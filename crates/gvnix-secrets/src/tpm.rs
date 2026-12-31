//! The master key, sealed by this computer's TPM (docs/02 §10): `tpm2-tools` as child
//! processes. The key and the PIN reach them through files in memory, never through their
//! arguments, the environment or the disk.

use gvnix_seal::{KeyKeeper, MasterKey, Parts, Zeroizing};
use std::ffi::OsString;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::process::Command;

const TOOLS: &str = "/usr/bin";
const DEVICE: &str = "/dev/tpmrm0";
const NEEDED: [&str; 4] = ["createprimary", "create", "load", "unseal"];

/// This computer's TPM. `spare`: a folder of the user's own for the tools' context files, when
/// there is no `$XDG_RUNTIME_DIR`.
pub struct TpmKeeper<'a> {
    pub spare: &'a Path,
}

/// The tools, and a folder of our own for their context files (which hold no secret).
struct Tpm {
    dir: PathBuf,
    tcti: OsString,
    simulator: bool,
}

impl Drop for Tpm {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Tpm {
    /// `spare`: where the folder goes when there is no `$XDG_RUNTIME_DIR`.
    fn new(spare: &Path) -> Result<Self, String> {
        for t in NEEDED {
            let p = format!("{TOOLS}/tpm2_{t}");
            if !Path::new(&p).exists() {
                return Err(format!(
                    "the TPM needs the package tpm2-tools (no {p}): sudo apt-get install tpm2-tools"
                ));
            }
        }
        // a simulator, for tests; the tools' own variable
        let own = std::env::var_os("TPM2TOOLS_TCTI").filter(|t| !t.is_empty());
        if own.is_none() {
            let opened = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(DEVICE);
            if let Err(e) = opened {
                return Err(match e.kind() {
                    std::io::ErrorKind::NotFound => {
                        format!("this computer has no TPM 2.0 that is switched on (no {DEVICE})")
                    }
                    std::io::ErrorKind::PermissionDenied => format!(
                        "you may not use the TPM ({DEVICE}): sudo usermod -aG tss \"$USER\", then \
                         log in again"
                    ),
                    _ => format!("{DEVICE}: {}", gvnix_sys::error_text(&e)),
                });
            }
        }
        let tcti = own.unwrap_or_else(|| format!("device:{DEVICE}").into());
        let base = std::env::var_os("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .filter(|d| d.is_absolute() && d.is_dir())
            .unwrap_or_else(|| spare.to_path_buf());
        let mut r = [0; 8];
        getrandom::fill(&mut r).map_err(|e| format!("the system's random generator: {e}"))?;
        let dir = base.join(format!(".gvnix-tpm-{:016x}", u64::from_ne_bytes(r)));
        gvnix_sys::create_private_dirs(&dir)
            .map_err(|e| format!("{}: {}", dir.display(), gvnix_sys::error_text(&e)))?;
        let simulator = tcti
            .to_str()
            .is_some_and(|t| t.starts_with("swtpm") || t.starts_with("mssim"));
        Ok(Self {
            dir,
            tcti,
            simulator,
        })
    }

    /// Runs `tpm2_TOOL ARGS`, with each of `files` as `OPTION PREFIX/dev/fd/N`.
    fn run(
        &self,
        tool: &str,
        args: &[&str],
        files: &[(&str, &str, &File)],
    ) -> Result<Zeroizing<Vec<u8>>, String> {
        let mut c = Command::new(format!("{TOOLS}/tpm2_{tool}"));
        c.current_dir(&self.dir)
            .env_clear()
            .env("TPM2TOOLS_TCTI", &self.tcti)
            .stdin(std::process::Stdio::null())
            .args(args);
        for (option, prefix, f) in files {
            let name = gvnix_sys::pass_to_child(&mut c, f).map_err(no_files)?;
            c.arg(option).arg(format!("{prefix}{name}"));
        }
        let out = c
            .output()
            .map_err(|e| format!("tpm2_{tool}: {}", gvnix_sys::error_text(&e)))?;
        let text = Zeroizing::new(out.stdout);
        if self.simulator {
            // the kernel does this for programs that use the real one through /dev/tpmrm0
            let _ = Command::new(format!("{TOOLS}/tpm2_flushcontext"))
                .arg("-t")
                .env("TPM2TOOLS_TCTI", &self.tcti)
                .output();
        }
        if out.status.success() {
            return Ok(text);
        }
        Err(explain(tool, &String::from_utf8_lossy(&out.stderr))) // lint: allow(lossy) a message
    }

    /// The key that the others hang from: the TPM makes the same one each time. `noda`: it has
    /// no PIN, and with the default attributes a locked TPM would refuse it, and so every key
    /// below it.
    fn primary(&self) -> Result<(), String> {
        let attributes =
            "restricted|decrypt|fixedtpm|fixedparent|sensitivedataorigin|userwithauth|noda";
        let args = ["-Q", "-C", "o", "-c", "primary", "-a", attributes];
        self.run("createprimary", &args, &[]).map(|_| ())
    }
}

fn no_files(e: std::io::Error) -> String {
    match e.kind() {
        std::io::ErrorKind::Unsupported => {
            "secrets sealed by the computer's chip are for Linux so far".into()
        }
        _ => gvnix_sys::error_text(&e),
    }
}

/// What the TPM's answer means for the user.
fn explain(tool: &str, err: &str) -> String {
    let has = |t: &str| err.contains(t);
    if has("0x98E") || has("0x98e") {
        return "wrong PIN (after a few wrong ones the TPM accepts none for a while)".into();
    }
    if has("0x921") {
        return "the TPM is locked after too many wrong PINs; it accepts the right one again \
                after a while, from minutes to a day (tpm2_getcap properties-variable says)"
            .into();
    }
    if has("integrity check failed") {
        return "the master key was sealed by another TPM, or this one was cleared: make a new one \
                (gvnix secret init --force) and set each secret again"
            .into();
    }
    let line = err
        .lines()
        .filter_map(|l| l.strip_prefix("ERROR: "))
        .find(|l| !l.starts_with("Unable to run"))
        .unwrap_or("failed without a message");
    format!("tpm2_{tool}: {line}")
}

/// The PIN as the tools take it: any text, as 32 bytes.
fn pin_file(pin: &str) -> Result<File, String> {
    use sha2::Digest as _;
    let mut h = Zeroizing::new(String::from("hex:"));
    for b in sha2::Sha256::digest(pin.as_bytes()) {
        h.push_str(&format!("{b:02x}"));
    }
    gvnix_sys::memory_file(h.as_bytes()).map_err(no_files)
}

impl KeyKeeper for TpmKeeper<'_> {
    fn kind(&self) -> &'static str {
        "tpm2-v1"
    }

    fn seal(&self, key: &MasterKey, pin: Option<&str>) -> Result<Parts, String> {
        let secret = gvnix_sys::memory_file(key.bytes()).map_err(no_files)?;
        let pin = pin.map(pin_file).transpose()?;
        let t = Tpm::new(self.spare)?;
        t.primary()?;
        let mut files = vec![("-i", "", &secret)];
        // Without a PIN there is nothing to guess: `noda` keeps wrong PINs of others, which lock
        // the TPM, from locking this key too.
        let attributes = match &pin {
            Some(p) => {
                files.push(("-p", "file:", p));
                "fixedtpm|fixedparent|userwithauth"
            }
            None => "fixedtpm|fixedparent|userwithauth|noda",
        };
        let args = [
            "-Q", "-C", "primary", "-u", "public", "-r", "private", "-a", attributes,
        ];
        t.run("create", &args, &files)?;
        let read = |n: &str| {
            std::fs::read(t.dir.join(n)).map_err(|e| format!("{n}: {}", gvnix_sys::error_text(&e)))
        };
        let part = |n: &str| Ok::<_, String>((n.to_string(), read(n)?));
        Ok([part("public")?, part("private")?].into())
    }

    fn unseal(&self, parts: &Parts, pin: Option<&str>) -> Result<MasterKey, String> {
        let pin = pin.map(pin_file).transpose()?;
        let t = Tpm::new(self.spare)?;
        for n in ["public", "private"] {
            let b = parts
                .get(n)
                .ok_or("the sealed master key is not complete")?;
            gvnix_sys::create_private(&t.dir.join(n), b)
                .map_err(|e| format!("{n}: {}", gvnix_sys::error_text(&e)))?;
        }
        t.primary()?;
        let args = [
            "-Q", "-C", "primary", "-u", "public", "-r", "private", "-c", "key",
        ];
        t.run("load", &args, &[])?;
        let files: Vec<_> = pin.iter().map(|p| ("-p", "file:", p)).collect();
        let k = t.run("unseal", &["-c", "key"], &files)?;
        MasterKey::from_bytes(&k).ok_or_else(|| "the TPM gave a key of the wrong size".into())
    }
}

#[cfg(test)]
mod tests {
    use super::explain;

    #[test]
    fn answers_are_explained() {
        for (said, means) in [
            (
                "ERROR: Esys_Unseal(0x98E) - tpm:session(1):the authorization HMAC check failed",
                "wrong PIN",
            ),
            (
                "ERROR: Esys_Unseal(0x921) - tpm:warn(2.0): authorizations",
                "locked",
            ),
            (
                "ERROR: Esys_Load(0x1DF) - tpm:parameter(1):integrity check failed",
                "another TPM",
            ),
            (
                "ERROR: Unable to run tpm2_load\nERROR: odd thing",
                "tpm2_load: odd thing",
            ),
            ("", "without a message"),
        ] {
            assert!(explain("load", said).contains(means), "{said}");
        }
    }
}
