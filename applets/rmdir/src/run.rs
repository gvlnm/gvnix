use gvnix_applet_api::prelude::*;
use std::io;

use crate::args::RmdirArgs;

// errno numbers as the pinned reference has them (asm-generic/errno.h on Linux), so that
// `error_text` prints the system's message and `ErrRecordExt::io` carries the name
// (04 §8). `applets/mkdir/src/run.rs` and `applets/rm/src/run.rs` do the same.
const EPERM: i32 = 1;
const EACCES: i32 = 13;
const EBUSY: i32 = 16;
const EEXIST: i32 = 17;
const ENOTDIR: i32 = 20;
const EROFS: i32 = 30;
const ENOTEMPTY: i32 = 39;

// POSIX rmdir(2): the codes that mean the directory is not empty, and the codes for a
// directory that could be found and might be not empty — which `--ignore-fail-on-non-empty`
// re-checks by reading it. Upstream's `NOT_EMPTY_CODES` / `PERHAPS_EMPTY_CODES`
// (`vendor/uutils-coreutils/src/uu/rmdir/src/rmdir.rs`).
const NOT_EMPTY_CODES: &[i32] = &[ENOTEMPTY, EEXIST];
const PERHAPS_EMPTY_CODES: &[i32] = &[EACCES, EBUSY, EPERM, EROFS];

/// `rmdir`: remove each DIRECTORY, and with `-p` each of its parents, through the core's
/// fs API so the auth policy sees every removal (class Delete) before it happens
/// (spec card §1). Never `std::fs` (the lint bans it).
///
/// The shape is upstream's (`vendor/uutils-coreutils/src/uu/rmdir/src/rmdir.rs`, the
/// `uumain`/`remove`/`remove_single`/`dir_not_empty` functions and the `#[cfg(unix)]`
/// symlink special case), with the removal itself going through `ctx.fs().remove_dir`
/// instead of `std::fs::remove_dir` (spec card §1.1). One operand at a time; an error is
/// reported and the next operand is still tried, as GNU's option loop does.
pub fn run(a: &RmdirArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    let mut r = Remover { a, ctx, io };
    for op in &a.operands {
        if r.ctx.cancelled() {
            return Ok(Status::cancelled());
        }
        if r.one_operand(Path::new(op)) == Flow::Stop {
            break;
        }
    }
    Ok(r.io.status())
}

struct Remover<'a> {
    a: &'a RmdirArgs,
    ctx: &'a mut RunCtx,
    io: &'a mut StageIo,
}

impl Remover<'_> {
    /// One operand: remove it, then (with `-p`) each parent, stopping at the first that
    /// cannot be removed (upstream's `remove` — its `remove_single(path)?` returns early,
    /// so the parents of a failed component are not tried). An error that
    /// `--ignore-fail-on-non-empty` forgives is not reported and ends the operand; any
    /// other error is reported and the next operand is still tried.
    ///
    /// `Flow::Stop` means the `-v` output's downstream left (SIGPIPE's point in GNU): stop
    /// before the removal that would follow the line.
    fn one_operand(&mut self, operand: &Path) -> Flow {
        // `path` starts at the operand and moves up with `Path::parent`; every step is the
        // operand's own text, never resolved (spec card §7 pitfall 8). `is_operand` is true
        // only for the first path: GNU words a parent's failure differently (see `report`).
        let mut path = operand;
        let mut is_operand = true;
        let mut failed: Option<(io::Error, &Path, bool)> = None;
        loop {
            if self.a.verbose && self.announce(path) == Flow::Stop {
                return Flow::Stop;
            }
            match self.ctx.fs().remove_dir(path) {
                Ok(()) => {}
                Err(e) => {
                    failed = Some((e, path, is_operand));
                    break;
                }
            }
            if !self.a.parents {
                break;
            }
            match path.parent() {
                Some(p) if !p.as_os_str().is_empty() => {
                    path = p;
                    is_operand = false;
                }
                _ => break,
            }
        }
        if let Some((e, at, is_op)) = failed
            && !(self.a.ignore_fail_on_non_empty && self.dir_not_empty(&e, at))
        {
            self.report(at, &e, is_op);
        }
        Flow::Continue
    }

    /// The `-v` line: a row whose only field is the directory, rendered by `text::RmdirText`
    /// (04 §9). Upstream prints it *before* the removal (`remove_single`), so a directory
    /// that then fails to be removed is still announced (measured: `rmdir -v nope` prints
    /// `removing directory, 'nope'` and then the error). With no `-v` the schema has no
    /// field present and nothing is emitted (spec card §4.1).
    fn announce(&mut self, path: &Path) -> Flow {
        self.io
            .out()
            .row()
            .set(crate::schema::RMDIR::PATH, path.as_os_str())
            .emit()
    }

    /// Upstream's `dir_not_empty`: is this error one `--ignore-fail-on-non-empty` forgives?
    /// `ENOTEMPTY`/`EEXIST` always are; the `PERHAPS_EMPTY_CODES` only when the directory
    /// can be read and is in fact not empty (so a permission error on a truly empty
    /// directory is still reported).
    fn dir_not_empty(&self, e: &io::Error, path: &Path) -> bool {
        let Some(code) = e.raw_os_error() else {
            return false;
        };
        if NOT_EMPTY_CODES.contains(&code) {
            return true;
        }
        PERHAPS_EMPTY_CODES.contains(&code)
            && self
                .ctx
                .fs()
                .read_dir(path)
                .is_ok_and(|mut it| it.next().is_some())
    }

    /// `rmdir: failed to remove 'NAME': <strerror>` — GNU's wording and quoting
    /// (`quoteaf`, the same shell-escape-always style as the `-v` line, measured). A parent
    /// reached with `-p` is worded `failed to remove directory 'NAME'` instead (measured:
    /// `rmdir -p a/b/c` with `a/b` non-empty says `failed to remove directory 'a/b'`);
    /// `uutils` words both the same, which UPSTREAM.md notes. The one exception to the
    /// strerror is GNU's special case (spec card §7 pitfall 5): a symlink named with a
    /// trailing slash, where `rmdir lnk/` would otherwise say `Not a directory`; GNU says
    /// `Symbolic link not followed` and never removes the target. It is an error record on
    /// `:err` with the errno and code (04 §8), and it sets the status to 1.
    fn report(&mut self, path: &Path, e: &io::Error, is_operand: bool) {
        let reason = if self.symlink_not_followed(path, e) {
            "Symbolic link not followed".to_string()
        } else {
            error_text(e)
        };
        let verb = if is_operand {
            "failed to remove"
        } else {
            "failed to remove directory"
        };
        let _ = self.io.err_record(
            ErrRecord::new(
                crate::Rmdir::META.name,
                format!(
                    "{verb} {}: {}",
                    quote_name(path.as_os_str(), QuoteStyle::ShellEscapeAlways),
                    reason
                ),
            )
            .path(path)
            .io(e),
        );
    }

    /// GNU's special case (spec card §7 pitfall 5, upstream's `#[cfg(unix)]` block): when
    /// the removal failed with `ENOTDIR` and the operand ends in a separator, the operand
    /// without its trailing slashes is a symlink that points at a directory (or dangles),
    /// then `rmdir lnk/` reports `Symbolic link not followed` rather than `Not a directory`.
    /// The target is never removed. (On Windows the core maps an in-use directory to a
    /// `Permission denied`-like error, spec card §6, and this case does not arise.)
    fn symlink_not_followed(&self, path: &Path, e: &io::Error) -> bool {
        if e.raw_os_error() != Some(ENOTDIR) || !ends_with_sep(path) {
            return false;
        }
        // `symlink_metadata` on `lnk/` would follow the link, so the check is made on
        // `lnk` (upstream strips the trailing slashes first).
        let no_slash = strip_trailing_seps(path);
        let is_link = self
            .ctx
            .fs()
            .metadata(&no_slash, false)
            .is_ok_and(|m| m.kind == FileKind::Symlink);
        if !is_link {
            return false;
        }
        // A dangling link has no target to point at a directory; upstream treats it as
        // pointing at one anyway (`unwrap_or(true)`), and so does this.
        self.ctx
            .fs()
            .metadata(&no_slash, true)
            .map(|m| m.kind == FileKind::Dir)
            .unwrap_or(true)
    }
}

/// A `/` (or, on Windows, a `\`): the same test GNU's `ISSLASH` makes.
/// `std::path::is_separator` is platform-aware without a `cfg` (04 §6).
fn is_sep(b: u8) -> bool {
    b == b'/' || std::path::is_separator(char::from(b))
}

/// Whether an operand ends in a path separator (so `rmdir lnk/` reaches the special case).
fn ends_with_sep(p: &Path) -> bool {
    p.as_os_str()
        .as_encoded_bytes()
        .last()
        .is_some_and(|c| is_sep(*c))
}

/// The operand without its trailing separators, as a path (upstream's
/// `strip_trailing_slashes_from_path`): the symlink check is made on `lnk`, whose
/// `symlink_metadata` does not follow the link.
fn strip_trailing_seps(p: &Path) -> PathBuf {
    let b = p.as_os_str().as_encoded_bytes();
    let mut end = b.len();
    while end > 0 && is_sep(b[end - 1]) {
        end -= 1;
    }
    crate::platform::path_from_bytes(&b[..end])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};

    /// A scratch tree of our own, named with the process id (as `applets/mkdir/src/run.rs`
    /// does): another test process must not remove these names while they are being
    /// checked. `Drop` takes the tree down so a failing test leaves nothing behind.
    struct Scratch(std::path::PathBuf);

    impl AsRef<std::path::Path> for Scratch {
        fn as_ref(&self) -> &std::path::Path {
            &self.0
        }
    }

    impl std::ops::Deref for Scratch {
        type Target = std::path::Path;
        fn deref(&self) -> &std::path::Path {
            &self.0
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = chmod_r(&self.0);
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn chmod_r(d: &std::path::Path) -> std::io::Result<()> {
        let mut stack = vec![d.to_path_buf()];
        while let Some(p) = stack.pop() {
            let _ = std::fs::set_permissions(&p, PermissionsExt::from_mode(0o700));
            if let Ok(rd) = std::fs::read_dir(&p) {
                for e in rd.flatten() {
                    let q = e.path();
                    if e.file_type().is_ok_and(|t| t.is_dir()) {
                        stack.push(q);
                    } else {
                        let _ = std::fs::set_permissions(&q, PermissionsExt::from_mode(0o700));
                    }
                }
            }
        }
        Ok(())
    }

    fn dir(name: &str) -> Scratch {
        let d = std::env::temp_dir().join(format!("gvnix-rmdir-run-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).expect("scratch dir");
        std::fs::set_permissions(&d, PermissionsExt::from_mode(0o700)).expect("chmod scratch");
        Scratch(d)
    }

    fn r(args: &[&str]) -> gvnix_applet_api::testing::RunOutput {
        gvnix_applet_api::testing::run::<crate::Rmdir>(args, b"")
    }

    fn err(o: &gvnix_applet_api::testing::RunOutput) -> String {
        String::from_utf8_lossy(&o.stderr).into_owned()
    }

    fn s(p: &std::path::Path) -> String {
        p.to_str().expect("utf-8 path").to_owned()
    }

    /// The whole applet end to end: an empty directory goes, status 0, nothing printed;
    /// the same operand again is `No such file or directory`, status 1 (spec card §7.1).
    #[test]
    fn an_empty_directory_is_removed() {
        let d = dir("basic");
        let t = d.join("t");
        std::fs::create_dir(&t).expect("mkdir");
        let o = r(&[&s(&t)[..]]);
        assert_eq!(o.code, 0, "{}", err(&o));
        assert_eq!(o.stdout, b"");
        assert!(!t.exists(), "the directory is gone");
        let o = r(&[&s(&t)[..]]);
        assert_eq!(o.code, 1);
        assert_eq!(
            err(&o),
            format!(
                "rmdir: failed to remove '{}': No such file or directory\n",
                s(&t)
            )
        );
    }

    /// A non-empty directory is `Directory not empty` and stays (spec card §7.1); the other
    /// operands are still tried.
    #[test]
    fn a_non_empty_directory_is_an_error_and_the_rest_go_on() {
        let d = dir("nonempty");
        let ne = d.join("ne");
        std::fs::create_dir(&ne).expect("mkdir");
        std::fs::write(ne.join("f"), b"x").expect("write");
        let e = d.join("e");
        std::fs::create_dir(&e).expect("mkdir");
        let o = r(&[&s(&ne)[..], &s(&e)[..]]);
        assert_eq!(o.code, 1);
        assert_eq!(
            err(&o),
            format!(
                "rmdir: failed to remove '{}': Directory not empty\n",
                s(&ne)
            )
        );
        assert!(ne.exists(), "the non-empty directory stands");
        assert!(!e.exists(), "the empty one went");
    }

    /// `-p` removes the operand and then its parents, innermost first (spec card §7.2).
    /// (On an absolute path `-p` keeps walking up past the scratch dir to a shared
    /// ancestor, which is GNU's behaviour; the chain inside the scratch is what is
    /// checked here, and the full-chain-then-stop is covered by the golden set.)
    #[test]
    fn parents_are_removed_innermost_first() {
        let d = dir("parents");
        let t = d.join("a/b/c");
        std::fs::create_dir_all(&t).expect("mkdir -p");
        r(&["-p", &s(&t)[..]]);
        assert!(!t.exists(), "the operand went");
        assert!(!d.join("a/b").exists(), "the parent went");
        assert!(!d.join("a").exists(), "the grandparent went");
    }

    /// `-p` stops at the first parent that cannot be removed (spec card §7.2): a non-empty
    /// parent ends the walk with that parent named, and the operand itself is already gone.
    #[test]
    fn p_stops_at_a_parent_that_cannot_go() {
        let d = dir("p-stops");
        // a/b is non-empty (holds f), so `a/b/c` goes but `a/b` does not, and `a` is not tried
        let t = d.join("a/b/c");
        std::fs::create_dir_all(&t).expect("mkdir -p");
        std::fs::write(d.join("a/b/f"), b"x").expect("write");
        let o = r(&["-p", &s(&t)[..]]);
        assert_eq!(o.code, 1);
        assert_eq!(
            err(&o),
            format!(
                "rmdir: failed to remove directory '{}': Directory not empty\n",
                s(&d.join("a/b"))
            )
        );
        assert!(!t.exists(), "the operand went");
        assert!(d.join("a/b").exists(), "the non-empty parent stands");
        assert!(d.join("a").exists(), "the grandparent is not tried");
    }

    /// `--ignore-fail-on-non-empty`: a non-empty directory is not an error, nothing is
    /// printed, status 0 (spec card §7.3).
    #[test]
    fn ignore_fail_on_non_empty_is_quiet() {
        let d = dir("ignore");
        let ne = d.join("ne");
        std::fs::create_dir(&ne).expect("mkdir");
        std::fs::write(ne.join("f"), b"x").expect("write");
        let o = r(&["--ignore-fail-on-non-empty", &s(&ne)[..]]);
        assert_eq!(o.code, 0, "{}", err(&o));
        assert_eq!(o.stdout, b"");
        assert_eq!(err(&o), "");
        assert!(ne.exists(), "the non-empty directory stands");
    }

    /// `-p --ignore-fail-on-non-empty`: the operand goes, the non-empty parent is forgiven,
    /// and the walk stops there (spec card §7.2).
    #[test]
    fn ignore_with_parents_forgives_the_parent() {
        let d = dir("ignore-p");
        let t = d.join("a/b/c");
        std::fs::create_dir_all(&t).expect("mkdir -p");
        std::fs::write(d.join("a/b/f"), b"x").expect("write");
        let o = r(&["-p", "--ignore-fail-on-non-empty", &s(&t)[..]]);
        assert_eq!(o.code, 0, "{}", err(&o));
        assert_eq!(o.stdout, b"");
        assert_eq!(err(&o), "");
        assert!(!t.exists(), "the operand went");
        assert!(d.join("a/b").exists(), "the non-empty parent stands");
    }

    /// A file is `Not a directory` (spec card §7.4).
    #[test]
    fn a_file_is_not_a_directory() {
        let d = dir("file");
        let f = d.join("f");
        std::fs::write(&f, b"x").expect("write");
        let o = r(&[&s(&f)[..]]);
        assert_eq!(o.code, 1);
        assert_eq!(
            err(&o),
            format!("rmdir: failed to remove '{}': Not a directory\n", s(&f))
        );
        assert!(f.exists(), "the file stands");
    }

    /// Spec card §7.5, both forms: `rmdir lnk` is `Not a directory`; `rmdir lnk/` is GNU's
    /// `Symbolic link not followed`, and the target is never removed.
    #[test]
    fn a_symlink_to_a_directory() {
        let d = dir("symlink");
        let target = d.join("target");
        std::fs::create_dir(&target).expect("mkdir");
        let lnk = d.join("lnk");
        symlink(&target, &lnk).expect("symlink");
        // without the slash: Not a directory
        let o = r(&[&s(&lnk)[..]]);
        assert_eq!(o.code, 1);
        assert_eq!(
            err(&o),
            format!("rmdir: failed to remove '{}': Not a directory\n", s(&lnk))
        );
        // with the slash: Symbolic link not followed
        let lnk_slash = format!("{}/", s(&lnk));
        let o = r(&[lnk_slash.as_str()]);
        assert_eq!(o.code, 1);
        assert_eq!(
            err(&o),
            format!(
                "rmdir: failed to remove '{}': Symbolic link not followed\n",
                lnk_slash
            )
        );
        assert!(target.is_dir(), "the target is untouched");
    }

    /// docs/etc/cve1.md (Zellic): a symlink to a directory with a *run* of trailing
    /// slashes is the same case — the operand is echoed as typed, GNU's message and
    /// status, and the target survives with its content (measured against GNU 9.4:
    /// `lnk//` and `lnk///`, both `failed to remove 'lnk//': Symbolic link not followed`,
    /// exit 1, target untouched). The golden `zellic-rmdir-symlink-*` cases pin the
    /// message and the kept content on both sides.
    #[test]
    fn a_symlink_to_a_directory_with_many_slashes() {
        let d = dir("symlink-slashes");
        let target = d.join("target");
        std::fs::create_dir(&target).expect("mkdir");
        std::fs::write(target.join("inner"), b"x").expect("write");
        let lnk = d.join("lnk");
        symlink(&target, &lnk).expect("symlink");
        for extra in ["//", "///", "////"] {
            let arg = format!("{}/{}", s(&lnk), extra);
            let o = r(&[arg.as_str()]);
            assert_eq!(o.code, 1, "{extra}");
            assert_eq!(
                err(&o),
                format!("rmdir: failed to remove '{arg}': Symbolic link not followed\n"),
                "{extra}"
            );
        }
        assert!(target.is_dir(), "the target is untouched");
        assert_eq!(
            std::fs::read(target.join("inner")).expect("read"),
            b"x",
            "the target's content is untouched"
        );
        assert!(lnk.symlink_metadata().is_ok(), "the link is untouched");
    }

    /// A dangling symlink with a trailing slash is also `Symbolic link not followed`
    /// (upstream's `test_rmdir_remove_symlink_dangling`).
    #[test]
    fn a_dangling_symlink_with_a_slash() {
        let d = dir("dangling");
        let lnk = d.join("lnk");
        symlink("nowhere", &lnk).expect("symlink");
        let lnk_slash = format!("{}/", s(&lnk));
        let o = r(&[lnk_slash.as_str()]);
        assert_eq!(o.code, 1);
        assert_eq!(
            err(&o),
            format!(
                "rmdir: failed to remove '{}': Symbolic link not followed\n",
                lnk_slash
            )
        );
    }

    /// The `-v` line, before the removal, on stdout, for the operand and for a parent
    /// reached with `-p` (spec card §2, §7.2). `a/b` is non-empty, so the walk stops there
    /// and `a` is not tried; the parent's failure is worded `failed to remove directory`.
    #[test]
    fn verbose_reports_each_directory() {
        let d = dir("verbose");
        let t = d.join("a/b/c");
        std::fs::create_dir_all(&t).expect("mkdir -p");
        std::fs::write(d.join("a/b/f"), b"x").expect("write");
        let o = r(&["-pv", &s(&t)[..]]);
        assert_eq!(o.code, 1, "{}", err(&o));
        assert_eq!(
            String::from_utf8_lossy(&o.stdout),
            format!(
                "rmdir: removing directory, '{}'\nrmdir: removing directory, '{}'\n",
                s(&t),
                s(&d.join("a/b"))
            )
        );
        assert_eq!(
            err(&o),
            format!(
                "rmdir: failed to remove directory '{}': Directory not empty\n",
                s(&d.join("a/b"))
            )
        );
    }

    /// The errno lists (spec card §7.3): `ENOTEMPTY`/`EEXIST` are always "not empty"; the
    /// `PERHAPS` codes are the ones `--ignore-fail-on-non-empty` re-checks by reading.
    #[test]
    fn which_errnos_are_not_empty() {
        for c in [ENOTEMPTY, EEXIST] {
            assert!(NOT_EMPTY_CODES.contains(&c), "{c} is always not-empty");
        }
        for c in [EACCES, EBUSY, EPERM, EROFS] {
            assert!(PERHAPS_EMPTY_CODES.contains(&c), "{c} is maybe not-empty");
        }
        // ENOTDIR (a file, or a symlink) is never "not empty"
        assert!(
            !NOT_EMPTY_CODES.contains(&ENOTDIR),
            "ENOTDIR is not not-empty"
        );
        assert!(
            !PERHAPS_EMPTY_CODES.contains(&ENOTDIR),
            "ENOTDIR is not maybe"
        );
    }

    /// `is_sep`, `ends_with_sep` and `strip_trailing_seps` (the symlink special case's
    /// helpers): a run of separators at the end is stripped, the rest is kept.
    #[test]
    fn trailing_separators_are_stripped() {
        assert!(ends_with_sep(Path::new("a/")));
        assert!(ends_with_sep(Path::new("a//")));
        assert!(!ends_with_sep(Path::new("a")));
        assert!(!ends_with_sep(Path::new("a/.")));
        assert_eq!(strip_trailing_seps(Path::new("a/b/")), Path::new("a/b"));
        assert_eq!(strip_trailing_seps(Path::new("a/b//")), Path::new("a/b"));
        assert_eq!(strip_trailing_seps(Path::new("a/")), Path::new("a"));
    }
}
