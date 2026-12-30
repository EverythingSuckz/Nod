use crate::object::SIG_BEGIN;
use crate::passkey::OWNER;
use crate::{Error, Result};
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD};
use base64::Engine;
use p256::ecdsa::signature::Verifier;
use sha2::{Digest, Sha256, Sha512};

const MAGIC: &[u8] = b"SSHSIG";
pub const NAMESPACE: &str = "git";
const HASH: &str = "sha512";
const ECDSA: &str = "ecdsa-sha2-nistp256";
const PASSKEY: &str = "sk-ecdsa-sha2-nistp256@openssh.com";
const LINE: usize = 70;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PublicKey {
    // 65 bytes: 0x04, then X and Y.
    P256(Vec<u8>),
    // The same, held by Windows Hello as a passkey for `application`.
    Passkey { point: Vec<u8>, application: String },
}

fn put(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
    out.extend_from_slice(bytes);
}

fn trimmed(bytes: &[u8]) -> &[u8] {
    let zeros = bytes.iter().take_while(|b| **b == 0).count();
    &bytes[zeros..]
}

fn put_number(out: &mut Vec<u8>, bytes: &[u8]) {
    let bytes = trimmed(bytes);
    if bytes.first().is_some_and(|b| b & 0x80 != 0) {
        put(out, &[&[0], bytes].concat());
    } else {
        put(out, bytes);
    }
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self) -> Result<&'a [u8]> {
        let bad = Error("the signature is malformed");
        let (size, rest) = self.0.split_at_checked(4).ok_or(bad)?;
        let size = u32::from_be_bytes(size.try_into().map_err(|_| bad)?) as usize;
        let (value, rest) = rest.split_at_checked(size).ok_or(bad)?;
        self.0 = rest;
        Ok(value)
    }

    fn end(&self) -> Result<()> {
        if self.0.is_empty() {
            Ok(())
        } else {
            Err(Error("the signature is malformed"))
        }
    }
}

impl PublicKey {
    pub fn p256(point: &[u8]) -> Result<Self> {
        if point.len() != 65 || p256::PublicKey::from_sec1_bytes(point).is_err() {
            return Err(Error("not a P-256 public key"));
        }
        Ok(PublicKey::P256(point.to_vec()))
    }

    pub fn passkey(point: &[u8], application: &str) -> Result<Self> {
        Self::p256(point)?;
        Ok(PublicKey::Passkey { point: point.to_vec(), application: application.into() })
    }

    fn name(&self) -> &'static str {
        match self {
            PublicKey::P256(_) => ECDSA,
            PublicKey::Passkey { .. } => PASSKEY,
        }
    }

    fn point(&self) -> &[u8] {
        match self {
            PublicKey::P256(point) | PublicKey::Passkey { point, .. } => point,
        }
    }

    pub fn blob(&self) -> Vec<u8> {
        let mut out = Vec::new();
        put(&mut out, self.name().as_bytes());
        put(&mut out, b"nistp256");
        put(&mut out, self.point());
        if let PublicKey::Passkey { application, .. } = self {
            put(&mut out, application.as_bytes());
        }
        out
    }

    pub fn from_blob(blob: &[u8]) -> Result<Self> {
        let unknown = Error("not a key Nod knows");
        let mut reader = Reader(blob);
        let (name, curve, point) = (reader.take()?, reader.take()?, reader.take()?);
        if curve != b"nistp256" {
            return Err(unknown);
        }
        let key = match name {
            name if name == ECDSA.as_bytes() => PublicKey::p256(point)?,
            name if name == PASSKEY.as_bytes() => {
                PublicKey::passkey(point, std::str::from_utf8(reader.take()?).map_err(|_| unknown)?)?
            }
            _ => return Err(unknown),
        };
        reader.end()?;
        Ok(key)
    }

    pub fn line(&self) -> String {
        format!("{} {}", self.name(), STANDARD.encode(self.blob()))
    }

    pub fn from_line(line: &str) -> Result<Self> {
        let mut parts = line.split_whitespace();
        let (Some(name), Some(blob)) = (parts.next(), parts.next()) else {
            return Err(Error("not a public key line"));
        };
        let key = Self::from_blob(&STANDARD.decode(blob).map_err(|_| Error("not a public key line"))?)?;
        if !key.line().starts_with(&format!("{name} ")) {
            return Err(Error("not a public key line"));
        }
        Ok(key)
    }

    pub fn fingerprint(&self) -> String {
        format!("SHA256:{}", STANDARD_NO_PAD.encode(Sha256::digest(self.blob())))
    }
}

// It names git, so the signature is good for nothing else.
pub fn to_sign(message: &[u8]) -> Vec<u8> {
    let mut out = MAGIC.to_vec();
    put(&mut out, NAMESPACE.as_bytes());
    put(&mut out, b"");
    put(&mut out, HASH.as_bytes());
    put(&mut out, &Sha512::digest(message));
    out
}

pub fn wrapped(application: &str, note: &[u8; 5], data: &[u8]) -> Vec<u8> {
    [&Sha256::digest(application)[..], note, &Sha256::digest(data)[..]].concat()
}

// `raw` is r then s, 32 bytes each. From a passkey, five bytes about the owner follow.
pub fn envelope(key: &PublicKey, raw: &[u8]) -> Result<Vec<u8>> {
    let wanted = if matches!(key, PublicKey::P256(_)) { 64 } else { 69 };
    if raw.len() != wanted {
        return Err(Error("the signature is malformed"));
    }
    let mut pair = Vec::new();
    put_number(&mut pair, &raw[..32]);
    put_number(&mut pair, &raw[32..64]);
    let mut signature = Vec::new();
    put(&mut signature, key.name().as_bytes());
    put(&mut signature, &pair);
    signature.extend_from_slice(&raw[64..]);
    let mut out = MAGIC.to_vec();
    out.extend_from_slice(&1u32.to_be_bytes());
    put(&mut out, &key.blob());
    put(&mut out, NAMESPACE.as_bytes());
    put(&mut out, b"");
    put(&mut out, HASH.as_bytes());
    put(&mut out, &signature);
    Ok(out)
}

fn fixed(number: &[u8]) -> Result<[u8; 32]> {
    let number = trimmed(number);
    let mut out = [0u8; 32];
    let start = 32usize.checked_sub(number.len()).ok_or(Error("the signature is malformed"))?;
    out[start..].copy_from_slice(number);
    Ok(out)
}

// Whether `envelope` is `key`'s signature over `message`, for git, and nothing else.
pub fn verify(key: &PublicKey, envelope: &[u8], message: &[u8]) -> Result<()> {
    let bad = Error("the signature does not match this commit and device");
    let body = envelope.strip_prefix(MAGIC).ok_or(bad)?.strip_prefix(&1u32.to_be_bytes()).ok_or(bad)?;
    let mut reader = Reader(body);
    let (blob, namespace, reserved, hash) = (reader.take()?, reader.take()?, reader.take()?, reader.take()?);
    let mut signature = Reader(reader.take()?);
    reader.end()?;
    if blob != key.blob() || namespace != NAMESPACE.as_bytes() || !reserved.is_empty() || hash != HASH.as_bytes() {
        return Err(bad);
    }
    let (name, mut pair) = (signature.take()?, Reader(signature.take()?));
    if name != key.name().as_bytes() {
        return Err(bad);
    }
    let signed = match key {
        PublicKey::P256(_) => {
            signature.end()?;
            to_sign(message)
        }
        PublicKey::Passkey { application, .. } => {
            let note: &[u8; 5] = signature.0.try_into().map_err(|_| bad)?;
            if note[0] & OWNER != OWNER {
                return Err(bad);
            }
            wrapped(application, note, &to_sign(message))
        }
    };
    let (r, s) = (fixed(pair.take()?)?, fixed(pair.take()?)?);
    pair.end()?;
    let raw = p256::ecdsa::Signature::from_scalars(r, s).map_err(|_| bad)?;
    let key = p256::ecdsa::VerifyingKey::from_sec1_bytes(key.point()).map_err(|_| bad)?;
    key.verify(&signed, &raw).map_err(|_| bad)
}

pub fn armor(envelope: &[u8]) -> String {
    let text = STANDARD.encode(envelope);
    let mut out = String::from(SIG_BEGIN);
    let mut rest = text.as_str();
    while !rest.is_empty() {
        let (line, more) = rest.split_at(rest.len().min(LINE));
        out.push_str(line);
        out.push('\n');
        rest = more;
    }
    out.push_str("-----END SSH SIGNATURE-----\n");
    out
}

pub fn dearmor(text: &str) -> Option<Vec<u8>> {
    let inside = text.strip_prefix(SIG_BEGIN)?.trim_end().strip_suffix("-----END SSH SIGNATURE-----")?;
    STANDARD.decode(inside.split_whitespace().collect::<String>()).ok()
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_signature_is_the_same_out_of_its_armor() {
        let envelope: Vec<u8> = (0..=255).collect();
        assert_eq!(dearmor(&armor(&envelope)), Some(envelope));
        assert_eq!(dearmor("-----BEGIN PGP SIGNATURE-----\nAAAA\n-----END PGP SIGNATURE-----\n"), None);
    }

    use super::*;
    use p256::ecdsa::signature::Signer;
    use p256::ecdsa::{Signature, SigningKey};

    fn key() -> (SigningKey, PublicKey) {
        let key = SigningKey::from_slice(&[7u8; 32]).unwrap();
        let point = key.verifying_key().to_encoded_point(false);
        (key, PublicKey::p256(point.as_bytes()).unwrap())
    }

    fn sign(message: &[u8]) -> (PublicKey, Vec<u8>) {
        let (secret, public) = key();
        let raw: Signature = secret.sign(&to_sign(message));
        let made = envelope(&public, &raw.to_bytes()).unwrap();
        (public, made)
    }

    fn sign_as_passkey(flags: u8, message: &[u8]) -> (PublicKey, Vec<u8>) {
        let (secret, public) = key();
        let public = PublicKey::passkey(public.point(), "ssh:nod").unwrap();
        let note = [flags, 0, 0, 1, 2];
        let raw: Signature = secret.sign(&wrapped("ssh:nod", &note, &to_sign(message)));
        let made = envelope(&public, &[&raw.to_bytes()[..], &note].concat()).unwrap();
        (public, made)
    }

    #[test]
    fn a_signature_fits_its_commit_and_key_only() {
        for (public, made) in [sign(b"tree a"), sign_as_passkey(5, b"tree a")] {
            assert_eq!(verify(&public, &made, b"tree a"), Ok(()));
            assert!(verify(&public, &made, b"tree b").is_err());
            let other = SigningKey::from_slice(&[8u8; 32]).unwrap();
            let point = other.verifying_key().to_encoded_point(false);
            assert!(verify(&PublicKey::p256(point.as_bytes()).unwrap(), &made, b"tree a").is_err());
            assert!(verify(&PublicKey::passkey(point.as_bytes(), "ssh:nod").unwrap(), &made, b"tree a").is_err());
        }
        let (public, made) = sign_as_passkey(5, b"tree a");
        let elsewhere = PublicKey::passkey(public.point(), "ssh:other").unwrap();
        assert!(verify(&elsewhere, &made, b"tree a").is_err());
    }

    #[test]
    fn a_passkey_counts_only_when_the_owner_was_checked() {
        for flags in [0, 1, 4] {
            let (public, made) = sign_as_passkey(flags, b"tree a");
            assert!(verify(&public, &made, b"tree a").is_err(), "{flags}");
        }
    }

    #[test]
    fn every_changed_or_missing_byte_is_noticed() {
        for (public, made) in [sign(b"tree a"), sign_as_passkey(5, b"tree a")] {
            for at in 0..made.len() {
                let mut bent = made.clone();
                bent[at] ^= 1;
                assert!(verify(&public, &bent, b"tree a").is_err(), "byte {at}");
                assert!(verify(&public, &made[..at], b"tree a").is_err());
            }
            assert!(verify(&public, &[made.as_slice(), b"x"].concat(), b"tree a").is_err());
        }
    }

    #[test]
    fn a_public_key_survives_being_written_down() {
        let (_, public) = key();
        assert_eq!(PublicKey::from_line(&format!("{} a comment", public.line())), Ok(public.clone()));
        let passkey = PublicKey::passkey(public.point(), "ssh:nod").unwrap();
        assert_eq!(PublicKey::from_line(&passkey.line()), Ok(passkey.clone()));
        assert!(PublicKey::from_line("ssh-ed25519 AAAA").is_err());
        assert!(PublicKey::from_line(&public.line().replace(ECDSA, PASSKEY)).is_err());
        for blob in [public.blob(), passkey.blob()] {
            assert!((0..blob.len()).all(|end| PublicKey::from_blob(&blob[..end]).is_err()));
            assert!(PublicKey::from_blob(&[&blob[..], b"x"].concat()).is_err());
        }
        assert!(public.fingerprint().starts_with("SHA256:"));
    }

    #[test]
    fn the_armor_has_lines_ssh_keygen_expects() {
        let text = armor(&[1; 200]);
        assert!(text.starts_with(SIG_BEGIN) && text.ends_with("\n-----END SSH SIGNATURE-----\n"));
        assert_eq!(text.lines().nth(1).unwrap().len(), 70);
        assert!(text.lines().all(|line| line.len() <= 70));
    }
}
