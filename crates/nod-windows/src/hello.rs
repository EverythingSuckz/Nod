// Windows asks the owner, so never call `create` or `sign` from a thread that draws a window.
use nod_protocol::passkey::{public, raw, APPLICATION};
use nod_protocol::sshsig::PublicKey;
use std::fmt;
use std::sync::Mutex;
use windows::core::{Error, GUID, HRESULT, HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, NTE_NOT_FOUND};
use windows::Win32::Networking::WindowsWebServices::*;

const TIME_LIMIT_MS: u32 = 180_000;
const USER: &[u8] = b"nod";
static ASKING: Mutex<Option<GUID>> = Mutex::new(None);

pub struct Passkey {
    pub id: Vec<u8>,
    pub public: PublicKey,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HelloError {
    Canceled,
    NotSetUp,
    Missing,
    Unsupported,
    Other(String),
}

impl fmt::Display for HelloError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            Self::Canceled => "Windows Hello was canceled or got no answer",
            Self::NotSetUp => "Windows Hello is not set up on this PC",
            Self::Missing => "this PC's signing key is gone from Windows Hello; make a new one in Nod",
            Self::Unsupported => {
                "Windows Hello on this PC cannot make the kind of key GitHub accepts; approve on your phone instead"
            }
            Self::Other(reason) => return write!(f, "Windows Hello failed: {reason}"),
        })
    }
}

impl std::error::Error for HelloError {}

impl From<Error> for HelloError {
    fn from(e: Error) -> Self {
        let name = unsafe { WebAuthNGetErrorName(e.code()).to_string() }.unwrap_or_default();
        match name.as_str() {
            "NotAllowedError" => Self::Canceled,
            "NotSupportedError" | "ConstraintError" => Self::Unsupported,
            _ => {
                let HRESULT(code) = e.code();
                Self::Other(format!("{} ({code:#010x})", e.message().trim()))
            }
        }
    }
}

impl From<nod_protocol::Error> for HelloError {
    fn from(e: nod_protocol::Error) -> Self {
        Self::Other(e.to_string())
    }
}

unsafe fn bytes(start: *const u8, length: u32) -> Vec<u8> {
    if start.is_null() {
        Vec::new()
    } else {
        std::slice::from_raw_parts(start, length as usize).to_vec()
    }
}

fn hwnd(window: u64) -> HWND {
    HWND(window as *mut _)
}

// Windows signs the SHA-256 of these bytes, whatever they are.
fn client_data(data: &mut [u8]) -> WEBAUTHN_CLIENT_DATA {
    WEBAUTHN_CLIENT_DATA {
        dwVersion: WEBAUTHN_CLIENT_DATA_CURRENT_VERSION,
        cbClientDataJSON: data.len() as u32,
        pbClientDataJSON: data.as_mut_ptr(),
        pwszHashAlgId: WEBAUTHN_HASH_ALGORITHM_SHA_256,
    }
}

pub fn is_set_up() -> bool {
    unsafe { WebAuthNIsUserVerifyingPlatformAuthenticatorAvailable() }.is_ok_and(|yes| yes.as_bool())
}

fn ids() -> Result<Vec<Vec<u8>>, HelloError> {
    let application = HSTRING::from(APPLICATION);
    let options = WEBAUTHN_GET_CREDENTIALS_OPTIONS {
        dwVersion: WEBAUTHN_GET_CREDENTIALS_OPTIONS_VERSION_1,
        pwszRpId: PCWSTR(application.as_ptr()),
        bBrowserInPrivateMode: false.into(),
    };
    unsafe {
        let list = match WebAuthNGetPlatformCredentialList(&options) {
            Ok(list) => list,
            Err(e) if e.code() == NTE_NOT_FOUND => return Ok(Vec::new()),
            Err(e) => return Err(e.into()),
        };
        let found = (0..(*list).cCredentialDetails as usize)
            .map(|at| &**(*list).ppCredentialDetails.add(at))
            .map(|one| bytes(one.pbCredentialID, one.cbCredentialID))
            .collect();
        WebAuthNFreePlatformCredentialList(list);
        Ok(found)
    }
}

pub fn find(id: &[u8]) -> Result<(), HelloError> {
    if ids()?.iter().any(|known| known == id) {
        Ok(())
    } else {
        Err(HelloError::Missing)
    }
}

pub fn create(window: u64, pc: &str) -> Result<Passkey, HelloError> {
    if !is_set_up() {
        return Err(HelloError::NotSetUp);
    }
    let (application, nod, user) =
        (HSTRING::from(APPLICATION), HSTRING::from("Nod"), HSTRING::from(format!("Commits on {pc}")));
    let mut user_id = USER.to_vec();
    let mut kind = WEBAUTHN_COSE_CREDENTIAL_PARAMETER {
        dwVersion: WEBAUTHN_COSE_CREDENTIAL_PARAMETER_CURRENT_VERSION,
        pwszCredentialType: WEBAUTHN_CREDENTIAL_TYPE_PUBLIC_KEY,
        lAlg: WEBAUTHN_COSE_ALGORITHM_ECDSA_P256_WITH_SHA256,
    };
    let mut challenge = nod_protocol::random::<32>();
    let made = unsafe {
        WebAuthNAuthenticatorMakeCredential(
            hwnd(window),
            &WEBAUTHN_RP_ENTITY_INFORMATION {
                dwVersion: WEBAUTHN_RP_ENTITY_INFORMATION_CURRENT_VERSION,
                pwszId: PCWSTR(application.as_ptr()),
                pwszName: PCWSTR(nod.as_ptr()),
                pwszIcon: PCWSTR::null(),
            },
            &WEBAUTHN_USER_ENTITY_INFORMATION {
                dwVersion: WEBAUTHN_USER_ENTITY_INFORMATION_CURRENT_VERSION,
                cbId: user_id.len() as u32,
                pbId: user_id.as_mut_ptr(),
                pwszName: PCWSTR(user.as_ptr()),
                pwszIcon: PCWSTR::null(),
                pwszDisplayName: PCWSTR(user.as_ptr()),
            },
            &WEBAUTHN_COSE_CREDENTIAL_PARAMETERS { cCredentialParameters: 1, pCredentialParameters: &mut kind },
            &client_data(&mut challenge),
            Some(&WEBAUTHN_AUTHENTICATOR_MAKE_CREDENTIAL_OPTIONS {
                dwVersion: WEBAUTHN_AUTHENTICATOR_MAKE_CREDENTIAL_OPTIONS_VERSION_4,
                dwTimeoutMilliseconds: TIME_LIMIT_MS,
                dwAuthenticatorAttachment: WEBAUTHN_AUTHENTICATOR_ATTACHMENT_PLATFORM,
                bRequireResidentKey: true.into(),
                dwUserVerificationRequirement: WEBAUTHN_USER_VERIFICATION_REQUIREMENT_REQUIRED,
                dwAttestationConveyancePreference: WEBAUTHN_ATTESTATION_CONVEYANCE_PREFERENCE_NONE,
                ..Default::default()
            }),
        )?
    };
    let (id, auth) = unsafe {
        let parts = (
            bytes((*made).pbCredentialId, (*made).cbCredentialId),
            bytes((*made).pbAuthenticatorData, (*made).cbAuthenticatorData),
        );
        WebAuthNFreeCredentialAttestation(Some(made));
        parts
    };
    match public(&auth) {
        Ok(public) => Ok(Passkey { id, public }),
        Err(e) => {
            let _ = unsafe { WebAuthNDeletePlatformCredential(&id) };
            Err(e.into())
        }
    }
}

pub fn forget(id: &[u8]) -> Result<(), HelloError> {
    match find(id) {
        Ok(()) => unsafe { WebAuthNDeletePlatformCredential(id)? },
        Err(HelloError::Missing) => {}
        Err(e) => return Err(e),
    }
    Ok(())
}

pub fn keep_only(id: &[u8]) -> Result<(), HelloError> {
    for old in ids()?.iter().filter(|known| *known != id) {
        unsafe { WebAuthNDeletePlatformCredential(old)? };
    }
    Ok(())
}

pub fn sign(id: &[u8], data: &[u8], window: u64) -> Result<Vec<u8>, HelloError> {
    // For a key it does not have, Windows would ask for a phone or a USB key.
    find(id)?;
    let application = HSTRING::from(APPLICATION);
    let (mut id, mut data) = (id.to_vec(), data.to_vec());
    let mut key = WEBAUTHN_CREDENTIAL_EX {
        dwVersion: WEBAUTHN_CREDENTIAL_EX_CURRENT_VERSION,
        cbId: id.len() as u32,
        pbId: id.as_mut_ptr(),
        pwszCredentialType: WEBAUTHN_CREDENTIAL_TYPE_PUBLIC_KEY,
        dwTransports: WEBAUTHN_CTAP_TRANSPORT_INTERNAL,
    };
    let mut keys: [*mut WEBAUTHN_CREDENTIAL_EX; 1] = [&mut key];
    let mut allowed = WEBAUTHN_CREDENTIAL_LIST { cCredentials: 1, ppCredentials: keys.as_mut_ptr() };
    unsafe {
        let mut asking = WebAuthNGetCancellationId()?;
        *ASKING.lock().unwrap() = Some(asking);
        let signed = WebAuthNAuthenticatorGetAssertion(
            hwnd(window),
            &application,
            &client_data(&mut data),
            Some(&WEBAUTHN_AUTHENTICATOR_GET_ASSERTION_OPTIONS {
                dwVersion: WEBAUTHN_AUTHENTICATOR_GET_ASSERTION_OPTIONS_VERSION_4,
                dwTimeoutMilliseconds: TIME_LIMIT_MS,
                dwAuthenticatorAttachment: WEBAUTHN_AUTHENTICATOR_ATTACHMENT_PLATFORM,
                dwUserVerificationRequirement: WEBAUTHN_USER_VERIFICATION_REQUIREMENT_REQUIRED,
                pCancellationId: &mut asking,
                pAllowCredentialList: &mut allowed,
                ..Default::default()
            }),
        );
        *ASKING.lock().unwrap() = None;
        let signed = signed?;
        let auth = bytes((*signed).pbAuthenticatorData, (*signed).cbAuthenticatorData);
        let signature = bytes((*signed).pbSignature, (*signed).cbSignature);
        WebAuthNFreeAssertion(signed);
        Ok(raw(&auth, &signature)?)
    }
}

pub fn cancel() {
    if let Some(asking) = ASKING.lock().unwrap().take() {
        let _ = unsafe { WebAuthNCancelCurrentOperation(&asking) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_say_what_to_do() {
        let from = |code: u32| HelloError::from(Error::from_hresult(HRESULT(code as i32)));
        // Canceled by the owner, and a kind of key this PC cannot make.
        assert_eq!(from(0x8007_04c7), HelloError::Canceled);
        assert_eq!(from(0x8009_0029), HelloError::Unsupported);
        assert!(matches!(from(0x8000_ffff), HelloError::Other(_)));
    }

    // Only looks. Nothing here makes Windows ask the owner for anything.
    #[test]
    fn looking_for_a_key_asks_nothing() {
        let _ = is_set_up();
        assert_eq!(find(b"no such key"), Err(HelloError::Missing));
    }
}
