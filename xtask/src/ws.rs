//! Workspace helpers: paths, applet discovery, running cargo, building the gvnix binary.

use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

/// The repository root (parent of `xtask/`).
pub fn root() -> &'static Path {
    static ROOT: OnceLock<PathBuf> = OnceLock::new();
    ROOT.get_or_init(|| {
        let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        manifest.parent().map(Path::to_path_buf).unwrap_or(manifest)
    })
}

pub fn applets_dir() -> PathBuf {
    root().join("applets")
}

pub fn applet_dir(name: &str) -> PathBuf {
    applets_dir().join(name)
}

pub fn spec_card(name: &str) -> PathBuf {
    root().join("docs/applets").join(format!("{name}.md"))
}

pub fn target_dir() -> PathBuf {
    std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| root().join("target"))
}

/// The maintainers' private checkout beside this one (docs/14): reviews under `records/`, the
/// CPU slot client under `tools/agents/`. `None` for everyone else: nothing here needs it.
pub fn dev_dir() -> Option<PathBuf> {
    std::env::var_os("GVNIX_DEV_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// Where `gate` leaves an applet's report: build output, never committed.
pub fn gate_report(name: &str) -> PathBuf {
    target_dir().join("gates").join(format!("{name}.md"))
}

/// Applets that exist only to exercise the tooling; never in CATALOG.md.
pub const FIXTURE_APPLETS: &[&str] = &["demo"];

/// Names of all applet crates under `applets/`, sorted.
pub fn applet_names() -> Result<Vec<String>> {
    let mut v = Vec::new();
    let dir = applets_dir();
    if !dir.exists() {
        return Ok(v);
    }
    for e in std::fs::read_dir(&dir)? {
        let e = e?;
        if e.path().join("Cargo.toml").exists() {
            v.push(e.file_name().to_string_lossy().into_owned());
        }
    }
    v.sort();
    Ok(v)
}

/// `[workspace.metadata.gvnix] milestone` from the root Cargo.toml, e.g. 0 for "M0".
pub fn milestone() -> Result<u32> {
    let text = std::fs::read_to_string(root().join("Cargo.toml"))?;
    let re = regex::Regex::new(r#"(?m)^milestone\s*=\s*"M(\d+)""#)?;
    let c = re
        .captures(&text)
        .context("no `milestone = \"M<n>\"` in [workspace.metadata.gvnix]")?;
    Ok(c[1].parse()?)
}

/// True when `UBOX_AGENT=qwen` (applet agents may not re-baseline anything).
pub fn is_qwen() -> bool {
    std::env::var("UBOX_AGENT").is_ok_and(|v| v == "qwen")
}

pub fn refuse_for_qwen(what: &str) -> Result<()> {
    if is_qwen() {
        bail!(
            "{what} is reserved for Claude (UBOX_AGENT=qwen): record from GNU instead, or ask in NOTES.md"
        );
    }
    Ok(())
}

pub fn cargo() -> Command {
    let mut c = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    c.current_dir(root());
    if let Some(t) = test_tmpdir() {
        c.env("TMPDIR", t);
    }
    c
}

/// The variable a nested xtask (`ci-full` runs `cargo xtask gate …`) finds its parent's
/// directory in; only the xtask that made the directory reports and removes it.
const TMP_OWNER: &str = "GVNIX_XTASK_TMPDIR";

/// The `TMPDIR` every cargo command of this xtask run gets: `$TMPDIR/gvnix-xtask-<pid>`.
/// Tests that write into `std::env::temp_dir()` and never clean up would otherwise fill the
/// host's /tmp with every CI run and gate; here [`finish_test_tmpdir`] reports what they
/// left and removes it. `None` if the directory cannot be made (the host's TMPDIR is used).
pub fn test_tmpdir() -> Option<&'static Path> {
    tmp_state().map(|(p, _)| p.as_path())
}

/// The directory, and whether this run made it (and so reports and removes it).
fn tmp_state() -> Option<&'static (PathBuf, bool)> {
    static DIR: OnceLock<Option<(PathBuf, bool)>> = OnceLock::new();
    DIR.get_or_init(|| {
        if let Some(p) = std::env::var_os(TMP_OWNER).map(PathBuf::from)
            && p.is_dir()
        {
            return Some((p, false));
        }
        // On the host's temporary file system, not under target/: tests depend on it
        // (du counts a symlink's blocks, find walks a directory in its order).
        let base = std::env::temp_dir();
        reap_dead_runs(&base);
        let p = base.join(format!("gvnix-xtask-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).ok()?;
        // SAFETY: called once, before any thread or child is started that reads it
        // (the first `cargo()` of the run); nested xtasks find the directory here.
        unsafe { std::env::set_var(TMP_OWNER, &p) };
        Some((p, true))
    })
    .as_ref()
}

/// Directories of earlier runs whose process is gone (killed, or a reboot).
fn reap_dead_runs(base: &Path) {
    let Ok(rd) = std::fs::read_dir(base) else {
        return;
    };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let Some(pid) = name.strip_prefix("gvnix-xtask-") else {
            continue;
        };
        if !Path::new("/proc").join(pid).exists() {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
}

/// At the end of the xtask that made it: name what the tests left in [`test_tmpdir`]
/// (grouped by family, digits folded), then remove it. A report, not a failure: the
/// applets named are the ones whose tests need a cleanup guard.
pub fn finish_test_tmpdir() {
    let Some((p, true)) = tmp_state() else {
        return; // none, or a nested run's: the parent reports
    };
    let mut fam = std::collections::BTreeMap::<String, usize>::new();
    if let Ok(rd) = std::fs::read_dir(p) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            // `gvnix-tee-unit-append-123` → `gvnix-tee-unit`: three words, digits cut.
            let head: String = n.split('-').take(3).collect::<Vec<_>>().join("-");
            let key: String = head
                .split(|c: char| c.is_ascii_digit())
                .next()
                .unwrap_or(&head)
                .trim_end_matches(['-', '_', '.'])
                .to_string();
            *fam.entry(if key.is_empty() { n } else { key }).or_default() += 1;
        }
    }
    if !fam.is_empty() {
        let list: Vec<String> = fam.iter().map(|(k, n)| format!("{k}* x{n}")).collect();
        eprintln!(
            "note: tests left {} entries in TMPDIR (removed): {}",
            fam.values().sum::<usize>(),
            list.join(", ")
        );
    }
    let _ = std::fs::remove_dir_all(p);
}

/// Runs a command, echoing it; fails on a non-zero exit.
pub fn run(cmd: &mut Command) -> Result<()> {
    eprintln!("$ {}", show(cmd));
    let st = cmd
        .status()
        .with_context(|| format!("spawning {}", show(cmd)))?;
    if !st.success() {
        bail!("command failed ({st}): {}", show(cmd));
    }
    Ok(())
}

/// Runs a command and captures stdout+stderr; returns (success, combined output).
pub fn run_capture(cmd: &mut Command) -> Result<(bool, String)> {
    let out = cmd
        .output()
        .with_context(|| format!("spawning {}", show(cmd)))?;
    let mut s = String::from_utf8_lossy(&out.stdout).into_owned();
    s.push_str(&String::from_utf8_lossy(&out.stderr));
    Ok((out.status.success(), s))
}

pub fn show(cmd: &Command) -> String {
    let mut s = cmd.get_program().to_string_lossy().into_owned();
    for a in cmd.get_args() {
        s.push(' ');
        s.push_str(&a.to_string_lossy());
    }
    s
}

pub const LINK_BEGIN: &str = "BEGIN applets (generated by `cargo xtask sync-applets`; do not edit)";
pub const LINK_END: &str = "END applets";

/// Applets linked into `crates/gvnix-cli` (its generated dependency block).
pub fn linked_applets() -> Result<Vec<String>> {
    let text = std::fs::read_to_string(root().join("crates/gvnix-cli/Cargo.toml"))?;
    let (_, block, _) = split_block(&text, "# ")?;
    Ok(block
        .lines()
        .filter_map(|l| l.split_once(" = ").map(|(k, _)| k.trim()))
        .filter_map(|k| k.strip_prefix("applet-"))
        .map(str::to_string)
        .collect())
}

/// Splits `text` around the generated block delimited by `<comment>BEGIN…`/`<comment>END…`.
pub fn split_block<'a>(text: &'a str, comment: &str) -> Result<(&'a str, &'a str, &'a str)> {
    let b = format!("{comment}{LINK_BEGIN}\n");
    let e = format!("{comment}{LINK_END}");
    let i = text
        .find(&b)
        .context("generated block start marker missing")?
        + b.len();
    let j = text[i..]
        .find(&e)
        .context("generated block end marker missing")?
        + i;
    Ok((&text[..i], &text[i..j], &text[j..]))
}

/// Builds the gvnix binary that contains every applet in the tree and returns its path.
///
/// On `main` every applet is linked into `crates/gvnix-cli`, so this is `target/debug/gvnix`.
/// On an `applet/<name>` branch the new applet isn't linked yet (its author may only change
/// `applets/<name>/`), so a throwaway crate in `target/xtask/gvnix-dev` links them all.
pub fn gvnix_bin() -> Result<PathBuf> {
    static BIN: OnceLock<PathBuf> = OnceLock::new();
    if let Some(b) = BIN.get() {
        return Ok(b.clone());
    }
    let bin = match given_bin()? {
        Some(b) => b,
        None => build_gvnix(false)?,
    };
    let _ = BIN.set(bin.clone());
    Ok(bin)
}

/// Like [`gvnix_bin`], with the release profile (for benchmarks, G10).
pub fn gvnix_bin_release() -> Result<PathBuf> {
    match given_bin()? {
        Some(b) => Ok(b),
        None => build_gvnix(true),
    }
}

/// GVNIX_XTASK_BIN: a gvnix built elsewhere, run as it is for both profiles (the arm64 musl
/// build under qemu-user, 2026-12-09); its tree must be this one, or the goldens disagree.
fn given_bin() -> Result<Option<PathBuf>> {
    let Some(b) = std::env::var_os("GVNIX_XTASK_BIN") else {
        return Ok(None);
    };
    let b = PathBuf::from(b);
    anyhow::ensure!(
        b.is_file(),
        "GVNIX_XTASK_BIN: {} is not a file",
        b.display()
    );
    Ok(Some(b))
}

fn build_gvnix(release: bool) -> Result<PathBuf> {
    let all = applet_names()?;
    let linked = linked_applets()?;
    let profile = if release { "release" } else { "debug" };
    if all.iter().all(|a| linked.contains(a)) {
        let mut c = cargo();
        c.args(["build", "--quiet", "-p", "gvnix-cli", "--bin", "gvnix"]);
        if release {
            c.arg("--release");
            static_linux(&mut c);
        }
        run(&mut c)?;
        Ok(out_dir(release).join(profile).join("gvnix"))
    } else {
        build_dev_binary(&all, release)
    }
}

fn build_dev_binary(applets: &[String], release: bool) -> Result<PathBuf> {
    let dir = target_dir().join("xtask/gvnix-dev");
    std::fs::create_dir_all(dir.join("src"))?;
    let r = root().display();
    let mut toml = format!(
        "[package]\nname = \"gvnix-dev\"\nversion = \"0.0.0\"\nedition = \"2024\"\npublish = false\n\n\
         [workspace]\n\n[dependencies]\ngvnix-cli = {{ path = \"{r}/crates/gvnix-cli\" }}\n"
    );
    let mut main =
        String::from("// Generated by xtask: gvnix with every applet in the tree linked.\n");
    for a in applets {
        toml.push_str(&format!("applet-{a} = {{ path = \"{r}/applets/{a}\" }}\n"));
        main.push_str(&format!("use applet_{} as _;\n", a.replace('-', "_")));
    }
    main.push_str("fn main() -> std::process::ExitCode {\n    gvnix_cli::main()\n}\n");
    write_if_changed(&dir.join("Cargo.toml"), &toml)?;
    write_if_changed(&dir.join("src/main.rs"), &main)?;
    if !dir.join("Cargo.lock").exists() {
        let _ = std::fs::copy(root().join("Cargo.lock"), dir.join("Cargo.lock"));
    }
    eprintln!(
        "note: applets not linked in crates/gvnix-cli; building {}",
        dir.display()
    );
    // The root workspace's profiles don't apply to this separate workspace: mirror release.
    let mut c = cargo();
    c.args(["build", "--quiet", "--manifest-path"])
        .arg(dir.join("Cargo.toml"))
        .arg("--target-dir")
        .arg(target_dir());
    if release {
        c.args([
            "--release",
            "--config",
            "profile.release.lto=\"fat\"",
            "--config",
            "profile.release.codegen-units=1",
            "--config",
            "profile.release.strip=true",
        ]);
        static_linux(&mut c);
    }
    run(&mut c)?;
    Ok(out_dir(release)
        .join(if release { "release" } else { "debug" })
        .join("gvnix-dev"))
}

/// The release binary as gvnix ships it on Linux x86_64 (docs/02: one static binary):
/// statically linked and not position-independent, so the process start has no dynamic
/// loader and no relocations to apply. `--target` keeps the flags off build scripts and
/// proc macros, which must stay dynamic. `--wrap` points the C start-up's registration
/// of `.eh_frame` at no-ops in `crates/gvnix-cli/src/main.rs`: libgcc would walk every FDE
/// before `main`, and the unwinder finds them through `.eh_frame_hdr` without it.
const STATIC_TARGET: &str = "x86_64-unknown-linux-gnu";

fn static_linux(c: &mut std::process::Command) {
    if cfg!(all(
        target_os = "linux",
        target_arch = "x86_64",
        target_env = "gnu"
    )) {
        c.args(["--target", STATIC_TARGET, "--config"]).arg(format!(
            "target.{STATIC_TARGET}.rustflags=[\"-C\", \"relocation-model=static\", \"-C\", \"target-feature=+crt-static\", \"-C\", \"link-arg=-Wl,--wrap=__register_frame_info\", \"-C\", \"link-arg=-Wl,--wrap=__deregister_frame_info\"]"
        ));
    }
}

fn out_dir(release: bool) -> PathBuf {
    if release
        && cfg!(all(
            target_os = "linux",
            target_arch = "x86_64",
            target_env = "gnu"
        ))
    {
        target_dir().join(STATIC_TARGET)
    } else {
        target_dir()
    }
}

pub fn write_if_changed(p: &Path, content: &str) -> Result<()> {
    if std::fs::read_to_string(p).ok().as_deref() != Some(content) {
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d)?;
        }
        std::fs::write(p, content)?;
    }
    Ok(())
}

/// `gvnix --gvnix-capabilities`, as a list.
pub fn capabilities() -> Result<Vec<String>> {
    let out = Command::new(gvnix_bin()?)
        .arg("--gvnix-capabilities")
        .output()?;
    Ok(String::from_utf8_lossy(&out.stdout)
        .split_whitespace()
        .map(str::to_string)
        .collect())
}

/// `gvnix --gvnix-introspect [names]` as JSON.
pub fn introspect(names: &[&str]) -> Result<serde_json::Value> {
    let out = Command::new(gvnix_bin()?)
        .arg("--gvnix-introspect")
        .args(names)
        .output()?;
    if !out.status.success() {
        bail!(
            "gvnix --gvnix-introspect failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    Ok(serde_json::from_slice(&out.stdout)?)
}

/// Short git description of HEAD (`<sha>` or `<sha>-dirty`). The `Cargo.lock` that cargo
/// rewrites on an applet branch (which never commits it, docs/10) does not count as dirty.
pub fn git_head() -> String {
    let sha = Command::new("git")
        .current_dir(root())
        .args(["rev-parse", "--short=12", "HEAD"])
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default();
    let dirty = Command::new("git")
        .current_dir(root())
        .args(["status", "--porcelain", "--untracked-files=no"])
        .output()
        .ok()
        .is_some_and(|o| porcelain_is_dirty(&String::from_utf8_lossy(&o.stdout)));
    if dirty { format!("{sha}-dirty") } else { sha }
}

/// Whether `git status --porcelain` output names a change other than ` M Cargo.lock`.
fn porcelain_is_dirty(status: &str) -> bool {
    status
        .lines()
        .any(|l| !l.is_empty() && l != " M Cargo.lock")
}

#[cfg(test)]
mod git_head_tests {
    use super::porcelain_is_dirty;

    #[test]
    fn a_rewritten_cargo_lock_alone_is_not_dirty() {
        assert!(!porcelain_is_dirty(""));
        assert!(!porcelain_is_dirty(" M Cargo.lock\n"));
        assert!(porcelain_is_dirty(
            " M Cargo.lock\n M applets/date/NOTES.md\n"
        ));
        assert!(porcelain_is_dirty("M  Cargo.lock\n")); // staged: about to be committed
        assert!(porcelain_is_dirty(" M crates/gvnix-cli/Cargo.lock\n"));
    }
}
