// The program that asks holds its file locked, so one nobody holds was left by one that was ended.
use crate::devices::{Devices, LinkKeys};
use crate::fsutil::lock;
use crate::net::push::{Pusher, Send};
use crate::paths::Paths;
use crate::store::SecretStore;
use anyhow::Result;
use nod_protocol::messages::{self, How, Id, ToPhone};
use nod_protocol::{b64, hex, random};
use std::fs::File;
use std::io::Read;
use std::path::PathBuf;
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

// Longer than a phone keeps a request.
const FORGOTTEN: Duration = Duration::from_secs(60 * 60);

pub struct Asked {
    path: PathBuf,
    file: File,
    phones: Vec<(String, Id)>,
}

impl Asked {
    pub fn keep(paths: &Paths, phones: Vec<(String, Id)>) -> Result<Self> {
        let dir = paths.asked_dir();
        let _held = lock(&dir)?;
        std::fs::create_dir_all(&dir)?;
        let path = dir.join(format!("{}.json", hex(&random::<8>())));
        let file = File::create_new(&path)?;
        file.try_lock()?;
        serde_json::to_writer(&file, &phones)?;
        Ok(Self { path, file, phones })
    }

    fn left(paths: &Paths) -> Vec<Self> {
        let dir = paths.asked_dir();
        if !dir.is_dir() {
            return Vec::new();
        }
        let Ok(_held) = lock(&dir) else { return Vec::new() };
        let files = std::fs::read_dir(&dir).into_iter().flatten().flatten();
        files.filter_map(|entry| Self::take(entry.path())).collect()
    }

    fn take(path: PathBuf) -> Option<Self> {
        let mut file = File::open(&path).ok()?;
        file.try_lock().ok()?;
        let mut text = String::new();
        file.read_to_string(&mut text).ok()?;
        let old = file.metadata().and_then(|about| about.modified()).ok()?.elapsed().is_ok_and(|age| age > FORGOTTEN);
        let phones = if old { Vec::new() } else { serde_json::from_str(&text).unwrap_or_default() };
        Some(Self { path, file, phones })
    }

    // Emptied first, so that nobody who gets hold of it in between has anything to tell.
    pub fn settle(self) {
        let _ = self.file.set_len(0);
        drop(self.file);
        let _ = std::fs::remove_file(self.path);
    }
}

pub fn waiting(paths: &Paths) -> bool {
    let dir = paths.asked_dir();
    if !dir.is_dir() {
        return false;
    }
    let Ok(_held) = lock(&dir) else { return true };
    let files = std::fs::read_dir(&dir).into_iter().flatten().flatten();
    files.filter_map(|entry| File::open(entry.path()).ok()).any(|file| file.try_lock().is_err())
}

// What cannot be told now is left for the next time.
pub fn take_back(paths: &Paths, store: &dyn SecretStore, devices: &Devices) -> Vec<JoinHandle<()>> {
    let pusher: Arc<Pusher> = Arc::default();
    let tell = |(phone, id): &(String, Id)| {
        let phone = devices.phone(phone)?;
        let keys = LinkKeys::load(store, &phone.id).ok()?;
        let done = ToPhone::Done { id: *id, how: How::Gone };
        let sealed = messages::seal_to_phone(&keys.key, &phone.link_key().ok()?, &done, b"").ok()?;
        Some((keys.sender, phone.push.clone(), sealed, b64(id)))
    };
    let told = |asked: Asked| {
        let words: Vec<_> = asked.phones.iter().filter_map(tell).collect();
        let pusher = pusher.clone();
        std::thread::spawn(move || {
            let how = |topic| Send { ttl: 600, urgent: false, topic: Some(topic) };
            if words.iter().all(|(from, to, sealed, topic)| pusher.send_once(from, to, sealed, how(topic)).is_ok()) {
                asked.settle();
            }
        })
    };
    Asked::left(paths).into_iter().map(told).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_nobody_is_asking_any_more_is_left() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::in_dir(dir.path());
        assert!(Asked::left(&paths).is_empty());

        let asking = Asked::keep(&paths, vec![("one".into(), [1; 16])]).unwrap();
        let ended = Asked::keep(&paths, vec![("two".into(), [2; 16])]).unwrap();
        assert!(Asked::left(&paths).is_empty(), "both are still being asked");
        assert!(waiting(&paths));

        drop(ended);
        let left = Asked::left(&paths);
        assert_eq!(left.iter().map(|asked| &asked.phones).collect::<Vec<_>>(), [&vec![("two".to_string(), [2; 16])]]);
        assert!(Asked::left(&paths).is_empty(), "somebody is already telling the phones");
        left.into_iter().for_each(Asked::settle);
        asking.settle();
        assert_eq!(std::fs::read_dir(paths.asked_dir()).unwrap().count(), 0);
        assert!(!waiting(&paths));
    }

    #[test]
    fn what_a_phone_has_long_dropped_and_what_cannot_be_read_is_not_told() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::in_dir(dir.path());
        let asked = Asked::keep(&paths, vec![("one".into(), [1; 16])]).unwrap();
        asked.file.set_modified(std::time::SystemTime::now() - FORGOTTEN * 2).unwrap();
        drop(asked);
        std::fs::write(paths.asked_dir().join("bad.json"), "[[").unwrap();
        let left = Asked::left(&paths);
        assert_eq!(left.len(), 2);
        assert!(left.iter().all(|asked| asked.phones.is_empty()));
    }
}
