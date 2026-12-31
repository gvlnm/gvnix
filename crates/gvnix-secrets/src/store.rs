//! What `gvnix secret init` and `gvnix secret set` write: the sealed master key
//! (`creds/.master`) and encrypted fields in the secrets' own files.

use crate::tpm::TpmKeeper;
use crate::{FileProvider, SecretRef, private};
use gvnix_seal::{MARK, MasterKey, SealedKey};
use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

const MASTER: &str = ".master";
const HEAD: &str = "# gvnix: this user's master key, sealed by this computer's TPM. A copy is of no use elsewhere.\n";

/// The keys this process has asked for, by folder: the TPM and the PIN once each. A failure is
/// kept too: another try with a wrong PIN would bring the TPM's lock nearer.
static KEYS: Mutex<BTreeMap<PathBuf, Result<MasterKey, String>>> = Mutex::new(BTreeMap::new());

fn at(p: &Path, e: &std::io::Error) -> String {
    format!("{}: {}", p.display(), gvnix_sys::error_text(e))
}

/// Replaces `p` as a whole, 0600: a reader sees the old text or the new one.
fn replace(p: &Path, text: &str) -> Result<(), String> {
    let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("secret");
    let tmp = p.with_file_name(format!(".{name}.{}.tmp", std::process::id()));
    let _ = std::fs::remove_file(&tmp);
    let write = || {
        gvnix_sys::create_private(&tmp, b"")?;
        let mut f = std::fs::OpenOptions::new().write(true).open(&tmp)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
        std::fs::rename(&tmp, p)
    };
    write().map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        at(p, &e)
    })
}

/// A field's name in a secret's file.
pub fn check_field(f: &str) -> Result<(), String> {
    if f == "hosts" {
        return Err(
            "'hosts' says where the secret may be sent and is not a secret: write it in the file"
                .into(),
        );
    }
    let ok = f.starts_with(|c: char| c.is_ascii_alphabetic())
        && f.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b));
    if ok {
        Ok(())
    } else {
        Err(format!(
            "'{f}': a field's name is letters, digits, '_' and '-', and begins with a letter"
        ))
    }
}

impl FileProvider {
    fn master(&self) -> Result<Option<SealedKey>, String> {
        if !self.check_dir()? {
            return Ok(None);
        }
        let p = self.dir.join(MASTER);
        let m = match gvnix_sys::sys().metadata(&p, false) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(at(&p, &e)),
            Ok(m) => m,
        };
        private(&p, &m, 0o600)?;
        let text = std::fs::read_to_string(&p).map_err(|e| at(&p, &e))?;
        let key = SealedKey::from_text(&text)
            .ok_or_else(|| format!("{}: not a master key that gvnix wrote", p.display()))?;
        Ok(Some(key))
    }

    fn keeper(&self) -> TpmKeeper<'_> {
        TpmKeeper { spare: &self.dir }
    }

    /// Whether there is a master key, and whether it wants a PIN.
    pub fn has_master(&self) -> Result<Option<bool>, String> {
        Ok(self.master()?.map(|m| m.pin))
    }

    /// Why there is no second master key without being told so.
    pub fn second(&self) -> String {
        format!(
            "{}: there is a master key already; --force makes a new one, and every value \
             encrypted with the old one is lost",
            self.dir.join(MASTER).display()
        )
    }

    /// Makes and seals a new master key. What an older one encrypted cannot be read any more.
    pub fn init(&self, pin: Option<&str>, force: bool) -> Result<PathBuf, String> {
        let p = self.dir.join(MASTER);
        gvnix_sys::create_private_dirs(&self.dir).map_err(|e| at(&self.dir, &e))?;
        self.check_dir()?;
        let _one = self.lock()?;
        if !force && std::fs::symlink_metadata(&p).is_ok() {
            return Err(self.second());
        }
        let (sealed, _) = SealedKey::create(&self.keeper(), pin)?;
        replace(&p, &format!("{HEAD}{}", sealed.to_text()))?;
        Ok(p)
    }

    /// The master key, once per process from the TPM.
    fn key(&self) -> Result<MasterKey, String> {
        let mut keys = KEYS.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(k) = keys.get(&self.dir) {
            return k.clone();
        }
        let k = self.unseal();
        keys.insert(self.dir.clone(), k.clone());
        k
    }

    fn unseal(&self) -> Result<MasterKey, String> {
        let Some(m) = self.master()? else {
            return Err("there is no master key here (gvnix secret init makes one)".into());
        };
        let pin = if m.pin {
            let asked = gvnix_sys::ask_unseen("gvnix: PIN of your master key: ")
                .map_err(|e| format!("the PIN: {}", gvnix_sys::error_text(&e)))?;
            match asked {
                Some(p) if !p.is_empty() => Some(zeroize::Zeroizing::new(p)),
                Some(_) => return Err("no PIN was typed".into()),
                None => {
                    return Err(
                        "the master key wants a PIN, and there is no terminal to ask on \
                                (a user that runs services: gvnix secret init without --pin)"
                            .into(),
                    );
                }
            }
        } else {
            None
        };
        m.unseal(&self.keeper(), pin.as_ref().map(|p| p.as_str()))
            .map_err(|e| format!("master key: {e}"))
    }

    /// Decrypts the encrypted ones of a file's fields. `stem`: the file's name without `.yml`.
    pub(crate) fn open_fields(
        &self,
        stem: &str,
        fields: &mut BTreeMap<String, String>,
    ) -> Result<(), String> {
        for (field, v) in fields {
            if v.starts_with(MARK) {
                let file = self.dir.join(format!("{stem}.yml"));
                let wrong = |e| format!("{}: field {field}: {e}", file.display());
                *v = gvnix_seal::open(&self.key().map_err(wrong)?, &format!("{stem}/{field}"), v)
                    .map_err(wrong)?;
            }
        }
        Ok(())
    }

    /// The names of the encrypted fields, without decrypting them.
    pub fn encrypted(&self, r: &SecretRef) -> Result<Vec<String>, String> {
        let mut out = Vec::new();
        if self.check_dir()? {
            for stem in stems(r) {
                for (k, v) in self.read(&self.path(&stem))?.unwrap_or_default() {
                    // a field of the profile's file hides the plain file's
                    out.retain(|o| *o != k);
                    if v.starts_with(MARK) {
                        out.push(k);
                    }
                }
            }
        }
        out.sort();
        Ok(out)
    }

    /// Whether `r`'s own file, not the plain one beside a profile's, has an encrypted field.
    pub fn encrypted_here(&self, r: &SecretRef) -> Result<bool, String> {
        let stem = stems(r).pop().unwrap_or_default();
        let fields = self.read(&self.path(&stem))?.unwrap_or_default();
        Ok(fields.iter().any(|(_, v)| v.starts_with(MARK)))
    }

    pub(crate) fn path(&self, stem: &str) -> PathBuf {
        self.dir.join(format!("{stem}.yml"))
    }

    /// Encrypts `value` and writes it as `field` of `r`'s own file (the profile's file when
    /// there is a profile). The file's other lines stay as they are.
    pub fn set(&self, r: &SecretRef, field: &str, value: &str) -> Result<PathBuf, String> {
        check_field(field)?;
        if let Some(p) = &r.profile {
            SecretRef::parse(p, None).map_err(|_| {
                format!("'{p}': a profile's name is letters, digits, '_', '-' and '.'")
            })?;
        }
        let stem = stems(r).pop().unwrap_or_default();
        let path = self.path(&stem);
        let sealed = gvnix_seal::seal(&self.key()?, &format!("{stem}/{field}"), value)?;
        let _one = self.lock()?;
        // the checks of a reader: ours, 0600, a regular file, a map
        let old = self.read(&path)?;
        let text = match &old {
            Some(_) => std::fs::read_to_string(&path).map_err(|e| at(&path, &e))?,
            None => String::new(),
        };
        let new = with_field(&text, field, &sealed).ok_or_else(|| {
            format!(
                "{}: written in a way that gvnix will not change by itself; put this line in it:\n\
                 {field}: {sealed}",
                path.display()
            )
        })?;
        replace(&path, &new)?;
        Ok(path)
    }

    /// One writer at a time.
    fn lock(&self) -> Result<std::fs::File, String> {
        let f = std::fs::File::open(&self.dir).map_err(|e| at(&self.dir, &e))?;
        f.lock().map_err(|e| at(&self.dir, &e))?;
        Ok(f)
    }
}

/// The files of `r`, the later one over the earlier.
pub(crate) fn stems(r: &SecretRef) -> Vec<String> {
    let mut v = vec![r.name.clone()];
    if let Some(p) = &r.profile {
        v.push(format!("{}.{p}", r.name));
    }
    v
}

/// `text` with the line `field: value` instead of the field it had, or after the others.
/// `None` when the result would not be exactly that.
fn with_field(text: &str, field: &str, value: &str) -> Option<String> {
    type Map = serde_norway::Mapping;
    let map = |t: &str| match serde_norway::from_str(t) {
        Ok(serde_norway::Value::Mapping(m)) => Some(m),
        Ok(serde_norway::Value::Null) => Some(Map::new()),
        _ => None,
    };
    let mut want = map(text)?;
    want.insert(field.into(), value.into());

    let is_field = |l: &str| {
        [
            field.to_string(),
            format!("\"{field}\""),
            format!("'{field}'"),
        ]
        .iter()
        .any(|n| {
            l.strip_prefix(n.as_str())
                .and_then(|r| r.trim_start().strip_prefix(':'))
                .is_some_and(|r| r.is_empty() || r.starts_with([' ', '\t', '\n', '\r']))
        })
    };
    let line = format!("{field}: {value}\n");
    let mut out = String::new();
    let (mut done, mut inside) = (false, false);
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    for (i, l) in lines.iter().enumerate() {
        if inside {
            // the old value's further lines: indented, or empty before an indented one
            let next = lines[i..].iter().find(|l| !l.trim().is_empty());
            if next.is_some_and(|l| l.starts_with([' ', '\t']) || l.starts_with("- ")) {
                continue;
            }
            inside = false;
        }
        if !done && is_field(l) {
            out.push_str(&line);
            (done, inside) = (true, true);
        } else {
            out.push_str(l);
        }
    }
    if !done {
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        out.push_str(&line);
    }
    (map(&out)? == want).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::with_field;

    #[test]
    fn a_field_is_written_and_the_rest_stays() {
        let v = "enc:v1:AAA=";
        for (text, want) in [
            ("", "t: enc:v1:AAA=\n"),
            ("# mine\n", "# mine\nt: enc:v1:AAA=\n"),
            ("a: 1", "a: 1\nt: enc:v1:AAA=\n"),
            (
                "a: 1 # why\nt: old\nhosts: [x]\n",
                "a: 1 # why\nt: enc:v1:AAA=\nhosts: [x]\n",
            ),
            ("\"t\" : old\nb: 2\n", "t: enc:v1:AAA=\nb: 2\n"),
            ("t: |\n  one\n\n  two\n\nb: 2\n", "t: enc:v1:AAA=\n\nb: 2\n"),
            ("t:\n- 1\nb: 2\n", "t: enc:v1:AAA=\nb: 2\n"),
            ("tt: 1\nt-t: 2\n", "tt: 1\nt-t: 2\nt: enc:v1:AAA=\n"),
            ("a: |\n  t: no\n", "a: |\n  t: no\nt: enc:v1:AAA=\n"),
            ("a: 1\r\nt: 2\r\n", "a: 1\r\nt: enc:v1:AAA=\n"),
        ] {
            assert_eq!(with_field(text, "t", v).as_deref(), Some(want), "{text:?}");
        }
        // not in a form that can be changed line by line
        for text in [
            "{a: 1, t: 2}\n",
            "- a\n",
            "a: 1\n...\n",
            "a: \"x\nt: y\"\n",
            "a: [\n",
        ] {
            assert_eq!(with_field(text, "t", v), None, "{text:?}");
        }
    }
}
