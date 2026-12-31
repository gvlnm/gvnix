//! Secrets that are of use on one device only. A value is encrypted with a [`MasterKey`]
//! ([`seal`], [`open`]), and the master key is kept by the device's own chip, behind
//! [`KeyKeeper`]: a TPM on Linux (`gvnix-secrets`), and others later, such as Windows' key
//! store, Apple's Secure Enclave or Android's Keystore.
//!
//! Nothing here reads a file, starts a program or asks a user, so the crate is the same on a
//! server, a phone or a TV: the program around it brings a keeper and a place for two texts,
//! the sealed key ([`SealedKey::to_text`]) and the values.

mod value;

pub use value::{MARK, MasterKey, open, seal};
pub use zeroize::Zeroizing;

/// A chip, or what stands for one, that seals a master key and gives it back.
///
/// `pin`: what the user must give each time, for a keeper that takes one. A keeper whose
/// system asks by itself (a fingerprint) needs none.
pub trait KeyKeeper {
    /// Its name in the stored text: letters, digits and `-`, with a version (`tpm2-v1`).
    fn kind(&self) -> &'static str;
    /// Seals `key`. The parts are what this keeper needs to give it back, and no secret.
    fn seal(&self, key: &MasterKey, pin: Option<&str>) -> Result<Parts, String>;
    /// The key again. Only for parts of the same [`KeyKeeper::kind`].
    fn unseal(&self, parts: &Parts, pin: Option<&str>) -> Result<MasterKey, String>;
}

/// Named pieces of a sealed key. A name is lower-case letters, digits and `-`.
pub type Parts = std::collections::BTreeMap<String, Vec<u8>>;

/// A master key as it is stored: safe to read, of no use on another device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SealedKey {
    /// The keeper it belongs to.
    pub kind: String,
    /// Whether it wants a PIN.
    pub pin: bool,
    pub parts: Parts,
}

impl SealedKey {
    /// A new master key, sealed by `keeper`, after the keeper has given it back once.
    pub fn create(keeper: &dyn KeyKeeper, pin: Option<&str>) -> Result<(Self, MasterKey), String> {
        let key = MasterKey::random()?;
        let parts = keeper.seal(&key, pin)?;
        if keeper.unseal(&parts, pin)?.bytes() != key.bytes() {
            return Err("the device's chip did not give the same key back".into());
        }
        let kind = keeper.kind().to_string();
        let pin = pin.is_some();
        Ok((Self { kind, pin, parts }, key))
    }

    pub fn unseal(&self, keeper: &dyn KeyKeeper, pin: Option<&str>) -> Result<MasterKey, String> {
        if self.kind != keeper.kind() {
            return Err(format!(
                "the master key was sealed another way ({}, not {})",
                self.kind,
                keeper.kind()
            ));
        }
        keeper.unseal(&self.parts, pin)
    }

    /// Lines of `name: value`, the parts in hex.
    pub fn to_text(&self) -> String {
        let pin = if self.pin { "yes" } else { "no" };
        let mut t = format!("sealed-by: {}\npin: {pin}\n", self.kind);
        for (k, v) in &self.parts {
            t.push_str(k);
            t.push_str(": ");
            for b in v {
                t.push_str(&format!("{b:02x}"));
            }
            t.push('\n');
        }
        t
    }

    /// The text of [`SealedKey::to_text`]; lines that begin with `#` are skipped.
    pub fn from_text(t: &str) -> Option<Self> {
        let (mut kind, mut pin, mut parts) = (None, None, Parts::new());
        for l in t.lines().filter(|l| !l.is_empty() && !l.starts_with('#')) {
            let (k, v) = l.split_once(": ")?;
            let new = match k {
                "sealed-by" => kind.replace(v.to_string()).is_none(),
                "pin" => pin
                    .replace(match v {
                        "yes" => true,
                        "no" => false,
                        _ => return None,
                    })
                    .is_none(),
                _ => parts.insert(k.to_string(), unhex(v)?).is_none(),
            };
            new.then_some(())?;
        }
        Some(Self {
            kind: kind?,
            pin: pin?,
            parts,
        })
    }
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    if !s.bytes().all(|b| b.is_ascii_hexdigit()) || s.len() % 2 != 0 {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A chip on paper: the key xor a device's number, and the PIN beside it.
    struct Toy(u8);
    impl KeyKeeper for Toy {
        fn kind(&self) -> &'static str {
            "toy-v1"
        }
        fn seal(&self, key: &MasterKey, pin: Option<&str>) -> Result<Parts, String> {
            let k = key.bytes().iter().map(|b| b ^ self.0).collect();
            let p = pin.unwrap_or("").into();
            Ok([("key".to_string(), k), ("p".to_string(), p)].into())
        }
        fn unseal(&self, parts: &Parts, pin: Option<&str>) -> Result<MasterKey, String> {
            if parts["p"] != pin.unwrap_or("").as_bytes() {
                return Err("wrong PIN".into());
            }
            let k: Vec<u8> = parts["key"].iter().map(|b| b ^ self.0).collect();
            MasterKey::from_bytes(&k).ok_or_else(|| "size".into())
        }
    }

    #[test]
    fn a_sealed_key_is_stored_as_text_and_comes_back() {
        for pin in [None, Some("1234")] {
            let (s, key) = SealedKey::create(&Toy(7), pin).unwrap();
            assert_eq!(s.pin, pin.is_some());
            let text = format!("# a comment\n{}", s.to_text());
            let back = SealedKey::from_text(&text).unwrap();
            assert_eq!(back, s);
            let k = back.unseal(&Toy(7), pin).unwrap();
            let v = seal(&key, "a/b", "secret").unwrap();
            assert_eq!(open(&k, "a/b", &v).unwrap(), "secret");
            assert!(back.unseal(&Toy(7), Some("other")).is_err());
            // another device gives another key, which opens nothing
            assert!(open(&back.unseal(&Toy(8), pin).unwrap(), "a/b", &v).is_err());
        }
        let ok = "sealed-by: x\npin: no\n";
        assert!(SealedKey::from_text(ok).is_some());
        for bad in [
            "",
            "pin: no\n",
            "sealed-by: x\n",
            "sealed-by: x\npin: perhaps\n",
            "junk",
        ] {
            assert_eq!(SealedKey::from_text(bad), None, "{bad:?}");
        }
        for more in [
            "key: 0",
            "key: zz",
            "key: +1",
            "key: é",
            "pin: no",
            "key: 00\nkey: 01",
        ] {
            assert_eq!(
                SealedKey::from_text(&format!("{ok}{more}\n")),
                None,
                "{more:?}"
            );
        }
    }
}
