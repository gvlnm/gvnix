//! `cargo xtask packages keygen|make`: the key that signs packages, and the packages and the
//! list of a release from folders that hold their files (02 §13.3). The private key is never in
//! the repository.

use crate::ws;
use anyhow::{Context, Result, bail, ensure};
use gvnix_pkg::format::{VERSION, list_name};
use gvnix_pkg::make::{self, Signer};
use gvnix_sign::Purpose;
use std::io::Read as _;
use std::path::{Path, PathBuf};

pub fn keygen(id: &str, dir: &Path) -> Result<()> {
    let public = crate::snippets::new_key(Purpose::PACKAGES, id, dir)?;
    println!(
        "to trust it in gvnix: the line of {} into BUILT_IN_KEYS in {}",
        public.display(),
        ws::root().join("crates/gvnix-pkg/src/place.rs").display()
    );
    Ok(())
}

/// Packs each of `folders`, and writes the packages and the signed list of the release to `out`.
/// `key`: the private key's file, or `-` for stdin, so a stored key need not become a file.
pub fn make(key: &str, id: &str, out: &Path, folders: &[PathBuf]) -> Result<()> {
    ensure!(!folders.is_empty(), "which folders?");
    let key = if key == "-" {
        let mut b = Vec::new();
        std::io::stdin().read_to_end(&mut b)?;
        b
    } else {
        std::fs::read(key).with_context(|| key.to_string())?
    };
    let signer = Signer { key: &key, id };
    std::fs::create_dir_all(out).with_context(|| out.display().to_string())?;
    let mut entries = Vec::new();
    let write = |name: &str, b: &[u8]| -> Result<()> {
        let p = out.join(name);
        std::fs::write(&p, b).with_context(|| p.display().to_string())?;
        println!("{:>10}  {}", b.len(), p.display());
        Ok(())
    };
    for f in folders {
        let m = make::package(f, signer).map_err(|e| anyhow::anyhow!("{}: {e}", f.display()))?;
        if gvnix_pkg::cmd::is_taken(&m.entry.name) || is_applet(&m.entry.name) {
            bail!("{} is a command of gvnix itself", m.entry.name);
        }
        write(&m.file_name, &m.bytes)?;
        entries.push(m.entry);
    }
    let (list, sig) = make::list(entries, signer).map_err(anyhow::Error::msg)?;
    write(&list_name(VERSION), list.as_bytes())?;
    write(&format!("{}.sig", list_name(VERSION)), sig.as_bytes())
}

/// The commands are not linked into this tool.
fn is_applet(name: &str) -> bool {
    ws::root().join("applets").join(name).is_dir()
}
