use gvnix_applet_api::prelude::*;
use std::path::Path;

use crate::args::SyncArgs;

/// `sync`: flush cached writes to storage, as GNU's `main` does (spec card §1).
///
/// No FILE (`sync`, `sync -f`): every file system, one `sync(2)`
/// ([`gvnix_applet_api::fs::sync_all_filesystems`], api-0.123). With FILEs: each operand,
/// in order, all of them even after an error — one `open_for_sync` + one flush per FILE
/// (fsync, `-d`: fdatasync, `-f`: syncfs), each failure named and reported (one error
/// record each, status 1), the loop going on (spec card §7 pitfall 4).
///
/// Everything goes through the core (api-0.123), never `std::fs` or `libc`:
/// [`AuthFs::open_for_sync`] is GNU's open — read-only and non-blocking, so a FIFO does
/// not wait for a writer (pitfall 5), write-only when reading is refused, and the
/// read-only open's error when both fail (pitfall 6). `SyncHandle`'s three methods are
/// the three flushes. The per-platform differences (macOS has no `syncfs`, Windows has
/// neither) are the core's (`src/platform/` is empty; card §6).
pub fn run(a: &SyncArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    if a.operands.is_empty() {
        if ctx.cancelled() {
            return Ok(Status::cancelled());
        }
        // `sync` and `sync -f` with no FILE: `sync(2)` flushes every file system.
        // `sync(2)` takes no arguments, so there is nothing to refuse and no message.
        gvnix_applet_api::fs::sync_all_filesystems();
        return Ok(io.status());
    }
    for op in &a.operands {
        if ctx.cancelled() {
            return Ok(Status::cancelled());
        }
        flush_one(ctx, io, Path::new(op), a);
    }
    Ok(io.status())
}

/// One FILE operand: the open, then the flush. Every failure is reported and the next
/// operand goes on being flushed (spec card §7 pitfall 4: "the other FILEs are still
/// flushed"). The messages are GNU's (measured, `cargo xtask gnu-run sync -- …`):
/// `error opening 'f': <strerror>` when the open fails and `error syncing 'f':
/// <strerror>` when the flush does; the quoting is `quoteaf`: `'…'`, `"…"` for a name
/// with a `'`, `$'\n'` for control bytes — `quote_name(ShellEscapeAlways)`.
fn flush_one(ctx: &mut RunCtx, io: &mut StageIo, op: &Path, a: &SyncArgs) {
    let handle = match ctx.fs().open_for_sync(op) {
        Ok(h) => h,
        Err(e) => {
            let _ = io.err_record(record(ctx, io, op, "error opening", &e));
            return;
        }
    };
    let r = if a.file_system {
        // `-f`: the whole file system holding the file (`syncfs`)
        handle.sync_file_system()
    } else if a.data {
        // `-d`: the data, and only the metadata needed to read it (`fdatasync`)
        handle.sync_data()
    } else {
        // the default: the file's data and metadata (`fsync`)
        handle.sync_all()
    };
    if let Err(e) = r {
        let _ = io.err_record(record(ctx, io, op, "error syncing", &e));
    }
}

/// The GNU-shaped error record: `sync: <what> '<name>': <strerror>`, with the path, the
/// errno and the code (04 §8, api-0.32); `err_record` sets the status to 1.
fn record(_ctx: &RunCtx, _io: &StageIo, op: &Path, what: &str, e: &std::io::Error) -> ErrRecord {
    ErrRecord::new(
        crate::Sync::META.name,
        format!(
            "{what} {}: {}",
            quote_name(op.as_os_str(), QuoteStyle::ShellEscapeAlways),
            error_text(e)
        ),
    )
    .path(op)
    .io(e)
}

#[cfg(test)]
mod tests {
    /// A scratch directory of our own, so the operands are absolute and the test does not
    /// care what the process working directory is (as in `applets/mkfifo/src/run.rs`),
    /// named with the process id — another test process must not delete this tree, or
    /// make a name in it, while we are using it.
    fn dir(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("gvnix-sync-unit-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).expect("scratch dir");
        d
    }

    fn r(args: &[&str]) -> gvnix_applet_api::testing::RunOutput {
        gvnix_applet_api::testing::run::<crate::Sync>(args, b"")
    }

    fn err(o: &gvnix_applet_api::testing::RunOutput) -> String {
        String::from_utf8_lossy(&o.stderr).into_owned()
    }

    /// The whole applet end to end, in-process: no FILE flushes every file system and
    /// prints nothing (pitfall 1), and a FILE is flushed the same way.
    #[test]
    fn success_prints_nothing() {
        let d = dir("success");
        let f = d.join("f");
        std::fs::write(&f, b"x\n").expect("write");
        for args in [
            vec![],
            vec!["-f"],
            vec!["-d", f.to_str().unwrap()],
            vec!["-f", f.to_str().unwrap()],
            vec![f.to_str().unwrap(), d.to_str().unwrap()],
        ] {
            let o = r(&args);
            assert_eq!(o.code, 0, "{args:?}: stderr: {}", err(&o));
            assert_eq!(o.stdout, b"", "{args:?}");
            assert_eq!(o.stderr, b"", "{args:?}");
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Pitfall 4: a missing FILE is `error opening '…': No such file or directory`,
    /// exit 1, and the good FILE after it is still flushed (no message of its own).
    #[test]
    fn missing_is_reported_and_the_rest_goes_on() {
        let d = dir("missing");
        let good = d.join("good");
        std::fs::write(&good, b"x\n").expect("write");
        let o = r(&["nosuch", good.to_str().unwrap()]);
        assert_eq!(o.code, 1);
        assert_eq!(o.stdout, b"");
        assert_eq!(
            err(&o),
            "sync: error opening 'nosuch': No such file or directory\n"
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Two missing FILEs: both are named, in order (upstream's
    /// `test_sync_multiple_nonexistent_files`).
    #[test]
    fn every_missing_is_named() {
        let o = r(&["bad1", "bad2"]);
        assert_eq!(o.code, 1);
        assert_eq!(
            err(&o),
            "sync: error opening 'bad1': No such file or directory\n\
             sync: error opening 'bad2': No such file or directory\n"
        );
    }

    /// Pitfall 5, in-process: a FIFO opens without waiting for a writer and the flush
    /// fails with EINVAL — `error syncing '…': Invalid argument`, exit 1, no hang.
    #[test]
    fn fifo_does_not_wait_and_the_flush_fails() {
        let d = dir("fifo");
        let fifo = d.join("sp");
        // gvnix_test::AtPath::mkfifo (crates/gvnix-test/src/util.rs) as in the ported
        // upstream tests; a unit test may use it for the fixture it makes.
        gvnix_test::util::AtPath::new(&d).mkfifo("sp");
        let o = r(&["-d", fifo.to_str().unwrap()]);
        assert_eq!(o.code, 1, "the flush must fail, not hang");
        assert_eq!(
            err(&o),
            format!(
                "sync: error syncing '{}': Invalid argument\n",
                fifo.display()
            )
        );
        // the default flush (`fsync`) fails the same way
        let o = r(&[fifo.to_str().unwrap()]);
        assert_eq!(o.code, 1);
        assert!(err(&o).contains("error syncing"), "{}", err(&o));
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Pitfall 6: a FILE whose read-only open is refused (`EACCES`) is tried
    /// write-only; a file without write permission at all keeps the read-only open's
    /// error. (Upstream's `test_sync_no_permission_dir` / `test_sync_no_permission_file`,
    /// run as an unprivileged user in the reference container — in-process here this test
    /// is skipped when the user can write a mode-0 file anyway.)
    #[test]
    fn unreadable_falls_back_to_write_only() {
        let d = dir("perm");
        let f = d.join("f");
        std::fs::write(&f, b"x\n").expect("write");
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o000)).expect("chmod 000");
        let o = r(&[f.to_str().unwrap()]);
        if o.code == 0 {
            // running as root (or with CAP_DAC_OVERRIDE): the open succeeded; nothing to check
            return;
        }
        assert_eq!(
            err(&o),
            format!("sync: error opening '{}': Permission denied\n", f.display())
        );
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o644)).ok();
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Pitfalls 2 and 3 are parse-time refusals, tested in `src/args.rs`; here they end
    /// to end through the runner, with GNU's exact bytes (measured).
    #[test]
    fn parse_refusals_end_to_end() {
        let o = r(&["-d"]);
        assert_eq!(o.code, 1);
        assert_eq!(err(&o), "sync: --data needs at least one argument\n");
        let o = r(&["-d", "-f", "f"]);
        assert_eq!(o.code, 1);
        assert_eq!(
            err(&o),
            "sync: cannot specify both --data and --file-system\n"
        );
    }

    /// `-` is a FILE called `-`, not the stage input (spec card: Input = none):
    /// `sync -` opens it and reports ENOENT, as GNU does (measured: `gnu-run sync -- -`).
    #[test]
    fn dash_names_a_file_called_dash() {
        let o = r(&["-"]);
        assert_eq!(o.code, 1);
        assert_eq!(
            err(&o),
            "sync: error opening '-': No such file or directory\n"
        );
    }

    /// A file is flushed whether it is regular or a directory (pitfall 1: `sync f d`),
    /// and quoting holds for awkward names (GNU's `quoteaf`: `'…'`, `"…'"` for a name
    /// with a `'`; measured: `gnu-run sync -- "a'b" 'a"b'`).
    #[test]
    fn quoting_of_awkward_names() {
        let o = r(&["a'b", "a\"b", "a b"]);
        assert_eq!(o.code, 1);
        assert_eq!(
            err(&o),
            "sync: error opening \"a'b\": No such file or directory\n\
             sync: error opening 'a\"b': No such file or directory\n\
             sync: error opening 'a b': No such file or directory\n"
        );
    }
}
