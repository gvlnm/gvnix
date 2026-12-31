//! Encrypted values: `enc:v1:` and the base64 of nonce, ciphertext and tag (AES-256-GCM). The
//! place it was written for, `FILE/FIELD`, is authenticated too, so a value copied to another
//! secret or field does not open there.

use aes_gcm::aead::{Aead as _, KeyInit as _, Payload};
use aes_gcm::{Aes256Gcm, Key, Nonce};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use zeroize::Zeroizing;

/// What every encrypted value begins with, of this version or a later one.
pub const MARK: &str = "enc:";
const V1: &str = "enc:v1:";
const NONCE: usize = 12;

/// The key that a user's values are encrypted with.
#[derive(Clone)]
pub struct MasterKey(Zeroizing<[u8; 32]>);

impl MasterKey {
    pub fn random() -> Result<Self, String> {
        let mut k = Zeroizing::new([0; 32]);
        getrandom::fill(k.as_mut()).map_err(|e| format!("the system's random generator: {e}"))?;
        Ok(Self(k))
    }

    pub fn from_bytes(b: &[u8]) -> Option<Self> {
        Some(Self(Zeroizing::new(b.try_into().ok()?)))
    }

    pub fn bytes(&self) -> &[u8] {
        self.0.as_ref()
    }

    fn cipher(&self) -> Aes256Gcm {
        let k: &Key<Aes256Gcm> = (&*self.0).into();
        Aes256Gcm::new(k)
    }
}

impl std::fmt::Debug for MasterKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("MasterKey([REDACTED])")
    }
}

/// `value` for `place` (`FILE/FIELD`), as text for the file.
pub fn seal(key: &MasterKey, place: &str, value: &str) -> Result<String, String> {
    let mut nonce = [0; NONCE];
    getrandom::fill(&mut nonce).map_err(|e| format!("the system's random generator: {e}"))?;
    let msg = Payload {
        msg: value.as_bytes(),
        aad: place.as_bytes(),
    };
    let sealed = key
        .cipher()
        .encrypt(&Nonce::from(nonce), msg)
        .map_err(|_| "the value cannot be encrypted".to_string())?;
    let mut out = nonce.to_vec();
    out.extend(sealed);
    Ok(format!("{V1}{}", B64.encode(out)))
}

/// The value of an `enc:` text written for `place`.
pub fn open(key: &MasterKey, place: &str, text: &str) -> Result<String, String> {
    let Some(b) = text.strip_prefix(V1) else {
        return Err("is encrypted in a way this gvnix does not know".into());
    };
    let changed = || {
        "cannot be decrypted: it was encrypted with another master key, for another secret or \
         field, or it was changed (set it again: gvnix secret set)"
            .to_string()
    };
    let b = B64.decode(b.trim()).map_err(|_| changed())?;
    let Some((nonce, sealed)) = b.split_first_chunk::<NONCE>() else {
        return Err(changed());
    };
    let msg = Payload {
        msg: sealed,
        aad: place.as_bytes(),
    };
    let plain = key
        .cipher()
        .decrypt(&Nonce::from(*nonce), msg)
        .map_err(|_| changed())?;
    String::from_utf8(plain).map_err(|_| changed())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_opens_only_with_its_key_in_its_place() {
        let (k, other) = (MasterKey::random().unwrap(), MasterKey::random().unwrap());
        for v in ["x", "päss wörd\nline: 2", &"long".repeat(10_000)] {
            let t = seal(&k, "db/password", v).unwrap();
            assert!(t.starts_with("enc:v1:") && !t.contains('\n'));
            assert_eq!(open(&k, "db/password", &t).unwrap(), v);
            assert_ne!(
                t,
                seal(&k, "db/password", v).unwrap(),
                "a new nonce each time"
            );
            for (key, place) in [
                (&other, "db/password"),
                (&k, "db/user"),
                (&k, "db.prod/password"),
            ] {
                assert!(open(key, place, &t).unwrap_err().contains("another"));
            }
            // one changed bit anywhere, or a part of it
            let b = B64.decode(&t[V1.len()..]).unwrap();
            for i in [0, 11, 12, b.len() - 1] {
                let mut c = b.clone();
                c[i] ^= 1;
                assert!(open(&k, "db/password", &format!("{V1}{}", B64.encode(c))).is_err());
            }
            for n in [0, 5, 12, 20] {
                assert!(open(&k, "db/password", &format!("{V1}{}", B64.encode(&b[..n]))).is_err());
            }
        }
        assert!(
            open(&k, "a/b", "enc:v2:AAAA")
                .unwrap_err()
                .contains("does not know")
        );
        assert_eq!(format!("{k:?}"), "MasterKey([REDACTED])");
    }
}
