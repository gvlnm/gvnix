//! Computes the build id stamped into every `SchemaId` (02 §2.2, §12.1): a hash of the
//! package version, the git commit, and the compiler. Two binaries
//! with the same id were built from the same sources by the same compiler.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::process::Command;

fn git(args: &[&str]) -> String {
    Command::new("git")
        .args(args)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default()
}

fn main() {
    let commit = git(&["rev-parse", "HEAD"]);
    let rustc = std::env::var("RUSTC").unwrap_or_default();
    let rustc_v = Command::new(&rustc)
        .arg("--version")
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default();
    let mut id = [0u8; 16];
    for (half, salt) in [(0usize, 0u8), (8, 1)] {
        let mut h = DefaultHasher::new();
        salt.hash(&mut h);
        env!("CARGO_PKG_VERSION").hash(&mut h);
        commit.hash(&mut h);
        rustc_v.hash(&mut h);
        id[half..half + 8].copy_from_slice(&h.finish().to_le_bytes());
    }
    let hex: String = id.iter().map(|b| format!("{b:02x}")).collect();
    println!("cargo:rustc-env=GVNIX_BUILD_ID={hex}");
    println!("cargo:rustc-env=GVNIX_GIT_COMMIT={commit}");
    // Re-run when HEAD moves (every commit and checkout appends to logs/HEAD). Not on
    // every `git add`: that would rebuild the whole workspace. The git directory is git's
    // answer, not `../../.git`: in a worktree `.git` is a file, and a path that does not
    // exist is stale for cargo on every build, so the whole workspace was rebuilt by every
    // cargo command in every worktree (each CI job, each agent's `q-*`). Only a path that
    // exists is named; without git (a source tarball) only build.rs is.
    let dir = git(&["rev-parse", "--absolute-git-dir"]);
    if !dir.is_empty() {
        let dir = std::path::Path::new(&dir);
        if let Some(f) = [dir.join("logs/HEAD"), dir.join("HEAD")]
            .into_iter()
            .find(|f| f.is_file())
        {
            println!("cargo:rerun-if-changed={}", f.display());
        }
    }
    println!("cargo:rerun-if-changed=build.rs");
}
