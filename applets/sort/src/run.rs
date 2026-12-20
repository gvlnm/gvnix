//! `sort`: read every input, sort (spilling sorted runs to unnamed temporary files when the
//! buffer is full), merge, write. `-m` merges the inputs as they are; `-c`/`-C` check.

use crate::args::{Check, SortArgs};
use crate::cmp::{self, Cmp, Numeric};
use crate::engine::{self, Dest, Fatal, Reader, RunReader, Sink, SortedRun, TmpDirs, TmpFile};
use gvnix_applet_api::WriteHandle;
use gvnix_applet_api::prelude::*;
use std::cmp::Ordering;
use std::io::{self, Read};

/// The default buffer budget (no `-S`): GNU sizes its buffer from the input and the
/// machine's memory; gvnix caps that at a fixed size so that a pipeline's memory stays
/// bounded (NOTES.md).
pub const DEFAULT_BUDGET: u64 = 32 << 20;

/// GNU's minimum (`nmerge * MIN_MERGE_BUFFER_SIZE`, its line struct being 32 bytes).
fn min_budget(nmerge: usize) -> u64 {
    (nmerge as u64).saturating_mul(34)
}

pub fn run(a: &SortArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    match go(a, ctx, io) {
        Ok(st) => Ok(st),
        Err(f) => Ok(report(f, io)),
    }
}

/// Reports a fatal error the way GNU does (one diagnostic, status 2).
pub fn report(f: Fatal, io: &mut StageIo) -> Status {
    match f {
        Fatal::Stop => Status::OK,
        Fatal::Pipe => Status::code(141),
        Fatal::Cancelled => Status::cancelled(),
        Fatal::Die { what, file, err } => {
            let msg = format!(
                "{what}: {}: {}",
                quote_name(&file, QuoteStyle::ShellEscape),
                error_text(&err)
            );
            let _ = io.err_record(ErrRecord::new("sort", msg).path(Path::new(&file)).io(&err));
            Status::code(2)
        }
        Fatal::Write { file, err, small } => {
            let msg = format!(
                "{}: {}: {}\nsort: write error",
                if small {
                    "fflush failed"
                } else {
                    "write failed"
                },
                quote_name(&file, QuoteStyle::ShellEscape),
                error_text(&err)
            );
            let _ = io.err_record(ErrRecord::new("sort", msg).io(&err));
            Status::code(2)
        }
        Fatal::Msg(m, e) => {
            let r = match &e {
                Some(e) => ErrRecord::new("sort", format!("{m}: {}", error_text(e))).io(e),
                None => ErrRecord::new("sort", m),
            };
            let _ = io.err_record(r);
            Status::code(2)
        }
    }
}

pub fn env_string(ctx: &RunCtx, k: &str) -> Option<String> {
    ctx.env(k).map(|v| v.to_string_lossy().into_owned()) // lint: allow(lossy) locale names
}

/// An operand that could not be opened: GNU's `open failed: FILE: …`.
fn open_failed(e: &OperandError) -> Fatal {
    Fatal::Die {
        what: "open failed",
        file: e.path().as_os_str().to_os_string(),
        err: copy_err(e.io()),
    }
}

fn copy_err(e: &io::Error) -> io::Error {
    match e.raw_os_error() {
        Some(n) => io::Error::from_raw_os_error(n),
        None => io::Error::new(e.kind(), e.to_string()),
    }
}

/// Reads `--files0-from`'s list (GNU `readtokens0`), with GNU's checks.
fn read_files0(ctx: &RunCtx, io: &mut StageIo, f: &OsStr) -> Result<Vec<OsString>, Fatal> {
    let mut data = Vec::new();
    // GNU reports no errno here
    let read_err = |_: io::Error| {
        Fatal::Msg(
            format!(
                "cannot read file names from {}",
                quote_name(f, QuoteStyle::ShellEscapeAlways)
            ),
            None,
        )
    };
    if f == "-" {
        let mut it = io.input(0).chunks();
        while let Some(c) = it.next_chunk() {
            data.extend_from_slice(c.map_err(read_err)?);
        }
    } else {
        let mut h = ctx.fs().open_read(Path::new(f)).map_err(|e| Fatal::Die {
            what: "open failed",
            file: f.to_os_string(),
            err: e,
        })?;
        h.read_to_end(&mut data).map_err(read_err)?;
    }
    let mut names: Vec<&[u8]> = data.split(|&c| c == 0).collect();
    if data.last() == Some(&0) || data.is_empty() {
        names.pop();
    }
    if names.is_empty() {
        return Err(Fatal::Msg(
            format!(
                "no input from {}",
                quote_name(f, QuoteStyle::ShellEscapeAlways)
            ),
            None,
        ));
    }
    let mut out = Vec::with_capacity(names.len());
    for (i, n) in names.iter().enumerate() {
        if *n == b"-" {
            return Err(Fatal::Msg(
                format!(
                    "when reading file names from stdin, no file name of {} allowed",
                    quote_name(OsStr::new("-"), QuoteStyle::ShellEscapeAlways)
                ),
                None,
            ));
        }
        if n.is_empty() {
            return Err(Fatal::Msg(
                format!(
                    "{}:{}: invalid zero-length file name",
                    quote_name(f, QuoteStyle::ShellEscape),
                    i + 1
                ),
                None,
            ));
        }
        out.push(crate::platform::os_from_bytes(n.to_vec()));
    }
    Ok(out)
}

/// `/proc/meminfo`'s total, for `-S N%` (1 GiB when it cannot be read).
fn physmem(ctx: &RunCtx) -> u64 {
    let mut s = String::new();
    if let Ok(mut h) = ctx.fs().open_read(Path::new("/proc/meminfo"))
        && h.read_to_string(&mut s).is_ok()
        && let Some(l) = s.lines().find(|l| l.starts_with("MemTotal:"))
        && let Some(kb) = l
            .split_whitespace()
            .nth(1)
            .and_then(|v| v.parse::<u64>().ok())
    {
        return kb.saturating_mul(1024);
    }
    1 << 30
}

/// The buffer budget in bytes (lines' bytes plus their bookkeeping).
pub fn budget(a: &SortArgs, ctx: &RunCtx) -> u64 {
    let mut b = a.buffer_bytes;
    if let Some(p) = a.buffer_percent {
        let m = (physmem(ctx) as f64 * p as f64 / 100.0) as u64;
        b = Some(b.map_or(m, |x| x.max(m)));
    }
    match b {
        Some(n) => n.max(min_budget(a.nmerge)),
        None => DEFAULT_BUDGET,
    }
}

/// 16 bytes for `-R`: from `--random-source`, else the run's generator (`--seed`).
fn random_salt(
    a: &SortArgs,
    ctx: &RunCtx,
    io: &mut StageIo,
    utf8: bool,
) -> Result<[u8; 16], Fatal> {
    let mut salt = [0u8; 16];
    match &a.random_source {
        Some(f) => {
            let mut got = Vec::with_capacity(16);
            let read_failed = |e: io::Error| Fatal::Die {
                what: "read failed",
                file: f.clone(),
                err: e,
            };
            if f == "-" {
                let mut it = io.input(0).chunks();
                while got.len() < 16 {
                    match it.next_chunk_max(16 - got.len()) {
                        Some(Ok(c)) => got.extend_from_slice(c),
                        Some(Err(e)) => return Err(read_failed(e)),
                        None => break,
                    }
                }
            } else {
                let h = ctx.fs().open_read(Path::new(f)).map_err(|e| Fatal::Die {
                    what: "open failed",
                    file: f.clone(),
                    err: e,
                })?;
                h.take(16).read_to_end(&mut got).map_err(read_failed)?;
            }
            if got.len() < 16 {
                return Err(Fatal::Msg(
                    format!(
                        "{}: end of file",
                        crate::keys::quote_l(&f.to_string_lossy(), utf8) // lint: allow(lossy) a name in a message
                    ),
                    None,
                ));
            }
            salt.copy_from_slice(&got[..16]);
        }
        None => {
            let r = ctx.rng();
            for c in salt.chunks_mut(8) {
                c.copy_from_slice(&r.next_u64().to_le_bytes());
            }
        }
    }
    Ok(salt)
}

/// GNU's `check_inputs`: every named input must be readable before anything is read.
fn check_inputs(ctx: &RunCtx, files: &[OsString]) -> Result<(), Fatal> {
    for f in files {
        if f == "-" {
            continue;
        }
        let p = Path::new(f);
        let die = |e| Fatal::Die {
            what: "cannot read",
            file: f.clone(),
            err: e,
        };
        let m = ctx.fs().metadata(p, true).map_err(die)?;
        // opening a FIFO would wait for a writer; access(2) does not
        if matches!(m.kind, FileKind::File | FileKind::Dir) {
            ctx.fs().open_read(p).map_err(die)?;
        }
    }
    Ok(())
}

/// What a run needs to know about the locale.
pub struct Locale {
    /// GNU's `setlocale` would fail (`--debug`: "failed to set locale").
    pub failed: bool,
    pub collate_name: String,
    /// `LC_CTYPE` is UTF-8.
    pub utf8: bool,
    pub hard: bool,
    pub num: Numeric,
}

pub fn locale(ctx: &RunCtx) -> Locale {
    let env = |k: &str| env_string(ctx, k);
    let failed = [
        "LC_COLLATE",
        "LC_CTYPE",
        "LC_NUMERIC",
        "LC_TIME",
        "LC_MESSAGES",
    ]
    .iter()
    .any(|c| !cmp::plausible_locale(&cmp::locale_of(&env, c)));
    let collate_name = cmp::effective_locale(&env, "LC_COLLATE");
    Locale {
        failed,
        hard: cmp::is_hard(&collate_name),
        num: Numeric::for_locale(&cmp::effective_locale(&env, "LC_NUMERIC")),
        utf8: crate::keys::is_utf8(&cmp::effective_locale(&env, "LC_CTYPE")),
        collate_name,
    }
}

fn go(a: &SortArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, Fatal> {
    // GNU checks every `-k KEYDEF` inside its option loop (sort.c:4514-4561,
    // `parse_field_count` at :4518), before the `--files0-from` list is read (:4663)
    // and before any file is opened. A KEYDEF that is a field name is this applet's
    // rows extension, and only the edge says whether it is a field of a schema, so
    // `args` defers that one check to here (NOTES.md, "Option errors in GNU's order").
    if a.named_keys() && crate::rows::reads_text(a, io) {
        return Err(Fatal::Msg(
            crate::rows::gnu_key_error(&crate::rows::first_key_name(a), locale(ctx).utf8),
            None,
        ));
    }
    let files: Vec<OsString> = match &a.files0_from {
        Some(f) => read_files0(ctx, io, f)?,
        None => a.files.clone(),
    };
    if let Some(m) = &a.deferred {
        return Err(Fatal::Msg(m.clone(), None));
    }
    // GNU checks --batch-size against RLIMIT_NOFILE (less stdin, stdout, stderr)
    if let (Some(arg), Some((soft, _))) = (&a.nmerge_arg, fd_room(ctx)) {
        let max = soft.saturating_sub(3);
        if a.nmerge as u64 > max {
            let q = |s: &str| crate::keys::quote_l(s, locale(ctx).utf8);
            return Err(Fatal::Msg(
                format!(
                    "--batch-size argument {} too large\nsort: maximum --batch-size argument with current rlimit is {max}",
                    q(arg)
                ),
                None,
            ));
        }
    }
    if a.named_keys() {
        return crate::rows::run_rows(a, ctx, io);
    }
    let loc = locale(ctx);
    if a.debug {
        if loc.failed {
            let _ = io.err().line(b"sort: failed to set locale");
        }
        for w in crate::debug::warnings(a, &loc.collate_name, loc.hard, loc.num, loc.utf8) {
            let _ = io.err().line(format!("sort: {w}").as_bytes());
        }
        let _ = io.err().flush();
    }
    let salt = if a.need_random {
        Some(random_salt(a, ctx, io, loc.utf8)?)
    } else {
        None
    };
    let cmp = Cmp::from_args(a, |k| env_string(ctx, k), salt);

    let files: Vec<OsString> = if files.is_empty() {
        vec![OsString::from("-")]
    } else {
        files
    };
    if let Some(mode) = a.check {
        return check(a, &cmp, ctx, io, &files[0], mode);
    }

    check_inputs(ctx, &files)?;
    // GNU's `check_output`: the output file is opened (created, not truncated) first
    let out_file = match &a.outfile {
        Some(o) => {
            let opts = WriteOpts {
                create: true,
                mode: Some(0o666),
                ..WriteOpts::default()
            };
            let h = ctx
                .fs()
                .open_write(Path::new(o), opts)
                .map_err(|e| Fatal::Die {
                    what: "open failed",
                    file: o.clone(),
                    err: e,
                })?;
            Some((h, o.clone()))
        }
        None => None,
    };
    let tmp_dirs: Vec<PathBuf> = if a.tmp_dirs.is_empty() {
        vec![ctx.tmp_dir().to_path_buf()]
    } else {
        a.tmp_dirs.iter().map(PathBuf::from).collect()
    };
    let mut tmp = TmpDirs::new(tmp_dirs);
    let budget = usize::try_from(budget(a, ctx)).unwrap_or(usize::MAX);
    let job = Job {
        a,
        cmp: &cmp,
        ctx,
        tmp: &mut tmp,
    };
    if a.merge {
        job.merge_inputs(io, &files, out_file)?;
    } else {
        job.sort_inputs(io, &files, out_file, budget)?;
    }
    Ok(io.status())
}

/// The output: stdout, or `-o FILE` truncated now (all input that could be overwritten
/// has been read or copied by then).
fn open_dest(
    io: &mut StageIo,
    out_file: Option<(WriteHandle, OsString)>,
) -> Result<Dest<'_>, Fatal> {
    match out_file {
        None => Ok(Dest::Stdout(io)),
        Some((h, name)) => {
            if let Err(e) = h.set_len(0)
                && h.metadata().is_ok_and(|m| m.kind == FileKind::File)
            {
                return Err(Fatal::Msg(
                    format!(
                        "{}: error truncating",
                        quote_name(&name, QuoteStyle::ShellEscape)
                    ),
                    Some(e),
                ));
            }
            Ok(Dest::File(h, name))
        }
    }
}

struct Job<'j> {
    a: &'j SortArgs,
    cmp: &'j Cmp,
    ctx: &'j RunCtx,
    tmp: &'j mut TmpDirs,
}

/// A reader over an opened input operand (for `-m`).
struct OpRead {
    op: Operand,
}

impl Read for OpRead {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let mut it = self.op.input.chunks();
        match it.next_chunk_max(out.len()) {
            None => Ok(0),
            Some(Err(e)) => Err(e),
            Some(Ok(c)) => {
                out[..c.len()].copy_from_slice(c);
                Ok(c.len())
            }
        }
    }
}

/// An input of `-m`: an operand, or a temporary run (a copy of an input that is also the
/// output, or the merge of a batch). Neither holds a descriptor while it waits.
enum MergeIn {
    Name(OsString),
    Copied(TmpFile),
}

impl Job<'_> {
    fn debug(&self) -> Option<&Cmp> {
        (self.a.debug && self.a.outfile.is_none()).then_some(self.cmp)
    }

    fn sort_inputs(
        self,
        io: &mut StageIo,
        files: &[OsString],
        out_file: Option<(WriteHandle, OsString)>,
        budget: usize,
    ) -> Result<(), Fatal> {
        let Job { a, cmp, ctx, tmp } = self;
        let eol = a.eol;
        let mut store = crate::store::pick_store(a, ctx, cmp, tmp, files, budget);
        let mut carry: Vec<u8> = Vec::new();
        for op in io.open_operands(ctx, files) {
            if ctx.cancelled() {
                return Err(Fatal::Cancelled);
            }
            let mut op = op.map_err(|e| open_failed(&e))?;
            loop {
                let mut it = op.input.chunks();
                let chunk = match it.next_chunk() {
                    None => break,
                    Some(Ok(c)) => c,
                    Some(Err(e)) => {
                        return Err(Fatal::Die {
                            what: "read failed",
                            file: op.name.clone(),
                            err: e,
                        });
                    }
                };
                let mut s = chunk;
                while let Some(i) = memchr::memchr(eol, s) {
                    if carry.is_empty() {
                        store.push(&s[..i])?;
                    } else {
                        carry.extend_from_slice(&s[..i]);
                        store.push(&carry)?;
                        carry.clear();
                    }
                    s = &s[i + 1..];
                }
                carry.extend_from_slice(s);
                if ctx.cancelled() {
                    return Err(Fatal::Cancelled);
                }
            }
            // a file's last line ends there, terminated or not
            if !carry.is_empty() {
                store.push(&carry)?;
                carry.clear();
            }
        }
        drop(carry);
        let mut sorted = store.finish()?;
        let debug = (a.debug && a.outfile.is_none()).then_some(cmp);
        let dest = open_dest(io, out_file)?;
        let mut sink = Sink::new(dest, eol, debug);
        engine::drain(&mut *sorted, cmp, &mut sink, ctx)?;
        sink.finish()?;
        Ok(())
    }

    /// `-m`: merge the inputs as they are (GNU `merge`), at most `--batch-size` at a time,
    /// and no more than the free file descriptors allow (inputs are opened a batch at a
    /// time). An input that is also the output is copied to a temporary file first.
    fn merge_inputs(
        self,
        io: &mut StageIo,
        files: &[OsString],
        out_file: Option<(WriteHandle, OsString)>,
    ) -> Result<(), Fatal> {
        let debug = self.debug().is_some();
        let Job { a, cmp, ctx, tmp } = self;
        let eol = a.eol;
        let out_id = match &out_file {
            Some((h, _)) => h.metadata().ok().and_then(|m| m.identity()),
            None => io.out().target_meta().and_then(FileMeta::identity),
        };
        let mut ins: Vec<MergeIn> = Vec::new();
        for f in files {
            let stdin = f == "-";
            let meta = if stdin {
                io.input(0).meta()
            } else {
                ctx.fs().metadata(Path::new(f), true).ok()
            };
            let same = a.outfile.as_ref().is_some_and(|o| o == f && !stdin)
                || (out_id.is_some()
                    && meta.as_ref().and_then(FileMeta::identity) == out_id
                    && meta.as_ref().is_some_and(|m| m.kind == FileKind::File));
            if !same {
                ins.push(MergeIn::Name(f.clone()));
                continue;
            }
            // GNU's `avoid_trashing_input`: copy it before the output is truncated
            let mut t = tmp.create(ctx)?;
            let w = t.writer()?;
            let mut src = open_input(io, ctx, f, eol)?;
            engine::write_run(
                &mut *src,
                cmp,
                false,
                w,
                t.name.clone().into_os_string(),
                ctx,
            )?;
            ins.push(MergeIn::Copied(t));
        }
        // fan-in: `--batch-size`, lowered to what the open-file limit allows for runs
        // that wait in levels (see `merge_batch`). The operands are still taken in the
        // order they were named — a merge never opens one before those before it have
        // been merged — but a merge of `k` of them writes a run that holds a descriptor
        // while it waits, so what stays bounded is the levels' count, not one batch's.
        let k = merge_batch(a.nmerge, ins.len() as u64, ctx);
        let mut merge = |batch: Vec<MergeIn>| -> Result<MergeIn, Fatal> {
            Ok(MergeIn::Copied(merge_ins(batch, io, cmp, tmp, ctx, eol)?))
        };
        let mut levels = engine::Levels::new(k);
        for i in ins {
            levels.push(i, &mut merge)?;
        }
        let srcs = open_ins(
            engine::reduce_batches(levels.into_runs(), k, &mut merge)?,
            io,
            ctx,
            eol,
        )?;
        let mut m = engine::Merger::new(srcs, cmp);
        let dest = open_dest(io, out_file)?;
        let mut sink = Sink::new(dest, eol, debug.then_some(cmp));
        engine::drain(&mut m, cmp, &mut sink, ctx)?;
        sink.finish()?;
        Ok(())
    }
}

/// Opens one input operand as a line source.
fn open_input(
    io: &mut StageIo,
    ctx: &RunCtx,
    f: &OsString,
    eol: u8,
) -> Result<Box<dyn SortedRun>, Fatal> {
    match io.open_operands(ctx, std::slice::from_ref(f)).next() {
        Some(Ok(op)) => {
            let name = op.name.clone();
            Ok(Box::new(Reader::new(OpRead { op }, name, eol)?))
        }
        Some(Err(e)) => Err(open_failed(&e)),
        None => Err(Fatal::Cancelled),
    }
}

fn open_ins(
    ins: Vec<MergeIn>,
    io: &mut StageIo,
    ctx: &RunCtx,
    eol: u8,
) -> Result<Vec<Box<dyn SortedRun>>, Fatal> {
    let mut v: Vec<Box<dyn SortedRun>> = Vec::with_capacity(ins.len());
    for i in ins {
        v.push(match i {
            MergeIn::Name(f) => open_input(io, ctx, &f, eol)?,
            MergeIn::Copied(mut t) => {
                let name = t.name.clone().into_os_string(); // the name stays: `Drop`
                Box::new(RunReader::new(t.reader()?, name)?)
            }
        });
    }
    Ok(v)
}

/// Merges a batch of inputs into a temporary run.
fn merge_ins(
    batch: Vec<MergeIn>,
    io: &mut StageIo,
    cmp: &Cmp,
    tmp: &mut TmpDirs,
    ctx: &RunCtx,
    eol: u8,
) -> Result<TmpFile, Fatal> {
    let srcs = open_ins(batch, io, ctx, eol)?;
    let mut t = tmp.create(ctx)?;
    let w = t.writer()?;
    let mut m = engine::Merger::new(srcs, cmp);
    engine::write_run(&mut m, cmp, false, w, t.name.clone().into_os_string(), ctx)?;
    Ok(t)
}

/// The descriptor soft limit and the descriptors open now (Linux `/proc/self`), if known.
pub fn fd_room(ctx: &RunCtx) -> Option<(u64, u64)> {
    let mut s = String::new();
    let mut h = ctx.fs().open_read(Path::new("/proc/self/limits")).ok()?;
    h.read_to_string(&mut s).ok()?;
    drop(h);
    let soft = s
        .lines()
        .find(|l| l.starts_with("Max open files"))?
        .split_whitespace()
        .nth(3)?
        .parse::<u64>()
        .ok()?;
    let open = ctx.fs().read_dir(Path::new("/proc/self/fd")).ok()?.count() as u64;
    // the listing itself held one
    Some((soft, open.saturating_sub(1)))
}

/// The largest merge batch the open-file limit allows.
///
/// `--batch-size` is the wish and the limit the ceiling. An `--batch-size` above the
/// limit is refused earlier, as GNU's `specify_nmerge` does (sort.c:1344-1376, see
/// `run`'s check); this covers the default 16 and any limit that drops below it, as
/// GNU's `merge` caps its batches ("in the case that nmerge is bogus, increment by the
/// maximum number of file descriptors allowed", sort.c:3890-3900, and `open_input_files`
/// :2986 opens only what it can).
///
/// It is no longer `nmerge` alone that has to fit. A run is unnamed from the moment it is
/// created and so holds a descriptor until it is merged (see [`engine::TmpFile`]), and
/// the runs wait in levels ([`engine::Levels`]): a level can hold `k-1` runs while the
/// level above is being merged, so a sort whose cascade reaches `levels` levels has at
/// most [`engine::runs_open_bound`] of them open at once. That sum is what has to fit
/// the descriptors that are free — and `runs`, the number of runs the sort is expected to
/// make, is where the level count comes from ([`engine::levels_for`], which
/// over-estimates: that only lowers the batch, and the output does not depend on it).
/// Never below 2: a merge of one run would make no progress.
pub fn merge_batch(nmerge: usize, runs: u64, ctx: &RunCtx) -> usize {
    let (soft, open) = match fd_room(ctx) {
        Some(v) => v,
        None => return nmerge,
    };
    let (soft, open) = (
        usize::try_from(soft).unwrap_or(usize::MAX),
        usize::try_from(open).unwrap_or(usize::MAX),
    );
    // what the limit leaves for runs: `open` is read from /proc/self/fd and covers the
    // core's own descriptors, and three more are ours while a sort runs — the input being
    // read, the output being written, and the writer of the run being made
    let room = soft.saturating_sub(open.saturating_add(3));
    if room < 2 || nmerge < 2 {
        return 2;
    }
    let fits = |k: usize| engine::runs_open_bound(k, engine::levels_for(k, runs)) <= room;
    let (mut lo, mut hi, mut best) = (2usize, nmerge.min(room), 2usize);
    while lo <= hi {
        let mid = lo + (hi - lo) / 2;
        if fits(mid) {
            best = mid;
            lo = mid.saturating_add(1);
        } else {
            hi = mid - 1;
        }
    }
    best
}

/// `-c`/`-C`: is the input sorted? GNU: `sort: FILE:N: disorder: LINE`, status 1.
fn check(
    a: &SortArgs,
    cmp: &Cmp,
    ctx: &RunCtx,
    io: &mut StageIo,
    file: &OsString,
    mode: Check,
) -> Result<Status, Fatal> {
    let eol = a.eol;
    let mut op = match io.open_operands(ctx, std::slice::from_ref(file)).next() {
        Some(Ok(op)) => op,
        Some(Err(e)) => return Err(open_failed(&e)),
        None => return Ok(Status::OK),
    };
    let mut prev: Vec<u8> = Vec::new();
    let mut have_prev = false;
    let mut n: u64 = 0;
    let disorder = |o: Ordering| {
        if a.unique {
            o != Ordering::Less
        } else {
            o == Ordering::Greater
        }
    };
    let mut found: Option<Vec<u8>> = None;
    {
        let mut lines = op.input.lines(eol);
        while let Some(l) = lines.next_line() {
            let l = l.map_err(|e| Fatal::Die {
                what: "read failed",
                file: file.clone(),
                err: e,
            })?;
            n += 1;
            if have_prev && disorder(cmp.compare(&prev, l)) {
                found = Some(l.to_vec());
                break;
            }
            prev.clear();
            prev.extend_from_slice(l);
            have_prev = true;
            if n % 65536 == 0 && ctx.cancelled() {
                return Err(Fatal::Cancelled);
            }
        }
    }
    let Some(line) = found else {
        return Ok(Status::OK);
    };
    if mode == Check::Diagnose {
        let mut m = b"sort: ".to_vec();
        m.extend_from_slice(file.as_encoded_bytes());
        m.extend_from_slice(format!(":{n}: disorder: ").as_bytes());
        m.extend_from_slice(&line);
        m.push(eol);
        let _ = io.out().flush();
        let _ = io.err().bytes(&m);
        let _ = io.err().flush();
    }
    Ok(Status::code(1))
}

#[cfg(test)]
mod tests {
    use crate::Sort;
    use gvnix_applet_api::testing::{RunOutput, run_env};

    /// A test's scratch directory, removed when the test ends: the gate reports what
    /// tests leave in TMPDIR, and this applet must not be named there (same shape
    /// as `struct Scratch` in applets/rm/src/run.rs).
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
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// A fresh directory for one test's files (removed by the `Scratch` guard).
    fn dir(name: &str) -> Scratch {
        let d = std::env::temp_dir().join(format!("gvnix-sort-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).expect("mkdir");
        Scratch(d)
    }

    fn file(d: &std::path::Path, name: &str, data: &[u8]) -> String {
        let p = d.join(name);
        std::fs::write(&p, data).expect("write");
        p.to_string_lossy().into_owned()
    }

    fn run(args: &[&str], stdin: &[u8]) -> RunOutput {
        run_env::<Sort>(args, stdin, &[("LC_ALL", "C.UTF-8")])
    }

    fn out(o: &RunOutput) -> String {
        String::from_utf8_lossy(&o.stdout).into_owned()
    }

    fn err(o: &RunOutput) -> String {
        String::from_utf8_lossy(&o.stderr).into_owned()
    }

    #[test]
    fn files_output_and_inplace() {
        let d = dir("files");
        let a = file(&d, "a", b"c\na");
        let b = file(&d, "b", b"b\n");
        let o = run(&[&a, &b, "-"], b"d\n");
        assert_eq!(out(&o), "a\nb\nc\nd\n");
        let o = run(&["-o", &a, &a, &b], b"");
        assert_eq!(o.code, 0, "{}", err(&o));
        assert_eq!(std::fs::read(&a).unwrap(), b"a\nb\nc\n");
        let o = run(&["-m", "-o", &a, &a, &b], b"");
        assert_eq!(o.code, 0, "{}", err(&o));
        assert_eq!(std::fs::read(&a).unwrap(), b"a\nb\nb\nc\n");
        let bad = d.join("nodir/x").to_string_lossy().into_owned();
        let o = run(&["-o", &bad, &b], b"");
        assert_eq!(o.code, 2);
        assert!(err(&o).contains("open failed"), "{}", err(&o));
    }

    #[test]
    fn errors_are_fatal_and_first() {
        let d = dir("errors");
        let a = file(&d, "a", b"x\n");
        let o = run(&[&a, &d.join("nope").to_string_lossy()], b"");
        assert_eq!((o.code, out(&o)), (2, String::new()));
        assert!(err(&o).contains("cannot read: "), "{}", err(&o));
        let o = run(&[&a, &d.to_string_lossy()], b"");
        assert_eq!(o.code, 2);
        assert!(err(&o).contains("read failed: "), "{}", err(&o));
        let o = run(&["-m", &d.join("nope").to_string_lossy()], b"");
        assert_eq!(o.code, 2);
        let o = run(&["-c", &d.join("nope").to_string_lossy()], b"");
        assert!(err(&o).contains("open failed: "), "{}", err(&o));
        let o = run(&["-k", "size"], b"a\n");
        assert_eq!(o.code, 2);
        assert!(err(&o).contains("invalid number at field start"));
    }

    #[test]
    fn the_keydef_check_precedes_every_read() {
        // GNU parses every `-k KEYDEF` inside its option loop (sort.c:4514-4561,
        // `parse_field_count` :4518): before `--files0-from`'s list (:4663) and before
        // any file is opened. parse() cannot make that check for a KEYDEF that is
        // a field name (the rows extension), so `run` makes it first, as
        // rows::reads_text describes.
        let d = dir("keydef-first");
        let list = d.join("names.0");
        std::fs::write(&list, b"nope\0").expect("write");
        let o = run(
            &["-k", "nope", "--files0-from", &list.to_string_lossy()],
            b"a\n",
        );
        assert_eq!(o.code, 2);
        assert!(
            err(&o).contains("invalid number at field start"),
            "the KEYDEF error, not the file: {}",
            err(&o)
        );
        // the same with an operand: the name is not a field of any schema
        let a = file(&d, "a", b"a\n");
        let o = run(&["-k", "nope", &a], b"");
        assert!(
            err(&o).contains("invalid number at field start"),
            "{}",
            err(&o)
        );
    }

    #[test]
    fn check_modes() {
        assert_eq!(run(&["-c"], b"a\nb\n").code, 0);
        let o = run(&["-c"], b"b\na\n");
        assert_eq!(
            (o.code, err(&o)),
            (1, "sort: -:2: disorder: a\n".to_string())
        );
        let o = run(&["-C"], b"b\na\n");
        assert_eq!((o.code, err(&o)), (1, String::new()));
        assert_eq!(run(&["-cu"], b"a\na\n").code, 1);
        let o = run(&["-cz"], b"b\0a\0");
        assert_eq!(o.stderr, b"sort: -:2: disorder: a\0");
    }

    #[test]
    fn merge_modes() {
        let d = dir("merge");
        let mut names = Vec::new();
        for i in 0..5 {
            names.push(file(
                &d,
                &format!("m{i}"),
                format!("{i}\n{}\n", i + 5).as_bytes(),
            ));
        }
        let mut args: Vec<&str> = vec!["-m", "--batch-size=2"];
        args.extend(names.iter().map(String::as_str));
        let o = run(&args, b"");
        assert_eq!(out(&o), "0\n1\n2\n3\n4\n5\n6\n7\n8\n9\n");
        let o = run(&["-m", "-u", &names[0], &names[0]], b"");
        assert_eq!(out(&o), "0\n5\n");
        let o = run(&["-m", "--debug", &names[0]], b"");
        assert!(out(&o).contains("_\n"));
    }

    #[test]
    fn spills_and_merges() {
        let mut input = Vec::new();
        for i in (0..20000).rev() {
            input.extend_from_slice(format!("{i:05} x\n").as_bytes());
        }
        let d = dir("spill");
        let t = d.to_string_lossy().into_owned();
        let o = run(&["-S", "16K", "-T", &t, "--batch-size=3"], &input);
        assert_eq!(o.code, 0, "{}", err(&o));
        assert!(out(&o).starts_with("00000 x\n00001 x\n"));
        assert_eq!(o.stdout.len(), input.len());
        let o = run(&["-S", "16K", "-u", "-k2,2"], &input);
        assert_eq!(out(&o), "19999 x\n");
        let o = run(
            &["-S", "1K", "-T", &d.join("nodir").to_string_lossy()],
            &input,
        );
        assert_eq!(o.code, 2);
        assert!(
            err(&o).contains("cannot create temporary file in"),
            "{}",
            err(&o)
        );
        let o = run(&["-S", "1%", "-n"], b"10\n9\n");
        assert_eq!(out(&o), "9\n10\n");
    }

    #[test]
    fn files0_from() {
        let d = dir("files0");
        let a = file(&d, "a", b"b\na\n");
        let mut list = a.clone().into_bytes();
        list.push(0);
        let l = file(&d, "list", &list);
        assert_eq!(out(&run(&["--files0-from", &l], b"")), "a\nb\n");
        assert_eq!(out(&run(&["--files0-from=-"], &list)), "a\nb\n");
        let l = file(&d, "dash", b"-\0");
        assert!(err(&run(&["--files0-from", &l], b"")).contains("no file name of '-' allowed"));
        let l = file(&d, "empty-name", b"a\0\0");
        assert!(
            err(&run(&["--files0-from", &l], b"")).contains(":2: invalid zero-length file name")
        );
        let l = file(&d, "empty", b"");
        assert!(err(&run(&["--files0-from", &l], b"")).contains("no input from"));
        let o = run(&["--files0-from", &d.join("nope").to_string_lossy()], b"");
        assert!(err(&o).contains("open failed"));
        let o = run(&["--files0-from", &d.to_string_lossy()], b"");
        assert!(
            err(&o).contains("cannot read file names from"),
            "{}",
            err(&o)
        );
        let l = file(&d, "deferred", &list);
        let o = run(&["--files0-from", &l, "-gn"], b"");
        assert_eq!(err(&o), "sort: options '-gn' are incompatible\n");
    }

    #[test]
    fn random_sources() {
        let d = dir("random");
        let r = file(&d, "r", b"0123456789abcdefXYZ");
        let a = run(&["-R", "--random-source", &r], b"a\nb\nc\na\n");
        let b = run(&["-R", "--random-source", &r], b"a\nb\nc\na\n");
        assert_eq!(a.stdout, b.stdout);
        let s = file(&d, "short", b"abc");
        let o = run(&["-R", "--random-source", &s], b"a\n");
        assert!(err(&o).contains("end of file"), "{}", err(&o));
        let o = run(
            &["-R", "--random-source", &d.join("nope").to_string_lossy()],
            b"a\n",
        );
        assert!(err(&o).contains("open failed"));
        let o = run(&["-R", "--random-source=-"], b"0123456789abcdef");
        assert_eq!(o.code, 0);
        let seeded = |s: &str| {
            run_env::<Sort>(
                &["-R"],
                b"a\nb\nc\nd\ne\n",
                &[("LC_ALL", "C"), ("GVNIX_SEED", s)],
            )
            .stdout
        };
        assert_eq!(seeded("3"), seeded("3"));
    }

    #[test]
    fn debug_output_and_locale_warnings() {
        let o = run(&["--debug", "-k2n"], b"a 1\n");
        assert!(err(&o).contains("sorting rules"));
        assert!(out(&o).contains("^ no match") || out(&o).contains('_'));
        let o = run_env::<Sort>(&["--debug"], b"x\n", &[("LC_ALL", "not-a-locale")]);
        assert!(
            err(&o).starts_with("sort: failed to set locale\n"),
            "{}",
            err(&o)
        );
    }
}
