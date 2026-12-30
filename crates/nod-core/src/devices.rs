use crate::fsutil;
use crate::paths::Paths;
use crate::store::{link_target, SecretStore};
use anyhow::{anyhow, ensure, Context, Result};
use nod_protocol::hpke::KeyPair;
use nod_protocol::link::Hello;
use nod_protocol::messages::Push;
use nod_protocol::sshsig::PublicKey;
use nod_protocol::{hex, random, unb64_exact};
use serde::{Deserialize, Serialize};
use std::fmt::Write;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pc {
    pub name: String,
    pub sign: String,
    #[serde(default)]
    pub passkey: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Phone {
    pub id: String,
    pub name: String,
    pub linked_at: u64,
    // Set once it has signed a test that went out by push and came back through a relay.
    #[serde(default)]
    pub works: bool,
    pub link_key: String,
    pub sign: String,
    pub batch: String,
    pub mailbox: String,
    #[serde(default)]
    pub card_at: u64,
    pub push: Push,
}

pub const PC: &str = "pc";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Former {
    pub key: String,
    pub device: String,
    pub name: String,
    pub kept: bool,
}

// What a device that is gone from here still has on GitHub. The name may be empty.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeftBehind {
    pub device: String,
    pub name: String,
    pub keys: Vec<String>,
}

impl LeftBehind {
    pub fn is_pc(&self) -> bool {
        self.device == PC
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Devices {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub on_github: Vec<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub skip_github: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pc: Option<Pc>,
    pub phones: Vec<Phone>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub former: Vec<Former>,
}

pub struct LinkKeys {
    pub key: KeyPair,
    pub sender: KeyPair,
}

impl LinkKeys {
    pub fn generate() -> Self {
        Self { key: KeyPair::generate(), sender: KeyPair::generate() }
    }

    pub fn save(&self, store: &dyn SecretStore, id: &str) -> Result<()> {
        store.set(&link_target(id), &[self.key.to_bytes(), self.sender.to_bytes()].concat())
    }

    pub fn load(store: &dyn SecretStore, id: &str) -> Result<Self> {
        let bytes = store.get(&link_target(id))?.context("the keys for this phone are gone; link it again")?;
        ensure!(bytes.len() == 64, "the keys for this phone are damaged; link it again");
        Ok(Self { key: KeyPair::from_bytes(&bytes[..32])?, sender: KeyPair::from_bytes(&bytes[32..])? })
    }
}

impl Pc {
    pub fn sign_key(&self) -> Result<PublicKey> {
        Ok(PublicKey::from_line(&self.sign)?)
    }
}

impl Phone {
    pub fn from_hello(hello: &Hello, now: u64) -> Result<Self> {
        Ok(Self {
            id: hex(&random::<16>()),
            name: hello.name.clone(),
            linked_at: now,
            works: false,
            link_key: hello.key.clone(),
            sign: hello.sign_key()?.line(),
            batch: hello.batch_key()?.line(),
            mailbox: hello.mailbox.clone(),
            card_at: 0,
            push: hello.push.clone(),
        })
    }

    pub fn link_key(&self) -> Result<[u8; 65]> {
        Ok(unb64_exact(&self.link_key)?)
    }

    pub fn sign_key(&self) -> Result<PublicKey> {
        Ok(PublicKey::from_line(&self.sign)?)
    }

    pub fn batch_key(&self) -> Result<PublicKey> {
        Ok(PublicKey::from_line(&self.batch)?)
    }
}

impl Devices {
    pub fn load(paths: &Paths) -> Result<Self> {
        let mut devices: Self = fsutil::load_toml(&paths.devices_file())?;
        let check = || -> Result<()> {
            if let Some(pc) = &devices.pc {
                pc.sign_key()?;
            }
            for phone in &devices.phones {
                phone.link_key()?;
                phone.sign_key()?;
                phone.batch_key()?;
                phone.push.check()?;
            }
            Ok(())
        };
        check().with_context(|| format!("{} cannot be read", paths.devices_file().display()))?;
        devices.settle(&[]);
        Ok(devices)
    }

    pub fn change<R>(paths: &Paths, change: impl FnOnce(&mut Devices) -> Result<R>) -> Result<R> {
        fsutil::change_toml(&paths.devices_file(), |devices: &mut Self| {
            devices.settle(&[]);
            let before = devices.owners();
            let result = change(devices)?;
            devices.settle(&before);
            Ok(result)
        })
    }

    fn owners(&self) -> Vec<Former> {
        let pc = self.pc.iter().map(|pc| (PC, &pc.name, &pc.sign));
        let phones =
            self.phones.iter().flat_map(|p| [(p.id.as_str(), &p.name, &p.sign), (p.id.as_str(), &p.name, &p.batch)]);
        let owner = |(device, name, line): (&str, &String, &String)| {
            Some(Former { key: fingerprint(line)?, device: device.into(), name: name.clone(), kept: false })
        };
        pc.chain(phones).filter_map(owner).collect()
    }

    fn settle(&mut self, before: &[Former]) {
        let ours = self.owners();
        let gone = |key: &String| !ours.iter().any(|owner| owner.key == *key);
        self.former.retain(|former| gone(&former.key) && self.on_github.contains(&former.key));
        for key in self.on_github.iter().filter(|key| gone(key)) {
            if !self.former.iter().any(|former| former.key == *key) {
                let known = before.iter().find(|owner| owner.key == *key).cloned();
                self.former.push(known.unwrap_or_else(|| Former { key: key.clone(), ..Former::default() }));
            }
        }
    }

    pub fn left_behind(&self) -> Vec<LeftBehind> {
        let mut left: Vec<LeftBehind> = Vec::new();
        for former in self.former.iter().filter(|former| !former.kept) {
            match left.iter_mut().find(|left| left.device == former.device) {
                Some(left) => left.keys.push(former.key.clone()),
                None => left.push(LeftBehind {
                    device: former.device.clone(),
                    name: former.name.clone(),
                    keys: vec![former.key.clone()],
                }),
            }
        }
        left
    }

    pub fn leave_on_github(&mut self, device: &str) {
        self.former.iter_mut().filter(|former| former.device == device).for_each(|former| former.kept = true);
    }

    pub fn take_off_github(&mut self, key: &str) {
        self.on_github.retain(|print| print != key);
    }

    pub fn any_on_github(&self) -> bool {
        self.all_keys().iter().any(|(_, line)| self.is_on_github(line))
    }

    pub fn phone(&self, id: &str) -> Option<&Phone> {
        self.phones.iter().find(|phone| phone.id == id)
    }

    pub fn main_key(&self) -> Option<&str> {
        self.pc.as_ref().map(|pc| pc.sign.as_str()).or(self.phones.first().map(|phone| phone.sign.as_str()))
    }

    pub fn all_keys(&self) -> Vec<(String, &str)> {
        let mut keys = Vec::new();
        if let Some(pc) = &self.pc {
            keys.push((pc.name.clone(), pc.sign.as_str()));
        }
        for phone in &self.phones {
            keys.push((phone.name.clone(), phone.sign.as_str()));
            keys.push((format!("{} (batches)", phone.name), phone.batch.as_str()));
        }
        keys
    }

    pub fn is_on_github(&self, line: &str) -> bool {
        fingerprint(line).is_some_and(|print| self.on_github.contains(&print))
    }

    pub fn github_left(&self) -> Vec<(String, &str)> {
        self.all_keys().into_iter().filter(|(_, line)| !self.is_on_github(line)).collect()
    }

    pub fn put_on_github(&mut self, line: &str) {
        self.skip_github = false;
        self.on_github.extend(fingerprint(line).filter(|_| !self.is_on_github(line)));
    }

    pub fn owns(&self, line: &str) -> bool {
        let Ok(key) = PublicKey::from_line(line) else { return false };
        self.all_keys().iter().any(|(_, ours)| PublicKey::from_line(ours).is_ok_and(|ours| ours == key))
    }

    pub fn allowed_signers(&self, email: &str) -> String {
        let clean =
            !email.is_empty() && !email.contains(|c: char| c.is_whitespace() || c.is_control() || "\",*?!".contains(c));
        let who = if clean { email } else { "owner" };
        let mut text = String::new();
        for (_, line) in self.all_keys() {
            let _ = writeln!(text, "{who} namespaces=\"git\" {line}");
        }
        text
    }
}

fn fingerprint(line: &str) -> Option<String> {
    PublicKey::from_line(line).ok().map(|key| key.fingerprint())
}

pub fn remove_phone(paths: &Paths, store: &dyn SecretStore, id: &str) -> Result<Phone> {
    let phone = Devices::change(paths, |devices| {
        let at = devices
            .phones
            .iter()
            .position(|phone| phone.id == id)
            .ok_or_else(|| anyhow!("that phone is not linked"))?;
        Ok(devices.phones.remove(at))
    })?;
    store.delete(&link_target(id))?;
    Ok(phone)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::MemoryStore;
    use crate::testing::hello;

    fn paths() -> (tempfile::TempDir, Paths) {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::in_dir(dir.path());
        (dir, paths)
    }

    #[test]
    fn a_phone_is_kept_and_forgotten_along_with_its_keys() {
        let (_dir, paths) = paths();
        let store = MemoryStore::default();
        let phone = Phone::from_hello(&hello("My phone"), 100).unwrap();
        let keys = LinkKeys::generate();
        keys.save(&store, &phone.id).unwrap();
        Devices::change(&paths, |devices| {
            devices.phones.push(phone.clone());
            Ok(())
        })
        .unwrap();

        let devices = Devices::load(&paths).unwrap();
        assert_eq!(devices.phone(&phone.id), Some(&phone));
        assert_eq!(devices.main_key(), Some(phone.sign.as_str()));
        assert_eq!(LinkKeys::load(&store, &phone.id).unwrap().key.public(), keys.key.public());

        remove_phone(&paths, &store, &phone.id).unwrap();
        assert!(Devices::load(&paths).unwrap().phones.is_empty());
        assert!(LinkKeys::load(&store, &phone.id).is_err());
        assert!(remove_phone(&paths, &store, &phone.id).is_err());
    }

    #[test]
    fn a_file_with_a_damaged_key_is_an_error_that_names_it() {
        let (_dir, paths) = paths();
        Devices::change(&paths, |devices| {
            devices.pc = Some(Pc { name: "PC".into(), sign: "ecdsa-sha2-nistp256 AAAA".into(), ..Pc::default() });
            Ok(())
        })
        .unwrap();
        assert!(format!("{:#}", Devices::load(&paths).unwrap_err()).contains("devices.toml"));
    }

    #[test]
    fn a_key_counts_as_on_github_until_it_is_replaced() {
        let (_dir, paths) = paths();
        let [phone, next] = [1, 2].map(|now| Phone::from_hello(&hello("My phone"), now).unwrap());
        let left =
            |devices: &Devices| devices.github_left().iter().map(|(_, line)| line.to_string()).collect::<Vec<_>>();
        Devices::change(&paths, |devices| {
            devices.phones.push(phone.clone());
            devices.put_on_github(&phone.sign);
            devices.put_on_github(&phone.sign);
            Ok(())
        })
        .unwrap();
        let mut devices = Devices::load(&paths).unwrap();
        assert_eq!((left(&devices), devices.on_github.len()), (vec![phone.batch.clone()], 1));

        devices.phones = vec![next.clone()];
        assert_eq!(left(&devices), [next.sign.clone(), next.batch.clone()]);
        devices.put_on_github(&next.batch);
        assert_eq!(left(&devices), [next.sign]);
        devices.skip_github = true;
        devices.put_on_github(&next.batch);
        assert!(!devices.skip_github, "whoever adds a key does use GitHub");
    }

    #[test]
    fn keys_that_an_unlinked_phone_left_on_github_are_remembered_until_they_are_dealt_with() {
        let (_dir, paths) = paths();
        let store = MemoryStore::default();
        let phone = Phone::from_hello(&hello("My phone"), 1).unwrap();
        let link = |phone: &Phone| {
            Devices::change(&paths, |devices| {
                devices.phones.push(phone.clone());
                Ok(())
            })
            .unwrap()
        };
        let left = || Devices::load(&paths).unwrap().left_behind();
        link(&phone);
        Devices::change(&paths, |devices| {
            devices.put_on_github(&phone.sign);
            Ok(())
        })
        .unwrap();
        assert!(left().is_empty(), "a linked phone leaves nothing behind");

        remove_phone(&paths, &store, &phone.id).unwrap();
        let sign = phone.sign_key().unwrap().fingerprint();
        let want = LeftBehind { device: phone.id.clone(), name: "My phone".into(), keys: vec![sign.clone()] };
        assert_eq!(left(), std::slice::from_ref(&want), "the batch key never was on GitHub");

        let again = Phone { id: "again".into(), ..phone.clone() };
        link(&again);
        let devices = Devices::load(&paths).unwrap();
        assert!(devices.is_on_github(&phone.sign) && devices.left_behind().is_empty());

        remove_phone(&paths, &store, "again").unwrap();
        Devices::change(&paths, |devices| {
            devices.leave_on_github("again");
            Ok(())
        })
        .unwrap();
        assert!(left().is_empty(), "the owner leaves them there");
        link(&phone);
        assert!(Devices::load(&paths).unwrap().is_on_github(&phone.sign));

        remove_phone(&paths, &store, &phone.id).unwrap();
        assert_eq!(left(), [want], "a phone unlinked anew is asked about anew");
        Devices::change(&paths, |devices| {
            devices.take_off_github(&sign);
            Ok(())
        })
        .unwrap();
        assert!(left().is_empty());
        link(&phone);
        assert!(!Devices::load(&paths).unwrap().is_on_github(&phone.sign));
    }

    #[test]
    fn keys_left_on_github_before_nod_kept_names_are_still_found() {
        let (_dir, paths) = paths();
        std::fs::write(paths.devices_file(), "on_github = [\"SHA256:one\", \"SHA256:two\"]\nphones = []\n").unwrap();
        let keys = vec!["SHA256:one".to_string(), "SHA256:two".into()];
        let want = LeftBehind { device: String::new(), name: String::new(), keys };
        assert_eq!(Devices::load(&paths).unwrap().left_behind(), [want]);
        Devices::change(&paths, |devices| {
            devices.leave_on_github("");
            Ok(())
        })
        .unwrap();
        assert!(Devices::load(&paths).unwrap().left_behind().is_empty());
    }

    #[test]
    fn a_new_key_for_the_pc_leaves_the_old_one_behind() {
        let (_dir, paths) = paths();
        let [old, new] = [1, 2].map(|now| Phone::from_hello(&hello("Any"), now).unwrap().sign);
        for sign in [&old, &new] {
            Devices::change(&paths, |devices| {
                devices.pc = Some(Pc { name: "PC".into(), sign: sign.clone(), ..Pc::default() });
                devices.put_on_github(sign);
                Ok(())
            })
            .unwrap();
        }
        let left = Devices::load(&paths).unwrap().left_behind();
        assert_eq!((left.len(), left[0].name.as_str(), left[0].is_pc()), (1, "PC", true));
        assert_eq!(left[0].keys, [PublicKey::from_line(&old).unwrap().fingerprint()]);
    }

    #[test]
    fn the_list_of_signers_holds_every_key_and_no_stray_words() {
        let phone = Phone::from_hello(&hello("My phone"), 100).unwrap();
        let devices = Devices { phones: vec![phone.clone()], ..Devices::default() };
        let text = devices.allowed_signers("me@example.com");
        assert_eq!(text.lines().count(), 2);
        assert!(text.starts_with("me@example.com namespaces=\"git\" ecdsa-sha2-nistp256 "));
        for odd in ["", "a b", "x\ny", "*", "a,b"] {
            assert!(devices.allowed_signers(odd).starts_with("owner "), "{odd:?}");
        }
        assert!(devices.owns(&phone.batch));
        assert!(devices.owns(&format!("{} a comment", phone.sign)));
        assert!(!devices.owns(&Phone::from_hello(&hello("Other"), 1).unwrap().sign));
    }
}
