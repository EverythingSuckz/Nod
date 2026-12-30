// SSH calls a passkey a security key: a signature also covers the application and a note on the owner.
use crate::sshsig::PublicKey;
use crate::{Error, Result};
use sha2::{Digest, Sha256};

pub const APPLICATION: &str = "ssh:nod";
const PRESENT: u8 = 0x01;
const CHECKED: u8 = 0x04;
const COPYABLE: u8 = 0x08;
const HAS_KEY: u8 = 0x40;
pub(crate) const OWNER: u8 = PRESENT | CHECKED;
const BEFORE_X: &[u8] = &[0xa5, 1, 2, 3, 0x26, 0x20, 1, 0x21, 0x58, 0x20];
const BEFORE_Y: &[u8] = &[0x22, 0x58, 0x20];

// The note, five bytes: what was checked, and how often the key was used.
fn note(auth: &[u8]) -> Result<([u8; 5], &[u8])> {
    let rest = auth
        .strip_prefix(&Sha256::digest(APPLICATION)[..])
        .ok_or(Error("Windows Hello answered for another application"))?;
    let (note, rest) = rest.split_first_chunk().ok_or(Error("Windows Hello gave an answer that is cut off"))?;
    if note[0] & OWNER != OWNER {
        return Err(Error("Windows Hello did not check who was there"));
    }
    Ok((*note, rest))
}

pub fn public(auth: &[u8]) -> Result<PublicKey> {
    let bad = Error("Windows Hello made a key of an unknown kind");
    let (note, rest) = note(auth)?;
    if note[0] & COPYABLE != 0 {
        return Err(Error(
            "the key was saved where it can be copied to other devices; choose this Windows device instead",
        ));
    }
    if note[0] & HAS_KEY == 0 {
        return Err(bad);
    }
    let (length, rest) = rest.get(16..).and_then(|rest| rest.split_first_chunk()).ok_or(bad)?;
    let key = rest.get(usize::from(u16::from_be_bytes(*length))..).ok_or(bad)?;
    let (x, rest) = key.strip_prefix(BEFORE_X).and_then(|rest| rest.split_at_checked(32)).ok_or(bad)?;
    let y = rest.strip_prefix(BEFORE_Y).and_then(|rest| rest.get(..32)).ok_or(bad)?;
    PublicKey::passkey(&[&[4], x, y].concat(), APPLICATION)
}

pub fn raw(auth: &[u8], signature: &[u8]) -> Result<Vec<u8>> {
    let (note, rest) = note(auth)?;
    if !rest.is_empty() {
        return Err(Error("Windows Hello signed more than it was asked to"));
    }
    let signature = p256::ecdsa::Signature::from_der(signature).map_err(|_| Error("the signature is malformed"))?;
    Ok([&signature.to_bytes()[..], &note].concat())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sshsig::wrapped;
    use crate::unhex;
    use p256::ecdsa::signature::Verifier;

    // What Windows 11 25H2 answered for a key that was made as a test and then deleted.
    const MADE: &str = "b5d46918730cdc521c80f847b0c49fa12cfaf750bf480463d37636c21084ba3a450000000008987058cadc4b81b6e130de50dcbe96002096f449c47713f06164ebbe6dc7eb39267187ce3e395afbba40855da8fe50cb14a5010203262001215820bff5c5299693cb21242ad8235511083b7b81cc0453f923a72355d1631df560042258209d69733acf4784229c2add3cf39c0b6fa1a90f00d16b3ca08aca341d99df5cd2";
    const SIGNED: &str = "b5d46918730cdc521c80f847b0c49fa12cfaf750bf480463d37636c21084ba3a0500000001";
    const SIGNATURE: &str = "3046022100cebe8b0cc50320bc1b74943e3f4b7eb2c415e4faa2a08bcbf3d254de2185d7f7022100839f280d319f81ef9d3be5407f613addc398c3c750f4f2b93fce122229fa453d";

    #[test]
    fn what_windows_answers_is_understood() {
        let made = unhex(MADE).unwrap();
        let key = public(&made).unwrap();
        assert!(key.line().starts_with("sk-ecdsa-sha2-nistp256@openssh.com "), "a kind GitHub takes");
        let raw = raw(&unhex(SIGNED).unwrap(), &unhex(SIGNATURE).unwrap()).unwrap();
        assert_eq!((raw.len(), &raw[64..]), (69, &[5, 0, 0, 0, 1][..]));

        let mut over = b"SSHSIG\0\0\0\x03git\0\0\0\0\0\0\0\x06sha512\0\0\0\x40".to_vec();
        over.extend([7; 64]);
        let PublicKey::Passkey { point, application } = &key else { panic!() };
        let checker = p256::ecdsa::VerifyingKey::from_sec1_bytes(point).unwrap();
        let signature = p256::ecdsa::Signature::from_slice(&raw[..64]).unwrap();
        let signed = wrapped(application, raw[64..].try_into().unwrap(), &over);
        assert!(checker.verify(&signed, &signature).is_ok());
    }

    #[test]
    fn a_key_that_can_be_copied_or_an_owner_who_was_not_checked_is_refused() {
        let bent = |text: &str, flags: u8| {
            let mut bytes = unhex(text).unwrap();
            bytes[32] = flags;
            bytes
        };
        assert!(public(&bent(MADE, 0x4d)).unwrap_err().0.contains("copied"));
        assert!(public(&bent(MADE, 0x41)).is_err());
        assert!(public(&bent(MADE, 0x05)).is_err());
        let signature = unhex(SIGNATURE).unwrap();
        assert!(raw(&bent(SIGNED, 0x01), &signature).is_err());
        let mut other = unhex(SIGNED).unwrap();
        other[0] ^= 1;
        assert!(raw(&other, &signature).is_err());
    }

    #[test]
    fn an_answer_that_is_cut_off_is_an_error() {
        let (made, signed, signature) = (unhex(MADE).unwrap(), unhex(SIGNED).unwrap(), unhex(SIGNATURE).unwrap());
        assert!((0..made.len()).all(|end| public(&made[..end]).is_err()));
        assert!((0..signed.len()).all(|end| raw(&signed[..end], &signature).is_err()));
        assert!((0..signature.len()).all(|end| raw(&signed, &signature[..end]).is_err()));
        assert!(raw(&made, &signature).is_err());
    }
}
