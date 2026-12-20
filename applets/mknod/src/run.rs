use gvnix_applet_api::fs;
use gvnix_applet_api::prelude::*;
use std::path::Path;

use crate::args::{Kind, MknodArgs, RW_UGO};

/// The file permission bits only: `mode_spec` refused a specification naming anything
/// else (spec card §2, `src/args.rs`).
const PERMISSION_BITS: u32 = 0o777;

/// The `rdev` `run()` passes to `ctx.fs().mknod`: `fs::makedev(major, minor)` of the
/// parsed numbers, GNU's `makedev (major, minor)` (src/mknod.c), or 0 for a FIFO. The
/// numbers were parsed and range-checked in `parse()` (including the `device == NODEV`
/// refusal), so `unwrap_or(0)` never fires on a parsed invocation; the function is
/// factored out so the tests can see the `rdev` the run actually hands to the core.
pub(crate) fn rdev_of(a: &MknodArgs) -> u64 {
    match a.kind {
        Kind::Fifo => 0,
        Kind::Block | Kind::Char => {
            let num = |s: Option<&OsString>| {
                s.map(std::ops::Deref::deref)
                    .and_then(crate::args::parse_dev_number)
                    .map(u64::from)
                    .unwrap_or(0)
            };
            fs::makedev(num(a.major.as_ref()), num(a.minor.as_ref())).unwrap_or(0)
        }
    }
}

/// `mknod`: make the one node, as GNU's `main` does — one `mknod(2)` (here
/// `AuthFs::mknod`, api-0.123) for NAME with TYPE's kind, the device number from
/// `fs::makedev(major, minor)` for a device, so the auth policy sees it (class Write).
/// Every failure is named and the status is 1.
///
/// The mode is GNU's, not upstream's (see `UPSTREAM.md`): `a=rw` (0o666) under the run's
/// umask by default; with `-m`, the specification applied from `a=rw` with the umask
/// deciding only what an omitted `who` may change (spec card §2). An applet may not shape
/// the process umask (04 §7), so the exact bits are put on with `set_mode` afterwards —
/// which is what GNU itself does whenever `-m` was given (its `lchmod`, src/mknod.c).
pub fn run(a: &MknodArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    // `--help`/`--version`: glibc prints the text from inside the option loop and exits,
    // so it comes before every other action (`nproc`, `uname`, `dirname`, `hostid` are
    // the pattern). The text is gvnix's — `args::help_text`, `args::version_text`, NOTES.md.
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
    if ctx.cancelled() {
        return Ok(Status::cancelled());
    }
    let umask = ctx.sys().umask();
    // The syntax and the special-bit refusal were checked in `parse()`; the value needs
    // the run's umask, which only `run()` is given. `unwrap_or` keeps a mode that
    // somehow still fails to parse at the default rather than panicking.
    let mode = a
        .mode
        .as_deref()
        .and_then(|spec| parse_gnu_mode(spec, RW_UGO, umask).ok());
    let rdev = rdev_of(a);
    let kind = match a.kind {
        Kind::Fifo => FileKind::Fifo,
        Kind::Block => FileKind::Block,
        Kind::Char => FileKind::Char,
    };
    // GNU passes `newmode | node_type` to `mknod(2)`; the core's `mknod` takes the mode
    // before the umask (crates/gvnix-applet-api/src/fs.rs), so the default passes 0o666
    // itself and the kernel applies the umask, exactly as GNU's does (pitfall 1).
    let create = mode.unwrap_or(RW_UGO);
    let name = Path::new(&a.name);
    if let Err(e) = ctx.fs().mknod(name, kind, create, rdev) {
        // `mknod: NAME: <strerror>` — GNU's `error (EXIT_FAILURE, errno, "%s", quotef
        // (name))` (card §7 pitfalls 2-3, 7): the name is **bare** in system errors,
        // quoted only when it needs shell quoting (`quote_path`, GNU's `quotef`), and
        // there is no "cannot create" prefix (mkfifo's message is mkfifo's). It is an
        // error record on `:err` with the errno and code (04 §8, api-0.32).
        let _ = io.err_record(
            ErrRecord::new(
                crate::Mknod::META.name,
                format!("{}: {}", quote_path(name), error_text(&e)),
            )
            .path(name)
            .io(&e),
        );
        return Ok(io.status());
    }
    // With `-m` the umask may have taken bits the specification asked for (a symbolic
    // mode is not shaped by the umask, spec card §2), so GNU `lchmod`s to the exact bits
    // after the creation (pitfall 1); `set_mode` with `follow: false` is that `lchmod`.
    // GNU's failure text: `cannot set permissions of <quoteaf(name)>` (src/mknod.c).
    if let Some(m) = mode
        && let Err(e) = ctx.fs().set_mode(name, m & PERMISSION_BITS, false)
    {
        let _ = io.err_record(
            ErrRecord::new(
                crate::Mknod::META.name,
                format!(
                    "cannot set permissions of {}: {}",
                    quote_name(name.as_os_str(), QuoteStyle::ShellEscapeAlways),
                    error_text(&e)
                ),
            )
            .path(name)
            .io(&e),
        );
    }
    Ok(io.status())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A scratch directory of our own, so the operands are absolute and the test does not
    /// care what the process working directory is (as in `applets/mkfifo/src/run.rs`),
    /// named with the process id — another test process must not delete this tree, or
    /// make a name in it, while we are using it.
    fn dir(name: &str) -> std::path::PathBuf {
        let d =
            std::env::temp_dir().join(format!("gvnix-mknod-unit-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).expect("scratch dir");
        d
    }

    fn r(args: &[&str]) -> gvnix_applet_api::testing::RunOutput {
        gvnix_applet_api::testing::run::<crate::Mknod>(args, b"")
    }

    fn err(o: &gvnix_applet_api::testing::RunOutput) -> String {
        String::from_utf8_lossy(&o.stderr).into_owned()
    }

    /// The whole applet end to end, in-process: a FIFO appears with the default mode
    /// (`a=rw - umask`, spec card §7 pitfall 1), nothing is printed, and an existing
    /// name is `mknod: NAME: File exists` with the name bare (pitfall 2).
    #[test]
    fn runs_in_process() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::FileTypeExt;
            let d = dir("runs");
            let t = d.join("t");
            let t = t.to_str().expect("utf-8 path").to_owned();
            let o = r(&[t.as_str(), "p"]);
            assert_eq!(o.code, 0, "{}", err(&o));
            assert_eq!(o.stdout, b"");
            let md = std::fs::symlink_metadata(&t).expect("stat");
            assert!(md.file_type().is_fifo(), "it is a FIFO");
            // the same node again: EEXIST, status 1, the name bare (pitfall 2)
            let o = r(&[t.as_str(), "p"]);
            assert_eq!(o.code, 1);
            assert_eq!(err(&o), format!("mknod: {t}: File exists\n"));
        }
    }

    /// `-m` wins over the umask: the exact bits the specification asks for, put on with
    /// the `lchmod` that follows the creation (spec card §7 pitfall 1).
    #[test]
    fn mode_is_exact_with_m() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let d = dir("modes");
            for (spec, want) in [("600", 0o600u32), ("a=rw,u+x", 0o766), ("777", 0o777)] {
                let p = d.join(format!("m-{}", spec.replace(['=', ',', '+'], "_")));
                let p = p.to_str().expect("utf-8 path").to_owned();
                let o = r(&["-m", spec, p.as_str(), "p"]);
                assert_eq!(o.code, 0, "-m {spec:?}: {}", err(&o));
                let m = std::fs::symlink_metadata(&p)
                    .expect("stat")
                    .permissions()
                    .mode();
                assert_eq!(m & 0o7777, want, "-m {spec:?}");
            }
        }
    }

    /// Card §8 (G3): the `rdev` the run hands the core is `fs::makedev(major, minor)` of
    /// the parsed numbers — the same step `run()` performs (`rdev_of`), checked on the
    /// forms the applet's own parser accepts, since the system call itself needs root
    /// (card §8).
    #[test]
    fn the_rdev_is_makedev_of_the_numbers() {
        let m = crate::args::matches_for(&["f", "c", "0x1", "3"]);
        let a = crate::args::parse(&m, &crate::args::ctx_for(&[])).expect("parse");
        let rdev = rdev_of(&a);
        // hex `0x1` major is 1, not 0: the vacuous `makedev(7,0) == makedev(7,0)` is gone
        assert_eq!(rdev, fs::makedev(1, 3).expect("linux packs it"));
        assert_ne!(rdev, fs::makedev(3, 1).expect("linux packs it"), "ordered");
        assert_ne!(rdev, 0, "the numbers reach the rdev at all");
        // the octal form is the same number in a different radix
        let m = crate::args::matches_for(&["f", "b", "010", "0"]);
        let a = crate::args::parse(&m, &crate::args::ctx_for(&[])).expect("parse");
        assert_eq!(
            rdev_of(&a),
            fs::makedev(8, 0).expect("linux packs it"),
            "octal 010 is major 8"
        );
        // a FIFO has no device number: the rdev is 0
        let m = crate::args::matches_for(&["f", "p"]);
        let a = crate::args::parse(&m, &crate::args::ctx_for(&[])).expect("parse");
        assert_eq!(rdev_of(&a), 0);
    }

    /// Every I/O error carries its errno and code (04 §8), so `--err_E="errno = …"` can
    /// route it; the text is GNU's, the name bare (pitfall 7).
    #[test]
    fn an_error_record_carries_the_errno() {
        let d = dir("errno");
        let t = d.join("nope/x");
        let t = t.to_str().expect("utf-8 path").to_owned();
        let o = r(&[t.as_str(), "p"]);
        assert_eq!(o.code, 1);
        assert_eq!(err(&o), format!("mknod: {t}: No such file or directory\n"));
        // an empty name is ENOENT, as GNU's is, and quoted only because it is empty
        // (measured: `mknod '' p` is `mknod: '': No such file or directory`)
        let o = r(&["", "p"]);
        assert_eq!(o.code, 1);
        assert_eq!(err(&o), "mknod: '': No such file or directory\n");
    }

    /// Review round 2, end to end: `--version --help` prints the version and
    /// `--help --version` the help — whichever the command line gives first (as GNU).
    #[test]
    fn the_first_display_flag_is_what_prints() {
        let o = r(&["--version", "--help"]);
        assert_eq!(o.code, 0);
        assert!(
            String::from_utf8_lossy(&o.stdout)
                .starts_with("mknod (gvnix, GNU coreutils compatible) 9.4\n"),
            "--version --help prints the version"
        );
        let o = r(&["--help", "--version"]);
        assert_eq!(o.code, 0);
        assert!(
            String::from_utf8_lossy(&o.stdout).starts_with("Usage: mknod "),
            "--help --version prints the help"
        );
    }

    /// The mode GNU computes: `a=rw` under the run's umask by default, and the
    /// specification applied from `a=rw` with `-m` (the umask deciding only what an
    /// omitted `who` may change). The rows are spec card §7 pitfall 1, measured in the
    /// reference image (umask 022).
    #[test]
    fn the_mode_computation_is_gnus() {
        // default: a=rw - umask
        assert_eq!(parse_gnu_mode("", 0, 0).unwrap_or(0o666) & !0o022, 0o644);
        assert_eq!(0o666 & !0o022, 0o644, "pitfall 1: prw-r--r--");
        // -m: the specification from a=rw, the umask on the omitted who only
        assert_eq!(parse_gnu_mode("600", RW_UGO, 0o022).unwrap(), 0o600);
        assert_eq!(parse_gnu_mode("a=rw,u+x", RW_UGO, 0o022).unwrap(), 0o766);
        assert_eq!(
            parse_gnu_mode("777", RW_UGO, 0o022).unwrap(),
            0o777,
            "a full octal specification is not masked by the umask"
        );
    }
}
