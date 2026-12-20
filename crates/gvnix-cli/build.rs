//! The source hash of every applet (api-0.106): `applet_tables.rs` holds each applet's
//! option table with the hash its sources had when `cargo xtask sync-applets` wrote it, and
//! the binary uses a table only while the hash still matches (an applet branch that changes
//! an option before the next sync gets its table from clap). The core's table builder
//! (`getopt.rs`) is part of every hash.

use std::path::{Path, PathBuf};

// `--examples` (api-0.140): the same rules `cargo xtask` checks the pages with
#[path = "../gvnix-applet-api/src/usage_examples.rs"]
#[allow(dead_code)]
mod usage_examples;

/// FNV-1a, 64 bits: no dependency, and a hash only has to tell two versions apart.
fn fnv(h: &mut u64, bytes: &[u8]) {
    for b in bytes {
        *h ^= u64::from(*b);
        *h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
}

fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            files(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

fn main() {
    let here = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets it"));
    let root = here.join("../..");
    let applets = root.join("applets");
    let getopt = root.join("crates/gvnix-applet-api/src/getopt.rs");
    // Not `applets/` itself: cargo walks a watched directory, and the applets' fuzz
    // targets make it gigabytes. Each `src/` below, and this crate's manifest, which
    // `sync-applets` changes when an applet is added.
    println!(
        "cargo:rerun-if-changed={}",
        here.join("Cargo.toml").display()
    );
    println!("cargo:rerun-if-changed={}", getopt.display());
    let core = std::fs::read(&getopt).unwrap_or_default();
    let mut names: Vec<String> = std::fs::read_dir(&applets)
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.path().join("Cargo.toml").is_file())
                .filter_map(|e| e.file_name().into_string().ok())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    let mut out = String::from("pub(crate) const SRC_HASHES: &[(&str, &str)] = &[\n");
    for n in &names {
        let src = applets.join(n).join("src");
        println!("cargo:rerun-if-changed={}", src.display());
        let mut fs = Vec::new();
        files(&src, &mut fs);
        fs.sort();
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        fnv(&mut h, &core);
        for f in &fs {
            fnv(
                &mut h,
                f.strip_prefix(&src)
                    .unwrap_or(f)
                    .to_string_lossy()
                    .as_bytes(),
            );
            fnv(&mut h, &[0]);
            fnv(&mut h, &std::fs::read(f).unwrap_or_default());
            fnv(&mut h, &[0]);
        }
        out.push_str(&format!("    ({n:?}, \"{h:016x}\"),\n"));
    }
    out.push_str("];\n");
    let dest = PathBuf::from(std::env::var_os("OUT_DIR").expect("cargo sets it"));
    std::fs::write(dest.join("src_hashes.rs"), out).expect("OUT_DIR is writable");

    // every applet's USAGE.md examples, and the shared page's (`gvnix --examples`)
    let mut ex = String::from(
        "/// `(applet, [(group, [(command, comment)])])` from each applet's USAGE.md; \"\"\n\
         /// is the shared applets/USAGE.md.\n\
         pub(crate) static EXAMPLES: &[(&str, gvnix_applet_api::examples::Examples)] = &[\n",
    );
    let shared = applets.join("USAGE.md");
    let pages = std::iter::once((String::new(), shared)).chain(
        names
            .iter()
            .map(|n| (n.clone(), applets.join(n).join("USAGE.md"))),
    );
    for (n, page) in pages {
        println!("cargo:rerun-if-changed={}", page.display());
        let Ok(md) = std::fs::read_to_string(&page) else {
            continue;
        };
        let groups = usage_examples::parse(&md);
        if groups.is_empty() {
            continue;
        }
        ex.push_str(&format!("    ({n:?}, &[\n"));
        for (g, items) in &groups {
            ex.push_str(&format!("        ({g:?}, &["));
            for (c, comment) in items {
                ex.push_str(&format!("({c:?}, {comment:?}), "));
            }
            ex.push_str("]),\n");
        }
        ex.push_str("    ]),\n");
    }
    ex.push_str("];\n");
    std::fs::write(dest.join("examples.rs"), ex).expect("OUT_DIR is writable");
}
