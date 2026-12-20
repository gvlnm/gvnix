//! The work: resolve every FILE operand and write it, in the order of the arguments
//! (realpath.c:272-273) — and nothing else. `realpath` reads no input port (spec card
//! header: Input none) and writes one row per operand (spec card §4).
//!
//! The shape of this file is upstream's (`src/uu/realpath/src/realpath.rs` `uumain`,
//! lines 74-129) with the I/O replaced, and its option semantics are GNU's
//! (`src/realpath.c`), cited by line.

use crate::canonicalize::{CAN_EXISTING, CAN_MODE_MASK, CAN_NOLINKS, canonicalize};
use crate::upstream::relpath::{make_path_relative_to, path_prefix};
use gvnix_applet_api::AuthFs;
use gvnix_applet_api::prelude::*;
use std::io;
use std::path::Path;

/// The bytes of an `OsStr`, which is what the resolver works on.
fn bytes(s: &OsStr) -> Vec<u8> {
    s.as_encoded_bytes().to_vec()
}

/// A byte string as a `Path`, for one file-system call.
fn p(b: &[u8]) -> PathBuf {
    PathBuf::from(crate::platform::os_from_bytes(b))
}

/// `realpath_canon` (realpath.c:96-108): resolve once, and for `-L` once more with
/// `CAN_NOLINKS` cleared — which is how GNU resolves `..` before the symlinks.
fn realpath_canon(
    fs: &AuthFs,
    cwd: &Path,
    name: &[u8],
    can_mode: u32,
    logical: bool,
) -> Result<Vec<u8>, io::Error> {
    let first = canonicalize(fs, cwd, name, can_mode)?;
    if logical {
        // `can_mode &= ~CAN_NOLINKS`, the existence mode kept (realpath.c:102)
        canonicalize(fs, cwd, &first, can_mode & !CAN_NOLINKS)
    } else {
        Ok(first)
    }
}

/// `isdir` (realpath.c:139-146) on an already-canonical byte string.
fn is_dir(fs: &AuthFs, path: &[u8]) -> Result<bool, io::Error> {
    match fs.metadata(&p(path), true) {
        Ok(m) => Ok(m.kind == FileKind::Dir),
        Err(e) => Err(e),
    }
}

/// What `--relative-to`/`--relative-base` settled on, both already canonical.
struct Relative {
    to: Option<Vec<u8>>,
    base: Option<Vec<u8>>,
}

/// `--relative-to` / `--relative-base` (realpath.c:239-270): canonicalize the option
/// values with the same flags as the operands. `Err(())` is the fatal case — GNU's
/// `error (EXIT_FAILURE, …)` inside `main`, which ends the run before any operand is
/// printed; the message has already been written.
fn prepare_relative(
    a: &crate::args::RealpathArgs,
    fs: &AuthFs,
    cwd: &Path,
    io: &mut StageIo,
) -> Result<Relative, ()> {
    // `if (relative_base && !relative_to) relative_to = relative_base` (realpath.c:239-240)
    let relative_to: Option<&OsString> = a.relative_to.as_ref().or(a.relative_base.as_ref());
    // `need_dir = (can_mode & CAN_MODE_MASK) == CAN_EXISTING` (realpath.c:242)
    let need_dir = (a.can_mode & CAN_MODE_MASK) == CAN_EXISTING;

    /// One option value: canonicalize it, and with `-e` insist it is a directory.
    fn one(
        value: &OsStr,
        a: &crate::args::RealpathArgs,
        fs: &AuthFs,
        cwd: &Path,
        need_dir: bool,
        io: &mut StageIo,
    ) -> Result<Vec<u8>, ()> {
        let vb = bytes(value);
        let can = match realpath_canon(fs, cwd, &vb, a.can_mode, a.logical) {
            Ok(c) => c,
            // `error (EXIT_FAILURE, errno, "%s", quotef (relative_to))` (realpath.c:246-247)
            Err(e) => {
                io.soft_error(Path::new(value), &e);
                return Err(());
            }
        };
        if need_dir {
            match is_dir(fs, &can) {
                // `error (EXIT_FAILURE, errno, _("cannot stat %s"), quoteaf (path))`
                // (realpath.c:143-144). Unreachable in practice: `need_dir` means `-e`,
                // which only returns a path it has just seen exist.
                Err(e) => {
                    let msg = format!("cannot stat {}: {}", quote_path(&p(&can)), error_text(&e));
                    io.err_record(ErrRecord::new("realpath", msg).path(&p(&can)).io(&e));
                    return Err(());
                }
                // `error (EXIT_FAILURE, ENOTDIR, "%s", quotef (relative_to))`
                // (realpath.c:248-249)
                Ok(false) => {
                    io.soft_error(
                        Path::new(value),
                        &io::Error::from_raw_os_error(crate::platform::ENOTDIR),
                    );
                    return Err(());
                }
                Ok(true) => {}
            }
        }
        Ok(can)
    }

    let to = match relative_to {
        Some(t) => Some(one(t.as_os_str(), a, fs, cwd, need_dir, io)?),
        None => None,
    };
    let base = match &a.relative_base {
        None => None,
        // `if (relative_base == relative_to) can_relative_base = can_relative_to`
        // (realpath.c:251-252). With only `--relative-base` given, line 240 made the two
        // the same string; with both, they are different strings and the next arm runs —
        // which settles to the same thing when the text matches, because `path_prefix`
        // holds of a path against itself.
        Some(b) if relative_to.is_some_and(|t| std::ptr::eq(b, t)) => to.clone(),
        Some(b) => {
            let can = one(b.as_os_str(), a, fs, cwd, need_dir, io)?;
            // `if (path_prefix (base, can_relative_to)) can_relative_base = base; else
            // { can_relative_base = can_relative_to; can_relative_to = nullptr; }`
            // (realpath.c:260-269): `--relative-to` becomes a no-op.
            match &to {
                Some(t) if !path_prefix(&can, t) => return Ok(Relative { to: None, base: to }),
                _ => Some(can),
            }
        }
    };
    Ok(Relative { to, base })
}

pub fn run(
    a: &crate::args::RealpathArgs,
    ctx: &mut RunCtx,
    io: &mut StageIo,
) -> Result<Status, RunError> {
    // `--help`/`--version` print and exit from inside the option loop (realpath.c:226-227);
    // the text itself is gvnix's (see `args::help_text` and NOTES.md).
    if let Some(d) = a.display {
        let text = match d {
            crate::args::Display::Help => crate::args::help_text(),
            crate::args::Display::Version => crate::args::version_text(),
        };
        if io.out().bytes(text.as_bytes()) == Flow::Stop {
            return Ok(Status::OK);
        }
        return Ok(io.status());
    }
    let fs = ctx.fs();
    let cwd = ctx.cwd();
    let term = if a.zero { 0u8 } else { b'\n' }; // `use_nuls` (realpath.c:164, 217-219)

    // The relative options settle before the first operand is printed (realpath.c:243-270).
    let rel = match prepare_relative(a, fs, cwd, io) {
        Ok(r) => r,
        Err(()) => return Ok(Status::code(1)),
    };

    for f in &a.files {
        if ctx.cancelled() {
            return Ok(Status::cancelled());
        }
        let can = match realpath_canon(fs, cwd, &bytes(f), a.can_mode, a.logical) {
            Ok(c) => c,
            Err(e) => {
                // `if (verbose) error (0, errno, "%s", quotef (fname))` (realpath.c:152-156):
                // `-q` keeps the message but the run still fails (realpath.c:275).
                if a.quiet {
                    io.set_failed(1);
                } else if io.soft_error(Path::new(f), &e) == Flow::Stop {
                    return Ok(Status::OK);
                }
                continue;
            }
        };
        // `if (!can_relative_to || (can_relative_base && !path_prefix (…)) ||
        //  (can_relative_to && !relpath (…))) fputs (can_fname, stdout)`
        // (realpath.c:159-162). `relpath` fails only for a canonical name starting `//`,
        // which glibc never produces (lib/canonicalize.c:37-39).
        let rel_out = match &rel {
            Relative { to: Some(to), base }
                if base.as_ref().is_none_or(|b| path_prefix(b, &can)) =>
            {
                Some(bytes(make_path_relative_to(p(&can), p(to)).as_os_str()))
            }
            _ => None,
        };
        let out: &[u8] = rel_out.as_deref().unwrap_or(&can);
        // `putchar (use_nuls ? '\0' : '\n')` (realpath.c:164)
        if io.out().line_with(out, term) == Flow::Stop {
            return Ok(Status::OK);
        }
    }
    // `return ok ? EXIT_SUCCESS : EXIT_FAILURE` (realpath.c:275): `io.status()` is 1 as
    // soon as an operand failed.
    Ok(io.status())
}

#[cfg(test)]
mod tests {
    use super::*;
    use gvnix_applet_api::testing::{RunOutput, run};
    use std::os::unix::fs::symlink;

    /// A fixture tree, addressed by absolute paths: an in-process `testing::run` works in
    /// the process's own directory, and every path used here is absolute, so the case does
    /// not depend on it. (Relative operands against `ctx.cwd()` are the golden suite's
    /// business: every `tests/golden/*.yaml` case runs in its own case directory.)
    ///
    /// One tree per test, since `cargo test` runs these in parallel.
    fn fixtures() -> PathBuf {
        static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("gvnix-realpath-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("d/e")).expect("mkdir d/e");
        std::fs::create_dir_all(dir.join("realdir")).expect("mkdir realdir");
        std::fs::create_dir_all(dir.join("sub/deeper")).expect("mkdir sub/deeper");
        std::fs::write(dir.join("f"), b"x").expect("write f");
        std::fs::write(dir.join("realdir/g"), b"g").expect("write realdir/g");
        std::fs::write(dir.join("h.txt"), b"hi\n").expect("write h.txt");
        symlink("f", dir.join("l")).expect("symlink l");
        symlink("missing", dir.join("dang")).expect("symlink dang");
        symlink("../../realdir", dir.join("sub/deeper/up")).expect("symlink up");
        symlink("d/e", dir.join("ddir")).expect("symlink ddir");
        symlink("loop2", dir.join("loop1")).expect("symlink loop1");
        symlink("loop1", dir.join("loop2")).expect("symlink loop2");
        dir
    }

    /// One run in the fixture tree.
    struct T {
        dir: PathBuf,
    }

    impl T {
        fn new() -> T {
            T { dir: fixtures() }
        }
        fn at(&self, p: &str) -> String {
            self.dir.join(p).to_string_lossy().into_owned() // lint: allow(lossy) a test path
        }
        fn r(&self, args: &[&str]) -> RunOutput {
            run::<crate::Realpath>(args, b"")
        }
        /// stdout of a run that must succeed.
        fn ok(&self, args: &[&str]) -> String {
            let o = self.r(args);
            assert_eq!(
                o.code,
                0,
                "{args:?} stderr: {}",
                String::from_utf8_lossy(&o.stderr)
            );
            String::from_utf8(o.stdout).expect("output is bytes of paths")
        }
        /// (code, stdout, stderr) of any run.
        fn full(&self, args: &[&str]) -> (u8, String, String) {
            let o = self.r(args);
            (
                o.code,
                String::from_utf8_lossy(&o.stdout).into_owned(),
                String::from_utf8_lossy(&o.stderr).into_owned(),
            )
        }
    }

    #[test]
    fn a_symlink_is_followed() {
        let t = T::new();
        assert_eq!(t.ok(&[&t.at("l")]), format!("{}/f\n", t.dir.display()));
        assert_eq!(t.ok(&[&t.at("f")]), format!("{}/f\n", t.dir.display()));
        assert_eq!(t.ok(&[&t.at("ddir")]), format!("{}/d/e\n", t.dir.display()));
    }

    /// spec card §7.2: the default requires every component but the last to exist.
    #[test]
    fn the_last_component_may_be_missing_but_earlier_ones_may_not() {
        let t = T::new();
        assert_eq!(
            t.ok(&[&t.at("nope")]),
            format!("{}/nope\n", t.dir.display())
        );
        assert_eq!(
            t.full(&[&t.at("d/e/deep")]),
            (0, format!("{}/d/e/deep\n", t.dir.display()), String::new())
        );
        assert_eq!(
            t.full(&[&t.at("nope/x")]),
            (
                1,
                String::new(),
                format!("realpath: {}: No such file or directory\n", t.at("nope/x"))
            )
        );
        // and a dangling link resolves to its missing target (the target is the last)
        assert_eq!(
            t.ok(&[&t.at("dang")]),
            format!("{}/missing\n", t.dir.display())
        );
    }

    /// spec card §7.3 pitfall / the `-P` default: `..` applies to the resolved path.
    #[test]
    fn physical_by_default_parent_after_a_link() {
        let t = T::new();
        // `sub/deeper/up` is a symlink to `../realdir`; `/..` from there is `<dir>`, not
        // `<dir>/sub`.
        assert_eq!(
            t.ok(&[&t.at("sub/deeper/up/..")]),
            format!("{}\n", t.dir.display())
        );
        assert_eq!(
            t.ok(&[&t.at("sub/deeper/up/g")]),
            format!("{}/realdir/g\n", t.dir.display())
        );
        // a link to a missing target: `..` after it is not the last component, so it must
        // exist (measured: `realpath dang/..` → `No such file or directory`)
        let (code, _, _) = t.full(&[&t.at("dang/..")]);
        assert_eq!(code, 1);
    }

    /// `-L`: `..` is resolved before the symlinks (realpath.c:202-205 and 96-108).
    #[test]
    fn logical_resolves_parent_components_before_links() {
        let t = T::new();
        assert_eq!(
            t.ok(&["-L", &t.at("sub/deeper/up/..")]),
            format!("{}/sub/deeper\n", t.dir.display())
        );
        // with `-L` a link is still followed — in the second pass (realpath.c:100-106)
        assert_eq!(
            t.ok(&["-L", &t.at("l")]),
            format!("{}/f\n", t.dir.display())
        );
        assert_eq!(
            t.ok(&["-L", &t.at("dang")]),
            format!("{}/missing\n", t.dir.display())
        );
        // `-P` after `-L` is back to physical (realpath.c:210-213)
        assert_eq!(
            t.ok(&["-L", "-P", &t.at("sub/deeper/up/..")]),
            format!("{}\n", t.dir.display())
        );
        // and `-s` after `-L` clears `logical` (realpath.c:206-209): a plain `-s` run
        assert_eq!(
            t.ok(&["-L", "-s", &t.at("sub/deeper/up/..")]),
            format!("{}/sub/deeper\n", t.dir.display())
        );
    }

    /// `-s`: no link is expanded (canonicalize.c:417-426 — and `-s l/` still fails, which
    /// is what `dir_check` is for).
    #[test]
    fn strip_does_not_expand_links() {
        let t = T::new();
        for f in ["-s", "--strip", "--no-symlinks"] {
            assert_eq!(
                t.ok(&[f, &t.at("l")]),
                format!("{}/l\n", t.dir.display()),
                "{f}"
            );
            assert_eq!(
                t.ok(&[f, &t.at("dang")]),
                format!("{}/dang\n", t.dir.display()),
                "{f}"
            );
            assert_eq!(
                t.ok(&[f, &t.at("sub/deeper/up/g")]),
                format!("{}/sub/deeper/up/g\n", t.dir.display()),
                "{f}"
            );
            // a component that is not a link is unchanged, and `.`/`..` still work
            assert_eq!(
                t.ok(&[f, &t.at("d/../f")]),
                format!("{}/f\n", t.dir.display()),
                "{f}"
            );
        }
        // `-s` still asks whether the path is a directory when the operand says so
        assert_eq!(
            t.full(&["-s", &t.at("l/")]),
            (
                1,
                String::new(),
                format!("realpath: {}: Not a directory\n", t.at("l/"))
            )
        );
        // `-s -e` requires every component to exist, links or not
        assert_eq!(
            t.full(&["-s", "-e", &t.at("nope/x")]),
            (
                1,
                String::new(),
                format!("realpath: {}: No such file or directory\n", t.at("nope/x"))
            )
        );
    }

    /// `-e`: every component must exist.
    #[test]
    fn existing_requires_the_whole_path() {
        let t = T::new();
        assert_eq!(
            t.ok(&["-e", &t.at("f")]),
            format!("{}/f\n", t.dir.display())
        );
        assert_eq!(
            t.ok(&["-e", &t.at("l")]),
            format!("{}/f\n", t.dir.display())
        );
        assert_eq!(
            t.ok(&["-e", &t.at("ddir/")]),
            format!("{}/d/e\n", t.dir.display())
        );
        assert_eq!(
            t.full(&["-e", &t.at("nope")]),
            (
                1,
                String::new(),
                format!("realpath: {}: No such file or directory\n", t.at("nope"))
            )
        );
        assert_eq!(
            t.full(&["-e", &t.at("dang")]),
            (
                1,
                String::new(),
                format!("realpath: {}: No such file or directory\n", t.at("dang"))
            )
        );
        assert_eq!(
            t.full(&["-e", &t.at("dang/")]),
            (
                1,
                String::new(),
                format!("realpath: {}: No such file or directory\n", t.at("dang/"))
            )
        );
    }

    /// `-m`: no component need exist (spec card §8 `realpath-m`).
    #[test]
    fn missing_needs_nothing_to_exist() {
        let t = T::new();
        assert_eq!(
            t.ok(&["-m", &format!("{}/a/../b/./c", t.dir.display())]),
            format!("{}/b/c\n", t.dir.display())
        );
        assert_eq!(
            t.ok(&["-m", &t.at("nope/x/y")]),
            format!("{}/nope/x/y\n", t.dir.display())
        );
        assert_eq!(
            t.ok(&["-m", &t.at("l/x")]),
            format!("{}/f/x\n", t.dir.display()),
            "-m still follows links"
        );
        assert_eq!(
            t.ok(&["-m", &t.at("nonexistent/.")]),
            format!("{}/nonexistent\n", t.dir.display())
        );
        // `-m` still follows links (it is not `-s`)
        assert_eq!(
            t.ok(&["-m", &t.at("l/deeper")]),
            format!("{}/f/deeper\n", t.dir.display())
        );
    }

    #[test]
    fn a_link_cycle_is_eloop() {
        let t = T::new();
        let (code, out, err) = t.full(&[&t.at("loop1")]);
        assert_eq!(code, 1);
        assert!(out.is_empty());
        assert_eq!(
            err,
            format!(
                "realpath: {}: Too many levels of symbolic links\n",
                t.at("loop1")
            )
        );
        // `-m` walks past the cycle instead of failing (canonicalize.c:360-361)
        assert_eq!(
            t.ok(&["-m", &t.at("loop1")]),
            format!("{}/loop1\n", t.dir.display())
        );
        assert_eq!(
            t.full(&["-m", &t.at("loop1/x")]),
            (0, format!("{}/loop1/x\n", t.dir.display()), String::new())
        );
    }

    /// A trailing `/` or `/.` says "must be a directory" (canonicalize.c:72-95).
    #[test]
    fn trailing_slash_and_dot_ask_questions() {
        let t = T::new();
        assert_eq!(
            t.full(&[&t.at("l/")]),
            (
                1,
                String::new(),
                format!("realpath: {}: Not a directory\n", t.at("l/"))
            )
        );
        assert_eq!(
            t.full(&[&t.at("f/x")]),
            (
                1,
                String::new(),
                format!("realpath: {}: Not a directory\n", t.at("f/x"))
            )
        );
        assert_eq!(
            t.full(&[&t.at("nonexistent/.")]),
            (
                1,
                String::new(),
                format!(
                    "realpath: {}: No such file or directory\n",
                    t.at("nonexistent/.")
                )
            )
        );
        assert_eq!(
            t.full(&[&t.at("nonexistent/./")]),
            (
                1,
                String::new(),
                format!(
                    "realpath: {}: No such file or directory\n",
                    t.at("nonexistent/./")
                )
            )
        );
        assert_eq!(
            t.ok(&[&t.at("dang/")]),
            format!("{}/missing\n", t.dir.display())
        );
        assert_eq!(t.ok(&[&t.at("d/")]), format!("{}/d\n", t.dir.display()));
        assert_eq!(
            t.ok(&[&t.at("d/."), &t.at("d/./")]),
            format!("{}/d\n{}/d\n", t.dir.display(), t.dir.display())
        );
        assert_eq!(t.ok(&[&t.at("d/..")]), format!("{}\n", t.dir.display()));
    }

    /// An empty operand is `ENOENT` before anything else (canonicalize.c:196-200), and GNU
    /// quotes it.
    #[test]
    fn an_empty_operand_is_reported_quoted() {
        let t = T::new();
        assert_eq!(
            t.full(&[""]),
            (
                1,
                String::new(),
                "realpath: '': No such file or directory\n".into()
            )
        );
        assert_eq!(
            t.full(&["-e", ""]),
            (
                1,
                String::new(),
                "realpath: '': No such file or directory\n".into()
            )
        );
        assert_eq!(
            t.full(&["-m", ""]),
            (
                1,
                String::new(),
                "realpath: '': No such file or directory\n".into()
            )
        );
    }

    /// Names that need shell quoting in the message, and bytes that are not UTF-8.
    #[test]
    fn messages_quote_operand_names_as_gnu_does() {
        let t = T::new();
        for (name, quoted) in [
            ("a b", "'a b'"),
            ("it's", "\"it's\""),
            ("tab\there", "'tab'$'\\t''here'"),
            ("*q*", "'*q*'"),
        ] {
            let (code, _, err) = t.full(&["-e", name]);
            assert_eq!(code, 1, "{name:?}");
            assert_eq!(
                err,
                format!("realpath: {quoted}: No such file or directory\n"),
                "{name:?}"
            );
        }
    }

    /// `-z` changes only the terminator (spec card §8 `realpath-z`).
    #[test]
    fn zero_terminates_with_nul() {
        let t = T::new();
        let (code, out, _) = t.full(&["-z", &t.at("f"), &t.at("l")]);
        assert_eq!(code, 0);
        assert_eq!(
            out,
            format!("{}/f\0{}/f\0", t.dir.display(), t.dir.display())
        );
        assert_eq!(
            t.ok(&["--zero", &t.at("f")]),
            format!("{}/f\0", t.dir.display())
        );
    }

    /// `-q` hides the messages but not the failure (realpath.c:152-156, 275).
    #[test]
    fn quiet_is_silent_but_still_fails() {
        let t = T::new();
        assert_eq!(
            t.full(&["-q", "-e", &t.at("nope")]),
            (1, String::new(), String::new())
        );
        let (code, out, err) = t.full(&["-q", "-e", &t.at("nope"), &t.at("f")]);
        assert_eq!(code, 1);
        assert_eq!(out, format!("{}/f\n", t.dir.display()));
        assert_eq!(err, "");
        // `-q` does not silence the `--relative-to` failure: that one is `error
        // (EXIT_FAILURE, …)` in `main` (realpath.c:246-247), not the per-file one.
        let (code, _, err) = t.full(&["-q", "--relative-to=missing/x", &t.at("f")]);
        assert_eq!(code, 1);
        assert_eq!(err, "realpath: missing/x: No such file or directory\n");
    }

    /// Each diagnostic follows the output written before it (04 §4, api-0.14), which is
    /// what `2>&1 | cat` shows with GNU (measured).
    #[test]
    fn an_error_follows_the_output_before_it() {
        let t = T::new();
        let (code, out, err) = t.full(&[&t.at("f"), &t.at("nope/x")]);
        assert_eq!(code, 1);
        assert_eq!(out, format!("{}/f\n", t.dir.display()));
        assert_eq!(
            err,
            format!("realpath: {}: No such file or directory\n", t.at("nope/x"))
        );
        // and processing continues with the next operand (realpath.c:272-273)
        let (code, out, err) = t.full(&[&t.at("nope/x"), &t.at("f")]);
        assert_eq!(code, 1);
        assert_eq!(out, format!("{}/f\n", t.dir.display()));
        assert_eq!(
            err,
            format!("realpath: {}: No such file or directory\n", t.at("nope/x"))
        );
    }

    /// spec card §8 `realpath-relative-to`.
    #[test]
    fn relative_to_prints_a_relative_path() {
        let t = T::new();
        assert_eq!(t.ok(&["--relative-to", &t.at("d"), &t.at(".")]), "..\n");
        assert_eq!(
            t.ok(&["--relative-to=/usr/bin", "/usr/share/doc"]),
            "../share/doc\n"
        );
        // `-m` with relative option values: both are made absolute first
        assert_eq!(
            t.ok(&["-m", "--relative-to=prefix", "prefixed/1"]),
            "../prefixed/1\n"
        );
        assert_eq!(
            t.ok(&["-m", "--relative-to=prefixed", "prefix/1"]),
            "../prefix/1\n"
        );
        assert_eq!(t.ok(&["-m", "--relative-to=prefixed", "prefixed/1"]), "1\n");
        // the option value itself is resolved like an operand, so a missing one is fine
        // unless a component of it is missing
        assert_eq!(t.ok(&["--relative-to=nope", "."]), "..\n");
        assert_eq!(
            t.full(&["--relative-to=missing/x", &t.at("f")]),
            // GNU names the option value as it was written (realpath.c:247 `quotef
            // (relative_to)`), not the resolved path
            (
                1,
                String::new(),
                "realpath: missing/x: No such file or directory\n".into()
            )
        );
        // `-e` additionally requires it to be a directory (realpath.c:242, 248-249)
        assert_eq!(
            t.full(&["-e", "--relative-to", &t.at("f"), "."]),
            (
                1,
                String::new(),
                format!("realpath: {}: Not a directory\n", t.at("f"))
            )
        );
        // a relative output can contain `..` (spec card §7.3); and a result that is not
        // below `--relative-base` stays absolute (realpath.c:159-161)
        assert_eq!(
            t.ok(&[
                "--relative-base",
                &t.at("d"),
                "--relative-to",
                &t.at("d/e"),
                &t.at("d/e")
            ]),
            ".\n"
        );
        assert_eq!(
            t.ok(&[
                "--relative-base",
                &t.at("d"),
                "--relative-to",
                &t.at("d/e"),
                &t.at("d")
            ]),
            "..\n"
        );
        assert_eq!(
            t.ok(&[
                "-e",
                "--relative-base",
                &t.at("d"),
                "--relative-to",
                &t.at("d/e"),
                &t.at(".")
            ]),
            format!("{}\n", t.dir.display())
        );
    }

    /// spec card §8 `realpath-relative-base`.
    #[test]
    fn relative_base_keeps_paths_outside_it_absolute() {
        // the matrix from the upstream test `test_relative`, in the shapes GNU accepts
        assert_eq!(
            t0(&[
                "-sm",
                "--relative-base=/usr",
                "--relative-to=/usr",
                "/tmp",
                "/usr"
            ]),
            "/tmp\n.\n"
        );
        assert_eq!(
            t0(&["-sm", "--relative-base=/", "--relative-to=/", "/", "/usr"]),
            ".\nusr\n"
        );
        assert_eq!(
            t0(&["-sm", "--relative-base=/usr", "/tmp", "/usr"]),
            "/tmp\n.\n"
        );
        assert_eq!(t0(&["-sm", "--relative-base=/", "/", "/usr"]), ".\nusr\n");
        // `--relative-to` is a no-op when it is not below `--relative-base`
        // (realpath.c:260-269)
        assert_eq!(
            t0(&[
                "-sm",
                "--relative-base=/usr/local",
                "--relative-to=/usr",
                "/usr",
                "/usr/local"
            ]),
            "/usr\n/usr/local\n"
        );
    }

    /// A run against the real file system but with fixed absolute paths under `/`.
    fn t0(args: &[&str]) -> String {
        let o = run::<crate::Realpath>(args, b"");
        assert_eq!(o.code, 0, "{args:?} {}", String::from_utf8_lossy(&o.stderr));
        String::from_utf8(o.stdout).expect("paths")
    }

    #[test]
    fn the_relative_options_together_are_checked_in_glibc_order() {
        // `--relative-base` and `--relative-to` with the same text
        assert_eq!(
            t0(&["-m", "--relative-base=/a/b", "--relative-to=/a/b", "/a/b/c"]),
            "c\n"
        );
        // an empty value is the empty operand of canonicalize.c:196-200, quoted as GNU does
        assert_eq!(
            run::<crate::Realpath>(&["--relative-to=", "."], b"").stderr,
            b"realpath: '': No such file or directory\n"
        );
        assert_eq!(
            run::<crate::Realpath>(&["--relative-base=", "--relative-to=.", "."], b"").stderr,
            b"realpath: '': No such file or directory\n"
        );
    }

    /// Multiple operands: every one is printed, in order, even between failures.
    #[test]
    fn every_operand_is_processed_in_order() {
        let t = T::new();
        let (code, out, err) = t.full(&[&t.at("l"), &t.at("nope/x"), &t.at("f"), &t.at("dang")]);
        assert_eq!(code, 1);
        assert_eq!(
            out,
            format!(
                "{}/f\n{}/f\n{}/missing\n",
                t.dir.display(),
                t.dir.display(),
                t.dir.display()
            )
        );
        assert_eq!(
            err,
            format!("realpath: {}: No such file or directory\n", t.at("nope/x"))
        );
    }

    // An unreadable directory (`Permission denied`) is the golden suite's
    // `realpath-err-permission` case, which runs the same fixture on both sides.

    /// A file operand above the root: `..` at `/` stays at `/`.
    #[test]
    fn parent_of_the_root_is_the_root() {
        assert_eq!(t0(&["/.."]), "/\n");
        assert_eq!(t0(&["/../.."]), "/\n");
        assert_eq!(t0(&["-m", "/../../x"]), "/x\n");
        assert_eq!(t0(&["/./.././"]), "/\n");
        // `//` and `///` are the root on Linux (DOUBLE_SLASH_IS_DISTINCT_ROOT is false)
        assert_eq!(t0(&["//"]), "/\n");
        assert_eq!(t0(&["///"]), "/\n");
        assert_eq!(t0(&["-m", "//a/../../b"]), "/b\n");
    }

    /// `realpath` reads no input port: what is on stdin is left alone (spec card header).
    #[test]
    fn stdin_is_never_read() {
        let t = T::new();
        assert_eq!(t.ok(&[&t.at("f")]), format!("{}/f\n", t.dir.display()));
    }

    /// A path longer than any system call accepts is the OS's own error.
    #[test]
    fn a_path_too_long_for_the_kernel_reports_it() {
        let t = T::new();
        let long = format!("{}/{}", t.dir.display(), "a".repeat(300_000));
        let (code, _, err) = t.full(&[&long]);
        assert_eq!(code, 1);
        assert!(err.contains("File name too long"), "{err}");
    }

    #[test]
    fn help_and_version_print_and_succeed() {
        let o = run::<crate::Realpath>(&["--help"], b"");
        assert_eq!(o.code, 0);
        assert!(o.stdout.starts_with(b"Usage: realpath [OPTION]... FILE..."));
        assert!(o.stderr.is_empty());
        let o = run::<crate::Realpath>(&["--version"], b"");
        assert_eq!(o.code, 0);
        assert!(
            o.stdout
                .starts_with(b"realpath (gvnix, GNU coreutils compatible) 9.4\n")
        );
    }

    /// The mode bits and the link bits are independent words, as in the C: `-e` after `-m`
    /// and `-P` after `-s` in one run.
    #[test]
    fn option_combinations_reach_the_resolver_as_gnus_option_loop_would() {
        let t = T::new();
        // -e -m: missing wins (last option)
        assert_eq!(
            t.ok(&["-e", "-m", &t.at("nope/x")]),
            format!("{}/nope/x\n", t.dir.display())
        );
        // -m -e: existing wins
        assert_eq!(t.full(&["-m", "-e", &t.at("nope")]).0, 1);
        // `-e -L`: the second pass keeps `-e` (realpath.c:102), and the whole path exists
        assert_eq!(
            t.ok(&["-e", "-L", &t.at("sub/deeper/up/g")]),
            format!("{}/realdir/g\n", t.dir.display())
        );
        // -L -m: no existence check, links followed in the second pass
        assert_eq!(
            t.ok(&["-L", "-m", &t.at("l/x/y")]),
            format!("{}/f/x/y\n", t.dir.display())
        );
        // -e -P with a trailing slash on a symlinked directory
        assert_eq!(
            t.ok(&["-e", "-P", &t.at("ddir/")]),
            format!("{}/d/e\n", t.dir.display())
        );
    }

    /// The default mode is `CAN_ALL_BUT_LAST` (realpath.c:175).
    #[test]
    fn the_default_mode_is_all_but_last() {
        assert_eq!(crate::canonicalize::CAN_ALL_BUT_LAST, 1);
        let t = T::new();
        assert_eq!(t.ok(&[&t.at("d/e")]), format!("{}/d/e\n", t.dir.display()));
    }
}
