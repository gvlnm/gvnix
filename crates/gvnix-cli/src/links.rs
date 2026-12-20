//! `gvnix install-links` (02 §3.5.2): the links that let gvnix live next to GNU's tools.
//!
//! - `--prefixed DIR`: `DIR/gv-NAME` for every applet of this build, and `DIR/gv-sh`.
//! - `--plain DIR`: `DIR/NAME` for every applet; `DIR/sh` only with `--with-sh`.
//! - `--remove DIR`: removes the links in `DIR` that point to a gvnix binary and are named
//!   after an applet, `gv-…` or `sh`.
//!
//! Every link points to the canonical path of the running binary. A name in `DIR` that is
//! not a link to a gvnix binary is never touched: it is listed as skipped, and the run exits 1.

use gvnix_runner::Session;
use std::ffi::OsString;

const USAGE: &str =
    "usage: gvnix install-links --prefixed|--plain [--with-sh]|--remove DIR [--dry-run]";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    Prefixed,
    Plain,
    Remove,
}

#[derive(Debug, PartialEq, Eq)]
struct Args {
    mode: Mode,
    with_sh: bool,
    dry_run: bool,
    dir: OsString,
}

fn parse(args: &[OsString]) -> Result<Args, String> {
    let (mut mode, mut with_sh, mut dry_run, mut dir) = (None, false, false, None);
    let mut only_operands = false;
    for a in args {
        let s = a.to_str().unwrap_or("");
        let m = match s {
            _ if only_operands => None,
            "--" => {
                only_operands = true;
                continue;
            }
            "--prefixed" => Some(Mode::Prefixed),
            "--plain" => Some(Mode::Plain),
            "--remove" => Some(Mode::Remove),
            "--with-sh" => {
                with_sh = true;
                continue;
            }
            "--dry-run" => {
                dry_run = true;
                continue;
            }
            _ if s.starts_with('-') && s.len() > 1 => {
                return Err(format!("unknown option '{s}'"));
            }
            _ => None,
        };
        match (m, mode) {
            (Some(m), None) => mode = Some(m),
            (Some(_), Some(_)) => {
                return Err("give one of --prefixed, --plain, --remove".into());
            }
            (None, _) if dir.is_none() => dir = Some(a.clone()),
            (None, _) => return Err("one DIR only".into()),
        }
    }
    let mode = mode.ok_or("give one of --prefixed, --plain, --remove")?;
    let dir = dir.ok_or("DIR is missing")?;
    if with_sh && mode != Mode::Plain {
        return Err("--with-sh goes with --plain".into());
    }
    Ok(Args {
        mode,
        with_sh,
        dry_run,
        dir,
    })
}

/// The names one mode writes, given the applets of this build (sorted).
#[cfg_attr(not(unix), allow(dead_code))] // only the unix writer and the tests call it
fn names(mode: Mode, with_sh: bool, applets: &[&str]) -> Vec<String> {
    let mut v: Vec<String> = match mode {
        Mode::Prefixed => applets
            .iter()
            .chain(std::iter::once(&"sh"))
            .map(|a| format!("{}{a}", gvnix_runner::LINK_PREFIX))
            .collect(),
        Mode::Plain => applets
            .iter()
            .map(|a| a.to_string())
            .chain(with_sh.then(|| "sh".to_string()))
            .collect(),
        Mode::Remove => Vec::new(),
    };
    v.sort();
    v.dedup();
    v
}

pub fn main(sess: &Session, args: &[OsString]) -> u8 {
    let a = match parse(args) {
        Ok(a) => a,
        Err(m) => {
            eprintln!("gvnix: install-links: {m}\n{USAGE}");
            return 2;
        }
    };
    imp::run(sess, args, a)
}

#[cfg(not(unix))]
mod imp {
    use super::*;
    pub fn run(_sess: &Session, _args: &[OsString], _a: Args) -> u8 {
        eprintln!("gvnix: install-links: symbolic links are only written on Unix for now");
        1
    }
}

#[cfg(unix)]
mod imp {
    use super::*;
    use std::io::Write;
    use std::os::unix::fs::DirBuilderExt;
    use std::path::{Path, PathBuf};

    /// What is at `DIR/NAME` now.
    #[derive(Debug, PartialEq, Eq)]
    enum Found {
        Nothing,
        /// a link to the running binary already
        Current,
        /// a link to another gvnix binary (an older install, another path, a dangling one)
        OtherGvnix,
        /// anything else: never touched
        NotOurs,
    }

    fn is_gvnix_name(p: &Path) -> bool {
        p.file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n == "gvnix" || n == "gvnix-dev")
    }

    fn found(path: &Path, exe: &Path) -> Found {
        let Ok(md) = std::fs::symlink_metadata(path) else {
            return Found::Nothing;
        };
        if !md.file_type().is_symlink() {
            return Found::NotOurs;
        }
        let Ok(target) = std::fs::read_link(path) else {
            return Found::NotOurs;
        };
        let canon = std::fs::canonicalize(path).ok();
        if canon.as_deref() == Some(exe) {
            Found::Current
        } else if is_gvnix_name(&target) || canon.as_deref().is_some_and(is_gvnix_name) {
            Found::OtherGvnix
        } else {
            Found::NotOurs
        }
    }

    /// Writes `path` -> `exe` through a temporary name and a rename, so a replaced link is
    /// never missing.
    fn link(path: &Path, exe: &Path) -> std::io::Result<()> {
        let name = path
            .file_name()
            .map(|n| n.to_os_string())
            .unwrap_or_default();
        let mut tmp_name = OsString::from(".");
        tmp_name.push(&name);
        tmp_name.push(".gvnix-tmp");
        let tmp = path.with_file_name(tmp_name);
        let _ = std::fs::remove_file(&tmp);
        std::os::unix::fs::symlink(exe, &tmp)?;
        std::fs::rename(&tmp, path).inspect_err(|_| {
            let _ = std::fs::remove_file(&tmp);
        })
    }

    pub fn run(sess: &Session, args: &[OsString], a: Args) -> u8 {
        let mut out = std::io::stdout().lock();
        // An empty DIR is no directory (as `mkdir ''`), not "cannot make an empty path
        // absolute" (release sweep 11).
        if a.dir.is_empty() {
            eprintln!("gvnix: install-links: '': No such file or directory");
            return 1;
        }
        let dir = match std::path::absolute(&a.dir) {
            Ok(d) => d,
            Err(e) => {
                eprintln!("gvnix: install-links: {}: {e}", Path::new(&a.dir).display());
                return 1;
            }
        };
        let exe = match std::env::current_exe().and_then(std::fs::canonicalize) {
            Ok(e) => e,
            Err(e) => {
                eprintln!("gvnix: install-links: cannot find this binary's path: {e}");
                return 1;
            }
        };
        let mut command = String::from("gvnix install-links");
        for w in args {
            command.push(' ');
            command.push_str(&w.to_string_lossy()); // lint: allow(lossy) audit text
        }
        if let Err(m) = gvnix_runner::authorize_install_links(sess, &dir, &command) {
            eprintln!("gvnix: install-links: {m}");
            return gvnix_core::Status::denied().as_u8();
        }
        let applets: Vec<&str> = gvnix_applet_api::registered()
            .iter()
            .map(|x| x.meta().name)
            .collect();
        let (mut done, mut same, mut skipped, mut failed) = (0usize, 0usize, 0usize, 0usize);
        if a.mode == Mode::Remove {
            let entries = match std::fs::read_dir(&dir) {
                Ok(r) => r,
                Err(e) => {
                    eprintln!("gvnix: install-links: {}: {e}", dir.display());
                    return 1;
                }
            };
            let mut paths: Vec<PathBuf> =
                entries.filter_map(|e| e.ok().map(|e| e.path())).collect();
            paths.sort();
            for p in paths {
                let Some(n) = p.file_name().and_then(|n| n.to_str()) else {
                    continue;
                };
                let ours_name =
                    n == "sh" || n.starts_with(gvnix_runner::LINK_PREFIX) || applets.contains(&n);
                if !ours_name || matches!(found(&p, &exe), Found::Nothing | Found::NotOurs) {
                    continue;
                }
                let _ = writeln!(out, "remove {}", p.display());
                if !a.dry_run
                    && let Err(e) = std::fs::remove_file(&p)
                {
                    eprintln!("gvnix: install-links: {}: {e}", p.display());
                    failed += 1;
                    continue;
                }
                done += 1;
            }
            let _ = writeln!(
                out,
                "install-links: {done} removed{}",
                if a.dry_run {
                    " (dry run: nothing changed)"
                } else {
                    ""
                }
            );
            return if failed > 0 { 1 } else { 0 };
        }
        // A DIR that exists and is no directory: say so, not DirBuilder's "File exists"
        // (release sweep 11).
        if dir.exists() && !dir.is_dir() {
            eprintln!("gvnix: install-links: {}: Not a directory", dir.display());
            return 1;
        }
        if !a.dry_run
            && !dir.is_dir()
            && let Err(e) = std::fs::DirBuilder::new()
                .recursive(true)
                .mode(0o755)
                .create(&dir)
        {
            eprintln!("gvnix: install-links: {}: {e}", dir.display());
            return 1;
        }
        let want = names(a.mode, a.with_sh, &applets);
        for n in &want {
            let p = dir.join(n);
            let action = match found(&p, &exe) {
                Found::Current => {
                    same += 1;
                    continue;
                }
                Found::NotOurs => {
                    let _ = writeln!(out, "skip {} (exists, not gvnix)", p.display());
                    skipped += 1;
                    continue;
                }
                Found::Nothing => "create",
                Found::OtherGvnix => "replace",
            };
            let _ = writeln!(out, "{action} {} -> {}", p.display(), exe.display());
            if !a.dry_run
                && let Err(e) = link(&p, &exe)
            {
                eprintln!("gvnix: install-links: {}: {e}", p.display());
                failed += 1;
                continue;
            }
            done += 1;
        }
        let _ = writeln!(
            out,
            "install-links: {done} written, {same} already in place, {skipped} skipped{}",
            if a.dry_run {
                " (dry run: nothing changed)"
            } else {
                ""
            }
        );
        path_advice(&mut out, sess, &dir, &want, a.mode);
        if skipped > 0 || failed > 0 { 1 } else { 0 }
    }

    /// After writing: the `export PATH=…` line when `DIR` is not on `PATH`; with `--plain`,
    /// how many names an earlier `PATH` entry shadows, and the completions note (02 §3.5.3).
    fn path_advice(out: &mut dyn Write, sess: &Session, dir: &Path, names: &[String], mode: Mode) {
        let path = sess
            .env
            .get(&OsString::from("PATH"))
            .cloned()
            .unwrap_or_default();
        let entries: Vec<PathBuf> = std::env::split_paths(&path)
            .map(|p| std::path::absolute(&p).unwrap_or(p))
            .collect();
        let Some(at) = entries.iter().position(|e| e == dir) else {
            let _ = writeln!(
                out,
                "{} is not on PATH; add to your shell's profile{}:\n  export PATH=\"{}:$PATH\"",
                dir.display(),
                if mode == Mode::Plain {
                    " (it must come first)"
                } else {
                    ""
                },
                dir.display()
            );
            return;
        };
        let mut shadowed: Vec<PathBuf> = Vec::new();
        for n in names {
            if let Some(p) = entries[..at].iter().map(|e| e.join(n)).find(|p| p.exists()) {
                shadowed.push(p);
            }
        }
        if let Some(first) = shadowed.first() {
            let _ = writeln!(
                out,
                "{} of these names are found earlier on PATH (e.g. {}): put {} before them",
                shadowed.len(),
                first.display(),
                dir.display()
            );
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn found_tells_ours_from_theirs() {
            let d = tempfile::tempdir().unwrap();
            let exe = d.path().join("bin/gvnix");
            std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
            std::fs::write(&exe, b"").unwrap();
            let exe = std::fs::canonicalize(&exe).unwrap();
            let other = d.path().join("other");
            std::fs::write(&other, b"").unwrap();
            std::os::unix::fs::symlink(&exe, d.path().join("cur")).unwrap();
            std::os::unix::fs::symlink("/opt/gone/gvnix", d.path().join("old")).unwrap();
            std::os::unix::fs::symlink(&other, d.path().join("theirs")).unwrap();
            assert_eq!(found(&d.path().join("none"), &exe), Found::Nothing);
            assert_eq!(found(&d.path().join("cur"), &exe), Found::Current);
            assert_eq!(found(&d.path().join("old"), &exe), Found::OtherGvnix);
            assert_eq!(found(&d.path().join("theirs"), &exe), Found::NotOurs);
            assert_eq!(found(&other, &exe), Found::NotOurs);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(a: &[&str]) -> Result<Args, String> {
        parse(&a.iter().map(OsString::from).collect::<Vec<_>>())
    }

    #[test]
    fn parse_needs_one_mode_and_one_dir() {
        assert_eq!(p(&["--prefixed", "d"]).unwrap().mode, Mode::Prefixed);
        let a = p(&["d", "--plain", "--with-sh", "--dry-run"]).unwrap();
        assert!(a.with_sh && a.dry_run && a.mode == Mode::Plain && a.dir == "d");
        assert!(p(&["d"]).is_err());
        assert!(p(&["--plain"]).is_err());
        assert!(p(&["--plain", "--remove", "d"]).is_err());
        assert!(p(&["--plain", "a", "b"]).is_err());
        assert!(p(&["--prefixed", "--with-sh", "d"]).is_err());
        assert!(p(&["--plain", "--force", "d"]).is_err());
        assert_eq!(p(&["--plain", "--", "--x"]).unwrap().dir, "--x");
    }

    #[test]
    fn the_sets() {
        let apps = ["cat", "ls"];
        assert_eq!(
            names(Mode::Prefixed, false, &apps),
            ["gv-cat", "gv-ls", "gv-sh"]
        );
        assert_eq!(names(Mode::Plain, false, &apps), ["cat", "ls"]);
        assert_eq!(names(Mode::Plain, true, &apps), ["cat", "ls", "sh"]);
    }
}
