//! `cargo xtask packages keygen|build|make`: the key that signs packages, the folders of our own
//! packages (`packages/`), and the packages and the list of a release from folders (02 §13.3).
//! The private key is never in the repository.

use crate::ws;
use anyhow::{Context, Result, bail, ensure};
use gvnix_pkg::format::{VERSION, list_name};
use gvnix_pkg::make::{self, Signer};
use gvnix_sign::Purpose;
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::Command;

pub fn keygen(id: &str, dir: &Path) -> Result<()> {
    let public = crate::snippets::new_key(Purpose::PACKAGES, id, dir)?;
    println!(
        "to trust it in gvnix: the line of {} into BUILT_IN_KEYS in {}",
        public.display(),
        ws::root().join("crates/gvnix-pkg/src/place.rs").display()
    );
    Ok(())
}

/// The systems that our packages are made for: a package's name for it, and Rust's.
const TARGETS: [(&str, &str); 2] = [
    ("linux-x86_64", "x86_64-unknown-linux-musl"),
    ("linux-aarch64", "aarch64-unknown-linux-musl"),
];

/// The folders of our own packages, made in `out`, ready for [`make`]: programs as static
/// binaries for each of [`TARGETS`], data once.
pub fn build(out: &Path) -> Result<Vec<PathBuf>> {
    std::fs::create_dir_all(out).with_context(|| out.display().to_string())?;
    let out = &out.canonicalize()?;
    let mut made = vec![folder(out, "file-rules", "any")?];
    let db = made[0].join("data/magic.db");
    std::fs::create_dir_all(made[0].join("data"))?;
    let mut c = ws::cargo();
    c.args(["run", "-q", "--release", "-p", "gvnix-file-rules", "--"]);
    run(c.arg(&db))?;
    std::fs::copy(
        source("file-rules").join("LICENSE"),
        made[0].join("LICENSE"),
    )?;

    for (platform, target) in TARGETS {
        let d = folder(out, "file", platform)?;
        let flags = ws::root().join("tools/image/release-flags.sh");
        let config = said(Command::new(&flags).args(["config", target]))?;
        let cflags = said(Command::new(&flags).arg("cflags"))?;
        let mut c = ws::cargo();
        c.args([
            "zigbuild",
            "-q",
            "--release",
            "-p",
            "gvnix-file",
            "--target",
            target,
        ]);
        run(c
            .args(["--config", config.trim_end()])
            .env("CFLAGS", cflags.trim_end()))?;
        let program = ws::target_dir().join(target).join("release/gvnix-file");
        run(Command::new(&flags).arg("check").arg(&program))?;
        std::fs::create_dir_all(d.join("bin"))?;
        std::fs::copy(&program, d.join("bin/gvnix-file"))?;
        std::fs::write(d.join("LICENSE"), licenses("gvnix-file", target)?)?;
        made.push(d);
    }
    Ok(made)
}

fn source(name: &str) -> PathBuf {
    ws::root().join("packages").join(name)
}

/// A new folder for the package, with its `package.yml` and `README`.
fn folder(out: &Path, name: &str, platform: &str) -> Result<PathBuf> {
    let d = out.join(format!("{name}-{platform}"));
    ensure!(!d.exists(), "{} is there already", d.display());
    std::fs::create_dir_all(&d)?;
    let yml = std::fs::read_to_string(source(name).join("package.yml"))?;
    let yml = yml
        .replace("version: VERSION", &format!("version: {VERSION}"))
        .replace("platform: PLATFORM", &format!("platform: {platform}"));
    std::fs::write(d.join("package.yml"), yml)?;
    std::fs::copy(source(name).join("README"), d.join("README"))?;
    Ok(d)
}

fn run(c: &mut Command) -> Result<()> {
    let s = c.status().with_context(|| format!("{c:?}"))?;
    ensure!(s.success(), "{c:?}: {s}");
    Ok(())
}

fn said(c: &mut Command) -> Result<String> {
    let o = c.output().with_context(|| format!("{c:?}"))?;
    ensure!(
        o.status.success(),
        "{c:?}: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    Ok(String::from_utf8(o.stdout)?)
}

/// Crates without a licence file, and a crate with the same text and the same holder.
const TEXT_OF: [(&str, &str); 1] = [("pure-magic", "dyf")];

/// The text `LICENSE` of a program: gvnix's own licence and that of every crate in it.
fn licenses(package: &str, target: &str) -> Result<String> {
    let tree = [
        "tree",
        "-e",
        "normal,no-proc-macro",
        "--prefix",
        "none",
        "--format",
        "{p}",
        "-p",
        package,
        "--target",
        target,
    ];
    let tree = said(ws::cargo().args(tree))?;
    let linked: BTreeSet<(&str, &str)> = tree
        .lines()
        .filter_map(|l| {
            let mut w = l.split(' ');
            Some((w.next()?, w.next()?.strip_prefix('v')?))
        })
        .filter(|(n, _)| !n.starts_with("gvnix-"))
        .collect();
    let meta = said(ws::cargo().args(["metadata", "--format-version", "1"]))?;
    let meta: serde_json::Value = serde_json::from_str(&meta)?;
    let all = meta["packages"].as_array().context("cargo metadata")?;
    let mut out = format!(
        "{package} is part of gvnix, free software under the GNU General Public License, version 3 or\n\
         (at your option) any later version. Its text is at the end. The source:\n\
         https://github.com/gvlnm/gvnix, tag v{VERSION}, packages/.\n\n\
         The program contains these crates, each under its own licence:\n\n"
    );
    // most have the same texts: each is there once, after the crates that have it
    let mut texts: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (name, version) in linked {
        let p = all
            .iter()
            .find(|p| p["name"] == name && p["version"] == version)
            .with_context(|| format!("{name} {version}: not in cargo metadata"))?;
        let license = p["license"].as_str().unwrap_or("see its text");
        out += &format!("  {name} {version}: {license}\n");
        let dir = Path::new(p["manifest_path"].as_str().context("manifest_path")?)
            .parent()
            .context("manifest_path")?;
        let mut files: Vec<PathBuf> = std::fs::read_dir(dir)?
            .filter_map(|e| Some(e.ok()?.path()))
            .filter(|f| is_license(f))
            .collect();
        files.sort();
        if files.is_empty() {
            // a few crates are published without the text that they name
            let same = TEXT_OF.iter().find(|(n, _)| *n == name);
            let (_, other) = same.with_context(|| format!("{name} {version}: no licence text"))?;
            out += &format!("    (its text: as of {other})\n");
        }
        for f in files {
            let t = String::from_utf8_lossy(&std::fs::read(&f)?)
                .trim()
                .to_string();
            let who = texts.entry(t).or_default();
            if !who.iter().any(|w| w == name) {
                who.push(name.to_string());
            }
        }
    }
    for (text, who) in texts {
        out += &format!("\n--- {} ---\n\n{text}\n", who.join(", "));
    }
    let own = std::fs::read_to_string(ws::root().join("COPYING"))?;
    Ok(format!("{out}\n--- {package} ---\n\n{own}"))
}

fn is_license(f: &Path) -> bool {
    let n = f.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    let n = n.to_ascii_uppercase();
    f.is_file()
        && ["LICENSE", "LICENCE", "COPYING", "COPYRIGHT", "NOTICE", "UNLICENSE"]
            .iter()
            .any(|s| n.starts_with(s))
        // the GPL is there once, as gvnix's own
        && !n.contains("GPL")
}

/// Packs each of `folders` (none: our own packages, built now), and writes the packages and the signed list of the release to `out`.
/// `key`: the private key's file, or `-` for stdin, so a stored key need not become a file.
pub fn make(key: &str, id: &str, out: &Path, folders: &[PathBuf]) -> Result<()> {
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
    let built = tempfile::tempdir()?;
    let own = match folders {
        [] => build(&built.path().join("packages"))?,
        _ => Vec::new(),
    };
    for f in folders.iter().chain(&own) {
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
