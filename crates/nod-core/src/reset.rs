use crate::devices::Devices;
use crate::paths::Paths;
use crate::store::{link_target, SecretStore};
use anyhow::{Context, Result};
use std::io::ErrorKind;

// Git has to be put back first, or it would ask a Nod that can no longer sign.
pub fn erase(paths: &Paths, store: &dyn SecretStore) -> Result<()> {
    for phone in &Devices::load(paths).unwrap_or_default().phones {
        store.delete(&link_target(&phone.id))?;
    }
    let emptied = Devices::change(paths, |devices| {
        devices.pc = None;
        devices.phones.clear();
        devices.skip_github = false;
        Ok(())
    });
    let damaged = emptied.is_err().then(|| paths.devices_file());
    let files = [
        paths.settings_file(),
        paths.install_file(),
        paths.signing_key_file(),
        paths.allowed_signers_file(),
        paths.activity_file(),
        paths.old_activity_file(),
        paths.batch_file(),
        paths.spare_file(),
    ];
    for file in files.into_iter().chain(damaged) {
        match std::fs::remove_file(&file) {
            Err(e) if e.kind() != ErrorKind::NotFound => {
                return Err(e).with_context(|| format!("{} could not be deleted", file.display()))
            }
            _ => {}
        }
    }
    match std::fs::remove_dir_all(paths.asked_dir()) {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(e).context("what the phones were asked could not be deleted"),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devices::{Pc, Phone};
    use crate::store::MemoryStore;
    use crate::testing::hello;

    fn set() -> (tempfile::TempDir, Paths, MemoryStore, Phone) {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::in_dir(dir.path());
        let store = MemoryStore::default();
        let phone = Phone::from_hello(&hello("My phone"), 1).unwrap();
        store.set(&link_target(&phone.id), b"half of the link").unwrap();
        for file in [paths.settings_file(), paths.activity_file(), paths.batch_file()] {
            std::fs::write(file, "").unwrap();
        }
        (dir, paths, store, phone)
    }

    #[test]
    fn everything_is_erased_but_which_keys_are_on_github() {
        let (_dir, paths, store, phone) = set();
        Devices::change(&paths, |devices| {
            devices.pc = Some(Pc { name: "PC".into(), sign: phone.batch.clone(), ..Pc::default() });
            devices.phones.push(phone.clone());
            devices.put_on_github(&phone.sign);
            devices.skip_github = true;
            Ok(())
        })
        .unwrap();
        erase(&paths, &store).unwrap();
        let devices = Devices::load(&paths).unwrap();
        assert!(devices.pc.is_none() && devices.phones.is_empty() && !devices.skip_github);
        assert!(!devices.any_on_github());
        assert_eq!(devices.left_behind()[0].name, "My phone");
        assert!(store.get(&link_target(&phone.id)).unwrap().is_none());
        assert!(!paths.settings_file().exists() && !paths.activity_file().exists() && !paths.batch_file().exists());
        erase(&paths, &store).unwrap();
    }

    #[test]
    fn a_damaged_list_of_devices_does_not_stand_in_the_way() {
        let (_dir, paths, store, _) = set();
        std::fs::write(paths.devices_file(), "phones = 7").unwrap();
        erase(&paths, &store).unwrap();
        assert_eq!(Devices::load(&paths).unwrap(), Devices::default());
    }
}
