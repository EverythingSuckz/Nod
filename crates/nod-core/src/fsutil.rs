use anyhow::{anyhow, bail, Context, Result};
use serde::de::DeserializeOwned;
use serde::Serialize;
use std::fs::{File, TryLockError};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const LOCK_LIMIT: Duration = Duration::from_secs(5);
const PAUSE: Duration = Duration::from_millis(20);

fn beside(path: &Path, ending: &str) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(ending);
    path.with_file_name(name)
}

pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = beside(path, &format!(".{}.tmp", std::process::id()));
    let mut file = File::create(&tmp)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    // Something else may have the old file open for a moment, such as a virus scanner.
    for _ in 0..10 {
        match std::fs::rename(&tmp, path) {
            Err(e) if e.kind() == ErrorKind::PermissionDenied => std::thread::sleep(PAUSE),
            done => return done,
        }
    }
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

// Held while a file is read, changed and written back. Let go when dropped, or when the program ends.
pub struct Lock(#[allow(dead_code)] File);

pub fn lock(path: &Path) -> Result<Lock> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let file = File::create(beside(path, ".lock")).with_context(|| format!("locking {}", path.display()))?;
    let started = Instant::now();
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(Lock(file)),
            Err(TryLockError::WouldBlock) if started.elapsed() < LOCK_LIMIT => std::thread::sleep(PAUSE),
            Err(TryLockError::WouldBlock) => bail!("{} is in use by another program", path.display()),
            Err(TryLockError::Error(e)) => return Err(e).with_context(|| format!("locking {}", path.display())),
        }
    }
}

pub fn read_if_there(path: &Path) -> Result<Option<String>> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| format!("reading {}", path.display())),
    }
}

// Never replaced with defaults when it cannot be read: that would throw away what the owner had.
pub fn load_toml<T: DeserializeOwned + Default>(path: &Path) -> Result<T> {
    let Some(text) = read_if_there(path)? else { return Ok(T::default()) };
    toml::from_str(&text).map_err(|e| {
        let line = 1 + e.span().map_or(0, |at| text[..at.start].matches('\n').count());
        anyhow!("{} cannot be read, line {line}: {}", path.display(), e.message())
    })
}

pub fn change_toml<T, R>(path: &Path, change: impl FnOnce(&mut T) -> Result<R>) -> Result<R>
where
    T: Serialize + DeserializeOwned + Default,
{
    let _held = lock(path)?;
    let mut value: T = load_toml(path)?;
    let result = change(&mut value)?;
    write_atomic(path, toml::to_string_pretty(&value)?.as_bytes())
        .with_context(|| format!("writing {}", path.display()))?;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    type Map = BTreeMap<String, u32>;

    #[test]
    fn writing_makes_the_folder_and_replaces_what_was_there() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a").join("b.txt");
        write_atomic(&path, b"one").unwrap();
        write_atomic(&path, b"two").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"two");
        assert_eq!(std::fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
    }

    #[test]
    fn a_damaged_file_is_an_error_that_names_it_and_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("devices.toml");
        assert!(load_toml::<Map>(&path).unwrap().is_empty());
        std::fs::write(&path, "this is = = not toml").unwrap();
        let error = format!("{:#}", load_toml::<Map>(&path).unwrap_err());
        assert!(error.contains("devices.toml"), "{error}");
        assert!(change_toml(&path, |map: &mut Map| Ok(map.insert("a".into(), 1))).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "this is = = not toml");
    }

    #[test]
    fn changes_made_at_the_same_moment_are_all_kept() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("count.toml");
        std::thread::scope(|scope| {
            for thread in 0..8u32 {
                let path = &path;
                scope.spawn(move || {
                    for turn in 0..5u32 {
                        change_toml(path, |map: &mut Map| Ok(map.insert(format!("k{thread}_{turn}"), 1))).unwrap();
                    }
                });
            }
        });
        assert_eq!(load_toml::<Map>(&path).unwrap().len(), 40);
    }
}
