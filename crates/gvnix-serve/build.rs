//! Embeds the built-in snippets, the trusted public keys, the Public bundle and the built page
//! (`ui/dist`, committed: building gvnix needs no Node).

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

fn files(dir: &Path, suffix: &str, recurse: bool) -> Vec<PathBuf> {
    let mut v = Vec::new();
    let Ok(rd) = std::fs::read_dir(dir) else {
        return v;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            if recurse {
                v.extend(files(&p, suffix, true));
            }
        } else if p.to_str().is_some_and(|s| s.ends_with(suffix)) {
            v.push(p);
        }
    }
    v.sort();
    v
}

fn main() {
    let root = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    for d in ["snippets/system", "snippets/public", "keys", "ui/dist"] {
        println!("cargo:rerun-if-changed={}", root.join(d).display());
    }
    let mut out = String::new();
    let name = |p: &Path| p.file_name().unwrap().to_str().unwrap().to_string();

    out.push_str("/// Built-in System snippets: (file name, YAML).\npub const BUILTIN_SYSTEM: &[(&str, &str)] = &[\n");
    for p in files(&root.join("snippets/system"), ".snippet.yml", false) {
        println!("cargo:rerun-if-changed={}", p.display());
        writeln!(
            out,
            "    ({:?}, include_str!({:?})),",
            name(&p),
            p.display().to_string()
        )
        .unwrap();
    }
    out.push_str("];\n");

    out.push_str("/// Trusted public keys compiled in: (file name, key line).\npub const BUILTIN_KEYS: &[(&str, &str)] = &[\n");
    for p in files(&root.join("keys"), ".pub", false) {
        println!("cargo:rerun-if-changed={}", p.display());
        writeln!(
            out,
            "    ({:?}, include_str!({:?})),",
            name(&p),
            p.display().to_string()
        )
        .unwrap();
    }
    out.push_str("];\n");

    out.push_str("/// The built-in Public bundles: (file name, YAML, signature).\npub const BUILTIN_PUBLIC: &[(&str, &str, Option<&str>)] = &[\n");
    for p in files(&root.join("snippets/public"), ".snippets.yml", false) {
        println!("cargo:rerun-if-changed={}", p.display());
        let sig = PathBuf::from(format!("{}.sig", p.display()));
        let sig = if sig.exists() {
            println!("cargo:rerun-if-changed={}", sig.display());
            format!("Some(include_str!({:?}))", sig.display().to_string())
        } else {
            "None".to_string()
        };
        writeln!(
            out,
            "    ({:?}, include_str!({:?}), {sig}),",
            name(&p),
            p.display().to_string()
        )
        .unwrap();
    }
    out.push_str("];\n");

    let dist = root.join("ui/dist");
    out.push_str(
        "/// The built page: (path under /, bytes).\npub const BUILTIN_UI: &[(&str, &[u8])] = &[\n",
    );
    for p in files(&dist, "", true) {
        println!("cargo:rerun-if-changed={}", p.display());
        let rel = p
            .strip_prefix(&dist)
            .unwrap()
            .to_str()
            .unwrap()
            .replace('\\', "/");
        writeln!(
            out,
            "    ({:?}, include_bytes!({:?})),",
            format!("/{rel}"),
            p.display().to_string()
        )
        .unwrap();
    }
    out.push_str("];\n");

    std::fs::write(
        PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("builtin.rs"),
        out,
    )
    .unwrap();
}
