// Web Push: RFC 8291 encryption in one RFC 8188 record, and the RFC 8292 sender header.
use crate::hpke::{KeyPair, PUBLIC_LEN};
use crate::{b64, random, Error, Result};
use aes_gcm::aead::{Aead, Payload};
use aes_gcm::{Aes128Gcm, KeyInit};
use hkdf::Hkdf;
use p256::ecdsa::signature::Signer;
use sha2::Sha256;

pub const AUTH_LEN: usize = 16;
const SALT_LEN: usize = 16;
const HEADER_LEN: usize = SALT_LEN + 4 + 1 + PUBLIC_LEN;
const RECORD: u32 = 4096;
// A push service must take 4096 bytes. This is what is left of them for the message.
pub const MAX_PLAIN: usize = 4096 - HEADER_LEN - 1 - 16;
// Who a push service can contact about misuse. The project, never the owner.
pub const CONTACT: &str = "https://wrench.rocks";
const TOKEN_LIFE_SECS: u64 = 12 * 3600;

fn cipher(shared: &[u8], auth: &[u8], receiver: &[u8], sender: &[u8], salt: &[u8]) -> (Aes128Gcm, [u8; 12]) {
    let mut ikm = [0u8; 32];
    let info = [b"WebPush: info\0".as_slice(), receiver, sender].concat();
    Hkdf::<Sha256>::new(Some(auth), shared).expand(&info, &mut ikm).expect("32 bytes always fit");
    let prk = Hkdf::<Sha256>::new(Some(salt), &ikm);
    let (mut key, mut nonce) = ([0u8; 16], [0u8; 12]);
    prk.expand(b"Content-Encoding: aes128gcm\0", &mut key).expect("16 bytes always fit");
    prk.expand(b"Content-Encoding: nonce\0", &mut nonce).expect("12 bytes always fit");
    (Aes128Gcm::new(&key.into()), nonce)
}

fn encrypt_with(sender: &KeyPair, salt: [u8; SALT_LEN], receiver: &[u8], auth: &[u8], plain: &[u8]) -> Result<Vec<u8>> {
    if auth.len() != AUTH_LEN {
        return Err(Error("the push address is malformed"));
    }
    if plain.len() > MAX_PLAIN {
        return Err(Error("the message is too long for a push"));
    }
    let shared = sender.agree(receiver)?;
    let public = sender.public();
    let (cipher, nonce) = cipher(&shared, auth, receiver, &public, &salt);
    let padded = [plain, &[2]].concat();
    let sealed = cipher.encrypt(&nonce.into(), padded.as_slice()).expect("the message is small");
    Ok([&salt[..], &RECORD.to_be_bytes(), &[PUBLIC_LEN as u8], &public, &sealed].concat())
}

pub fn encrypt(receiver: &[u8], auth: &[u8], plain: &[u8]) -> Result<Vec<u8>> {
    encrypt_with(&KeyPair::generate(), random(), receiver, auth, plain)
}

pub fn decrypt(me: &KeyPair, auth: &[u8], body: &[u8]) -> Result<Vec<u8>> {
    let bad = Error("did not open");
    let (header, sealed) = body.split_at_checked(HEADER_LEN).ok_or(bad)?;
    if header[SALT_LEN + 4] as usize != PUBLIC_LEN {
        return Err(bad);
    }
    let sender = &header[HEADER_LEN - PUBLIC_LEN..];
    let (cipher, nonce) = cipher(&me.agree(sender)?, auth, &me.public(), sender, &header[..SALT_LEN]);
    let mut plain = cipher.decrypt(&nonce.into(), Payload { msg: sealed, aad: b"" }).map_err(|_| bad)?;
    while plain.last() == Some(&0) {
        plain.pop();
    }
    if plain.pop() != Some(2) {
        return Err(bad);
    }
    Ok(plain)
}

pub fn origin(endpoint: &str) -> Result<&str> {
    let bad = Error("the push address is malformed");
    let clean = endpoint.len() <= 1000 && endpoint.bytes().all(|b| (33..=126).contains(&b));
    let local = ["http://127.0.0.1:", "http://localhost:"].iter().any(|start| endpoint.starts_with(start));
    if !clean || !(endpoint.starts_with("https://") || local) {
        return Err(bad);
    }
    let start = endpoint.find("://").map(|at| at + 3).ok_or(bad)?;
    let end = endpoint[start..].find('/').map_or(endpoint.len(), |at| start + at);
    let host = &endpoint[start..end];
    if host.is_empty() || host.contains(['@', '?', '#', '\\']) {
        return Err(bad);
    }
    Ok(&endpoint[..end])
}

pub fn sender_header(key: &KeyPair, endpoint: &str, now: u64) -> Result<String> {
    let claims = serde_json::json!({
        "aud": origin(endpoint)?,
        "exp": now + TOKEN_LIFE_SECS,
        "sub": CONTACT,
    });
    let text = format!("{}.{}", b64(br#"{"typ":"JWT","alg":"ES256"}"#), b64(claims.to_string().as_bytes()));
    let signature: p256::ecdsa::Signature = p256::ecdsa::SigningKey::from(key.secret()).sign(text.as_bytes());
    Ok(format!("vapid t={text}.{}, k={}", b64(&signature.to_bytes()), b64(&key.public())))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{unb64, unb64_exact};
    use p256::ecdsa::signature::Verifier;

    const RECEIVER: &str = "q1dXpw3UpT5VOmu_cf_v6ih07Aems3njxI-JWgLcM94";
    const AUTH: &str = "BTBZMqHH6r4Tts7J_aSIgg";

    #[test]
    fn it_matches_the_example_in_the_standard() {
        let sender = KeyPair::from_bytes(&unb64("yfWPiYE-n46HLnH0KqZOF1fJJU3MYrct3AELtAQ-oRw").unwrap()).unwrap();
        let me = KeyPair::from_bytes(&unb64(RECEIVER).unwrap()).unwrap();
        let auth = unb64(AUTH).unwrap();
        let plain = b"When I grow up, I want to be a watermelon";
        let body =
            encrypt_with(&sender, unb64_exact("DGv6ra1nlYgDCS1FRnbzlw").unwrap(), &me.public(), &auth, plain).unwrap();
        let expected = "DGv6ra1nlYgDCS1FRnbzlwAAEABBBP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A_yl95bQpu6cVPTpK4Mqgkf1CXztLVBSt2Ks3oZwbuwXPXLWyouBWLVWGNWQexSgSxsj_Qulcy4a-fN";
        assert_eq!(b64(&body), expected);
        assert_eq!(decrypt(&me, &auth, &body).unwrap(), plain);
    }

    #[test]
    fn a_push_opens_only_for_its_phone() {
        let (me, other) = (KeyPair::generate(), KeyPair::generate());
        let body = encrypt(&me.public(), &[9; 16], &[7; MAX_PLAIN]).unwrap();
        assert_eq!(body.len(), 4096);
        assert_eq!(decrypt(&me, &[9; 16], &body).unwrap(), [7; MAX_PLAIN]);
        assert!(decrypt(&other, &[9; 16], &body).is_err());
        assert!(decrypt(&me, &[8; 16], &body).is_err());
        assert!(decrypt(&me, &[9; 16], &body[..60]).is_err());
        assert!(encrypt(&me.public(), &[9; 16], &[7; MAX_PLAIN + 1]).is_err());
    }

    #[test]
    fn the_sender_header_is_signed_and_names_only_the_push_service() {
        let key = KeyPair::generate();
        let header = sender_header(&key, "https://fcm.googleapis.com/fcm/send/abc", 1_000).unwrap();
        let token = header.strip_prefix("vapid t=").unwrap().split(',').next().unwrap();
        let (text, signature) = token.rsplit_once('.').unwrap();
        let claims = unb64(text.split_once('.').unwrap().1).unwrap();
        let claims: serde_json::Value = serde_json::from_slice(&claims).unwrap();
        assert_eq!(claims["aud"], "https://fcm.googleapis.com");
        assert_eq!(claims["exp"], 1_000 + 12 * 3600);
        assert_eq!(claims["sub"], CONTACT);
        let signature = p256::ecdsa::Signature::from_slice(&unb64(signature).unwrap()).unwrap();
        let public = p256::ecdsa::VerifyingKey::from_sec1_bytes(&key.public()).unwrap();
        assert!(public.verify(text.as_bytes(), &signature).is_ok());
    }

    #[test]
    fn only_a_real_push_address_is_used() {
        assert_eq!(origin("https://a.example/x/y"), Ok("https://a.example"));
        assert_eq!(origin("http://127.0.0.1:99/x"), Ok("http://127.0.0.1:99"));
        for bad in ["http://a.example/x", "file:///c:/x", "https://", "https://a@b/x", "https://a b/", "x"] {
            assert!(origin(bad).is_err(), "{bad}");
        }
    }
}
