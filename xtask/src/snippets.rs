//! `cargo xtask snippets keygen|sign|check`: the Public snippet bundle's key and signature
//! (owner 2026-12-12: the owner keeps the private key offline and signs; only the public key
//! is in the repository), and a run of every snippet (`gvnix serve --check --run`).

use crate::ws;
use anyhow::{Context, Result, bail, ensure};
use gvnix_sign::Purpose;
use std::path::{Path, PathBuf};

fn serve_dir() -> PathBuf {
    ws::root().join("crates/gvnix-serve")
}

/// The bundle signed by default.
pub fn default_bundle() -> PathBuf {
    serve_dir().join("snippets/public/public.snippets.yml")
}

/// A new key pair: `DIR/ID.key` (PKCS#8, mode 0600) and `DIR/ID.pub`. DIR must be outside
/// the repository, so the private key cannot be committed by accident.
pub fn keygen(id: &str, dir: &Path) -> Result<()> {
    let public = new_key(Purpose::SNIPPETS, id, dir)?;
    println!(
        "to trust it in gvnix: copy {} to {}/keys/",
        public.display(),
        serve_dir().display()
    );
    Ok(())
}

/// The files of a new key pair in DIR; the public one's path.
pub fn new_key(purpose: Purpose, id: &str, dir: &Path) -> Result<PathBuf> {
    ensure!(
        !id.is_empty() && id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-'),
        "key id: letters, digits and '-'"
    );
    std::fs::create_dir_all(dir).with_context(|| dir.display().to_string())?;
    let dir = dir.canonicalize()?;
    if dir.starts_with(ws::root().canonicalize()?) {
        bail!(
            "{} is inside the repository: keep the private key elsewhere (offline)",
            dir.display()
        );
    }
    let (sk, pk) = gvnix_sign::keygen(purpose, id).map_err(anyhow::Error::msg)?;
    let key = dir.join(format!("{id}.key"));
    ensure!(!key.exists(), "{} exists: not overwritten", key.display());
    {
        use std::io::Write as _;
        use std::os::unix::fs::OpenOptionsExt as _;
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&key)?;
        f.write_all(&sk)?;
    }
    let public = dir.join(format!("{id}.pub"));
    std::fs::write(&public, pk.line())?;
    println!(
        "private key: {} (keep it offline; never commit it)",
        key.display()
    );
    println!("public key:  {}", public.display());
    Ok(public)
}

/// Signs BUNDLE with the key, writes BUNDLE.sig, and verifies it against the repository's keys.
pub fn sign(key: &Path, id: &str, bundle: &Path) -> Result<()> {
    let sk = std::fs::read(key).with_context(|| key.display().to_string())?;
    let data = std::fs::read(bundle).with_context(|| bundle.display().to_string())?;
    // a bundle that does not parse as snippets is not signed
    let text =
        std::str::from_utf8(&data).with_context(|| format!("{}: not UTF-8", bundle.display()))?;
    gvnix_serve::snippets::Snippet::parse_bundle(text)
        .map_err(|e| anyhow::anyhow!("{}: not a list of snippets: {e}", bundle.display()))?;
    let sig = gvnix_sign::sign(Purpose::SNIPPETS, &sk, id, &data).map_err(anyhow::Error::msg)?;
    let sig_path = PathBuf::from(format!("{}.sig", bundle.display()));
    let keys: Vec<_> = std::fs::read_dir(serve_dir().join("keys"))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "pub"))
        .filter_map(|e| std::fs::read_to_string(e.path()).ok())
        .filter_map(|t| gvnix_sign::PublicKey::parse(Purpose::SNIPPETS, &t).ok())
        .collect();
    match gvnix_sign::verify(Purpose::SNIPPETS, &data, &sig, &keys) {
        Ok(_) => {}
        Err(e) => bail!("signed, but {e}: add the public key to crates/gvnix-serve/keys/ first"),
    }
    std::fs::write(&sig_path, sig)?;
    println!("signed {} -> {}", bundle.display(), sig_path.display());
    Ok(())
}

/// `gvnix serve --check --run` with a small home (the real one may hold millions of files).
pub fn check() -> Result<bool> {
    let gvnix = ws::gvnix_bin()?;
    let d = tempfile::tempdir()?;
    let home = d.path().join("home");
    std::fs::create_dir_all(home.join("docs"))?;
    std::fs::write(home.join("docs/notes.txt"), "hello TODO\nreport due\n")?;
    std::fs::write(home.join("big.bin"), vec![0u8; 12 << 20])?;
    // what the defaults name: `tail ~/.bashrc`, `locate report`
    std::fs::write(home.join(".bashrc"), "export EDITOR=vi\n")?;
    std::fs::write(home.join("docs/report-2026.txt"), "Q4\n")?;
    // the locate snippets need an index: one of this home only (a bare updatedb walks `/`)
    let st = std::process::Command::new(&gvnix)
        .arg("updatedb")
        .arg("-U")
        .arg(&home)
        .env("HOME", &home)
        .env("GVNIX_HOME", d.path().join("gv"))
        .status()?;
    anyhow::ensure!(st.success(), "gvnix updatedb over the snippet home failed");
    let st = std::process::Command::new(gvnix)
        .args(["serve", "--check", "--run"])
        .env("HOME", &home)
        .env("GVNIX_HOME", d.path().join("gv"))
        .env_remove("GVNIX_RESTRICT_POLICY")
        .status()?;
    Ok(st.success())
}
