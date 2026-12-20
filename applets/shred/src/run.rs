//! The run engine: a port of GNU coreutils 9.4 `src/shred.c`'s scheduling half.
//!
//! Why this is fresh code and not a port of `vendor/uutils-coreutils/src/uu/shred`
//! (playbook §1.1 approach 4): uutils' engine schedules its own way — its `-u` takes a
//! value from the optstring (`u:`), its `-n` defaults through clap and its sizes go
//! through `uucore::parser::parse_size_u64` — every one of those differs from GNU 9.4,
//! measured with `cargo xtask gnu-run shred`. The card (§1.1) says GNU wins, so only
//! [`crate::upstream::shred::RemoveMethod`] (a verbatim mirror of GNU's
//! `enum remove_method`) is reused; the engine here follows `shred.c` line for line.
//!
//! The one structural difference from GNU is that gvnix hands an applet no file
//! descriptor: [`gvnix_applet_api::fs::AuthFs`] opens a fresh handle per pass instead of
//! GNU keeping one fd and `lseek`ing it back to 0 between passes ([`dopass`] writes from
//! offset 0 on a fresh handle, which is what GNU's `dorewind` achieves). The stdout `-`
//! operand goes through the output port ([`Output::target_meta`], [`Output::bytes`])
//! because the port is the only reachable stdout; see `NOTES.md` for what that cannot do
//! (rewind, truncate, fsync).

use gvnix_applet_api::errno_name;
use gvnix_applet_api::fs::WriteHandle;
use gvnix_applet_api::prelude::*;
use std::io;

use crate::args::{Display, ShredArgs};
use crate::passes::{self, RandRead};
use crate::upstream::shred::RemoveMethod;

/// GNU's `VERBOSE_UPDATE` (`shred.c:100`): seconds between progress updates.
const VERBOSE_UPDATE: i64 = 5;
/// GNU's `DEFAULT_PASSES` (`shred.c:96`): `-n` defaults to 3.
const DEFAULT_PASSES: u64 = 3;
/// `DEV_BSIZE` (gnulib `stat-size.h`): the fallback block size when `st_blksize` is
/// unusable, and the block size assumed for a stdout regular file (whose `st_blksize`
/// the output port does not report).
const DEV_BSIZE: u64 = 512;
/// gvnix's ceiling on `-n`/`--iterations` (NOTES.md, "Deliberate deviations"): GNU runs
/// any count it parses — `-n 2147483647` is 2^31 fsync'd passes, which never finishes —
/// but an invocation must end (05 §G9's huge-argument cases give it 10 s). A count
/// above the ceiling is **refused** (review round 2, blocker 2): the invocation exits 1
/// naming it, before any operand is opened, and nothing is written. Clamping was the
/// wrong answer — it ran fewer passes than asked over the file's bytes and still
/// reported success, and as a timing bet it lost under load anyway (a clamped 25-pass
/// golden hung past its 10 s on the host at load average 22). 64 is above every schedule a
/// real workload names (Gutmann's 35 is the best known published; GNU's own examples
/// and tests are ≤ 25), and no gate runs more than 25 passes, so the refusal is what
/// CI ever meets.
const MAX_ITERATIONS: u64 = 64;
/// gvnix's growth limit on `-s` (NOTES.md, same section): `-s N` up to the file's own
/// size is the file's own bytes — never limited (review round 2, blocker 1a); above
/// that, N grows the file, and the growth is allowed up to this limit. A `-s N` above
/// both the file's size and the limit is **refused** before anything is written
/// (blocker 1b): the operand exits 1 with the refusal, no pass, no `-u`. Clamping was
/// the wrong answer — it left bytes of the file un-overwritten and still exited 0,
/// and with `-u` removed the file. The limit stays at 256 MiB — the size of the G10
/// bench file (`-s 268435456` on an empty file sits exactly at it and must pass).
const MAX_SIZE: u64 = 256 << 20;

/// Entry point wired into [`AppletImpl::run`].
pub fn run(a: &ShredArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    // `--help` / `--version`: GNU prints to stdout and exits 0 before touching anything
    // else (`shred.c:1170-1186`, the `usage`/`version_etc` cases).
    if let Some(d) = &a.display {
        let text = match d {
            Display::Help => crate::args::help_text(),
            Display::Version => crate::args::version_text(),
        };
        io.out().bytes(text.as_bytes());
        return Ok(io.status());
    }
    // A value GNU's option loop refused (`-n abc`, `-s abc`, a repeated `--random-source`,
    // a refused `--remove` value): GNU reports it with `error (EXIT_FAILURE, 0, …)` — one
    // line, no `Try` line, exit 1 (`shred.c:1190/1214/1229`) — and exits before the file
    // loop. [`crate::args`] deferred it here as `ShredArgs::error`.
    if let Some(msg) = &a.error {
        io.err_record(ErrRecord::new(crate::Shred::META.name, msg.clone()));
        return Ok(io.status());
    }

    // gvnix's `-n` ceiling (NOTES.md): a count above it is refused before anything is
    // opened — one line, exit 1, nothing written (review round 2, blocker 2).
    if let Some(msg) = iterations_refusal(a) {
        io.err_record(ErrRecord::new(crate::Shred::META.name, msg));
        return Ok(io.status());
    }

    // GNU: `randint_source = randint_all_new (random_source, SIZE_MAX)` (`shred.c:1248`);
    // on failure `error (EXIT_FAILURE, errno, "%s", quotef (name))` (`shred.c:1249`). One
    // source, shared by every operand and every pass, read sequentially (the position
    // carries over between operands — measured with strace). With no `--random-source` the
    // source is gvnix's own [`Rng`], which cannot fail (GNU seeds ISAAC from `getrandom`;
    // see [`RandRead`] in `crate::passes`).
    let (rs, rs_name) = match &a.random_source {
        Some(name) => match ctx.fs().open_read(Path::new(name)) {
            Ok(h) => (RandRead::File(h), Some(name.clone())),
            Err(e) => {
                // GNU quotes the source name with `quotef` (`quote_path`): unquoted when it
                // holds no special character, `'no:such'` when it holds a colon (measured).
                io.err_record(ErrRecord::new(
                    crate::Shred::META.name,
                    format!("{}: {}", quote_path(Path::new(name)), error_text(&e)),
                ));
                return Ok(io.status());
            }
        },
        None => (RandRead::Builtin(ctx.rng()), None),
    };

    let mut runner = Runner::new(a, ctx, io, rs, rs_name);
    runner.run_all();
    Ok(runner.io.status())
}

/// gvnix's `-n` ceiling ([`MAX_ITERATIONS`]): the refusal message for a count above it,
/// `None` at or below it (or unset — GNU's default of 3). Pure so the tests can pin it;
/// gvnix-only behaviour (NOTES.md).
fn iterations_refusal(a: &ShredArgs) -> Option<String> {
    a.iterations
        .filter(|n| *n > MAX_ITERATIONS)
        .map(|n| format!("-n {n}: gvnix runs at most {MAX_ITERATIONS} passes"))
}

/// gvnix's `-s` limit ([`MAX_SIZE`]): the refusal message for a size above both the
/// file's own size and the limit, `None` otherwise. `-s N` at or below the file's size
/// is the file's own bytes — never limited, however large the file is (review round 2,
/// blocker 1a). Pure (the limit is a parameter) so the tests pin the rule with a small
/// limit instead of a 300 MiB file; gvnix-only behaviour (NOTES.md).
fn size_growth_refusal(n: u64, file_size: u64, limit: u64) -> Option<String> {
    (n > file_size && n > limit)
        .then(|| format!("-s {n} would grow the file past gvnix's limit of {limit} bytes"))
}

/// What a pass writes to: an operand file, or the stdout port (`-`).
enum Target {
    File(PathBuf),
    Stdout,
}

/// Per-invocation state: the parsed arguments, the shared random source, and the
/// accumulator GNU's `ok` is.
struct Runner<'a> {
    a: &'a ShredArgs,
    ctx: &'a mut RunCtx,
    io: &'a mut StageIo,
    rs: RandRead,
    /// The raw `--random-source` name, for gnulib's `randread_error` quoting (which uses
    /// `quote`, i.e. [`QuoteStyle::Locale`], not the `quotef` of the open failure).
    rs_name: Option<OsString>,
    /// GNU's `ok` (`shred.c:1166`): every operand must succeed for exit 0.
    ok: bool,
    /// Set when the random source dies: GNU's `error (exit_failure, …)` ends the run, so
    /// no later operand is touched.
    stop: bool,
}

impl<'a> Runner<'a> {
    fn new(
        a: &'a ShredArgs,
        ctx: &'a mut RunCtx,
        io: &'a mut StageIo,
        rs: RandRead,
        rs_name: Option<OsString>,
    ) -> Self {
        Self {
            a,
            ctx,
            io,
            rs,
            rs_name,
            ok: true,
            stop: false,
        }
    }

    /// GNU `main`'s file loop (`shred.c:1255-1269`): every operand in order, `-` meaning
    /// stdout. A refused operand does not stop the next one (`ok &= …`); a dead random
    /// source does (`stop`).
    fn run_all(&mut self) {
        // Clone the operands so the iteration does not borrow `self.a` while the per-operand
        // methods take `&mut self`.
        let operands = self.a.operands.clone();
        for name in &operands {
            if self.stop {
                break;
            }
            // GNU: `qname = xstrdup (quotef (file[i]))` (`shred.c:1257`).
            let qname = quote_path(Path::new(name));
            let ok = if name.as_encoded_bytes() == b"-" {
                self.wipe_stdout(&qname)
            } else {
                self.wipe_file(name, &qname)
            };
            self.ok &= ok;
        }
        // GNU: `return ok ? EXIT_SUCCESS : EXIT_FAILURE`. Every operand failure has already
        // raised an error record (status 1); this is the safety net for a failure that only
        // flipped `ok`.
        if !self.ok {
            self.io.set_failed(1);
        }
    }

    /// GNU `wipefile` (`shred.c:1119-1146`): open, wipe, close, then `-u` wipename.
    fn wipe_file(&mut self, name: &OsStr, qname: &str) -> bool {
        let p = Path::new(name);
        // gvnix shreds regular files only (NOTES.md): a FIFO operand would block this
        // open forever (there is no `O_NONBLOCK` in the API), and a character or block
        // device takes an endless blind write — GNU `/dev/null` measured 23 GiB of
        // `random` in 10 s and would not stop. GNU's own refusal wording for the `-`
        // target is reused. A directory falls through to the open, which fails with GNU's
        // `EISDIR` text; a missing file or a dangling symlink likewise (the probe's own
        // error is not GNU's answer). The `-` target is classified by `wipe_stdout`.
        if let Ok(m) = self.ctx.fs().metadata(p, true)
            && !matches!(m.kind, FileKind::File | FileKind::Dir)
        {
            self.note(format!("{qname}: invalid file type"));
            return false;
        }
        // GNU opens once and keeps the fd; gvnix opens a handle to read the metadata, then
        // [`dopass`] re-opens per pass (there is no `lseek` to rewind one fd — see the
        // module doc). The stat handle wrote nothing, so its close cannot fail.
        let handle = match self.open_for_write(p, qname) {
            Some(h) => h,
            None => return false,
        };
        let st = match handle.metadata() {
            Ok(m) => m,
            Err(e) => {
                // GNU: `%s: fstat failed` (`shred.c:833`).
                self.note(format!("{qname}: fstat failed: {}", error_text(&e)));
                return false;
            }
        };
        let kind = st.kind;
        let file_size = st.size;
        let blksize = st_blksize(st.blksize);
        // gvnix's `-s` limit ([`MAX_SIZE`], review round 2, blocker 1): `-s N` above the
        // file's own size and above the limit would leave bytes of the file
        // un-overwritten while the run reported success (and `-u` would then remove it),
        // so the operand is refused here — before any pass, before any `-u`. The open
        // above wrote nothing (the default `WriteOpts` does not truncate), so "before
        // anything is written" holds. At or below the file's size the size is never
        // limited (the file's own bytes); above it the growth is allowed up to the limit.
        if kind == FileKind::File
            && let Some(n) = self.a.size
            && let Some(msg) = size_growth_refusal(n, file_size, MAX_SIZE)
        {
            self.note(format!("{qname}: {msg}"));
            return false;
        }
        // The identity guard (review round 1, blocker 1): the file this operand opened is
        // the file every pass and the `-u` truncate write. GNU keeps one fd on the inode;
        // gvnix re-opens by name, so the first handle's identity (dev, inode) is the
        // reference every re-open is compared against (`dopass`, `do_wipefd`).
        let identity = st.identity();
        drop(handle);

        let mut ok = self.do_wipefd(
            &Target::File(p.to_path_buf()),
            qname,
            kind,
            file_size,
            blksize,
            identity,
        );
        // GNU: `if (ok && flags->remove_file) ok = wipename (…)` (`shred.c:1140`).
        if ok && self.a.remove != RemoveMethod::None {
            ok = self.wipename(name, qname);
        }
        ok
    }

    /// GNU's `-` operand: `wipefd(STDOUT_FILENO, …)` (`shred.c:957-977`) wraps
    /// [`do_wipefd`]. gvnix has no stdout fd, so the operand is classified through the
    /// output port's target metadata and the passes go through [`Output::bytes`]. GNU
    /// refuses `(S_ISCHR && isatty) || S_ISFIFO || S_ISSOCK` with "invalid file type"
    /// (`shred.c:842-849`); the same classification is mirrored here. Limitations
    /// (`NOTES.md`): the port cannot be rewound, so a multi-pass `-` appends rather than
    //  overwrites; a non-regular stdout has an unknown size (GNU `lseek(END)`); the port
    //  cannot be fsynced or truncated.
    fn wipe_stdout(&mut self, qname: &str) -> bool {
        // Copy the two fields out so the borrow of `self.io` ends before the diagnostics.
        let (kind, size) = match self.io.out().target_meta() {
            Some(m) => (m.kind, m.size),
            None => (FileKind::Other, 0),
        };
        let tty = self.io.out().is_terminal();
        let reject = match kind {
            FileKind::Fifo | FileKind::Socket => true,
            FileKind::Char => tty,
            FileKind::File => false,
            // GNU `lseek(END)` would size a block device; the port cannot, so refuse it
            // rather than shred blind (measured: a pipe is refused by GNU too).
            _ => true,
        };
        if reject {
            self.note(format!("{qname}: invalid file type"));
            return false;
        }
        // Review round 1, blocker 2: a `-` on a *regular* stdout can only be done wrong.
        // The output port is sequential and cannot rewind or truncate, so every pass after
        // the first appends instead of overwriting (measured: `shred -n 3 -x - 1<>f` leaves
        // three copies of the schedule's bytes where GNU's leaves one; with `-z` the bytes
        // are not even zero). Until the port can rewind, refuse a schedule of more than one
        // pass (`-n`'s iterations plus `-z`'s zero fill) or `-u`, rather than report
        // success for a result GNU never produces. A single pass stays: it writes from the
        // current offset, which `1<>` makes 0. (gvnix-only wording: GNU has no such case
        // to compare with — it rewinds its fd.)
        let n_iter = self.a.iterations.unwrap_or(DEFAULT_PASSES);
        if kind == FileKind::File
            && (n_iter + u64::from(self.a.zero) > 1 || self.a.remove != RemoveMethod::None)
        {
            self.note(format!(
                "{qname}: cannot overwrite standard output in place"
            ));
            return false;
        }
        // `-` never reaches wipename: only `wipefile` calls it, `wipefd` does not
        // (`shred.c:1259-1266`). No identity guard: the port is not re-opened by name.
        self.do_wipefd(&Target::Stdout, qname, kind, size, DEV_BSIZE, None)
    }

    /// Open `p` for writing, applying GNU's `-f` recovery (`shred.c:1122-1135`): on
    /// `EACCES` with `--force`, `chmod(name, S_IWUSR)` and retry; if the chmod fails, the
    /// chmod's errno stands (the `FIXME` at `shred.c:1112`).
    fn open_for_write(&mut self, p: &Path, qname: &str) -> Option<WriteHandle> {
        match self.ctx.fs().open_write(p, WriteOpts::default()) {
            Ok(h) => Some(h),
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied && self.a.force => {
                // GNU: `chmod (name, S_IWUSR)` — this *sets* the mode to owner-write-only
                // (stripping the rest), which is what GNU does; reproduced verbatim.
                match self.ctx.fs().set_mode(p, 0o200, true) {
                    Ok(()) => match self.ctx.fs().open_write(p, WriteOpts::default()) {
                        Ok(h) => Some(h),
                        Err(e2) => {
                            self.note_open_fail(qname, &e2);
                            None
                        }
                    },
                    Err(ec) => {
                        self.note_open_fail(qname, &ec);
                        None
                    }
                }
            }
            Err(e) => {
                self.note_open_fail(qname, &e);
                None
            }
        }
    }

    fn note_open_fail(&mut self, qname: &str, e: &io::Error) {
        // GNU: `%s: failed to open for writing` (`shred.c:1137`).
        self.note(format!(
            "{qname}: failed to open for writing: {}",
            error_text(e)
        ));
    }

    /// GNU `do_wipefd` (`shred.c:815-955`): size the file, generate the pass schedule, run
    /// every pass, and (with `-u`) truncate to zero. Returns GNU's `ok`.
    #[allow(clippy::too_many_arguments)]
    fn do_wipefd(
        &mut self,
        tgt: &Target,
        qname: &str,
        kind: FileKind,
        file_size: u64,
        blksize: u64,
        identity: Option<(u64, u64)>,
    ) -> bool {
        let n_iter = self.a.iterations.unwrap_or(DEFAULT_PASSES);
        let zero_fill = u64::from(self.a.zero);
        // GNU: `n = verbose ? n_iterations + zero_fill : 0` (`shred.c:828`); 0 means "don't
        // print progress".
        let n = if self.a.verbose {
            n_iter + zero_fill
        } else {
            0
        };

        // The negative-size check (`st_size < 0`, `shred.c:838`) cannot fire: gvnix's
        // `FileMeta::size` is a `u64`. The type check for a file operand happens at open
        // (a directory fails `EISDIR` → "failed to open for writing"); `-` was classified by
        // the caller.

        // size / i_size (`shred.c:868-897`). `size == -1` means "not given with -s".
        let mut size: i64 = self.a.size.map_or(-1, |s| s as i64);
        let mut i_size: u64 = 0;
        if size == -1 {
            if kind == FileKind::File {
                size = file_size as i64;
                if !self.a.exact {
                    // Round up to the file system block size, remembering the original size
                    // so a small file is written at its real size first (`i_size`).
                    let remainder = (size as u64) % blksize;
                    if size != 0 && (size as u64) < blksize {
                        i_size = size as u64;
                    }
                    if remainder != 0 {
                        let size_incr = blksize - remainder;
                        size += std::cmp::min(size_incr as i64, i64::MAX - size);
                    }
                }
            } else {
                // GNU: `size = lseek (fd, 0, SEEK_END); if (size <= 0) size = -1;`
                // (`shred.c:893`). The port cannot seek, so the size stays unknown.
                size = -1;
            }
        } else if kind == FileKind::File {
            // `-s N` on a regular file smaller than min(blksize, N): write the real size
            // first, then N (`shred.c:895-897`).
            if (file_size as i64) < std::cmp::min(blksize as i64, size) {
                i_size = file_size;
            }
        }

        // genpattern (`shred.c:900`). The borrow of `self.rs` ends with the block so the
        // error path can report through `self.io`.
        let gen_res = {
            let mut rand = passes::RandInt::new(&mut self.rs);
            passes::genpattern(n_iter as usize, &mut rand)
        };
        let passarray = match gen_res {
            Ok(p) => p,
            Err(e) => {
                self.randread_error(&e);
                return false;
            }
        };

        let total = (n_iter + zero_fill) as usize;
        let mut ok = true;
        let mut fatal = false;
        'size_loop: loop {
            // GNU's `while (true)` over the (at most two) pass sizes: the remembered small
            // size first (`pn = 0`, no progress), then the rounded size (`pn = n`).
            let mut pass_size: i64;
            let mut pn = n;
            if i_size != 0 {
                pass_size = i_size as i64;
                i_size = 0;
                pn = 0;
            } else if size != 0 {
                pass_size = size;
                size = 0;
            } else {
                break;
            }
            for i in 0..total {
                // `-z` adds zero-fill passes beyond the generated schedule (`shred.c:928`).
                let pass_kind = *passarray.get(i).unwrap_or(&0);
                let err = self.dopass(
                    tgt,
                    qname,
                    &mut pass_size,
                    pass_kind,
                    i as u64 + 1,
                    pn,
                    identity,
                );
                if err != 0 {
                    ok = false;
                    if err < 0 {
                        // GNU: `if (err < 0) goto wipefd_out` (`shred.c:936`); a fatal pass
                        // skips the `-u` truncate below.
                        fatal = true;
                        break 'size_loop;
                    }
                }
            }
        }

        // GNU: `ftruncate (fd, 0)` on `-u` (`shred.c:944-951`), reported only for a regular
        // file, and skipped entirely if a pass hit a fatal (err < 0) error (`goto
        // wipefd_out`). gvnix re-opens (the per-pass handles are closed) and truncates.
        if !fatal && self.a.remove != RemoveMethod::None {
            match tgt {
                Target::File(p) => {
                    // The stat before the open, as every re-open does (review round 2,
                    // finding 3): a FIFO swapped in for the name would block this open.
                    // A stat that fails falls through to the open, which reports the
                    // failure itself.
                    let changed = match identity {
                        Some(id) => match self.ctx.fs().metadata(p, true) {
                            Ok(m) => m.identity() != Some(id),
                            Err(_) => false,
                        },
                        None => false,
                    };
                    if changed {
                        self.note(format!("{qname}: file changed during the run"));
                        ok = false;
                    } else {
                        match self.ctx.fs().open_write(p, WriteOpts::default()) {
                            Ok(h) => {
                                // The identity guard once more, before `set_len`: never
                                // truncate a file that is not the one this operand opened
                                // (review round 1, blocker 1). A mismatch stops the operand
                                // the same way `dopass` stops it: nothing truncated, no `-u`
                                // rename/unlink of whatever stands at the name now (`ok` is
                                // false, so `wipe_file` skips `wipename`).
                                let changed = identity.is_some()
                                    && h.metadata().ok().and_then(|m| m.identity()) != identity;
                                if changed {
                                    self.note(format!("{qname}: file changed during the run"));
                                    ok = false;
                                } else if let Err(e) = h.set_len(0)
                                    && kind == FileKind::File
                                {
                                    self.note(format!(
                                        "{qname}: error truncating: {}",
                                        error_text(&e)
                                    ));
                                    ok = false;
                                }
                                if let Err(e) = h.close() {
                                    self.note(format!(
                                        "{qname}: failed to close: {}",
                                        error_text(&e)
                                    ));
                                    ok = false;
                                }
                            }
                            Err(e) => {
                                self.note_open_fail(qname, &e);
                                ok = false;
                            }
                        }
                    }
                }
                // `-`: GNU ftruncates the stdout fd; the output port cannot be truncated
                // (`NOTES.md`).
                Target::Stdout => {}
            }
        }
        ok
    }

    /// GNU `dopass` (`shred.c:394-620`): write one pass. Returns 0 (ok), 1 (a write error
    /// GNU would tolerate) or -1 (an error GNU gives up on).
    ///
    /// gvnix has no `O_DIRECT`, so GNU's `direct_mode` / `try_without_directio` retry and
    /// its `EIO` bad-sector `lseek` skip have no counterpart: a write error is reported and
    /// the pass ends (a regular-file `EIO` is vanishingly rare; `NOTES.md`).
    #[allow(clippy::too_many_arguments)]
    fn dopass(
        &mut self,
        tgt: &Target,
        qname: &str,
        pass_size: &mut i64,
        kind: i32,
        k: u64,
        n: u64,
        identity: Option<(u64, u64)>,
    ) -> i8 {
        let mut write_error = false;
        let mut other_error = false;

        // The pattern buffer, GNU's `FILLPATTERN_SIZE` bytes.
        let out_size = passes::output_size(kind);
        let fill_len = passes::fillpattern_len(kind);
        let mut pbuf = vec![0u8; fill_len];

        // GNU re-winds the fd to 0 here (`dorewind`, `shred.c:354-376`). gvnix's fresh
        // handle is already at 0, and the stdout port is sequential (no rewind — `NOTES.md`).

        // The pass name (`shred.c:428-437`). A constant pattern fills only as much of the
        // buffer as the pass needs, so the name comes from the first three bytes.
        let pass_string = if kind >= 0 {
            let lim = if known(*pass_size) && (*pass_size as u64) < fill_len as u64 {
                *pass_size as usize
            } else {
                fill_len
            };
            passes::fillpattern(kind, &mut pbuf[..lim.max(3)]);
            passes::passname(Some(&pbuf[..3]))
        } else {
            passes::passname(None)
        };

        // GNU's first progress line is bare (`shred.c:440-445`); later ones append
        // `<offset>/<size> <pct>%`. `n == 0` means "no progress" (no `-v`).
        if n != 0 {
            self.vline(format!("{qname}: pass {k}/{n} ({pass_string})..."));
        }
        let mut thresh: i64 = 0;
        let mut previous_offset = String::new();
        if n != 0 {
            thresh = self.now_secs() + VERBOSE_UPDATE;
        }

        // The test hook (review round 1, blocker 1): swap the operand's name before the
        // re-open, so the identity guard's mismatch path is exercised deterministically.
        #[cfg(test)]
        if matches!(tgt, Target::File(_)) {
            run_pass_hook();
        }

        // The stat before the re-open (review round 2, finding 3): a name swapped for a
        // FIFO would block this open forever — the API has no `O_NONBLOCK` — before the
        // handle check below could look at it. So the name is stat-ed first (following a
        // symlink, as the open does) and its identity compared; a mismatch stops the
        // operand without opening. A stat that fails falls through to the open, which
        // reports the failure itself. The microsecond window between this stat and the
        // open remains (NOTES.md); the handle check after the open closes it for writes.
        if let Target::File(p) = tgt
            && let Some(id) = identity
            && let Ok(m) = self.ctx.fs().metadata(p, true)
            && m.identity() != Some(id)
        {
            self.note(format!("{qname}: file changed during the run"));
            return -1;
        }

        // Open this pass's handle (a file operand); `-` writes through the port.
        let mut handle: Option<WriteHandle> = match tgt {
            Target::File(p) => match self.ctx.fs().open_write(p, WriteOpts::default()) {
                Ok(h) => {
                    // The identity guard (review round 1, blocker 1): the name must still
                    // stand at the file this operand opened, checked before a byte is
                    // written (the open itself writes nothing: `WriteOpts::default()` does
                    // not truncate). On a mismatch the operand stops — this pass writes
                    // nothing, the `-u` truncate is skipped (`-1` is fatal) and `wipename`
                    // never runs on whatever stands at the name now.
                    if let Some(id) = identity
                        && h.metadata().ok().and_then(|m| m.identity()) != Some(id)
                    {
                        drop(h);
                        self.note(format!("{qname}: file changed during the run"));
                        return -1;
                    }
                    Some(h)
                }
                Err(e) => {
                    // GNU opened once in `wipefile`; a re-open failure here is gvnix-only
                    // (`NOTES.md`).
                    self.note_open_fail(qname, &e);
                    return -1;
                }
            },
            Target::Stdout => None,
        };

        let mut offset: i64 = 0;
        'chunk: loop {
            // How much to write this time (`shred.c:455-465`).
            let mut lim = out_size;
            if known(*pass_size) {
                if *pass_size < offset {
                    break;
                }
                if (*pass_size as u64) - (offset as u64) < out_size as u64 {
                    lim = ((*pass_size as u64) - (offset as u64)) as usize;
                    if lim == 0 {
                        break;
                    }
                }
            }
            // A random pass refills the buffer from the source (`shred.c:467`).
            if kind < 0
                && let Err(e) = self.rs.read(&mut pbuf[..lim])
            {
                self.randread_error(&e);
                return -1;
            }
            // Retry partial writes (`shred.c:469-528`).
            let mut soff = 0usize;
            while soff < lim {
                let wrote = match tgt {
                    Target::Stdout => match self.io.out().bytes(&pbuf[soff..lim]) {
                        Flow::Continue => lim - soff,
                        // Downstream closed: GNU would get `EPIPE`; treat it as a zero write
                        // and let the size logic below decide (`NOTES.md`).
                        Flow::Stop => 0,
                    },
                    Target::File(_) => {
                        // A `Target::File` always has its handle: the open happens before
                        // the loop and a failure returns -1 first. The case cannot occur;
                        // no panic path is left — if it ever did, report and stop.
                        let Some(h) = handle.as_mut() else {
                            self.note(format!("{qname}: internal: missing write handle"));
                            other_error = true;
                            break 'chunk;
                        };
                        match h.write(&pbuf[soff..lim]) {
                            Ok(m) => m,
                            Err(e) => {
                                // A write error (`shred.c:498-527`). The `!known(size)` EOF
                                // case is handled below; everything else is an error GNU
                                // gives up on (gvnix cannot `lseek` past a bad sector).
                                if !known(*pass_size)
                                    && (e.kind() == io::ErrorKind::WriteZero
                                        || errno_name(&e) == Some("ENOSPC"))
                                {
                                    // Fall through to the EOF detection after the loop.
                                    break;
                                }
                                self.note(format!(
                                    "{qname}: error writing at offset {}",
                                    offset as u64 + soff as u64
                                ));
                                other_error = true;
                                break 'chunk;
                            }
                        }
                    }
                };
                if wrote == 0 {
                    // A zero write: EOF when the size is unknown (`shred.c:474-483`).
                    if !known(*pass_size) {
                        if (soff as i64) <= i64::MAX - offset {
                            *pass_size = offset + soff as i64;
                            // `pass_size` is the caller's `size`; keep the local in step.
                        }
                        break;
                    }
                    // A zero write with a known size is not EOF; GNU reports it as a write
                    // error. gvnix maps a short/zero write to `WriteZero`, reported above.
                    self.note(format!(
                        "{qname}: error writing at offset {}",
                        offset as u64 + soff as u64
                    ));
                    other_error = true;
                    break 'chunk;
                }
                soff += wrote;
            }
            if other_error {
                break;
            }
            // GNU's overflow guard (`shred.c:532-536`).
            if (i64::MAX as u64) - (offset as u64) < soff as u64 {
                self.note(format!("{qname}: file too large"));
                other_error = true;
                break;
            }
            offset += soff as i64;
            // Sync `*pass_size` when EOF moved it (the caller's `size` tracks the file).
            if known(*pass_size) && (*pass_size as u64) < (offset as u64) {
                *pass_size = offset;
            }

            let done = offset == *pass_size;
            // Progress (`shred.c:541-596`): only when `-v`, and only when done or when the
            // human-readable offset changed since the last update.
            if n != 0 {
                let now = self.now_secs();
                if (done && !previous_offset.is_empty()) || thresh <= now {
                    let human_offset = human_readable(offset as u64, false);
                    if done || human_offset != previous_offset {
                        let shown = if done {
                            human_readable(*pass_size as u64, true)
                        } else {
                            human_offset.clone()
                        };
                        if !known(*pass_size) {
                            self.vline(format!("{qname}: pass {k}/{n} ({pass_string})...{shown}"));
                        } else {
                            let size_u = *pass_size as u64;
                            let pct = percent(offset as u64, size_u);
                            let human_size = human_readable(size_u, true);
                            self.vline(format!(
                                "{qname}: pass {k}/{n} ({pass_string})...{shown}/{human_size} {pct}%"
                            ));
                        }
                        previous_offset = shown;
                        thresh = now + VERBOSE_UPDATE;
                        // GNU forces a sync so the displayed progress is accurate
                        // (`shred.c:585-594`).
                        if let Some(e) = self.dosync(qname, handle.as_mut()) {
                            if errno_name(&e) == Some("EIO") {
                                write_error = true;
                            } else {
                                other_error = true;
                                break;
                            }
                        }
                    }
                }
            }
        }

        // Force what was written to hit the media (`shred.c:601-609`).
        if let Some(e) = self.dosync(qname, handle.as_mut()) {
            if errno_name(&e) == Some("EIO") {
                write_error = true;
            } else {
                other_error = true;
            }
        }
        // GNU closes the fd in `wipefile` (`%s: failed to close`, `shred.c:1141-1144`);
        // gvnix closes each pass's handle here.
        if let Some(h) = handle
            && let Err(e) = h.close()
        {
            self.note(format!("{qname}: failed to close: {}", error_text(&e)));
            write_error = true;
        }

        if other_error {
            -1
        } else if write_error {
            1
        } else {
            0
        }
    }

    /// GNU `wipename` (`shred.c:1037-1103`): obfuscate the directory entry through shorter
    /// names, then unlink. Returns GNU's `ok`.
    fn wipename(&mut self, name: &OsStr, qname: &str) -> bool {
        let p = Path::new(name);
        let dir = p.parent().unwrap_or(Path::new(""));
        let mut base: Vec<u8> = p
            .file_name()
            .unwrap_or(OsStr::new(""))
            .as_encoded_bytes()
            .to_vec();
        let base_len = base.len();
        let mut ok = true;

        // GNU opens the directory (`dir_fd`) only for `remove_wipesync`, to `fsync` it after
        // each rename (`shred.c:1048`). `AuthFs` has no directory sync, so gvnix skips that
        // (`NOTES.md`); the renames and the unlink are unchanged.

        if self.a.verbose {
            self.vline(format!("{qname}: removing"));
        }

        // The file's current on-disk name (GNU's `oldname`, updated after every rename).
        let mut cur_old: PathBuf = p.to_path_buf();
        if self.a.remove != RemoveMethod::Unlink {
            // Obfuscate from the longest name down to one character (`shred.c:1063-1090`).
            let mut first = true;
            let mut len = base_len;
            while len != 0 {
                // `memset (base, nameset[0], len); base[len] = 0;`
                for b in base[..len].iter_mut() {
                    *b = b'0';
                }
                base.truncate(len);
                let mut target = join_path(dir, &base);
                // GNU: `renameatu (…, RENAME_NOREPLACE)`; on `EEXIST`, `incname` and retry.
                // `AuthFs::rename` overwrites (no `renameat2`), so the no-replace semantics
                // are emulated with an existence check — a race could still overwrite
                // (`NOTES.md`).
                let mut rename_ok = false;
                loop {
                    // `AuthFs::metadata` is the run-stage existence probe (GNU's
                    // RENAME_NOREPLACE fails with EEXIST when the target is there).
                    if self.ctx.fs().metadata(&target, false).is_ok() {
                        if !passes::incname(&mut base) {
                            break;
                        }
                        target = join_path(dir, &base);
                        continue;
                    }
                    match self.ctx.fs().rename(&cur_old, &target) {
                        Ok(()) => {
                            rename_ok = true;
                            break;
                        }
                        // GNU retries only on `EEXIST` (handled above); any other error ends
                        // the rename with `rename_ok = false`.
                        Err(_) => break,
                    }
                }
                if rename_ok {
                    if self.a.verbose {
                        // GNU quotes the old name only the first time (`shred.c:1078-1082`).
                        // The obfuscated names are pure NAMESET (ASCII), so the raw display
                        // is exact; a non-ASCII directory would go through lossy (`NOTES.md`).
                        let old = if first {
                            qname.to_string()
                        } else {
                            path_raw(&cur_old)
                        };
                        self.vline(format!("{old}: renamed to {}", path_raw(&target)));
                        first = false;
                    }
                    // `memcpy (oldname + (base - newname), base, len + 1);`
                    cur_old = target;
                }
                len -= 1;
            }
        }

        // `unlink (oldname)` (`shred.c:1093-1100`).
        match self.ctx.fs().remove_file(&cur_old) {
            Ok(()) => {
                if self.a.verbose {
                    self.vline(format!("{qname}: removed"));
                }
            }
            Err(e) => {
                self.note(format!("{qname}: failed to remove: {}", error_text(&e)));
                ok = false;
            }
        }
        ok
    }

    /// One diagnostic: a structured error record (text mode renders `<applet>: <message>`)
    /// and status 1. GNU's `error (0, errno, …)` leaves the exit to the final `ok`; gvnix
    /// raises the status here and still accumulates `ok`.
    fn note(&mut self, message: String) {
        self.io
            .err_record(ErrRecord::new(crate::Shred::META.name, message));
    }

    /// A `-v` progress / lifecycle line: stderr, status untouched (GNU's `error (0, 0, …)`).
    /// glibc's `error()` prefixes the program name, and the text port does not, so the
    /// prefix is added here (the same prefix [`Runner::note`] gets from `ErrRecord`).
    fn vline(&mut self, message: String) {
        let applet = crate::Shred::META.name;
        let _ = self
            .io
            .err()
            .line(format!("{applet}: {message}").as_bytes());
    }

    /// The stage clock, in seconds (GNU's `time (nullptr)`). [`RunCtx::now`] is
    /// nanoseconds since the epoch (ctx.rs `pub type Timestamp = i64`), so floor-divide.
    fn now_secs(&self) -> i64 {
        self.ctx.now().div_euclid(1_000_000_000)
    }

    /// gnulib `randread_error` (`randread.c:105-111`): `error (exit_failure, errno,
    /// errno == 0 ? "%s: end of file" : "%s: read error", quote (name))`. The name goes
    /// through `quote` ([`QuoteStyle::Locale`], i.e. `‘rs’`), not the `quotef` of the open
    /// failure. A short read is gnulib's "end of file" (errno 0); anything else is a read
    /// error.
    fn randread_error(&mut self, e: &io::Error) {
        let name = self
            .rs_name
            .as_ref()
            .map(|n| quote_name(n.as_os_str(), QuoteStyle::Locale))
            .unwrap_or_else(|| "getrandom".to_string());
        let message = if e.kind() == io::ErrorKind::UnexpectedEof {
            format!("{name}: end of file")
        } else {
            format!("{name}: read error: {}", error_text(e))
        };
        self.note(message);
        // GNU's `error (exit_failure, …)` ends the run.
        self.stop = true;
    }

    /// GNU `dosync` (`shred.c:298-329`): `fdatasync` then `fsync`, falling back to `sync`.
    /// `ignorable_sync_errno` (`shred.c:283-290`) is `EINVAL || EBADF || EISDIR`. gvnix's
    /// [`WriteHandle::sync`] is an `fsync`; the stdout port has nothing to sync. Returns
    /// `Some(err)` on a non-ignorable failure (already reported), `None` on success.
    fn dosync(&mut self, qname: &str, handle: Option<&mut WriteHandle>) -> Option<io::Error> {
        let Some(h) = handle else {
            // `-`: the output port cannot be fsynced (`NOTES.md`); GNU syncs the stdout fd,
            // but a pipe has nothing to sync and a regular-file stdout is a documented
            // limitation.
            return None;
        };
        match h.sync() {
            Ok(()) => None,
            Err(e) => {
                let en = errno_name(&e);
                if matches!(en, Some("EINVAL") | Some("EBADF") | Some("EISDIR")) {
                    return None;
                }
                // GNU prints "fdatasync failed" then "fsync failed"; gvnix reports the one
                // sync it has.
                self.note(format!("{qname}: fsync failed: {}", error_text(&e)));
                Some(e)
            }
        }
    }
}

/// gnulib `known` (`shred.c:190`): `0 <= size`.
fn known(size: i64) -> bool {
    size >= 0
}

// The test hook for the identity guard (review round 1, blocker 1): runs before every
// pass re-open of a file operand, on the thread that runs the applet. Tests install it
// with `set_pass_hook` to swap the operand's name between two passes; it is
// `#[cfg(test)]`-only, so a production build carries no hook at all.
#[cfg(test)]
thread_local! {
    static PASS_HOOK: std::cell::RefCell<Option<Box<dyn FnMut()>>> =
        const { std::cell::RefCell::new(None) };
}

/// Install (or clear, with `None`) the per-pass test hook. Returns the hook it replaced,
/// so a test can put the previous one back.
#[cfg(test)]
fn set_pass_hook(h: Option<Box<dyn FnMut()>>) -> Option<Box<dyn FnMut()>> {
    PASS_HOOK.with(|cell| cell.replace(h))
}

/// Run the installed test hook, if any (no-op without one).
#[cfg(test)]
fn run_pass_hook() {
    PASS_HOOK.with(|cell| {
        if let Some(f) = cell.borrow_mut().as_mut() {
            f();
        }
    });
}

/// gnulib `stat-size.h`'s `ST_BLKSIZE`: `st_blksize` when it is a sane positive value,
/// else `DEV_BSIZE`. gvnix's `FileMeta::blksize` is an `Option<u64>`.
fn st_blksize(blksize: Option<u64>) -> u64 {
    match blksize {
        Some(b) if b > 0 && b <= (u64::MAX / 8) + 1 => b,
        _ => DEV_BSIZE,
    }
}

/// GNU's progress percent (`shred.c:563-567`): `size == 0 ? 100 : off*100/size`, guarding
/// the multiplication against `uintmax_t` overflow.
fn percent(offset: u64, size: u64) -> u64 {
    if size == 0 {
        100
    } else if offset <= u64::MAX / 100 {
        offset * 100 / size
    } else {
        offset / (size / 100)
    }
}

/// gnulib `human_readable` (`human.c`), specialised to the one option set GNU's progress
/// uses: `human_base_1024 | human_SI | human_B | human_autoscale`, plus `human_floor`
/// (`ceil == false`) or `human_ceiling` (`ceil == true`). `human_suppress_point_zero` is
/// not set, so a one-digit mantissa always keeps its `.0` (measured: `2.0MiB`). Integer
/// arithmetic only — no floats — following the `use_integer_arithmetic` path.
fn human_readable(n: u64, ceil: bool) -> String {
    const BASE: u64 = 1024;
    // `power_letter[]` minus the leading zero: K=1 … Q=10.
    const LETTERS: &[u8] = b"KMGTPEZYRQ";
    const EXP_MAX: i32 = 10;

    let mut amt = n;
    let mut tenths: u64 = 0;
    let mut rounding: u64 = 0;
    let mut exponent: i32 = 0;
    let mut frac: Option<u64> = None;

    if BASE <= amt {
        loop {
            let r10 = (amt % BASE) * 10 + tenths;
            let r2 = (r10 % BASE) * 2 + (rounding >> 1);
            amt /= BASE;
            tenths = r10 / BASE;
            rounding = if r2 < BASE {
                u64::from((r2 + rounding) != 0)
            } else {
                2 + u64::from(BASE < r2 + rounding)
            };
            exponent += 1;
            if amt < BASE || exponent >= EXP_MAX {
                break;
            }
        }
        if amt < 10 {
            if ceil && rounding > 0 {
                tenths += 1;
                rounding = 0;
                if tenths == 10 {
                    amt += 1;
                    tenths = 0;
                }
            }
            if amt < 10 {
                // `human_suppress_point_zero` is not set → the fraction is always printed.
                frac = Some(tenths);
                tenths = 0;
                rounding = 0;
            }
        }
    }
    // The final ceiling rounding (`human.c`: `inexact_style == human_ceiling && 0 <
    // tenths + rounding`).
    if ceil && (tenths + rounding) > 0 {
        amt += 1;
        if amt == BASE && exponent < EXP_MAX {
            exponent += 1;
            // A carry to the next power prints a bare `.0` (suppress-point-zero is off).
            frac = Some(0);
            amt = 1;
        }
    }

    let mut s = format!("{amt}");
    if let Some(f) = frac {
        s.push('.');
        s.push_str(&f.to_string());
    }
    if exponent > 0 {
        // `power_letter[exponent]`; `human_SI` + `human_B` → the `iB` suffix.
        s.push(LETTERS[(exponent - 1) as usize] as char);
        s.push('i');
        s.push('B');
    } else {
        s.push('B');
    }
    s
}

/// A path displayed raw (GNU prints the obfuscated names unquoted; they are pure NAMESET,
/// ASCII, so the lossy conversion is exact — `NOTES.md` records the non-ASCII-directory
/// caveat).
fn path_raw(p: &Path) -> String {
    // lint: allow(lossy) NAMESET names are ASCII; a non-ASCII directory is documented.
    p.to_string_lossy().into_owned()
}

/// `dir/base`, or just `base` when `dir` is empty (a bare operand name).
fn join_path(dir: &Path, base: &[u8]) -> PathBuf {
    let b = crate::platform::os_from_bytes(base);
    if dir.as_os_str().is_empty() {
        PathBuf::from(b)
    } else {
        dir.join(b)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn human_readable_matches_measured_gnu_progress() {
        // Measured from `shred -v -n 1 -s 2000000 --random-source=<fifo>` (coreutils 9.4):
        // `768KiB/2.0MiB 39%`, `1.5MiB/2.0MiB 81%`, `2.0MiB/2.0MiB 100%`.
        assert_eq!(human_readable(768 * 1024, false), "768KiB");
        assert_eq!(human_readable(1_620_000, false), "1.5MiB");
        // The ceiling of 2000000 is 2.0MiB (human_suppress_point_zero is off).
        assert_eq!(human_readable(2_000_000, true), "2.0MiB");
        // Sub-KiB sizes keep the byte suffix.
        assert_eq!(human_readable(512, false), "512B");
        assert_eq!(human_readable(1024, false), "1.0KiB");
        // A ceiling that rounds a fraction up to the next power prints a bare `.0`.
        assert_eq!(human_readable(1023 * 1024 + 1, true), "1.0MiB");
    }

    #[test]
    fn percent_matches_gnu() {
        assert_eq!(percent(768 * 1024, 2_000_000), 39);
        assert_eq!(percent(1_620_000, 2_000_000), 81);
        assert_eq!(percent(2_000_000, 2_000_000), 100);
        // size == 0 → 100 (shred.c:563).
        assert_eq!(percent(0, 0), 100);
    }

    #[test]
    fn st_blksize_falls_back_to_dev_bsize() {
        assert_eq!(st_blksize(Some(4096)), 4096);
        assert_eq!(st_blksize(Some(0)), DEV_BSIZE);
        assert_eq!(st_blksize(None), DEV_BSIZE);
        // A value past SIZE_MAX/8+1 is rejected (stat-size.h).
        assert_eq!(st_blksize(Some((u64::MAX / 8) + 2)), DEV_BSIZE);
        assert_eq!(st_blksize(Some((u64::MAX / 8) + 1)), (u64::MAX / 8) + 1);
    }

    #[test]
    fn known_is_non_negative() {
        assert!(known(0));
        assert!(known(1));
        assert!(!known(-1));
    }

    #[test]
    fn join_path_bare_and_directory() {
        assert_eq!(join_path(Path::new(""), b"abc"), PathBuf::from("abc"));
        assert_eq!(
            join_path(Path::new("d"), b"abc"),
            PathBuf::from("d").join("abc")
        );
    }

    /// `-z -n 0` is the one fully deterministic pass: a single `000000` pass, so the file
    /// ends up all zeros. Smoke test for the whole engine (open → size → pass → close).
    #[test]
    fn smoke_zero_fill_leaves_only_zeros() {
        let path = "shred_smoke_zeros";
        std::fs::write(path, b"hello world, hello world").unwrap();
        let out = gvnix_applet_api::testing::run::<crate::Shred>(&["-z", "-n", "0", path], b"");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let content = std::fs::read(path).unwrap();
        assert!(!content.is_empty());
        assert!(
            content.iter().all(|&b| b == 0),
            "the file should be all zeros"
        );
        std::fs::remove_file(path).unwrap();
    }

    /// `-v` names the pass on stderr with glibc's `shred: ` prefix and GNU's pass format.
    #[test]
    fn smoke_verbose_names_the_zero_pass() {
        let path = "shred_smoke_verbose";
        std::fs::write(path, b"xxxxxxxx").unwrap();
        let out =
            gvnix_applet_api::testing::run::<crate::Shred>(&["-v", "-z", "-n", "0", path], b"");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(
            err.contains("shred: shred_smoke_verbose: pass 1/1 (000000)..."),
            "stderr was: {err}"
        );
        std::fs::remove_file(path).unwrap();
    }

    /// A missing operand file is a per-operand error (exit 1), GNU's `error (0, errno, …)`.
    #[test]
    fn smoke_missing_file_reports_and_exits_1() {
        let out =
            gvnix_applet_api::testing::run::<crate::Shred>(&["-n", "1", "shred_smoke_absent"], b"");
        assert_eq!(out.code, 1);
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(
            err.contains(
                "shred: shred_smoke_absent: failed to open for writing: No such file or directory"
            ),
            "stderr was: {err}"
        );
    }

    /// The `-n` limit check itself (review round 2, blocker 2): 64 is accepted; 65 and
    /// 2^31-1 are refused with the message. No golden runs 64 passes (one fsync each,
    /// too slow on CI), so this pins the check; `smoke_huge_iterations_refused` pins
    /// the wiring.
    #[test]
    fn iterations_limit_check() {
        let at = crate::args::ShredArgs {
            iterations: Some(super::MAX_ITERATIONS),
            ..Default::default()
        };
        assert_eq!(super::iterations_refusal(&at), None);
        // Unset (GNU's default of 3) is untouched.
        assert_eq!(
            super::iterations_refusal(&crate::args::ShredArgs::default()),
            None
        );
        for n in [65, 2147483647] {
            let a = crate::args::ShredArgs {
                iterations: Some(n),
                ..Default::default()
            };
            assert_eq!(
                super::iterations_refusal(&a).as_deref(),
                Some(format!("-n {n}: gvnix runs at most 64 passes").as_str()),
                "-n {n}"
            );
        }
    }

    /// The `-s` rule (review round 2, blocker 1): a size at or below the file's own size
    /// is never limited — however far past the limit it is — because those are the
    /// file's own bytes; growth above the file's size is allowed up to the limit, and
    /// past it the operand is refused. A small limit stands in for the 256 MiB one, so
    /// the test needs no 300 MiB file.
    #[test]
    fn size_rule_never_limits_the_files_own_bytes() {
        const LIMIT: u64 = 4096;
        // N ≤ file size: never limited, even when N is past the limit.
        assert_eq!(
            super::size_growth_refusal(300 << 20, 300 << 20, LIMIT),
            None
        );
        assert_eq!(super::size_growth_refusal(5000, 6000, LIMIT), None);
        // Growth at or below the limit: allowed (the file grows to N).
        assert_eq!(super::size_growth_refusal(LIMIT, 1, LIMIT), None);
        assert_eq!(super::size_growth_refusal(4095, 1, LIMIT), None);
        // Past both: refused, naming the size and the limit.
        assert_eq!(
            super::size_growth_refusal(5000, 1, LIMIT).as_deref(),
            Some("-s 5000 would grow the file past gvnix's limit of 4096 bytes")
        );
        assert_eq!(
            super::size_growth_refusal(2147483647, 1, super::MAX_SIZE).as_deref(),
            Some("-s 2147483647 would grow the file past gvnix's limit of 268435456 bytes")
        );
    }

    /// gvnix's `-n` ceiling (review round 2, blocker 2; NOTES.md): a count above the
    /// ceiling is refused before any operand is opened — status 1, nothing written. The
    /// old clamp ran the requested file for fewer passes than asked and still exited
    /// 0, which is the one way this tool can hurt a user.
    #[test]
    fn smoke_huge_iterations_refused() {
        let path = "shred_smoke_huge_n";
        std::fs::write(path, b"keep me").unwrap();
        let out = gvnix_applet_api::testing::run::<crate::Shred>(&["-n", "2147483647", path], b"");
        assert_eq!(
            out.code,
            1,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(
            err.contains("shred: -n 2147483647: gvnix runs at most 64 passes"),
            "stderr was: {err}"
        );
        // Nothing written: the file keeps every byte.
        assert_eq!(std::fs::read(path).unwrap(), b"keep me");
        std::fs::remove_file(path).unwrap();
    }

    /// gvnix's `-s` limit (review round 2, blocker 1; NOTES.md): `-s N` above both the
    /// file's own size and the cap refuses the operand before anything is written —
    /// no pass, no `-u`, status 1. The old clamp left bytes of the file un-overwritten
    /// and still exited 0 (with `-u`, it then removed the file).
    #[test]
    fn smoke_huge_size_refused_file_untouched() {
        let path = "shred_smoke_huge_s";
        std::fs::write(path, b"keep").unwrap();
        let out = gvnix_applet_api::testing::run::<crate::Shred>(
            &["-n", "3", "-s", "2147483647", path],
            b"",
        );
        assert_eq!(
            out.code,
            1,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(
            err.contains(
                "shred: shred_smoke_huge_s: -s 2147483647 would grow the file past gvnix's limit of 268435456 bytes"
            ),
            "stderr was: {err}"
        );
        assert_eq!(std::fs::read(path).unwrap(), b"keep");
        // The refusal stands with `-u` too: the file is not removed.
        let out =
            gvnix_applet_api::testing::run::<crate::Shred>(&["-u", "-s", "2147483647", path], b"");
        assert_eq!(out.code, 1);
        assert!(
            std::path::Path::new(path).exists(),
            "the file should still be there"
        );
        std::fs::remove_file(path).unwrap();
    }

    /// Growth below the cap (review round 2, blocker 1b): `-s N` past the file's size
    /// grows the file to N exactly as GNU does, with no warning.
    #[test]
    fn smoke_size_growth_under_cap() {
        let path = "shred_smoke_grow";
        std::fs::write(path, b"x").unwrap();
        let out = gvnix_applet_api::testing::run::<crate::Shred>(
            &["-x", "-n", "1", "-s", "4096", path],
            b"",
        );
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(!err.contains("warning"), "stderr was: {err}");
        assert_eq!(std::fs::metadata(path).unwrap().len(), 4096);
        std::fs::remove_file(path).unwrap();
    }

    /// Review round 1, blocker 1: a name swapped between two passes gets no more passes.
    /// gvnix re-opens the operand by name every pass; GNU keeps one fd on the inode it
    /// opened. The swap here stands a second file (`victim`) at the operand's name after
    /// the first pass; the operand must stop with `file changed during the run`, and the
    /// file that stands at the name now must keep every byte (no pass, no `-u` truncate,
    /// no rename/unlink).
    #[test]
    fn smoke_swap_between_passes_stops_the_operand() {
        let t = "shred_race_t";
        let victim = "shred_race_victim";
        std::fs::write(t, b"target file").unwrap();
        std::fs::write(victim, b"victim file").unwrap();

        // Swap after the first pass's open (the hook runs before every pass re-open):
        // the second pass re-opens the name and finds the victim's inode.
        let mut n = 0u32;
        let old = set_pass_hook(Some(Box::new(move || {
            n += 1;
            if n == 1 {
                let _ = std::fs::rename(victim, t);
            }
        })));

        let out =
            gvnix_applet_api::testing::run::<crate::Shred>(&["-n", "3", "-x", "-s", "4", t], b"");
        set_pass_hook(old);

        assert_eq!(
            out.code,
            1,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(
            err.contains("shred: shred_race_t: file changed during the run"),
            "stderr was: {err}"
        );
        // The victim (now named t) kept every byte, and nothing renamed or removed it.
        assert_eq!(std::fs::read(t).unwrap(), b"victim file");
        std::fs::remove_file(t).unwrap();
    }

    /// Review round 2, finding 3: a name swapped for a FIFO between passes. gvnix
    /// re-opens the operand by name every pass, and opening a FIFO with no reader
    /// blocks forever (the API has no `O_NONBLOCK`), so the name is stat-ed and its
    /// identity checked before every re-open: the operand stops with `file changed
    /// during the run` without the open ever happening. The test is bounded: a
    /// watchdog opens the FIFO read-side 10 s in — which lets any blocked open through
    /// — and fails the test if the run needed it. The Linux-specific part is a
    /// `#[cfg]` block (04 §6 keeps platform `#[cfg]` attributes out of this file; the
    /// same shape `to`'s tests use): elsewhere the test body is empty.
    #[test]
    fn smoke_fifo_swap_between_passes_stops_the_operand() {
        #[cfg(target_os = "linux")]
        {
            let t = "shred_fifo_t";
            let t_old = "shred_fifo_t_old";
            std::fs::write(t, b"target file").unwrap();

            // Swap after the first pass's open (the hook runs before every pass re-open):
            // the second pass would re-open the name and find a FIFO instead.
            let mut n = 0u32;
            let old = set_pass_hook(Some(Box::new(move || {
                n += 1;
                if n == 1 {
                    let _ = std::fs::rename(t, t_old);
                    let _ = std::process::Command::new("mkfifo").arg(t).status();
                }
            })));

            // The watchdog: if the run is still going 10 s in, the FIFO open blocked.
            let timed_out = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let (tx, rx) = std::sync::mpsc::channel::<()>();
            let wd_flag = timed_out.clone();
            let wd_path = std::path::Path::new(t).to_path_buf();
            let watchdog = std::thread::spawn(move || {
                if rx.recv_timeout(std::time::Duration::from_secs(10)).is_ok() {
                    return; // the run finished in time: nothing to unblock
                }
                wd_flag.store(true, std::sync::atomic::Ordering::Relaxed);
                // Opening a FIFO read-side never blocks: it lets the blocked open_write
                // through, so the test fails cleanly instead of hanging.
                if std::fs::OpenOptions::new()
                    .read(true)
                    .open(&wd_path)
                    .is_ok()
                {
                    std::thread::sleep(std::time::Duration::from_millis(500));
                }
            });

            let out = gvnix_applet_api::testing::run::<crate::Shred>(
                &["-n", "3", "-x", "-s", "4", t],
                b"",
            );
            let _ = tx.send(());
            let _ = watchdog.join();
            set_pass_hook(old);

            assert!(
                !timed_out.load(std::sync::atomic::Ordering::Relaxed),
                "the run blocked on the FIFO open (no pre-open stat check)"
            );
            assert_eq!(
                out.code,
                1,
                "stderr: {}",
                String::from_utf8_lossy(&out.stderr)
            );
            let err = String::from_utf8_lossy(&out.stderr);
            assert!(
                err.contains("shred: shred_fifo_t: file changed during the run"),
                "stderr was: {err}"
            );
            // The FIFO kept its type (nothing was written into it) and the moved file kept
            // every byte.
            use std::os::unix::fs::FileTypeExt;
            let m = std::fs::symlink_metadata(t).unwrap();
            assert!(m.file_type().is_fifo(), "the name should still be a FIFO");
            assert_eq!(std::fs::read(t_old).unwrap(), b"target file");
            let _ = std::fs::remove_file(t);
            let _ = std::fs::remove_file(t_old);
        }
    }

    /// `-u` removes the file after overwriting it.
    #[test]
    fn smoke_remove_unlinks() {
        let path = "shred_smoke_remove";
        std::fs::write(path, b"delete me").unwrap();
        let out = gvnix_applet_api::testing::run::<crate::Shred>(&["-u", path], b"");
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            !std::path::Path::new(path).exists(),
            "the file should be gone"
        );
    }
}
