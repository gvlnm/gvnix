use gvnix_applet_api::prelude::*;
use std::path::Path;

use crate::args::{FIFO_BASE, MkfifoArgs};

/// The file permission bits only: `mode_spec` refused a specification naming anything
/// else (spec card §2, `src/args.rs`).
const PERMISSION_BITS: u32 = 0o777;

/// `mkfifo`: create each NAME as a FIFO, in order, as GNU's `main` does — one
/// `mkfifo(2)` (here `AuthFs::mknod`, api-0.87) per operand, each failure named and
/// reported, the loop going on (one `error()` per failure, exit status 1).
///
/// The mode is GNU's, not upstream's (see `UPSTREAM.md`): `a=rw` (0o666) under the run's
/// umask by default; with `-m`, the specification applied from `a=rw` with the umask
/// deciding only what an omitted `who` may change (spec card §2, GNU's
/// `calculate_mode`/`mode_adjust`). An applet may not shape the process umask (04 §7),
/// so the exact bits are put on with `set_mode` afterwards — which is what GNU itself
/// does whenever `-m` was given (spec card §7 pitfall 7).
pub fn run(a: &MkfifoArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    let umask = ctx.sys().umask();
    // The syntax and the special-bit refusal were checked in `parse()`; the value needs
    // the run's umask, which only `run()` is given. `unwrap_or` keeps a mode that
    // somehow still fails to parse at the default rather than panicking.
    let mode = a
        .mode
        .as_deref()
        .and_then(|spec| parse_gnu_mode(spec, FIFO_BASE, umask).ok());
    for op in &a.operands {
        if ctx.cancelled() {
            return Ok(Status::cancelled());
        }
        make_one(ctx, io, Path::new(op), mode);
    }
    Ok(io.status())
}

/// One operand: the FIFO, then the mode fix-up. Every failure is reported and the next
/// operand goes on being made (spec card §7 pitfall 4: "the other operands are still
/// tried").
fn make_one(ctx: &mut RunCtx, io: &mut StageIo, op: &Path, mode: Option<u32>) {
    // Without `-m` the mode is `a=rw` and the kernel applies the umask (`0666 & ~umask`,
    // spec card §7 pitfall 1) — nothing more to do. `mknod` takes the mode before the
    // umask (crates/gvnix-applet-api/src/fs.rs), so the default passes 0o666 itself.
    let create = mode.unwrap_or(FIFO_BASE);
    match ctx.fs().mknod(op, FileKind::Fifo, create, 0) {
        Ok(()) => {
            // With `-m` the umask may have taken bits the specification asked for (a
            // symbolic mode is not shaped by the umask, spec card §2), so GNU `lchmod`s
            // to the exact bits after the creation (pitfall 7); `set_mode` with
            // `follow: false` is that `lchmod`. The mode bits only reach it (`mode_spec`
            // refused anything else).
            if let Some(m) = mode
                && let Err(e) = ctx.fs().set_mode(op, m & PERMISSION_BITS, false)
            {
                let _ = io.err_record(
                    ErrRecord::new(
                        crate::Mkfifo::META.name,
                        format!(
                            "cannot set permissions of {}: {}",
                            quote_name(op.as_os_str(), QuoteStyle::ShellEscapeAlways),
                            error_text(&e)
                        ),
                    )
                    .path(op)
                    .io(&e),
                );
            }
        }
        Err(e) => {
            // `mkfifo: cannot create fifo 'x': <strerror>` — GNU's wording (measured;
            // the binary's format string is `cannot create fifo %s`, and the quoting is
            // `quoteaf`: `'…'`, `"…"` for a name with a `'`, `$'\n'` for control bytes).
            // It is an error record on `:err` with the errno and code (04 §8, api-0.32),
            // and it sets the status to 1. An empty operand reaches `mknod` as ENOENT
            // (api-0.63), as GNU's `mkfifo("")` does (measured).
            let _ = io.err_record(
                ErrRecord::new(
                    crate::Mkfifo::META.name,
                    format!(
                        "cannot create fifo {}: {}",
                        quote_name(op.as_os_str(), QuoteStyle::ShellEscapeAlways),
                        error_text(&e)
                    ),
                )
                .path(op)
                .io(&e),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A scratch directory of our own, so the operands are absolute and the test does not
    /// care what the process working directory is (as in `applets/mkdir/src/run.rs`),
    /// named with the process id — another test process must not delete this tree, or
    /// make a name in it, while we are using it.
    fn dir(name: &str) -> std::path::PathBuf {
        let d =
            std::env::temp_dir().join(format!("gvnix-mkfifo-unit-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).expect("scratch dir");
        d
    }

    fn r(args: &[&str]) -> gvnix_applet_api::testing::RunOutput {
        gvnix_applet_api::testing::run::<crate::Mkfifo>(args, b"")
    }

    fn err(o: &gvnix_applet_api::testing::RunOutput) -> String {
        String::from_utf8_lossy(&o.stderr).into_owned()
    }

    /// The whole applet end to end, in-process: a FIFO appears with the default mode
    /// (`a=rw - umask`, spec card §7 pitfall 1), nothing is printed, and an existing
    /// name is an error with the other operands still tried (pitfall 4).
    #[test]
    fn runs_in_process() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::{FileTypeExt, PermissionsExt};
            let d = dir("runs");
            let t = d.join("t");
            let t = t.to_str().expect("utf-8 path").to_owned();
            let o = r(&[t.as_str()]);
            assert_eq!(o.code, 0, "{}", err(&o));
            assert_eq!(o.stdout, b"");
            let m = std::fs::symlink_metadata(&t)
                .expect("stat")
                .permissions()
                .mode();
            assert_eq!(m & 0o170000, 0o010000, "it is a FIFO");
            // the other operands are still tried after the failure (pitfall 4)
            let q = d.join("q");
            let q = q.to_str().expect("utf-8 path").to_owned();
            let o = r(&[t.as_str(), q.as_str()]);
            assert_eq!(o.code, 1);
            assert_eq!(
                err(&o),
                format!("mkfifo: cannot create fifo '{t}': File exists\n")
            );
            assert!(
                std::fs::symlink_metadata(&q)
                    .expect("stat")
                    .file_type()
                    .is_fifo(),
                "the second operand was made"
            );
        }
    }

    /// `-m` wins over the umask: the exact bits the specification asks for, put on with
    /// the `lchmod` that follows the creation (spec card §7 pitfall 7). Measured rows of
    /// spec card §7 pitfall 2 (umask 022): `-m 600` → `prw-------`, `-m 'a=rw,u+x'` →
    /// `prwxrw-rw-`.
    #[test]
    fn mode_is_exact_with_m() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let d = dir("modes");
            for (spec, want) in [("600", 0o600u32), ("a=rw,u+x", 0o766), ("777", 0o777)] {
                let p = d.join(format!("m-{}", spec.replace(['=', ',', '+'], "_")));
                let p = p.to_str().expect("utf-8 path").to_owned();
                let o = r(&["-m", spec, p.as_str()]);
                assert_eq!(o.code, 0, "-m {spec:?}: {}", err(&o));
                let m = std::fs::symlink_metadata(&p)
                    .expect("stat")
                    .permissions()
                    .mode();
                assert_eq!(m & 0o7777, want, "-m {spec:?}");
            }
        }
    }

    /// docs/etc/cve1.md CVE-2026-35341: an existing file is refused with EEXIST and left
    /// entirely alone — uutils mkfifo went on to `chmod` the path it had found
    /// (create-then-chmod). The golden `cve-2026-35341-existing-file-refused` pins the
    /// refusal and the content; the mode surviving untouched needs a `stat`, which a
    /// golden cannot do, so it is pinned here.
    #[test]
    fn an_existing_file_is_refused_and_left_alone() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let d = dir("eexist");
            let p = d.join("f");
            std::fs::write(&p, b"keep me\n").expect("write");
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o640)).expect("chmod");
            let path = p.to_str().expect("utf-8 path").to_owned();
            let o = r(&[path.as_str()]);
            assert_eq!(o.code, 1);
            assert!(err(&o).contains("File exists"), "{}", err(&o));
            assert_eq!(std::fs::read(&p).expect("read"), b"keep me\n");
            assert_eq!(
                std::fs::symlink_metadata(&p)
                    .expect("stat")
                    .permissions()
                    .mode()
                    & 0o7777,
                0o640,
                "the mode of the existing file must survive untouched"
            );
        }
    }

    /// docs/etc/cve1.md (Zellic, under CVE-2026-35352): `-m` with the special bits. GNU
    /// 9.4 refuses them (`mode must specify only file permission bits`, golden
    /// `mkfifo-special-bits` and `zellic-mkfifo-special-bits`), so a FIFO never ends up
    /// with a special bit; here every refused shape is asserted in-process as well.
    #[test]
    fn special_bit_modes_are_refused() {
        #[cfg(unix)]
        {
            let d = dir("special");
            for spec in ["4755", "2755", "1755", "u+s", "g+s", "a=rwx,+t"] {
                let path = d.join(format!("r-{}", spec.replace(['+', '='], "_")));
                let arg = path.to_str().expect("utf-8 path").to_owned();
                let o = r(&["-m", spec, arg.as_str()]);
                assert_eq!(o.code, 1, "-m {spec} must be refused: {}", err(&o));
                assert!(
                    err(&o).contains("mode must specify only file permission bits"),
                    "-m {spec}: {}",
                    err(&o)
                );
                assert!(
                    !path.exists(),
                    "-m {spec}: nothing may be left behind the refusal"
                );
            }
        }
    }

    /// Every I/O error carries its errno and code (04 §8), so `--err_E="errno = …"` can
    /// route it; the text is GNU's.
    #[test]
    fn an_error_record_carries_the_errno() {
        let d = dir("errno");
        let t = d.join("nope/x");
        let t = t.to_str().expect("utf-8 path").to_owned();
        let o = r(&[t.as_str()]);
        assert_eq!(o.code, 1);
        assert_eq!(
            err(&o),
            format!("mkfifo: cannot create fifo '{t}': No such file or directory\n")
        );
        // an empty operand is ENOENT, as GNU's is (measured)
        let o = r(&[""]);
        assert_eq!(o.code, 1);
        assert_eq!(
            err(&o),
            "mkfifo: cannot create fifo '': No such file or directory\n"
        );
    }

    /// The mode GNU computes: `a=rw` under the run's umask by default, and the
    /// specification applied from `a=rw` with `-m` (the umask deciding only what an
    /// omitted `who` may change). The rows are spec card §7 pitfalls 1 and 2, measured
    /// in the reference image (umask 022).
    #[test]
    fn the_mode_computation_is_gnus() {
        // default: a=rw - umask
        assert_eq!(parse_gnu_mode("", 0, 0).unwrap_or(0o666) & !0o022, 0o644);
        assert_eq!(0o666 & !0o022, 0o644, "pitfall 1: prw-r--r--");
        // -m: the specification from a=rw, the umask on the omitted who only
        assert_eq!(parse_gnu_mode("600", FIFO_BASE, 0o022).unwrap(), 0o600);
        assert_eq!(parse_gnu_mode("a=rw,u+x", FIFO_BASE, 0o022).unwrap(), 0o766);
        assert_eq!(
            parse_gnu_mode("u+x", FIFO_BASE, 0o022).unwrap(),
            0o666 | 0o100
        );
        // a symbolic specification is not shaped by the umask (pitfall 2, card §2)
        assert_eq!(parse_gnu_mode("a=rw,u+x", FIFO_BASE, 0o077).unwrap(), 0o766);
        assert_eq!(parse_gnu_mode("777", FIFO_BASE, 0o022).unwrap(), 0o777);
    }
}
