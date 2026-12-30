use anyhow::{anyhow, bail, Result};
use nod_core::store::{Secret, SecretStore};
use windows::core::{HRESULT, PCWSTR, PWSTR};
use windows::Win32::Security::Credentials::{
    CredDeleteW, CredFree, CredReadW, CredWriteW, CREDENTIALW, CRED_FLAGS, CRED_PERSIST_LOCAL_MACHINE,
    CRED_TYPE_GENERIC,
};
use zeroize::Zeroizing;

const NOT_FOUND: HRESULT = HRESULT(0x80070490u32 as i32);
const MAX_BLOB: usize = 2560;

pub struct CredentialManagerStore;

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

impl SecretStore for CredentialManagerStore {
    fn get(&self, target: &str) -> Result<Option<Secret>> {
        let target = wide(target);
        let mut cred: *mut CREDENTIALW = std::ptr::null_mut();
        match unsafe { CredReadW(PCWSTR(target.as_ptr()), CRED_TYPE_GENERIC, None, &mut cred) } {
            Ok(()) => {}
            Err(e) if e.code() == NOT_FOUND => return Ok(None),
            Err(e) => return Err(anyhow!("reading the credential failed: {e}")),
        }
        let secret = unsafe {
            let blob = (*cred).CredentialBlob;
            let len = (*cred).CredentialBlobSize as usize;
            let copy = Zeroizing::new(std::slice::from_raw_parts(blob, len).to_vec());
            std::ptr::write_bytes(blob, 0, len);
            CredFree(cred as *const _);
            copy
        };
        Ok(Some(secret))
    }

    fn set(&self, target: &str, secret: &[u8]) -> Result<()> {
        if secret.len() > MAX_BLOB {
            bail!("secret is longer than Credential Manager allows ({MAX_BLOB} bytes)");
        }
        let target = wide(target);
        let user = wide("nod");
        let mut blob = Zeroizing::new(secret.to_vec());
        let cred = CREDENTIALW {
            Flags: CRED_FLAGS(0),
            Type: CRED_TYPE_GENERIC,
            TargetName: PWSTR(target.as_ptr() as *mut u16),
            CredentialBlobSize: blob.len() as u32,
            CredentialBlob: blob.as_mut_ptr(),
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            UserName: PWSTR(user.as_ptr() as *mut u16),
            ..Default::default()
        };
        unsafe { CredWriteW(&cred, 0) }.map_err(|e| anyhow!("writing the credential failed: {e}"))
    }

    fn delete(&self, target: &str) -> Result<bool> {
        let target = wide(target);
        match unsafe { CredDeleteW(PCWSTR(target.as_ptr()), CRED_TYPE_GENERIC, None) } {
            Ok(()) => Ok(true),
            Err(e) if e.code() == NOT_FOUND => Ok(false),
            Err(e) => Err(anyhow!("deleting the credential failed: {e}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target() -> String {
        format!("Nod/test/{}", nod_protocol::hex(&nod_protocol::random::<16>()))
    }

    #[test]
    fn credential_manager_round_trips() {
        let store = CredentialManagerStore;
        let name = target();
        assert!(store.get(&name).unwrap().is_none());
        store.set(&name, "p%ss w\u{e9}rd ".as_bytes()).unwrap();
        assert_eq!(&store.get(&name).unwrap().unwrap()[..], "p%ss w\u{e9}rd ".as_bytes());
        store.set(&name, b"replaced").unwrap();
        assert_eq!(&store.get(&name).unwrap().unwrap()[..], b"replaced");
        assert!(store.delete(&name).unwrap());
        assert!(store.get(&name).unwrap().is_none());
        assert!(!store.delete(&name).unwrap());
    }

    #[test]
    fn oversized_secrets_are_refused() {
        let store = CredentialManagerStore;
        assert!(store.set(&target(), &vec![b'x'; 3000]).is_err());
    }
}
