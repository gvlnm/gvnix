//! The run: `truncate.c`'s per-file work.
//!
//! upstream's shape is the same (`truncate()` then `file_truncate()` in
//! `src/uu/truncate/src/truncate.rs`), with three differences that are GNU's and are marked
//! where they appear: the reference is stat'ed once before the first operand, the `-o` block
//! count is scaled *after* the operand is opened (so a `-o` overflow still creates the file
//! it was going to truncate: measured), and the overflow line names the file.

use std::path::Path;

use gvnix_applet_api::prelude::*;

use crate::args::{Display, TruncateArgs};
use crate::upstream::{CalcError, Mode};

/// The errnos `truncate.c`'s branches compare, as the reference's system numbers them
/// (`asm-generic/errno.h` on Linux).
const ENOENT: i32 = 2;
const ENXIO: i32 = 6;

/// uucore's `sane_blksize::DEFAULT` (`src/uucore/src/lib/features/fs.rs:965`), the block
/// size assumed of a file that reports none. Every file system measured in the reference
/// container reports 4096, including `/dev/null`, so this is only reachable through a
/// hand-built `TruncateArgs` (see `tests::a_file_that_reports_no_block_size`).
const BLKSIZE_DEFAULT: u64 = 512;

pub fn run(a: &TruncateArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    // `--help`/`--version`: print and finish. glibc prints from inside the option loop, so
    // nothing else is looked at (measured: `truncate --help -s %0` prints the help). The
    // text is ours — NOTES.md.
    if let Some(d) = a.display {
        let text = match d {
            Display::Help => crate::args::help_text(),
            Display::Version => crate::args::version_text(),
        };
        io.out().bytes(text.as_bytes());
        return Ok(io.status());
    }

    // A size GNU refuses (`Invalid number`, `division by zero`): one message, exit 1, no
    // `Try 'truncate --help'` line, and no file touched — so it is an error record, not a
    // `UsageError` (the reference dies inside its option loop, `truncate.c:352-361`).
    if let Some(message) = &a.error {
        io.err_record(ErrRecord::new(crate::Truncate::META.name, message.clone()));
        return Ok(io.status());
    }

    // `-r`: the reference is stat'ed once, before any operand is opened. Measured: with `-c`
    // a missing reference is still `cannot stat` and no operand is created (`-c` covers the
    // operands, not the reference), and `truncate -r a -r b -s +1 c` uses `b` — the one
    // `args::scan` kept.
    let mut reference: Option<u64> = None;
    if let Some(r) = &a.reference {
        let path = Path::new(r);
        let shown = || quote_name(r.as_os_str(), QuoteStyle::ShellEscapeAlways);
        // Both of `truncate.c`'s reference answers are `error (EXIT_FAILURE, errno, …)`, so
        // either one ends the run at exit 1 before an operand is opened or created.
        let m = match ctx.fs().metadata(path, true) {
            Ok(m) => m,
            // `cannot stat %s` — even with `-c`, which covers the operands only.
            Err(e) => {
                io.err_record(
                    ErrRecord::new(
                        crate::Truncate::META.name,
                        format!("cannot stat {}: {}", shown(), error_text(&e)),
                    )
                    .path(path)
                    .io(&e),
                );
                return Ok(io.status());
            }
        };
        match reference_len(&m) {
            Ok(n) => reference = Some(n),
            // `cannot get the size of %s`: the name is there and its length is not.
            Err(e) => {
                io.err_record(
                    ErrRecord::new(
                        crate::Truncate::META.name,
                        format!("cannot get the size of {}: {}", shown(), error_text(&e)),
                    )
                    .path(path)
                    .io(&e),
                );
                return Ok(io.status());
            }
        }
    }

    // Every operand is attempted: a failure on one does not stop the rest (measured:
    // `truncate -s 0 a dir b` sizes `a` and `b` and exits 1).
    for f in &a.operands {
        if ctx.cancelled() {
            return Ok(Status::cancelled());
        }
        truncate_one(a, ctx, io, f, reference);
    }
    Ok(io.status())
}

/// One `FILE`: `truncate.c`'s body of the operand loop, and upstream's `file_truncate`.
fn truncate_one(
    a: &TruncateArgs,
    ctx: &RunCtx,
    io: &mut StageIo,
    file: &OsString,
    reference: Option<u64>,
) {
    let path = Path::new(file);
    // The reference opens `O_WRONLY | (O_CREAT unless -c) | O_NONBLOCK | O_NOCTTY`; the
    // core's `AuthFs::open_write` has no `O_NONBLOCK` (04 §4), so a FIFO or a socket — which
    // that open answers with `ENXIO` (measured: `cannot open 'p' for writing: No such device
    // or address`, and the same with `-c`, because the descriptor is what the size is asked
    // of) — is refused here instead of blocking the stage forever.
    if !opens_without_blocking(ctx, path) {
        cannot_open(io, file, &std::io::Error::from_raw_os_error(ENXIO));
        return;
    }
    let fh = match ctx.fs().open_write(
        path,
        WriteOpts {
            create: !a.no_create,
            ..Default::default()
        },
    ) {
        Ok(h) => h,
        Err(e) => {
            // `-c` with a name that is not there is passed over in silence: exit 0, nothing
            // created (spec card §7 pitfall 2, measured — including `-c` through a missing
            // directory).
            if a.no_create && errno_of(&e) == Some(ENOENT) {
                return;
            }
            cannot_open(io, file, &e);
            return;
        }
    };
    // The size the mode works on, and the block size `-o` counts in, both from the open file
    // (`fstat`), as upstream takes them from a `stat` of the name — the same answer, and the
    // descriptor is the file that gets the length (04 §9). A bare `-s N` with neither `-r` nor
    // `-o` asks neither question, and the `fstat` is left out of that run (G10: it is one of
    // the syscalls inside the timed window; see [`needs_open_metadata`]).
    let meta = if needs_open_metadata(a, reference) {
        match fh.metadata() {
            Ok(m) => Some(m),
            Err(e) => {
                cannot_open(io, file, &e);
                return;
            }
        }
    } else {
        None
    };
    // `0` stands for "nobody asked the file's own size", which is reachable only with an
    // absolute `-s` — the one mode that ignores the base.
    let base = reference
        .or_else(|| meta.as_ref().map(|m| m.size))
        .unwrap_or(0);
    // No `-s` means `-r` alone: every operand gets the reference's own length. Upstream
    // spells the same thing as `TruncateMode::Extend(0)`; `Absolute(base)` is the same
    // arithmetic.
    let (mode, count) = match a.size {
        Some(z) => (z.mode, z.value),
        None => (Mode::Absolute, base),
    };
    // `-o`: the count is a number of this file's I/O blocks. Scaled here, after the open —
    // measured: `truncate -o -s 9223372036854775807 newf` creates `newf` empty and *then*
    // reports the overflow.
    let (mode, count) = if a.io_blocks {
        // `-o` is a reason to have taken the metadata above, so `meta` is there; the fallback
        // is `sane_blksize`'s own answer for a file that reports nothing, never a panic.
        let blk = meta.as_ref().map_or(BLKSIZE_DEFAULT, sane_blksize);
        match blk.checked_mul(count) {
            Some(bytes) => (mode, bytes),
            None => {
                // `truncate.c`: `error (0, 0, "overflow in %s * %s byte blocks for file %s")`,
                // the count as typed and the block size (upstream's line leaves the file out,
                // and its `mode.value()` is the same count). Per file: this operand is left
                // at whatever the open made it, and the run goes on.
                io.err_record(
                    ErrRecord::new(
                        crate::Truncate::META.name,
                        format!(
                            "overflow in {count} * {blk} byte blocks for file {}",
                            quote_name(file.as_os_str(), QuoteStyle::ShellEscapeAlways)
                        ),
                    )
                    .path(path),
                );
                return;
            }
        }
    } else {
        (mode, count)
    };
    let target = match mode.to_size(count, base) {
        Ok(n) => n,
        // Unreachable from `parse`, which refuses `/0` and `%0` while it reads the option;
        // kept because `to_size` is the arithmetic of a hand-built `TruncateArgs` too.
        Err(CalcError::DivisionByZero) => {
            io.err_record(ErrRecord::new(
                crate::Truncate::META.name,
                "division by zero",
            ));
            return;
        }
        Err(CalcError::Overflow) => {
            // `truncate.c`: `error (0, 0, "overflow extending size of file %s")`, which is
            // per file: the operand keeps the length the open gave it and the next one is
            // attempted (measured with two operands, both lines printed, exit 1).
            io.err_record(
                ErrRecord::new(
                    crate::Truncate::META.name,
                    format!(
                        "overflow extending size of file {}",
                        quote_name(file.as_os_str(), QuoteStyle::ShellEscapeAlways)
                    ),
                )
                .path(path),
            );
            return;
        }
    };
    if let Err(e) = fh.set_len(target) {
        // `truncate.c`: `error (0, errno, "failed to truncate %s at %s bytes", quoteaf
        // (file), to_string (target_size))` — the length asked for, in a `uintmax_t`
        // (measured: `… at 9223372036854775807 bytes: File too large`).
        io.err_record(
            ErrRecord::new(
                crate::Truncate::META.name,
                format!(
                    "failed to truncate {} at {target} bytes: {}",
                    quote_name(file.as_os_str(), QuoteStyle::ShellEscapeAlways),
                    error_text(&e)
                ),
            )
            .path(path)
            .io(&e),
        );
    }
    let _ = fh.close();
}

/// `error (0, errno, _("cannot open %s for writing"), quoteaf (file))` (`truncate.c`'s
/// open branch): the name always quoted, and the record carrying the path and the errno so
/// `--err_<Port>` can route on it (04 §8, G8).
fn cannot_open(io: &mut StageIo, file: &OsString, e: &std::io::Error) {
    io.err_record(
        ErrRecord::new(
            crate::Truncate::META.name,
            format!(
                "cannot open {} for writing: {}",
                quote_name(file.as_os_str(), QuoteStyle::ShellEscapeAlways),
                error_text(e)
            ),
        )
        .path(Path::new(file))
        .io(e),
    );
}

/// What `-r` measures its reference by.
///
/// `truncate.c` reads a **regular** file's length from `stat` and never opens it (measured:
/// a mode-`000` reference sizes the operands, exit 0). For every other kind it opens the name
/// `O_RDONLY` and asks `lseek(fd, 0, SEEK_END)` — `0` for a character device (measured:
/// `-r /dev/null f` and `-r /dev/zero f` empty `f`, exit 0), `ENXIO` for a socket (measured:
/// `cannot get the size of 'sock': No such device or address`), a wait for a writer on a FIFO
/// (measured: the run hangs), and for a directory whatever the file system calls its greatest
/// offset — ext4 answers `9223372036854775807`, which the operand's `ftruncate` then refuses
/// (`failed to truncate 'f' at 9223372036854775807 bytes: File too large`), while tmpfs
/// refuses the seek (`cannot get the size of 'd': Invalid argument`).
///
/// `gvnix-applet-api` gives an applet no seek on a read handle (`ReadHandle`: `metadata` and
/// `Read`, fs.rs:269-283) and 04 §4 forbids `std::fs`, so the port reads `st_size` for those
/// kinds too: the same `0` for a device, and the directory's own block (4096 on ext4) where
/// GNU fails — the one behaviour divergence, written up in NOTES.md with the request in
/// `docs/04-api-request.md`. A FIFO or socket is refused here rather than opened, both
/// because the core's `open_read` has no `O_NONBLOCK` (04 §4, and the operand side of the
/// same gap in `opens_without_blocking`) and because waiting for a writer is a hang (G7).
fn reference_len(m: &FileMeta) -> Result<u64, std::io::Error> {
    match m.kind {
        FileKind::Fifo | FileKind::Socket => Err(std::io::Error::from_raw_os_error(ENXIO)),
        _ => Ok(m.size),
    }
}

/// Whether this operand's `fstat` can change the answer, which decides whether `truncate_one`
/// asks for it (G10, job 170's deep-stage round: the `truncate-1g` row timed one absolute
/// extend, and every syscall in that window is a fifth of the measured work).
///
/// The open file's metadata answers exactly two questions:
///
/// - what length a **relative** mode (`+`, `-`, `<`, `>`, `/`, `%`) works from, unless `-r`
///   supplied that length instead;
/// - what block size `-o` counts its magnitude in — always the operand's own, never the
///   reference's (measured, `o_counts_the_size_in_the_files_block_size`).
///
/// A bare `-s N` with a reference gives neither: the target is `N` bytes, whatever the file
/// is, and `-o` is off. GNU's `truncate.c` asks `fstat` unconditionally (uutils' `truncate`
/// too, through its `stat` of the name); the difference is not observable — the only answer
/// an `fstat` of a freshly opened file can give that changes the run is an error, and
/// `cannot open …` is what the open itself would have said.
fn needs_open_metadata(a: &TruncateArgs, reference: Option<u64>) -> bool {
    if a.io_blocks {
        return true;
    }
    if reference.is_some() {
        return false;
    }
    // No `-s` at all: every operand takes the *file's own* length (upstream's
    // `TruncateMode::Extend(0)`), which is a question about the open file.
    match a.size {
        Some(z) => z.mode.is_relative(),
        None => true,
    }
}

/// `sane_blksize` of the open file: uucore's `sane_blksize_from_metadata`
/// (`src/uucore/src/lib/features/fs.rs:985-998`) over what the core reports; `None` is its
/// `0` case.
fn sane_blksize(m: &FileMeta) -> u64 {
    match m.blksize {
        Some(b) if b > 0 => b,
        _ => BLKSIZE_DEFAULT,
    }
}

/// Whether opening the operand can block: the reference's `O_NONBLOCK` answers `ENXIO` for a
/// FIFO or a socket (`touch` runs into the same gap in `AuthFs::open_write`, 04 §4, and
/// handles it the same way).
fn opens_without_blocking(ctx: &RunCtx, file: &Path) -> bool {
    match ctx.fs().metadata(file, true) {
        // Not there: the create-open is what makes the file (spec card §1).
        Err(_) => true,
        Ok(m) => !matches!(m.kind, FileKind::Fifo | FileKind::Socket),
    }
}

fn errno_of(e: &std::io::Error) -> Option<i32> {
    e.raw_os_error()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Truncate;
    use crate::args::Size;
    use gvnix_applet_api::Registration;
    use std::os::unix::fs::{MetadataExt, PermissionsExt};

    /// The clock of every run here (the golden harness pins the same, `exec.TEST_NOW`);
    /// `truncate` reads no time, so it only has to be a number (04 §7: no wall clock in a
    /// stage).
    const NOW_NS: i64 = 1_767_225_600_000_000_000;

    /// A scratch tree named with the process id and taken down by `Drop` whatever the test
    /// does (08 §4 step 9.8: the gate prints `note: tests left N entries in TMPDIR`). The
    /// shape is `applets/touch/src/run.rs:1128-1170`, `chmod_r` included.
    struct Scratch(PathBuf);

    impl AsRef<Path> for Scratch {
        fn as_ref(&self) -> &Path {
            &self.0
        }
    }

    impl std::ops::Deref for Scratch {
        type Target = Path;
        fn deref(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            chmod_r(&self.0);
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn chmod_r(d: &Path) {
        let mut stack = vec![d.to_path_buf()];
        while let Some(p) = stack.pop() {
            let _ = std::fs::set_permissions(&p, PermissionsExt::from_mode(0o700));
            if let Ok(rd) = std::fs::read_dir(&p) {
                for e in rd.flatten() {
                    if e.file_type().is_ok_and(|t| t.is_dir()) {
                        stack.push(e.path());
                    } else {
                        let _ =
                            std::fs::set_permissions(e.path(), PermissionsExt::from_mode(0o700));
                    }
                }
            }
        }
    }

    fn dir(name: &str) -> Scratch {
        let d = std::env::temp_dir().join(format!(
            "gvnix-truncate-run-{pid}-{name}",
            pid = std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).expect("scratch dir");
        std::fs::set_permissions(&d, PermissionsExt::from_mode(0o700)).expect("chmod scratch");
        Scratch(d)
    }

    /// A stage context whose working directory is `d`, the way the dispatcher builds one
    /// (04 §3). The codeset is named because it decides how a message quotes a name
    /// (api-0.71), and it is the code the golden harness uses.
    fn ctx_at(d: impl AsRef<Path>) -> RunCtx {
        RunCtx::new(
            d.as_ref().to_path_buf(),
            [("LC_ALL".into(), "C.UTF-8".into())]
                .into_iter()
                .collect::<std::collections::BTreeMap<OsString, OsString>>(),
            NOW_NS,
            Arc::new(std::sync::atomic::AtomicBool::new(false)),
        )
    }

    fn ctx_cancelled(d: impl AsRef<Path>) -> RunCtx {
        RunCtx::new(
            d.as_ref().to_path_buf(),
            Default::default(),
            NOW_NS,
            Arc::new(std::sync::atomic::AtomicBool::new(true)),
        )
    }

    /// A shared byte sink, like the one `gvnix_applet_api::testing` builds (a stage's output
    /// must be `'static`, so a local `Vec` cannot be borrowed into it).
    #[derive(Clone, Default)]
    struct Buf(Arc<std::sync::Mutex<Vec<u8>>>);

    impl std::io::Write for Buf {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.lock().expect("not poisoned").extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// Runs the applet in `d` exactly as the dispatcher does — the same `main` a stage gets
    /// (04 §2), which parses, describes and runs, and turns a `UsageError` into the text and
    /// the exit code — and returns the status and both streams as text. The arguments are
    /// bytes, so a case can name a file that is not valid UTF-8 (08 §4 step 9.3).
    fn run_in(d: impl AsRef<Path>, argv: Vec<OsString>) -> (u8, String, String) {
        run_in_ctx(d, argv, |p| ctx_at(p))
    }

    fn run_in_ctx(
        d: impl AsRef<Path>,
        argv: Vec<OsString>,
        mk: impl FnOnce(&Path) -> RunCtx,
    ) -> (u8, String, String) {
        let applet = Registration::new::<Truncate>().applet();
        let mut full: Vec<OsString> = vec![OsString::from("truncate")];
        full.extend(argv.iter().cloned());
        let out = Buf::default();
        let err = Buf::default();
        let mut io = StageIo::new(
            Box::new(std::io::Cursor::new(Vec::new())),
            Box::new(out.clone()),
            Box::new(err.clone()),
        );
        let mut ctx = mk(d.as_ref());
        let code = applet.main(full, &mut ctx, &mut io);
        drop(io);
        let take = |b: &Buf| -> String {
            String::from_utf8_lossy(&b.0.lock().expect("not poisoned")).into_owned()
        };
        (code, take(&out), take(&err))
    }

    /// [`run_in`] with text arguments, which is how most of the cases below read.
    fn in_dir(d: impl AsRef<Path>, argv: Vec<&str>) -> (u8, String, String) {
        run_in(d, argv.iter().map(OsString::from).collect())
    }

    /// The bytes of a file, or `None` when the name is not there.
    fn bytes_of(d: impl AsRef<Path>, name: &str) -> Option<Vec<u8>> {
        match std::fs::read(d.as_ref().join(name)) {
            Ok(b) => Some(b),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => panic!("read {name}: {e}"),
        }
    }

    /// The length of a file, which is the whole observable result of `truncate`.
    fn size_of(d: impl AsRef<Path>, name: &str) -> Option<u64> {
        bytes_of(&d, name).map(|b| b.len() as u64)
    }

    /// The mode of a file, octal as the reference's `ls` writes it.
    fn mode_of(d: impl AsRef<Path>, name: &str) -> u32 {
        std::fs::metadata(d.as_ref().join(name))
            .expect("stat")
            .permissions()
            .mode()
            & 0o7777
    }

    fn put(d: impl AsRef<Path>, name: &str, content: &[u8]) {
        std::fs::write(d.as_ref().join(name), content).expect("write");
    }

    /// The reference container's file system, which is what the goldens and the GNU
    /// measurements ran on: `st_blksize` 4096 for every file measured (`/dev/null` included,
    /// `cargo xtask gnu-run truncate -- -o -s 1 /dev/null`). The host's own scratch directory
    /// is normally the same, and these runs only need *a* block size, so `-o` cases ask for
    /// the one the run actually saw instead of hard-coding 4096.
    fn blksize_of(d: impl AsRef<Path>, name: &str) -> u64 {
        let m = std::fs::metadata(d.as_ref().join(name)).expect("stat");
        m.blksize()
    }

    // ---------------------------------------------------------------- the size, on a real file

    /// Spec card §2 and §7 pitfall 1: the six modes and the bare `-s`, on a file that
    /// already has bytes. Each arithmetic case is pinned to two decimals by
    /// `upstream::tests::to_size_is_the_references_arithmetic` and to a real file here.
    #[test]
    fn each_mode_sizes_a_file_as_gnu_does() {
        let d = dir("modes");
        for (arg, want) in [
            ("3", 3u64),
            ("5", 5),
            ("+2", 7),
            ("-1", 4),
            ("<2", 2),
            ("<9", 5),
            (">2", 5),
            (">9", 9),
            ("/3", 3),
            ("/2", 4),
            ("%3", 6),
            ("%5", 5),
            ("+0", 5),
            ("-0", 5),
            ("0", 0),
        ] {
            put(&d, "f", b"12345");
            let (c, o, e) = in_dir(&d, vec!["-s", arg, "f"]);
            assert_eq!((c, o.as_str(), e.as_str()), (0, "", ""), "-s {arg}");
            assert_eq!(size_of(&d, "f"), Some(want), "-s {arg}");
        }
    }

    /// Card §10's "sparse: no data written", pinned as a fact about the file rather than
    /// about a stopwatch: `-s 1G` makes the file a GiB long and occupies (practically) no
    /// blocks. An implementation that grew a file by writing NULs would pass every golden,
    /// every differential row and the exit code — and would take a second and a gigabyte of
    /// disk, which is what the `truncate-1g` benchmark row measures. This is the test that
    /// notices when that row goes red for a reason inside the applet.
    #[test]
    fn a_grow_to_one_gibibyte_allocates_no_data() {
        let d = dir("sparse-1g");
        put(&d, "f", b"abc");
        let (code, _, e) = in_dir(&d, vec!["-s", "1G", "f"]);
        assert_eq!((code, e.as_str()), (0, ""));
        let m = std::fs::metadata(d.join("f")).expect("stat");
        assert_eq!(m.size(), 1 << 30, "the length asked for");
        // `st_blocks` counts 512-byte units. A hole costs an extent record, not a block: a
        // GiB of written data would be 2 097 152 of these.
        let occupied = m.blocks() * 512;
        assert!(
            occupied <= 1 << 20,
            "a 1 GiB hole occupies {occupied} bytes of blocks: the grow wrote data"
        );
        assert_eq!(m.len(), 1 << 30, "and the length really is a GiB");
    }

    /// G10 (job 170's deep-stage round): which shapes of argument may ask the open file what
    /// it is. One `fstat` less in the timed window of a plain `-s N`; no answer of the run
    /// changes, because a bare `-s N` ignores the base (see [`needs_open_metadata`]).
    #[test]
    fn only_a_relative_or_block_size_question_asks_the_open_file() {
        // `hand` builds the arguments; the second argument of `needs_open_metadata` is the
        // reference's length, which `run` has already stat'ed by the time it gets here.
        let hand = |mode: Mode, io_blocks: bool| TruncateArgs {
            size: Some(Size { mode, value: 3 }),
            io_blocks,
            ..Default::default()
        };
        for mode in [
            Mode::Plus,
            Mode::Minus,
            Mode::AtMost,
            Mode::AtLeast,
            Mode::RoundDown,
            Mode::RoundUp,
        ] {
            assert!(
                needs_open_metadata(&hand(mode, false), None),
                "{mode:?} works from the size the file has"
            );
            // `-r` supplies that size instead.
            assert!(
                !needs_open_metadata(&hand(mode, false), Some(9)),
                "{mode:?} with a reference"
            );
        }
        assert!(
            !needs_open_metadata(&hand(Mode::Absolute, false), None),
            "-s N is the length"
        );
        assert!(
            !needs_open_metadata(&hand(Mode::Absolute, false), Some(9)),
            "-r N is the length"
        );
        // `-o` counts the magnitude in the *operand's* blocks, whatever the mode is.
        for mode in [Mode::Absolute, Mode::Plus, Mode::RoundUp] {
            assert!(
                needs_open_metadata(&hand(mode, true), Some(9)),
                "-o with {mode:?}"
            );
        }
        // No `-s` at all: the operand is sized to itself (with `-r`, to the reference).
        let bare = TruncateArgs {
            size: None,
            ..Default::default()
        };
        assert!(
            needs_open_metadata(&bare, None),
            "the file's own length is the target"
        );
        assert!(!needs_open_metadata(&bare, Some(9)), "-r alone");
    }

    /// Spec card §7 pitfall 3: a relative reduction that would go below zero ends at zero,
    /// with exit 0 — and so does the extreme spelling of the same, which is why the parser
    /// keeps the magnitude and `to_size` saturates.
    #[test]
    fn a_reduction_past_zero_ends_at_zero() {
        let d = dir("clamp");
        for arg in ["-99", "-99999", "-9223372036854775808"] {
            put(&d, "f", b"12345");
            let (c, _, e) = in_dir(&d, vec!["-s", arg, "f"]);
            assert_eq!((c, e.as_str()), (0, ""), "-s {arg}");
            assert_eq!(size_of(&d, "f"), Some(0), "-s {arg}");
        }
    }

    /// A grow keeps the bytes and adds a hole that reads as zero (card §1); the mode of an
    /// existing file is not touched.
    #[test]
    fn growing_keeps_the_bytes_and_the_mode() {
        let d = dir("grow");
        put(&d, "f", b"abc");
        std::fs::set_permissions(d.join("f"), PermissionsExt::from_mode(0o640)).expect("chmod");
        let (c, _, e) = in_dir(&d, vec!["-s", "9", "f"]);
        assert_eq!((c, e.as_str()), (0, ""));
        assert_eq!(bytes_of(&d, "f"), Some(b"abc\0\0\0\0\0\0".to_vec()));
        assert_eq!(mode_of(&d, "f"), 0o640, "the mode is not part of the size");
    }

    /// The special bits go and the ordinary ones stay: measured `4755 → 755`, `2755 → 755`,
    /// `6755 → 755` and `750 → 750` for `-s 3`. Neither program does this on purpose —
    /// `truncate.c` only calls `ftruncate`, and the kernel drops `S_ISUID`/`S_ISGID` from a
    /// size change made by a writer that is not privileged. The case is here to pin that the
    /// core's `set_len` really is an `ftruncate` on the opened file rather than a path-based
    /// reopen that could keep the bits (or lose them on a file whose size never changed).
    #[test]
    fn truncation_clears_the_setuid_and_setgid_bits() {
        let d = dir("special-bits");
        for (mode, want) in [
            (0o4755, 0o755u32),
            (0o2755, 0o755),
            (0o6755, 0o755),
            (0o750, 0o750),
            (0o644, 0o644),
        ] {
            let name = format!("m{mode:o}");
            put(&d, &name, b"12345");
            std::fs::set_permissions(d.join(&name), PermissionsExt::from_mode(mode))
                .expect("chmod");
            let (code, _, e) = in_dir(&d, vec!["-s", "3", &name]);
            assert_eq!((code, e.as_str()), (0, ""), "{name}");
            assert_eq!(mode_of(&d, &name), want, "{name} after -s 3");
        }
    }

    /// Card §1: a file that does not exist is created, empty then sized, with the usual
    /// create mode (`MODE_RW_UGO` and the umask, as `fd_reopen` gets it).
    #[test]
    fn a_missing_file_is_created_at_the_requested_size() {
        let d = dir("create");
        let (c, _, e) = in_dir(&d, vec!["-s", "4", "newf"]);
        assert_eq!((c, e.as_str()), (0, ""));
        assert_eq!(bytes_of(&d, "newf"), Some(vec![0u8; 4]));
        assert!(
            mode_of(&d, "newf") & 0o200 != 0,
            "writable by its owner: {:o}",
            mode_of(&d, "newf")
        );
        // `-s 0` is the way to make an empty file, and `-c` refuses to.
        let (c, _, e) = in_dir(&d, vec!["-s", "0", "-c", "nope"]);
        assert_eq!((c, e.as_str()), (0, ""));
        assert_eq!(size_of(&d, "nope"), None);
    }

    // ---------------------------------------------------------------- -c (card §7 pitfall 2)

    /// `-c` with a name that is not there: silence, exit 0, nothing created — including
    /// through a directory that does not exist, where the open's `ENOENT` is the same one.
    #[test]
    fn c_neither_creates_nor_complains() {
        let d = dir("no-create");
        for name in ["nope", "nodir/x"] {
            let (c, _, e) = in_dir(&d, vec!["-c", "-s", "5", name]);
            assert_eq!((c, e.as_str()), (0, ""), "{name}");
            assert_eq!(size_of(&d, name), None, "{name} was created");
        }
        // `-c` with `-o` and a name that is not there: still nothing, and no overflow talk.
        let (c, _, e) = in_dir(&d, vec!["-c", "-o", "-s", "9223372036854775807", "nope"]);
        assert_eq!((c, e.as_str()), (0, ""), "-c -o overflow");
        assert_eq!(size_of(&d, "nope"), None);
        // Without `-c` the same name is an error, and the file is *not* created: the
        // overflow is found after the open, and there is nothing to open here.
        let (c, _, e) = in_dir(&d, vec!["-o", "-s", "9223372036854775807", "nodir/x"]);
        assert_eq!(c, 1);
        assert_eq!(
            e,
            "truncate: cannot open 'nodir/x' for writing: No such file or directory\n"
        );
    }

    /// `-c` on a file that IS there: it is truncated like any other.
    #[test]
    fn c_truncates_an_existing_file() {
        let d = dir("c-existing");
        put(&d, "f", b"12345");
        let (c, _, e) = in_dir(&d, vec!["-c", "-s", "2", "f"]);
        assert_eq!((c, e.as_str()), (0, ""));
        assert_eq!(size_of(&d, "f"), Some(2));
    }

    // ---------------------------------------------------------------- -r

    /// `-r` names the length an operand is sized *from*; without `-s` it is the length the
    /// operand gets (upstream's `TruncateMode::Extend(0)`).
    #[test]
    fn the_reference_supplies_the_base_or_the_whole_size() {
        let d = dir("reference");
        put(&d, "ref", b"12345");
        put(&d, "f", b"abcdefghij");
        let (c, _, e) = in_dir(&d, vec!["-r", "ref", "f"]);
        assert_eq!((c, e.as_str()), (0, ""));
        assert_eq!(size_of(&d, "f"), Some(5), "the reference's own length");

        for (arg, want) in [
            ("+5", 10u64),
            ("-2", 3),
            ("<3", 3),
            (">8", 8),
            ("/2", 4),
            ("%2", 6),
        ] {
            put(&d, "f", b"abcdefghij");
            let (c, _, e) = in_dir(&d, vec!["-r", "ref", "-s", arg, "f"]);
            assert_eq!((c, e.as_str()), (0, ""), "-r ref -s {arg}");
            assert_eq!(size_of(&d, "f"), Some(want), "-r ref -s {arg}");
        }
        // The reference is created from: a missing operand is still created, at the
        // reference's length.
        let (c, _, e) = in_dir(&d, vec!["-r", "ref", "-s", "+1", "newf"]);
        assert_eq!((c, e.as_str()), (0, ""));
        assert_eq!(size_of(&d, "newf"), Some(6));
    }

    /// The last `-r` wins (measured: `truncate -r a -r b -s +1 c` sizes `c` from `b`), and a
    /// reference that cannot be stat'ed ends the run before any operand is touched — `-c`
    /// included, because `-c` covers the operands (`truncate.c`'s reference branch is
    /// `error (EXIT_FAILURE, …)`).
    #[test]
    fn the_last_reference_wins_and_a_missing_one_ends_the_run() {
        let d = dir("ref-order");
        put(&d, "a", b"1");
        put(&d, "b", b"12345");
        put(&d, "c", b"");
        let (code, _, e) = in_dir(&d, vec!["-r", "a", "-r", "b", "-s", "+1", "c"]);
        assert_eq!((code, e.as_str()), (0, ""));
        assert_eq!(size_of(&d, "c"), Some(6), "b's 5 plus 1");

        for flag in [vec![], vec!["-c"]] {
            put(&d, "f", b"12345");
            let mut argv = flag.clone();
            argv.extend(["-r", "nosuch", "-s", "+1", "f"]);
            let (code, _, e) = in_dir(&d, argv);
            assert_eq!(code, 1, "{flag:?}");
            assert_eq!(
                e, "truncate: cannot stat 'nosuch': No such file or directory\n",
                "{flag:?}"
            );
            assert_eq!(size_of(&d, "f"), Some(5), "{flag:?} unchanged");
        }
        // A reference named with a leading hyphen (`-r -4`): the option takes the word, and
        // the name is what is not there.
        let (code, _, e) = in_dir(&d, vec!["-r", "-4", "-s", "+1", "f"]);
        assert_eq!(code, 1);
        assert_eq!(e, "truncate: cannot stat '-4': No such file or directory\n");
    }

    /// A non-regular reference: GNU opens it and seeks to the end, which is `ENXIO` for a
    /// socket (`cannot get the size of 'sock': No such device or address`, measured, and what
    /// `reference_len` answers for a socket and a FIFO both — the core's `open_read` has no
    /// `O_NONBLOCK`, and GNU's own open on a FIFO waits for a writer forever). Either way the
    /// run ends there, at exit 1, with the operands untouched, like a failed `stat`.
    #[test]
    fn a_reference_whose_length_is_not_there_ends_the_run() {
        let d = dir("ref-socket");
        put(&d, "f", b"12345");
        let listener = std::os::unix::net::UnixListener::bind(d.join("sock")).expect("bind");
        let (code, _, e) = in_dir(&d, vec!["-r", "sock", "f"]);
        assert_eq!(code, 1);
        assert_eq!(
            e,
            "truncate: cannot get the size of 'sock': No such device or address\n"
        );
        assert_eq!(size_of(&d, "f"), Some(5));
        drop(listener);
    }

    /// The port's one behaviour divergence from GNU, pinned so that it cannot grow quietly:
    /// a **directory** as the reference. GNU seeks on the open directory and so fails
    /// (ext4: `failed to truncate 'f' at 9223372036854775807 bytes: File too large`; tmpfs:
    /// `cannot get the size of 'd': Invalid argument`). The port has no seek (see
    /// `reference_len`) and sizes the operand to the directory's `st_size`, which is 4096 on
    /// ext4 but 40 on tmpfs — so the case is asserted as *this file system's* number, and no
    /// golden records either answer. NOTES.md "What a `-r` reference's length is" and
    /// `docs/04-api-request.md` are the fix; delete this test when the seek lands.
    #[test]
    fn a_directory_reference_uses_the_directories_own_block() {
        let d = dir("ref-dir");
        std::fs::create_dir(d.join("d")).expect("mkdir");
        put(&d, "f", b"12345");
        let want = std::fs::metadata(d.join("d")).expect("stat").size();
        let (code, _, e) = in_dir(&d, vec!["-r", "d", "f"]);
        assert_eq!((code, e.as_str()), (0, ""), "divergence: GNU exits 1 here");
        assert_eq!(size_of(&d, "f"), Some(want), "DIVERGENCE, see NOTES.md");
    }

    /// A character device reference: `st_size` 0 is both the port's answer and GNU's seek
    /// (measured: `-r /dev/null f` empties `f`, exit 0), so this half of `reference_len` is
    /// not a divergence.
    #[test]
    fn a_device_reference_is_the_zero_it_reports() {
        let d = dir("ref-device");
        put(&d, "f", b"12345");
        let (code, _, e) = in_dir(&d, vec!["-r", "/dev/null", "f"]);
        assert_eq!((code, e.as_str()), (0, ""));
        assert_eq!(size_of(&d, "f"), Some(0));
    }

    // ---------------------------------------------------------------- -o

    /// `-o` counts `SIZE` in the operand's own I/O blocks — `st_blksize` of the file that was
    /// opened, not of the reference (measured: `-r ref -o -s +1 f` on a 5-byte `f` gives
    /// `blksize + 5`).
    #[test]
    fn o_counts_the_size_in_the_files_block_size() {
        let d = dir("io-blocks");
        put(&d, "f", b"12345");
        let blk = blksize_of(&d, "f");
        assert!(blk > 0, "the host reports a block size");
        let (code, _, e) = in_dir(&d, vec!["-o", "-s", "2", "f"]);
        assert_eq!((code, e.as_str()), (0, ""), "-o -s 2");
        assert_eq!(size_of(&d, "f"), Some(2 * blk), "-o -s 2");

        // The base is the reference's length, not the operand's: `f` holds 5 bytes, the
        // reference 9, and the result is the reference's 9 plus one block of `f`'s file
        // system. (A single measurement of `-r ref -o -s +1` with both files at 5 bytes
        // cannot tell the two bases apart; this one can.)
        put(&d, "ref", b"123456789");
        put(&d, "f", b"12345");
        let (code, _, e) = in_dir(&d, vec!["-r", "ref", "-o", "-s", "+1", "f"]);
        assert_eq!((code, e.as_str()), (0, ""), "-r -o -s +1");
        assert_eq!(
            size_of(&d, "f"),
            Some(blk + 9),
            "f's block size, ref's length"
        );

        // A file that is created first is sized in the block size it has after the create.
        let (code, _, e) = in_dir(&d, vec!["-o", "-s", "1", "newf"]);
        assert_eq!((code, e.as_str()), (0, ""), "-o -s 1 newf");
        assert_eq!(size_of(&d, "newf"), Some(blk), "one block");

        // The overflow line names the file and quotes the count as typed (measured); the
        // operand was already opened, so without `-c` it is there, empty.
        let (code, _, e) = in_dir(&d, vec!["-o", "-s", "9223372036854775807", "over"]);
        assert_eq!(code, 1);
        assert_eq!(
            e,
            format!(
                "truncate: overflow in 9223372036854775807 * {} byte blocks for file 'over'\n",
                blksize_of(&d, "over")
            )
        );
        assert_eq!(size_of(&d, "over"), Some(0), "created, then refused");
    }

    /// `sane_blksize` on the metadata the core can report: a file system that names no
    /// `st_blksize` (or names an absurd one) falls back to 512, as uucore's does. No real
    /// file in the container reports anything but 4096, so the fallback is asked of the
    /// function itself; the `Size` it feeds is what `-o -s 2` would have carried.
    #[test]
    fn sane_blksize_falls_back_to_512() {
        let m = |blksize: Option<u64>| FileMeta {
            kind: FileKind::File,
            size: 0,
            mode: None,
            uid: None,
            gid: None,
            nlink: None,
            inode: None,
            dev: None,
            atime: None,
            mtime: None,
            ctime: None,
            btime: None,
            blocks: None,
            rdev: None,
            blksize,
        };
        assert_eq!(
            sane_blksize(&m(Some(4096))),
            4096,
            "what the container reports"
        );
        assert_eq!(sane_blksize(&m(Some(0))), BLKSIZE_DEFAULT);
        assert_eq!(sane_blksize(&m(None)), BLKSIZE_DEFAULT);
    }

    /// `/0` and `%0` refused by hand: `parse` never lets them reach `run`, but `to_size` is
    /// the arithmetic of a hand-built `TruncateArgs` too, and the branch answers GNU's line.
    #[test]
    fn a_round_by_zero_reaches_run_as_division_by_zero() {
        let d = dir("div0-hand");
        put(&d, "f", b"12345");
        for mode in [Mode::RoundDown, Mode::RoundUp] {
            let a = TruncateArgs {
                operands: vec![OsString::from("f")],
                size: Some(Size { mode, value: 0 }),
                ..Default::default()
            };
            let mut ctx = ctx_at(&d);
            let mut io = StageIo::new(
                Box::new(std::io::Cursor::new(Vec::new())),
                Box::new(Buf::default()),
                Box::new(Buf::default()),
            );
            let s = run(&a, &mut ctx, &mut io).expect("no run error");
            assert_eq!(s.as_u8(), 1, "{mode:?}");
            assert_eq!(size_of(&d, "f"), Some(5), "{mode:?}");
        }
    }

    /// `/0` and `%0` are refused while the option is read (`args::parse`), which is why the
    /// reference's `division by zero` arrives before the operand check, before the `-o`
    /// check, and instead of `--help`.
    #[test]
    fn division_by_zero_is_refused_before_any_file() {
        let d = dir("div0");
        put(&d, "f", b"12345");
        for argv in [
            vec!["-s", "/0", "f"],
            vec!["-s", "%0", "f"],
            vec!["-o", "-s", "%0"],
            vec!["-r", "nosuch", "-s", "/0", "f"],
            vec!["-s", "%0", "--help"],
        ] {
            let (code, o, e) = in_dir(&d, argv.clone());
            assert_eq!(code, 1, "{argv:?}");
            assert_eq!(o, "", "{argv:?}");
            assert_eq!(e, "truncate: division by zero\n", "{argv:?}");
        }
        assert_eq!(size_of(&d, "f"), Some(5), "no file was touched");
    }

    // ---------------------------------------------------------------- per-file errors

    /// The three per-file diagnostics of `truncate.c`, each with the name quoted as `quoteaf`
    /// always quotes it, the run continuing over the operands and ending at exit 1 (card §7
    /// pitfall 4): `cannot open … for writing`, and `failed to truncate … at N bytes`.
    #[test]
    fn a_bad_operand_does_not_stop_the_others() {
        let d = dir("per-file");
        std::fs::create_dir(d.join("dir")).expect("mkdir");
        put(&d, "a", b"111");
        put(&d, "b", b"222");
        let (code, _, e) = in_dir(&d, vec!["-s", "0", "a", "dir", "b"]);
        assert_eq!(code, 1);
        assert_eq!(
            e,
            "truncate: cannot open 'dir' for writing: Is a directory\n"
        );
        assert_eq!(size_of(&d, "a"), Some(0), "before the bad name");
        assert_eq!(size_of(&d, "b"), Some(0), "after the bad name");
    }

    /// A name whose parent is not there, the empty name, and a name under a plain file:
    /// `ENOENT`, `ENOENT` and `ENOTDIR` at the open (measured all three).
    #[test]
    fn an_unopenable_name_is_cannot_open() {
        let d = dir("open-errors");
        put(&d, "plain", b"not a directory");
        for (name, why) in [
            ("nodir/x", "No such file or directory"),
            ("", "No such file or directory"),
            ("plain/x", "Not a directory"),
        ] {
            let (code, _, e) = in_dir(&d, vec!["-s", "5", name]);
            assert_eq!(code, 1, "{name:?}");
            assert_eq!(
                e,
                format!("truncate: cannot open '{name}' for writing: {why}\n"),
                "{name:?}"
            );
        }
        // A directory opens for nothing: `EISDIR` from the create-open, and `-c` does not
        // hide it (measured — `-c` only hides a name that is not there).
        std::fs::create_dir(d.join("dir")).expect("mkdir");
        for argv in [vec!["-s", "0", "dir"], vec!["-c", "-s", "0", "dir"]] {
            let (code, _, e) = in_dir(&d, argv.clone());
            assert_eq!(code, 1, "{argv:?}");
            assert_eq!(
                e, "truncate: cannot open 'dir' for writing: Is a directory\n",
                "{argv:?}"
            );
        }
    }

    /// A name that needs quoting in the message: single quotes around a plain name and one
    /// carrying a `"`, double quotes around one carrying a `'` (GNU's `quoteaf`, which always
    /// quotes an operand), measured for each. A name beginning with `-` has to come after
    /// `--`, because otherwise getopt claims the word — and then the reference says
    /// `invalid option -- 'w'`, which this applet says too (last case).
    #[test]
    fn operand_names_are_quoted_as_gnu_quotes_them() {
        let d = dir("quoting");
        for (name, shown) in [
            ("-w", "'-w/nope'"),
            ("sp ace", "'sp ace/nope'"),
            ("a\"b", "'a\"b/nope'"),
            ("a'b", "\"a'b/nope\""),
        ] {
            let bad = format!("{name}/nope");
            let (code, _, e) = run_in(
                &d,
                vec![
                    OsString::from("-s"),
                    OsString::from("5"),
                    OsString::from("--"),
                    OsString::from(&bad),
                ],
            );
            assert_eq!(code, 1, "{name:?}");
            assert_eq!(
                e,
                format!("truncate: cannot open {shown} for writing: No such file or directory\n"),
                "{name:?}"
            );
        }
        // The same word without `--`: getopt claims it, in both programs.
        let (code, _, e) = in_dir(&d, vec!["-s", "5", "-w/nope"]);
        assert_eq!(code, 1);
        assert_eq!(
            e,
            "truncate: invalid option -- 'w'\nTry 'truncate --help' for more information.\n"
        );
    }

    /// A character device opens and is not there to be sized: `EINVAL` from `ftruncate`, in
    /// GNU's `failed to truncate … at N bytes` form (measured for both a grow and a no-op
    /// length).
    #[test]
    fn a_special_file_fails_at_the_truncate() {
        let d = dir("special");
        for (arg, at) in [("0", "0"), ("5", "5")] {
            let (code, _, e) = in_dir(&d, vec!["-s", arg, "/dev/null"]);
            assert_eq!(code, 1, "-s {arg} /dev/null");
            assert_eq!(
                e,
                format!(
                    "truncate: failed to truncate '/dev/null' at {at} bytes: Invalid argument\n"
                )
            );
        }
    }

    /// A length the file system will not hold: `EFBIG`, with the length the reference would
    /// have asked for (measured on a 5-byte file: `at 9223372036854775807 bytes`), and the
    /// file left as it was.
    #[test]
    fn a_length_too_large_for_the_file_system_is_efbig() {
        let d = dir("efbig");
        put(&d, "f", b"12345");
        let (code, _, e) = in_dir(&d, vec!["-s", "9223372036854775807", "f"]);
        assert_eq!(code, 1);
        assert_eq!(
            e,
            "truncate: failed to truncate 'f' at 9223372036854775807 bytes: File too large\n"
        );
        assert_eq!(size_of(&d, "f"), Some(5));
    }

    /// A `+SIZE` whose sum is no longer a file length is refused by the arithmetic, before
    /// `ftruncate` is asked (measured: `truncate -s +9223372036854775807 a b` reports the
    /// line once per operand, both files left at 5 bytes, exit 1). A length that is still a
    /// length reaches the file system and is its answer (`EFBIG`), and a file this run
    /// created starts at 0, so the same `+MAX` is `EFBIG` there rather than an overflow.
    #[test]
    fn a_grow_past_the_greatest_file_length_is_an_overflow() {
        let d = dir("grow-overflow");
        put(&d, "a", b"12345");
        put(&d, "b", b"12345");
        let (code, _, e) = in_dir(&d, vec!["-s", "+9223372036854775807", "a", "b"]);
        assert_eq!(code, 1);
        assert_eq!(
            e,
            "truncate: overflow extending size of file 'a'\n\
             truncate: overflow extending size of file 'b'\n"
        );
        assert_eq!(size_of(&d, "a"), Some(5));
        assert_eq!(size_of(&d, "b"), Some(5));

        let (code, _, e) = in_dir(&d, vec!["-s", "9223372036854775807", "a"]);
        assert_eq!(code, 1);
        assert_eq!(
            e,
            "truncate: failed to truncate 'a' at 9223372036854775807 bytes: File too large\n"
        );

        let (code, _, e) = in_dir(&d, vec!["-s", "+9223372036854775807", "newf"]);
        assert_eq!(code, 1);
        assert_eq!(
            e,
            "truncate: failed to truncate 'newf' at 9223372036854775807 bytes: File too large\n"
        );
        assert_eq!(size_of(&d, "newf"), Some(0), "created, then refused");
    }

    /// A FIFO or a socket is refused by `opens_without_blocking`, because the core's
    /// `open_write` has no `O_NONBLOCK` (04 §4) and the stage would wait for a reader that
    /// never comes (G7: an unbounded wait is a hang). The reference's own `O_NONBLOCK` open
    /// answers `ENXIO`, which is the line `cannot_open` prints for it; `tests/uutils.rs`
    /// (`a_fifo_operand_is_no_such_device_or_address`) runs the case for real, since only
    /// the ported harness can make a FIFO (`AtPath::mkfifo`).
    #[test]
    fn the_enxio_line_is_gnus_for_a_fifo() {
        // The words `cannot_open` builds the refusal from, measured against the reference:
        // `truncate: cannot open 'p' for writing: No such device or address`.
        assert_eq!(
            error_text(&std::io::Error::from_raw_os_error(ENXIO)),
            "No such device or address"
        );
    }

    /// Cancellation: `run()` asks once per operand (G7.5), so a stage that is asked to stop
    /// in the middle of a long operand list leaves the rest alone.
    #[test]
    fn a_cancelled_run_leaves_the_rest_of_the_operands() {
        let d = dir("cancel");
        put(&d, "a", b"11");
        put(&d, "b", b"22");
        let argv: Vec<OsString> = ["-s", "0", "a", "b"].iter().map(OsString::from).collect();
        let (code, _, e) = run_in_ctx(&d, argv, |p| ctx_cancelled(p));
        assert_eq!(code, 130, "Status::cancelled(): {e}");
        assert_eq!(size_of(&d, "a"), Some(2), "nothing was sized");
        assert_eq!(size_of(&d, "b"), Some(2));
    }

    // ---------------------------------------------------------------- what `run` prints first

    /// `--help`/`--version` print on stdout and exit 0, and a size refused *earlier* in the
    /// option loop is what the run prints instead (measured both ways: `--help -s %0` prints
    /// the help, `-s %0 --help` prints the error).
    #[test]
    fn help_and_version_print_and_nothing_is_touched() {
        let d = dir("display");
        put(&d, "f", b"12345");
        for (argv, head) in [
            (vec!["--help"], "Usage: truncate OPTION... FILE..."),
            (
                vec!["--version"],
                "truncate (gvnix, GNU coreutils compatible) 9.4\n",
            ),
        ] {
            let (code, o, e) = in_dir(&d, argv);
            assert_eq!((code, e.as_str()), (0, ""));
            assert!(o.starts_with(head), "{o}");
            assert!(o.ends_with('\n'));
        }
        assert_eq!(size_of(&d, "f"), Some(5));
        let (code, o, e) = in_dir(&d, vec!["-s", "abc", "--help"]);
        assert_eq!((code, o.as_str()), (1, ""));
        assert_eq!(e, "truncate: Invalid number: ‘abc’\n");
    }

    /// A refused size is one error record: the message GNU prints, exit 1, no
    /// `Try 'truncate --help'` line, nothing touched (card §7 pitfall 5; `<prog>:` comes from
    /// the record's source, 04 §8).
    #[test]
    fn a_refused_size_is_one_line_and_no_file_is_touched() {
        let d = dir("bad-size");
        put(&d, "f", b"12345");
        for (arg, why) in [
            ("abc", "Invalid number: ‘abc’"),
            ("1w", "Invalid number: ‘1w’"),
            ("", "Invalid number: ‘’"),
            (
                "1Z",
                "Invalid number: ‘1Z’: Value too large for defined data type",
            ),
        ] {
            let (code, o, e) = in_dir(&d, vec!["-s", arg, "f"]);
            assert_eq!((code, o.as_str()), (1, ""), "-s {arg:?}");
            assert_eq!(e, format!("truncate: {why}\n"), "-s {arg:?}");
            assert_eq!(size_of(&d, "f"), Some(5), "-s {arg:?}");
        }
    }
}
