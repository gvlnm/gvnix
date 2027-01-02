//! Ed25519 signatures, and the files that hold keys and signatures. Each file is one line that
//! names what the key is for, so a key for one thing is never taken for another:
//!
//! ```text
//! gvnix-PURPOSE-key v1 KEYID HEX32
//! gvnix-PURPOSE-sig v1 KEYID HEX64
//! ```
//!
//! The signature is over the bytes of the signed file as they are. The private key is PKCS#8.

/// What a key signs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Purpose(&'static str);

impl Purpose {
    /// The Public snippets of `gvnix serve`.
    pub const SNIPPETS: Purpose = Purpose("snippets");
    /// Packages and the list of a release (`gvnix pkg`).
    pub const PACKAGES: Purpose = Purpose("pkg");

    fn key_word(self) -> String {
        format!("gvnix-{}-key", self.0)
    }

    fn sig_word(self) -> String {
        format!("gvnix-{}-sig", self.0)
    }

    /// Whether `text` is a key file, but one for something else.
    pub fn is_other_key(self, text: &str) -> bool {
        text.split_whitespace()
            .next()
            .is_some_and(|w| w != self.key_word() && w.starts_with("gvnix-") && w.ends_with("-key"))
    }
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

pub fn unhex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 || !s.bytes().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok())
        .collect()
}

/// A key's name: letters, digits, `-`, `_` and `.`.
pub fn good_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.'))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PublicKey {
    pub purpose: Purpose,
    pub id: String,
    pub key: Vec<u8>,
}

impl PublicKey {
    pub fn parse(purpose: Purpose, text: &str) -> Result<Self, String> {
        let word = purpose.key_word();
        match text.split_whitespace().collect::<Vec<_>>().as_slice() {
            [w, "v1", id, k] if *w == word => Ok(Self {
                purpose,
                id: id.to_string(),
                key: unhex(k)
                    .filter(|k| k.len() == 32)
                    .ok_or("not a 32-byte key")?,
            }),
            _ => Err(format!("not a `{word} v1 KEYID HEX` line")),
        }
    }

    pub fn line(&self) -> String {
        format!(
            "{} v1 {} {}\n",
            self.purpose.key_word(),
            self.id,
            hex(&self.key)
        )
    }
}

/// The key's name and the signature in a signature file.
pub fn parse_sig(purpose: Purpose, text: &str) -> Result<(String, Vec<u8>), String> {
    let word = purpose.sig_word();
    match text.split_whitespace().collect::<Vec<_>>().as_slice() {
        [w, "v1", id, s] if *w == word => {
            let sig = unhex(s)
                .filter(|s| s.len() == 64)
                .ok_or("not a 64-byte signature")?;
            Ok((id.to_string(), sig))
        }
        _ => Err(format!("not a `{word} v1 KEYID HEX` line")),
    }
}

/// Checks `data` against a signature file with the trusted keys: the name of the key that
/// signed it. Two keys may have one name.
pub fn verify(
    purpose: Purpose,
    data: &[u8],
    sig_text: &str,
    keys: &[PublicKey],
) -> Result<String, String> {
    let (id, sig) = parse_sig(purpose, sig_text)?;
    let mut known = false;
    for k in keys.iter().filter(|k| k.purpose == purpose && k.id == id) {
        known = true;
        if sys::verify(&k.key, data, &sig)? {
            return Ok(id);
        }
    }
    Err(if known {
        format!("the signature by key {id:?} does not match")
    } else {
        format!("signed by key {id:?}, which is not trusted here")
    })
}

/// A new key pair: the PKCS#8 private key, and the public key.
pub fn keygen(purpose: Purpose, id: &str) -> Result<(Vec<u8>, PublicKey), String> {
    if !good_id(id) {
        return Err(format!(
            "{id:?} is no name for a key: letters, digits and '-'"
        ));
    }
    let (pkcs8, key) = sys::keygen()?;
    Ok((
        pkcs8,
        PublicKey {
            purpose,
            id: id.to_string(),
            key,
        },
    ))
}

/// The public half of a private key.
pub fn public_key(purpose: Purpose, pkcs8: &[u8], id: &str) -> Result<PublicKey, String> {
    Ok(PublicKey {
        purpose,
        id: id.to_string(),
        key: sys::public_key(pkcs8)?,
    })
}

/// The signature file for `data`.
pub fn sign(purpose: Purpose, pkcs8: &[u8], id: &str, data: &[u8]) -> Result<String, String> {
    if !good_id(id) {
        return Err(format!("{id:?} is no name for a key"));
    }
    Ok(format!(
        "{} v1 {id} {}\n",
        purpose.sig_word(),
        hex(&sys::sign(pkcs8, data)?)
    ))
}

#[cfg(any(
    target_os = "linux",
    all(any(target_os = "macos", windows), feature = "desktop")
))]
mod sys {
    use ring::rand::SystemRandom;
    use ring::signature::{ED25519, Ed25519KeyPair, KeyPair as _, UnparsedPublicKey};

    pub fn verify(key: &[u8], data: &[u8], sig: &[u8]) -> Result<bool, String> {
        Ok(UnparsedPublicKey::new(&ED25519, key)
            .verify(data, sig)
            .is_ok())
    }

    pub fn keygen() -> Result<(Vec<u8>, Vec<u8>), String> {
        let pkcs8 =
            Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).map_err(|e| e.to_string())?;
        let public = public_key(pkcs8.as_ref())?;
        Ok((pkcs8.as_ref().to_vec(), public))
    }

    fn pair(pkcs8: &[u8]) -> Result<Ed25519KeyPair, String> {
        Ed25519KeyPair::from_pkcs8(pkcs8).map_err(|e| format!("the private key: {e}"))
    }

    pub fn public_key(pkcs8: &[u8]) -> Result<Vec<u8>, String> {
        Ok(pair(pkcs8)?.public_key().as_ref().to_vec())
    }

    pub fn sign(pkcs8: &[u8], data: &[u8]) -> Result<Vec<u8>, String> {
        Ok(pair(pkcs8)?.sign(data).as_ref().to_vec())
    }
}

#[cfg(not(any(
    target_os = "linux",
    all(any(target_os = "macos", windows), feature = "desktop")
)))]
mod sys {
    fn no<T>() -> Result<T, String> {
        Err("signatures are not built in on this platform (on macOS and Windows a build with `--features desktop` has them)".into())
    }

    pub fn verify(_: &[u8], _: &[u8], _: &[u8]) -> Result<bool, String> {
        no()
    }

    pub fn keygen() -> Result<(Vec<u8>, Vec<u8>), String> {
        no()
    }

    pub fn public_key(_: &[u8]) -> Result<Vec<u8>, String> {
        no()
    }

    pub fn sign(_: &[u8], _: &[u8]) -> Result<Vec<u8>, String> {
        no()
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn a_key_signs_for_one_purpose() {
        let p = Purpose::PACKAGES;
        let (sk, pk) = keygen(p, "k1").unwrap();
        assert_eq!(PublicKey::parse(p, &pk.line()).unwrap(), pk);
        assert!(pk.line().starts_with("gvnix-pkg-key v1 k1 "));
        let sig = sign(p, &sk, "k1", b"data").unwrap();
        assert_eq!(
            verify(p, b"data", &sig, std::slice::from_ref(&pk)).unwrap(),
            "k1"
        );
        let e = verify(p, b"datb", &sig, std::slice::from_ref(&pk)).unwrap_err();
        assert!(e.contains("does not match"), "{e}");
        assert!(
            verify(p, b"data", &sig, &[])
                .unwrap_err()
                .contains("not trusted")
        );
        // the same key and the same name, for something else
        let s = Purpose::SNIPPETS;
        assert!(PublicKey::parse(s, &pk.line()).is_err());
        assert!(s.is_other_key(&pk.line()) && !p.is_other_key(&pk.line()));
        assert!(!s.is_other_key("junk"));
        assert!(verify(s, b"data", &sig, std::slice::from_ref(&pk)).is_err());
        let other = PublicKey {
            purpose: s,
            ..pk.clone()
        };
        assert!(
            verify(p, b"data", &sig, std::slice::from_ref(&other))
                .unwrap_err()
                .contains("not trusted")
        );
        // two keys of one name: the one that fits counts
        let (_, second) = keygen(p, "k1").unwrap();
        assert!(verify(p, b"data", &sig, &[second, pk.clone()]).is_ok());
        assert!(keygen(p, "a b").is_err());
        assert!(sign(p, b"junk", "k1", b"").is_err());
        assert_eq!(public_key(p, &sk, "k1").unwrap(), pk);
    }

    #[test]
    fn hex_digits_only() {
        assert_eq!(unhex("00ff").unwrap(), [0, 255]);
        for bad in ["0", "0g", "+1", "é"] {
            assert!(unhex(bad).is_none(), "{bad}");
        }
    }
}
