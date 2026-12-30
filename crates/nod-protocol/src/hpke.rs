// RFC 9180: DHKEM(P-256, HKDF-SHA256), HKDF-SHA256, AES-128-GCM, one message per context.
use crate::{random, Error, Result};
use aes_gcm::aead::{Aead, Payload};
use aes_gcm::{Aes128Gcm, KeyInit};
use hkdf::Hkdf;
use p256::elliptic_curve::sec1::ToEncodedPoint;
use p256::{PublicKey, SecretKey};
use sha2::Sha256;

pub const PUBLIC_LEN: usize = 65;
const TAG_LEN: usize = 16;
const MODE_PSK: u8 = 1;
const MODE_AUTH: u8 = 2;
const KEM_SUITE: &[u8] = b"KEM\x00\x10";
const SUITE: &[u8] = b"HPKE\x00\x10\x00\x01\x00\x01";

pub const OVERHEAD: usize = PUBLIC_LEN + TAG_LEN;

#[derive(Clone)]
pub struct KeyPair(SecretKey);

impl KeyPair {
    pub fn generate() -> Self {
        loop {
            if let Ok(key) = SecretKey::from_slice(&random::<32>()) {
                return Self(key);
            }
        }
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        SecretKey::from_slice(bytes).map(Self).map_err(|_| Error("not a P-256 private key"))
    }

    pub fn to_bytes(&self) -> [u8; 32] {
        self.0.to_bytes().into()
    }

    pub fn public(&self) -> [u8; PUBLIC_LEN] {
        let mut out = [0u8; PUBLIC_LEN];
        out.copy_from_slice(self.0.public_key().to_encoded_point(false).as_bytes());
        out
    }

    pub fn agree(&self, with: &[u8]) -> Result<[u8; 32]> {
        if with.len() != PUBLIC_LEN {
            return Err(Error("not a P-256 public key"));
        }
        let with = PublicKey::from_sec1_bytes(with).map_err(|_| Error("not a P-256 public key"))?;
        let shared = p256::ecdh::diffie_hellman(self.0.to_nonzero_scalar(), with.as_affine());
        Ok((*shared.raw_secret_bytes()).into())
    }

    pub(crate) fn secret(&self) -> &SecretKey {
        &self.0
    }
}

fn extract(suite: &[u8], salt: &[u8], label: &str, ikm: &[u8]) -> Hkdf<Sha256> {
    let ikm = [b"HPKE-v1", suite, label.as_bytes(), ikm].concat();
    Hkdf::new(Some(salt), &ikm)
}

fn extract_bytes(suite: &[u8], salt: &[u8], label: &str, ikm: &[u8]) -> [u8; 32] {
    let ikm = [b"HPKE-v1", suite, label.as_bytes(), ikm].concat();
    Hkdf::<Sha256>::extract(Some(salt), &ikm).0.into()
}

fn expand<const N: usize>(prk: &Hkdf<Sha256>, suite: &[u8], label: &str, info: &[u8]) -> [u8; N] {
    let info = [&(N as u16).to_be_bytes(), b"HPKE-v1".as_slice(), suite, label.as_bytes(), info].concat();
    let mut out = [0u8; N];
    prk.expand(&info, &mut out).expect("32 bytes always fit");
    out
}

fn kem(dh: &[u8], context: &[u8]) -> [u8; 32] {
    expand(&extract(KEM_SUITE, b"", "eae_prk", dh), KEM_SUITE, "shared_secret", context)
}

fn schedule(mode: u8, shared: &[u8; 32], info: &[u8], psk: &[u8], psk_id: &[u8]) -> (Aes128Gcm, [u8; 12]) {
    let context =
        [&[mode][..], &extract_bytes(SUITE, b"", "psk_id_hash", psk_id), &extract_bytes(SUITE, b"", "info_hash", info)]
            .concat();
    let secret = extract(SUITE, shared, "secret", psk);
    let key: [u8; 16] = expand(&secret, SUITE, "key", &context);
    let nonce: [u8; 12] = expand(&secret, SUITE, "base_nonce", &context);
    (Aes128Gcm::new(&key.into()), nonce)
}

fn finish(cipher: (Aes128Gcm, [u8; 12]), enc: &[u8], aad: &[u8], plain: &[u8]) -> Vec<u8> {
    let sealed = cipher.0.encrypt(&cipher.1.into(), Payload { msg: plain, aad }).expect("the message is small");
    [enc, &sealed].concat()
}

fn start(cipher: (Aes128Gcm, [u8; 12]), aad: &[u8], sealed: &[u8]) -> Result<Vec<u8>> {
    cipher.0.decrypt(&cipher.1.into(), Payload { msg: sealed, aad }).map_err(|_| Error("did not open"))
}

fn split(sealed: &[u8]) -> Result<(&[u8], &[u8])> {
    sealed.split_at_checked(PUBLIC_LEN).ok_or(Error("did not open"))
}

fn seal_psk_with(
    eph: &KeyPair,
    to: &[u8],
    psk: &[u8],
    psk_id: &[u8],
    info: &[u8],
    aad: &[u8],
    plain: &[u8],
) -> Result<Vec<u8>> {
    let enc = eph.public();
    let shared = kem(&eph.agree(to)?, &[&enc, to].concat());
    Ok(finish(schedule(MODE_PSK, &shared, info, psk, psk_id), &enc, aad, plain))
}

pub fn seal_psk(to: &[u8], psk: &[u8], psk_id: &[u8], info: &[u8], aad: &[u8], plain: &[u8]) -> Result<Vec<u8>> {
    seal_psk_with(&KeyPair::generate(), to, psk, psk_id, info, aad, plain)
}

pub fn open_psk(me: &KeyPair, psk: &[u8], psk_id: &[u8], info: &[u8], aad: &[u8], sealed: &[u8]) -> Result<Vec<u8>> {
    let (enc, sealed) = split(sealed)?;
    let shared = kem(&me.agree(enc)?, &[enc, &me.public()].concat());
    start(schedule(MODE_PSK, &shared, info, psk, psk_id), aad, sealed)
}

fn seal_auth_with(eph: &KeyPair, from: &KeyPair, to: &[u8], info: &[u8], aad: &[u8], plain: &[u8]) -> Result<Vec<u8>> {
    let enc = eph.public();
    let dh = [eph.agree(to)?, from.agree(to)?].concat();
    let shared = kem(&dh, &[&enc, to, &from.public()].concat());
    Ok(finish(schedule(MODE_AUTH, &shared, info, b"", b""), &enc, aad, plain))
}

pub fn seal_auth(from: &KeyPair, to: &[u8], info: &[u8], aad: &[u8], plain: &[u8]) -> Result<Vec<u8>> {
    seal_auth_with(&KeyPair::generate(), from, to, info, aad, plain)
}

pub fn open_auth(me: &KeyPair, from: &[u8], info: &[u8], aad: &[u8], sealed: &[u8]) -> Result<Vec<u8>> {
    let (enc, sealed) = split(sealed)?;
    let dh = [me.agree(enc)?, me.agree(from)?].concat();
    let shared = kem(&dh, &[enc, &me.public(), from].concat());
    start(schedule(MODE_AUTH, &shared, info, b"", b""), aad, sealed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::unhex;

    fn vectors() -> serde_json::Value {
        let all: serde_json::Value = serde_json::from_str(include_str!("../../../protocol/vectors.json")).unwrap();
        all["hpke"].clone()
    }

    #[test]
    fn it_matches_the_published_vectors() {
        let mut seen = Vec::new();
        for v in vectors().as_array().unwrap() {
            let get = |name: &str| unhex(v[name].as_str().unwrap_or("")).unwrap();
            let eph = KeyPair::from_bytes(&get("skEm")).unwrap();
            let me = KeyPair::from_bytes(&get("skRm")).unwrap();
            assert_eq!(me.public().to_vec(), get("pkRm"));
            let (info, aad, plain) = (get("info"), get("aad"), get("pt"));
            let expected = [get("enc"), get("ct")].concat();
            if v["mode"] == 1 {
                let (psk, id) = (get("psk"), get("psk_id"));
                let sealed = seal_psk_with(&eph, &me.public(), &psk, &id, &info, &aad, &plain).unwrap();
                assert_eq!(sealed, expected);
                assert_eq!(open_psk(&me, &psk, &id, &info, &aad, &sealed).unwrap(), plain);
            } else {
                let from = KeyPair::from_bytes(&get("skSm")).unwrap();
                let sealed = seal_auth_with(&eph, &from, &me.public(), &info, &aad, &plain).unwrap();
                assert_eq!(sealed, expected);
                assert_eq!(open_auth(&me, &from.public(), &info, &aad, &sealed).unwrap(), plain);
            }
            seen.push(v["mode"].as_u64().unwrap());
        }
        assert_eq!(seen, [1, 2]);
    }

    #[test]
    fn a_message_from_someone_else_does_not_open() {
        let (pc, phone, stranger) = (KeyPair::generate(), KeyPair::generate(), KeyPair::generate());
        let sealed = seal_auth(&phone, &pc.public(), b"i", b"a", b"hello").unwrap();
        assert_eq!(sealed.len(), 5 + OVERHEAD);
        assert_eq!(open_auth(&pc, &phone.public(), b"i", b"a", &sealed).unwrap(), b"hello");
        assert!(open_auth(&pc, &stranger.public(), b"i", b"a", &sealed).is_err());
        assert!(open_auth(&stranger, &phone.public(), b"i", b"a", &sealed).is_err());
        assert!(open_auth(&pc, &phone.public(), b"other", b"a", &sealed).is_err());
        assert!(open_auth(&pc, &phone.public(), b"i", b"b", &sealed).is_err());
        assert!(open_auth(&pc, &phone.public(), b"i", b"a", &sealed[..40]).is_err());
        let forged = seal_auth(&stranger, &pc.public(), b"i", b"a", b"hello").unwrap();
        assert!(open_auth(&pc, &phone.public(), b"i", b"a", &forged).is_err());
    }

    #[test]
    fn the_wrong_one_time_secret_does_not_open() {
        let pc = KeyPair::generate();
        let sealed = seal_psk(&pc.public(), &[1; 32], b"id", b"i", b"", b"hello").unwrap();
        assert_eq!(open_psk(&pc, &[1; 32], b"id", b"i", b"", &sealed).unwrap(), b"hello");
        assert!(open_psk(&pc, &[2; 32], b"id", b"i", b"", &sealed).is_err());
    }
}
