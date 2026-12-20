//! The run: read every input, count what the flags asked for, report each input and then
//! the total — in the order and with the messages of GNU (`src/wc.c`'s `main`).
//!
//! Three phases, because GNU does them in this order:
//!
//! 1. the inputs are listed: the operands, or the names from a `--files0-from` list (a list
//!    in a small regular file is read whole first, as GNU's `readtokens0` does, so that its
//!    names are known before anything is counted);
//! 2. the column width is computed from the *sizes* of those inputs — `stat`/`fstat`, before
//!    a byte is read (`upstream::wc::compute_number_width`, spec card §7.2);
//! 3. each input is counted and its row emitted. Errors go where GNU's go: a name that will
//!    not open is reported instead of a row; an input that fails while being read is
//!    reported and then counted for what was read, as GNU does (measured with
//!    `wc a-directory`, which prints its error and then a row of zeros).
//!
//! A `WHERE` term that reads only `file` is tested between the second and the third phase
//! (predicate pushdown, 04 §2.2, api-0.28): an input it rejects is not opened, read, or
//! complained about. The width pass still sees every operand, and every name still counts
//! for the reference's rules about the number of inputs — see [`Early`].

use crate::count::Counter;
use crate::schema::WC;
use crate::upstream::wc::{InputStatus, Show, TotalWhen, compute_number_width};
use crate::upstream::word_count::WordCount;
use gvnix_applet_api::gnu::Files0Error;
use gvnix_applet_api::locale::Codeset;
use gvnix_applet_api::prelude::*;
use std::io;

/// How much of a `--files0-from` list GNU reads into memory: `MIN (10 * 1024 * 1024,
/// physmem_available () / 2)`. The second term asks for the machine's memory, which the
/// contract does not expose — NOTES.md; it only matters on a machine with under 20 MiB free.
const FILES0_PRELOAD_MAX: u64 = 10 * 1024 * 1024;

/// One entry of the input list: the name to read, and the name to print for it. `None` is
/// the input no operand named — the standard input of `wc` given no arguments, which GNU
/// prints without a name.
type Entry = Option<OsString>;

pub fn run(
    a: &crate::args::WcArgs,
    ctx: &mut RunCtx,
    io: &mut StageIo,
) -> Result<Status, RunError> {
    if let Some(d) = a.display {
        let text = match d {
            crate::args::Display::Help => crate::args::help_text(),
            crate::args::Display::Version => crate::args::version_text(),
        };
        io.out().bytes(text.as_bytes());
        // The help text is buffered, so a failure only appears when it is flushed — and it
        // must be answered in the reference's words there too (`wc --help > /dev/full`).
        if io.out().flush() == Flow::Stop {
            return Ok(output_stopped(io));
        }
        return Ok(io.status());
    }

    let show = a.show;
    // GNU reads this once, at startup; it changes one thing — whether its four non-breaking
    // spaces separate words.
    let posixly = ctx.env("POSIXLY_CORRECT").is_some();
    // The stage's codeset (api-0.71): under the C/POSIX locale every byte is one character
    // and nothing above 0x7F is printable (`Codeset::SingleByte`); a UTF-8 locale decodes.
    let single_byte = !Codeset::from_env(|k| ctx.env(k).map(OsStr::to_os_string)).is_utf8();
    // Which counts this run computes and sets on a row: the flags' narrowed by what the
    // output port still presents (§4.3). The port carries the mask `describe()` settled on
    // after pushdown (`Output::schema()`, api-0.21), so with no projection this is exactly
    // `show` and the run is GNU's flag-only run; a count nobody downstream reads is neither
    // computed nor set.
    let compute = crate::schema::compute(&show, io.out().schema());

    let mut walk = walk_of(a, ctx, io)?;

    // Predicate pushdown (04 §2.2, api-0.28): the `WHERE` terms of the first `--sql`
    // fragment that read only `file` — a field this run knows before the work behind it.
    // Decided once, before the first input, because of that section's first rule: a total
    // row is computed from the input rows, so a run whose total the terms could keep skips
    // nothing at all.
    let early = early(a, &walk, io.early_filter().cloned());

    // 2. The width, from the sizes of the inputs, before reading any of them.
    let width = match &walk {
        // Names arriving as we go: the reference keeps no list to stat, and prints wide.
        Walk::StdinList { .. } | Walk::FileList { .. } => 1,
        Walk::Argv { operands, .. } => {
            number_width(&argv_entries(operands), &show, a.total, ctx, io)
        }
        Walk::Preloaded { names, .. } => number_width(
            &names.iter().map(entry_of_name).collect::<Vec<_>>(),
            &show,
            a.total,
            ctx,
            io,
        ),
    };
    a.text.set(width);

    let mut total = WordCount::default();
    let mut n_args: usize = 0;

    while let Some(step) = walk.next(io) {
        n_args += 1;
        if ctx.cancelled() {
            return Ok(Status::cancelled());
        }
        let entry = match step {
            Ok(entry) => entry,
            Err(bad) => {
                // A name the list could not offer: report it and go on.
                report_list_error(io, &walk, &bad);
                continue;
            }
        };
        if walk.list_is_stdin() && entry.as_deref() == Some(OsStr::new("-")) {
            // `--files0-from=-` with a name of `-` would read the list's own stream: the
            // reference refuses every entry that asks for it, and says so once per entry.
            let _ = io.err_record(ErrRecord::new(
                "wc",
                "when reading file names from stdin, no file name of '-' allowed",
            ));
            continue;
        }

        if !early.keeps(entry.as_deref()) {
            // The query stage after this one applies the whole `WHERE`, so this row is
            // dropped whatever its counts: the input is not opened, not read, and not
            // reported on — an operand that is not opened cannot fail to open (04 §2.2, the
            // owner's decision of 2026-11-13). Two things do not change: `n_args` above has
            // already counted the name, because the reference decides a total row by the
            // number of *named* inputs, and the width pass has stat-ed every operand.
            //
            // Above the `-` refusal, not below it: that message is not an error about an
            // open (the reference refuses such an entry without touching a file), and
            // skipping is only allowed to remove work, never an answer.
            continue;
        }

        let Some(opened) = open_input(&entry, ctx, io) else {
            continue;
        };
        let mut input = match opened {
            Ok(i) => i,
            Err(err) => {
                // `wc: <name>: <strerror>`, then on to the next input.
                let _ = io.soft_error(err.path(), err.io());
                continue;
            }
        };
        let (counts, read_err) = count_input(&compute, posixly, single_byte, ctx, &mut input);
        if let Some(err) = read_err {
            let _ = io.soft_error(&error_name(&entry), &err);
        }
        total += counts;

        if a.total.shows_inputs() {
            if emit(io, &compute, entry.as_deref(), &counts, false) == Flow::Stop {
                return Ok(output_stopped(io));
            }
            // Each input's counts reach the reader before the next input is opened: the
            // reference is a back-and-forth tool when its inputs arrive as a stream
            // (`--files0-from=-` over a pipe), which upstream's own
            // `test_files0_progressive_stream` checks, and which is what makes
            // `gvnix wc --files0-from=- | …` answer as each name arrives.
            if io.out().flush() == Flow::Stop {
                return Ok(output_stopped(io));
            }
        }
    }

    if a.total.is_row_visible(n_args) && emit(io, &compute, None, &total, true) == Flow::Stop {
        return Ok(output_stopped(io));
    }
    // The last row can still be in the buffer when its write fails. Flushing here is what
    // lets the failure be answered in the reference's words rather than the core's.
    if io.out().flush() == Flow::Stop {
        return Ok(output_stopped(io));
    }
    Ok(io.status())
}

/// The `file` value of a row: the name as given, or NULL for the input no operand named
/// (which the reference prints without a name). `emit` sets this, and the pushed terms are
/// tested against it — the same value, so a row the terms reject is a row the query after
/// this stage rejects (04 §2.2).
fn file_value(name: Option<&OsStr>) -> Value {
    match name {
        Some(n) => Value::from(n),
        None => Value::Null,
    }
}

/// The part of a pushed `WHERE` that this run applies (04 §2.2). Evaluating the terms is the
/// core's (`EarlyFilter::keeps` over a row of this applet's schema); what is decided here is
/// which value the early field carries and whether this run may skip anything, so a filter
/// arrives as a test on that value. `None` inside: skip nothing — nothing was pushed, or the
/// total-row rule says not to.
struct Early(Option<FileTest>);

impl Early {
    /// Whether the row of the input named `name` reaches the work behind it.
    fn keeps(&self, name: Option<&OsStr>) -> bool {
        match &self.0 {
            None => true,
            Some(t) => t(&file_value(name)),
        }
    }
}

/// A test on the `file` value of a row. The core evaluates the terms it pushes
/// (`EarlyFilter::keeps`); this is that evaluation with the value already in place, which is
/// the shape [`Early`] works with and the shape the unit tests write.
type FileTest = Box<dyn Fn(&Value) -> bool>;

/// The core's terms as a [`FileTest`]: the same row `emit` would carry, with only the early
/// field set (`EarlyFilter::row()` starts every other field `Absent`).
fn terms(f: &EarlyFilter) -> FileTest {
    let f = f.clone();
    Box::new(move |v| f.keeps(&f.row().set(WC::FILE, v.clone())))
}

/// [`Early`] for this run: the pushed terms, unless 04 §2.2's first rule withdraws them.
///
/// That rule is about rows computed from other rows — here, the total. It is tested with the
/// value such a row carries for the early field (`file_value(None)`, NULL), and asks whether
/// the terms could *keep* it: `WHERE file = 'a.txt'` answers unknown for a NULL name, so the
/// total row is dropped by the query and skipping cannot change anything it is printed for;
/// `WHERE file = 'a.txt' OR file IS NULL` keeps it, and then the total of what was skipped
/// would be missing from a row that does appear. So: no skipping at all in that run.
fn early(a: &crate::args::WcArgs, walk: &Walk, pushed: Option<EarlyFilter>) -> Early {
    early_decide(a, walk, pushed.as_ref().map(terms))
}

/// The same decision with the test written out, which is what the unit tests use.
fn early_decide(a: &crate::args::WcArgs, walk: &Walk, test: Option<FileTest>) -> Early {
    let Some(test) = test else {
        return Early(None);
    };
    if total_row_possible(a, walk) && test(&file_value(None)) {
        Early(None)
    } else {
        Early(Some(test))
    }
}

/// Whether this run writes a total row at all — the reference's rule on the number of named
/// inputs, decided before reading any. A list that is being streamed (`--files0-from` over a
/// pipe, or from the stage input) has no count yet, so the answer is "possibly": the
/// conservative side of 04 §2.2's first rule, which costs work and never an answer.
fn total_row_possible(a: &crate::args::WcArgs, walk: &Walk) -> bool {
    match a.total {
        TotalWhen::Never => false,
        TotalWhen::Always | TotalWhen::Only => true,
        TotalWhen::Auto => match named_inputs(walk) {
            Some(n) => a.total.is_row_visible(n),
            None => true,
        },
    }
}

/// How many inputs this run will name, when that is known up front. No operand is one input:
/// the unnamed standard input (`Walk::next` yields exactly that entry).
fn named_inputs(walk: &Walk) -> Option<usize> {
    match walk {
        Walk::Argv { operands, .. } => Some(operands.len().max(1)),
        Walk::Preloaded { names, .. } => Some(names.len()),
        Walk::FileList { .. } | Walk::StdinList { .. } => None,
    }
}

/// What a stopped output means. `wc.c` classifies its own failed write:
/// `error (EXIT_FAILURE, 0, "write error")` — the applet's name, the words, and no errno
/// text — and for a broken pipe it dies of `SIGPIPE`, which the shell sees as 141 with no
/// message. Left alone, the core reports `<prog>: write error: <strerror>` (04 §4), which is
/// right for tools that do not look; so the error is taken here and answered as the
/// reference does. `None` means a downstream gvnix stage simply stopped reading, which is
/// never an error.
fn output_stopped(io: &mut StageIo) -> Status {
    match io.out().take_error() {
        None => Status::OK,
        Some(e) if e.kind() == io::ErrorKind::BrokenPipe => {
            io.set_failed(141);
            io.status()
        }
        Some(_) => {
            let _ = io.err_record(ErrRecord::new("wc", "write error"));
            io.status()
        }
    }
}

/// The row of one input: the counts this run computes, and what they are the counts of.
/// `file` and `is_total` are part of every row (§4.1); a count is set exactly when it is
/// present in the schema of the port, which is the same mask `compute` counted with.
fn emit(
    io: &mut StageIo,
    compute: &Show,
    name: Option<&OsStr>,
    c: &WordCount,
    is_total: bool,
) -> Flow {
    let mut b = io.out().row();
    b = b.set(WC::FILE, file_value(name));
    if compute.lines {
        b = b.set(WC::LINES, c.lines);
    }
    if compute.words {
        b = b.set(WC::WORDS, c.words);
    }
    if compute.chars {
        b = b.set(WC::CHARS, c.chars);
    }
    if compute.bytes {
        b = b.set(WC::BYTES, c.bytes);
    }
    if compute.max_line_length {
        b = b.set(WC::MAX_LINE_LENGTH, c.max_line_length);
    }
    b.set(WC::IS_TOTAL, is_total).emit()
}

/// Count one input, and only the counts `compute` asks for (the flags' narrowed by the
/// projection, spec card §4.3). The second answer is a read error: the reference counts what
/// it managed to read, reports the error, and goes on to the next input.
fn count_input(
    compute: &Show,
    posixly: bool,
    single_byte: bool,
    ctx: &mut RunCtx,
    input: &mut Input,
) -> (WordCount, Option<io::Error>) {
    let mut counter = Counter::new(compute, posixly, single_byte);
    let mut err = None;
    {
        let mut chunks = input.chunks();
        // `-c` and nothing else is GNU's `wc_bytes`: for a regular file the count is the
        // size the directory entry already carries, so the bytes are never read (`wc.c`:
        // `usable_st_size`, then `lseek`). `skip_sized` (api-0.17) is that shortcut; what it
        // cannot trust — a size that is a whole page, as `/proc` and `/sys` files report —
        // it leaves to the read below, so the count stays exact. A pipe or an in-process
        // edge returns 0 and nothing changes. "and nothing else" is the *computed* set, not
        // the flags: a projection that leaves only `bytes` is the same run of GNU's.
        if compute.bytes && compute.number_enabled() == 1 {
            counter.skip(chunks.skip_sized());
        }
        loop {
            match chunks.next_chunk() {
                None => break,
                Some(Err(e)) => {
                    err = Some(e);
                    break;
                }
                Some(Ok(b)) => {
                    counter.feed(b);
                    if ctx.cancelled() {
                        break;
                    }
                }
            }
        }
    }
    (counter.finish(), err)
}

/// Open one entry. `None` is the input no operand named, which `open_operands` answers with
/// the stage input — the same path `cat` takes.
fn open_input(
    entry: &Entry,
    ctx: &mut RunCtx,
    io: &mut StageIo,
) -> Option<Result<Input, OperandError>> {
    let names: &[OsString] = match entry {
        None => &[],
        Some(n) => std::slice::from_ref(n),
    };
    // `open_operands` answers exactly one item per name; `None` would mean it had none.
    let mut ops = io.open_operands(ctx, names);
    ops.next().map(|r| r.map(|op| op.input))
}

/// What to name in a message: the operand as given, or `standard input` for the input no
/// operand named (GNU's `file = file_x ? file_x : _("standard input")`).
fn error_name(entry: &Entry) -> PathBuf {
    match entry {
        Some(n) => PathBuf::from(n),
        None => PathBuf::from("standard input"),
    }
}

/// A problem with one entry of a `--files0-from` list: report it and skip that entry, as the
/// reference does. Its messages name the list and the entry's position in it.
fn report_list_error(io: &mut StageIo, walk: &Walk, bad: &Files0Error) {
    let list = walk.list_name().unwrap_or_else(|| OsString::from("-"));
    let quoted = quote_name(&list, QuoteStyle::ShellEscape);
    match bad {
        Files0Error::ZeroLength { index } => {
            let _ = io.err_record(
                ErrRecord::new(
                    "wc",
                    format!("{quoted}:{index}: invalid zero-length file name"),
                )
                .path(Path::new(&list)),
            );
        }
        Files0Error::NotRepresentable { index, bytes } => {
            // Cannot happen on unix, where an `OsString` is the bytes; the reference has no
            // such case, so this wording is ours.
            let _ = io.err_record(
                ErrRecord::new(
                    "wc",
                    format!(
                        "{quoted}:{index}: file name of {} bytes cannot be represented",
                        bytes.len()
                    ),
                )
                .path(Path::new(&list)),
            );
        }
        Files0Error::Io(e) => {
            // `wc: <list>: read error: <strerror>`; the reference reads no more names.
            let _ = io.err_record(
                ErrRecord::new("wc", format!("{quoted}: read error: {}", error_text(e)))
                    .path(Path::new(&list)),
            );
        }
        // `Files0Error` is `#[non_exhaustive]`; the three cases above are the ones it has.
        _ => {}
    }
}

/// The column width for a list of entries: their statuses, then the reference's rule.
fn number_width(
    entries: &[Entry],
    show: &Show,
    total: TotalWhen,
    ctx: &mut RunCtx,
    io: &mut StageIo,
) -> usize {
    // The reference skips its `stat` pass in exactly the cases where the width is 1 anyway
    // (`get_input_fstatus`), so it never touches the file system for them either.
    if total == TotalWhen::Only
        || entries.is_empty()
        || (entries.len() == 1 && show.number_enabled() == 1)
    {
        return 1;
    }
    let statuses: Vec<InputStatus> = entries
        .iter()
        .map(|e| match e {
            None => stdin_status(io),
            Some(n) if n == "-" => stdin_status(io),
            Some(n) => path_status(ctx, n),
        })
        .collect();
    compute_number_width(&statuses, show, total)
}

/// The status of a name, for the width: `stat` following a symlink, as the reference's does.
/// A name that cannot be stat-ed contributes nothing (a dangling symlink, measured); the
/// failure itself is reported later, by the open.
fn path_status(ctx: &mut RunCtx, name: &OsStr) -> InputStatus {
    if name.is_empty() {
        // `stat ("")` is ENOENT in the reference (there is no file with no name), which
        // contributes nothing to the width. A VFS that reads an empty path as the current
        // directory would answer "a directory" instead, and widen every column.
        return InputStatus::Unknown;
    }
    match ctx.fs().metadata(Path::new(name), true) {
        Ok(m) if m.kind == FileKind::File => InputStatus::Regular(m.size),
        Ok(_) => InputStatus::NotRegular,
        Err(_) => InputStatus::Unknown,
    }
}

/// The stage input's status: a regular file contributes its size (the reference `fstat`s
/// it), anything else — a pipe, a FIFO, a port from another stage — is not a file and
/// forces the reference's minimum width.
fn stdin_status(io: &mut StageIo) -> InputStatus {
    match io.input(0).meta() {
        Some(m) if m.kind == FileKind::File => InputStatus::Regular(m.size),
        _ => InputStatus::NotRegular,
    }
}

/// The entries of the operand list: no operand at all means one unnamed standard input.
fn argv_entries(operands: &[OsString]) -> Vec<Entry> {
    if operands.is_empty() {
        vec![None]
    } else {
        operands.iter().map(|o| Some(o.clone())).collect()
    }
}

/// The entry of one name from a list. A name the list could not offer still occupies its
/// place in the reference's table of inputs, so it is counted with no status.
fn entry_of_name(name: &Result<OsString, Files0Error>) -> Entry {
    match name {
        Ok(n) => Some(n.clone()),
        Err(_) => Some(OsString::new()),
    }
}

// ---------------------------------------------------------------------------------------
// the input list
// ---------------------------------------------------------------------------------------

/// The inputs of this run, in the reference's order.
enum Walk {
    /// Operands, or the single unnamed standard input when there are none.
    Argv { operands: Vec<OsString>, at: usize },
    /// `--files0-from` with the whole list read up front: a regular file within the bound.
    Preloaded {
        names: std::collections::VecDeque<Result<OsString, Files0Error>>,
        list: OsString,
    },
    /// `--files0-from=F` with F a file, read one name at a time. Boxed because the reader
    /// is over a `ReadHandle`, whose name the applet does not need.
    FileList {
        names: Box<dyn Iterator<Item = Result<OsString, Files0Error>>>,
        list: OsString,
    },
    /// `--files0-from=-`: names as they arrive from the stage input. The list has no name
    /// of its own to report: it is `-`.
    StdinList { names: StdinNames },
}

impl Walk {
    fn next(&mut self, io: &mut StageIo) -> Option<Result<Entry, Files0Error>> {
        match self {
            Walk::Argv { operands, at } => {
                if operands.is_empty() {
                    let once = *at == 0;
                    *at += 1;
                    return once.then_some(Ok(None));
                }
                let n = operands.get(*at)?.clone();
                *at += 1;
                Some(Ok(Some(n)))
            }
            Walk::Preloaded { names, .. } => names.pop_front().map(|n| n.map(Some)),
            Walk::FileList { names, .. } => names.next().map(|r| r.map(Some)),
            Walk::StdinList { names, .. } => names.next(io).map(|r| r.map(Some)),
        }
    }

    /// The name to put in a message about the list itself.
    fn list_name(&self) -> Option<OsString> {
        match self {
            Walk::Preloaded { list, .. } | Walk::FileList { list, .. } => Some(list.clone()),
            Walk::StdinList { .. } => Some(OsString::from("-")),
            Walk::Argv { .. } => None,
        }
    }

    /// Whether the list came from the standard input, which makes a name of `-` illegal.
    fn list_is_stdin(&self) -> bool {
        matches!(self, Walk::StdinList { .. }) || self.list_name() == Some(OsString::from("-"))
    }
}

fn walk_of(a: &crate::args::WcArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Walk, RunError> {
    let Some(list) = a.files0_from.clone() else {
        return Ok(Walk::Argv {
            operands: a.operands.clone(),
            at: 0,
        });
    };
    if list == "-" {
        // The stage input is the list; whether it is read whole first is what the reference
        // decides from its size.
        if small_regular(io.input(0).meta()) {
            let mut names = StdinNames::new();
            let mut all = std::collections::VecDeque::new();
            while let Some(n) = names.next(io) {
                all.push_back(n);
            }
            return Ok(Walk::Preloaded { names: all, list });
        }
        return Ok(Walk::StdinList {
            names: StdinNames::new(),
        });
    }
    let handle = match ctx.fs().open_read(Path::new(&list)) {
        Ok(h) => h,
        Err(e) => {
            // The reference's fatal case: `cannot open %s for reading`, and nothing else.
            return Err(RunError::Other(format!(
                "cannot open {} for reading: {}",
                quote_name(&list, QuoteStyle::ShellEscapeAlways),
                error_text(&e)
            )));
        }
    };
    if small_regular(handle.metadata().ok()) {
        let all: std::collections::VecDeque<Result<OsString, Files0Error>> =
            Files0From::new(handle).collect();
        return Ok(Walk::Preloaded { names: all, list });
    }
    Ok(Walk::FileList {
        names: Box::new(Files0From::new(handle)),
        list,
    })
}

fn small_regular(meta: Option<FileMeta>) -> bool {
    matches!(meta, Some(m) if m.kind == FileKind::File && m.size <= FILES0_PRELOAD_MAX)
}

/// The `--files0-from` reader for a stage input: NUL-separated names, taken one at a time so
/// that a pipe keeps its back-and-forth with `wc` (the reference's behaviour, which its own
/// `test_files0_progressive_stream` checks), and never reading past the NUL that ends a name.
struct StdinNames {
    buf: Vec<u8>,
    at: usize,
    index: u64,
    done: bool,
}

impl StdinNames {
    fn new() -> StdinNames {
        StdinNames {
            buf: Vec::new(),
            at: 0,
            index: 0,
            done: false,
        }
    }

    fn next(&mut self, io: &mut StageIo) -> Option<Result<OsString, Files0Error>> {
        loop {
            if let Some(end) = memchr::memchr(0, &self.buf[self.at..]) {
                let name = self.buf[self.at..self.at + end].to_vec();
                self.at += end + 1;
                return Some(self.take(name));
            }
            if self.done {
                // A last name with no NUL after it still counts.
                if self.at < self.buf.len() {
                    let name = self.buf[self.at..].to_vec();
                    self.at = self.buf.len();
                    return Some(self.take(name));
                }
                return None;
            }
            // One chunk at a time, and only when the buffered bytes do not already hold the
            // next name: a pipe's back-and-forth stays in step (see `list_is_stdin`).
            let mut chunks = io.input(0).chunks();
            match chunks.next_chunk() {
                Some(Ok(b)) => self.buf.extend_from_slice(b),
                Some(Err(e)) => {
                    self.done = true;
                    return Some(Err(Files0Error::Io(e)));
                }
                None => self.done = true,
            }
        }
    }

    /// The 1-based entry numbering the reference prints in `invalid zero-length file name`.
    fn take(&mut self, name: Vec<u8>) -> Result<OsString, Files0Error> {
        self.index += 1;
        if name.is_empty() {
            return Err(Files0Error::ZeroLength { index: self.index });
        }
        Ok(crate::platform::os_from_bytes(&name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run_(argv: &[&str], stdin: &[u8]) -> gvnix_applet_api::testing::RunOutput {
        let out = gvnix_applet_api::testing::run::<crate::Wc>(argv, stdin);
        assert_eq!(
            out.code,
            0,
            "args {argv:?} should succeed; stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        out
    }

    #[test]
    fn an_empty_operand_list_is_one_unnamed_input() {
        assert_eq!(argv_entries(&[]), vec![None]);
        assert_eq!(
            argv_entries(&[OsString::from("-")]),
            vec![Some(OsString::from("-"))]
        );
    }

    #[test]
    fn error_names_follow_the_references_wording() {
        assert_eq!(error_name(&None), PathBuf::from("standard input"));
        assert_eq!(error_name(&Some(OsString::from("-"))), PathBuf::from("-"));
    }

    #[test]
    fn a_list_is_preloaded_only_within_the_references_bound() {
        let m = |kind: FileKind, size: u64| FileMeta {
            kind,
            size,
            ..FileMeta::default()
        };
        assert!(small_regular(Some(m(FileKind::File, 0))));
        assert!(small_regular(Some(m(FileKind::File, FILES0_PRELOAD_MAX))));
        assert!(!small_regular(Some(m(
            FileKind::File,
            FILES0_PRELOAD_MAX + 1
        ))));
        assert!(!small_regular(Some(m(FileKind::Fifo, 0))));
        assert!(!small_regular(None));
    }

    #[test]
    fn the_names_of_a_list_keep_their_positions_and_their_failures() {
        assert_eq!(
            entry_of_name(&Ok(OsString::from("a"))),
            Some(OsString::from("a"))
        );
        // A name the list could not offer still occupies an entry, and the reference stats
        // its place in the table (an empty name fails its `stat`).
        assert_eq!(
            entry_of_name(&Err(Files0Error::ZeroLength { index: 2 })),
            Some(OsString::new())
        );
    }

    #[test]
    fn names_come_out_of_a_list_in_order_and_a_last_one_without_a_nul_counts() {
        let mut io = io_with(b"a\0b\0c");
        let mut names = StdinNames::new();
        for want in ["a", "b", "c"] {
            assert_eq!(
                names.next(&mut io).and_then(|r| r.ok()),
                Some(OsString::from(want)),
                "{want}"
            );
        }
        assert!(names.next(&mut io).is_none());
    }

    #[test]
    fn a_zero_length_name_is_reported_with_its_position_in_the_list() {
        let mut io = io_with(b"a\0\0b\0");
        let mut names = StdinNames::new();
        assert_eq!(
            names.next(&mut io).and_then(|r| r.ok()),
            Some(OsString::from("a"))
        );
        match names.next(&mut io) {
            Some(Err(Files0Error::ZeroLength { index })) => assert_eq!(index, 2),
            other => panic!("expected the zero-length name, got {other:?}"),
        }
        assert_eq!(
            names.next(&mut io).and_then(|r| r.ok()),
            Some(OsString::from("b"))
        );
        assert!(names.next(&mut io).is_none());
    }

    #[test]
    fn the_walk_of_the_stage_input_yields_one_unnamed_entry() {
        let mut io = io_with(b"x\n");
        let mut w = walk_of_argv(&[]);
        assert!(matches!(w.next(&mut io), Some(Ok(None))));
        assert!(w.next(&mut io).is_none());
        assert_eq!(w.list_name(), None);
        assert!(!w.list_is_stdin());
    }

    fn walk_of_argv(operands: &[&str]) -> Walk {
        Walk::Argv {
            operands: operands.iter().map(OsString::from).collect(),
            at: 0,
        }
    }

    fn io_with(bytes: &[u8]) -> StageIo {
        StageIo::new(
            Box::new(std::io::Cursor::new(bytes.to_vec())),
            Box::new(std::io::sink()),
            Box::new(std::io::sink()),
        )
    }

    // ---- the whole run, through the core's in-process harness: the rows and their text ----
    //
    // The stage input here is a pipe, not a file, which is the reference's case of an input
    // it cannot `stat`: every column is 7 wide. `tests/golden/` compares the same cases
    // against GNU byte for byte.

    #[test]
    fn a_pipe_is_counted_in_seven_wide_columns_and_named_nothing() {
        let out = run_(&[], b"two lines\nhere\n");
        assert_eq!(out.stdout, b"      2       3      15\n");
    }

    #[test]
    fn each_flag_narrows_the_columns_to_the_counts_it_asks_for() {
        assert_eq!(run_(&["-l"], b"a\nb\n").stdout, b"2\n");
        assert_eq!(run_(&["-w"], b"a b\n").stdout, b"2\n");
        assert_eq!(run_(&["-c"], b"abc\n").stdout, b"4\n");
        assert_eq!(run_(&["-m"], b"ab\n").stdout, b"3\n");
        assert_eq!(run_(&["-L"], b"abcd\n").stdout, b"4\n");
        // GNU's order: newline, word, character, byte, maximum line length.
        // A pipe is not a file, so every column is the reference's minimum width.
        assert_eq!(
            run_(&["-lwcL"], b"a b\n").stdout,
            b"      1       2       4       3\n"
        );
    }

    #[test]
    fn two_inputs_get_a_total_row_and_one_does_not() {
        let out = run_(&["-", "-"], b"a b c\n");
        assert_eq!(
            out.stdout,
            b"      1       3       6 -\n      0       0       0 -\n      1       3       6 total\n"
        );
        // With a single input, `--total=auto` writes no total row.
        assert_eq!(run_(&["-"], b"x\n").stdout, b"      1       1       2 -\n");
    }

    #[test]
    fn total_always_and_never_override_the_count_of_inputs() {
        assert_eq!(
            run_(&["--total=always", "-l"], b"x\n").stdout,
            b"1\n1 total\n"
        );
        assert_eq!(run_(&["--total=never", "-l"], b"x\ny\n").stdout, b"2\n");
    }

    #[test]
    fn total_only_prints_the_total_row() {
        let out = run_(&["--total=only", "-l"], b"x\ny\n");
        assert_eq!(out.stdout, b"2\n");
        // `--total=only`: the totals alone, and without the word `total` after them.
        let out = run_(&["--total=only", "-l", "-", "-"], b"x\n");
        assert_eq!(out.stdout, b"1\n");
    }

    #[test]
    fn a_name_that_will_not_open_is_reported_and_the_run_continues() {
        let out = gvnix_applet_api::testing::run::<crate::Wc>(
            &["-l", "/no-such-file-for-wc-tests", "-"],
            b"a\nb\n",
        );
        assert_eq!(out.code, 1);
        assert_eq!(
            out.stderr,
            b"wc: /no-such-file-for-wc-tests: No such file or directory\n"
        );
        // The input that did open is still counted, its error came first, and the total
        // row is there because two inputs were named — as in the reference, where the count
        // of *named* inputs decides, not the count of ones that opened.
        assert_eq!(out.stdout, b"      2 -\n      2 total\n");
    }

    #[test]
    fn a_list_from_the_stage_input_names_the_inputs() {
        // `--files0-from=-`: the stage input is the list, and `-` in it is refused.
        let out =
            gvnix_applet_api::testing::run::<crate::Wc>(&["-l", "--files0-from=-"], b"-\0-\0");
        assert_eq!(out.code, 1);
        assert_eq!(
            out.stderr,
            b"wc: when reading file names from stdin, no file name of '-' allowed\n\
              wc: when reading file names from stdin, no file name of '-' allowed\n"
        );
        // Two entries were named, so the total row is written even though neither was read.
        assert_eq!(out.stdout, b"0 total\n");
        // A list of two names that both open is the ordinary case; `wc` reads what the
        // names say, and the total row is there because two inputs were named.
        let out = run_(&["-l", "--files0-from=-"], b"/dev/null\0/dev/null\0");
        assert_eq!(out.stdout, b"0 /dev/null\n0 /dev/null\n0 total\n");

        // A zero-length name: the reference names the list and the position in it.
        let out = gvnix_applet_api::testing::run::<crate::Wc>(&["-l", "--files0-from=-"], b"\0");
        assert_eq!(out.code, 1);
        assert_eq!(out.stderr, b"wc: -:1: invalid zero-length file name\n");
    }

    #[test]
    fn a_list_cannot_be_opened_the_run_stops() {
        let out = gvnix_applet_api::testing::run::<crate::Wc>(
            &["-l", "--files0-from=/no-such-list-for-wc-tests"],
            b"a\n",
        );
        assert_eq!(out.code, 1);
        assert_eq!(
            out.stderr,
            b"wc: cannot open '/no-such-list-for-wc-tests' for reading: No such file or directory\n"
        );
        assert_eq!(out.stdout, b"");
    }

    /// §4.3, at the function level: the mask `run()` reads off its output port is what the
    /// counting and the row follow. A port carrying a projected schema — what the core puts
    /// there for `wc … --sql "SELECT lines"` — leaves `lines` to compute, and `count_input`
    /// with that mask never reaches the word or character path (`Counter::decoded` counts the
    /// bytes that loop saw, asserted in `count::tests`; here the counts of the run and the row
    /// built from them are the observable half — setting a field the mask dropped is a
    /// `debug_assert` in `RowBuilder::set`, so this test would panic on the old code).
    #[test]
    fn a_projected_output_schema_narrows_the_counting_and_the_row() {
        let all = Show {
            bytes: true,
            chars: true,
            lines: true,
            words: true,
            max_line_length: true,
        };
        let text: &[u8] = b"one two\ncaf\xc3\xa9 \xe4\xb8\xad\xe6\x96\x87\n";
        let buf = Buf::default();
        let mut io = StageIo::new(
            Box::new(std::io::Cursor::new(text.to_vec())),
            Box::new(buf.clone()),
            Box::new(std::io::sink()),
        );
        let projected = Arc::new(
            crate::schema::WC
                .with_present(&["file", "lines", "is_total"])
                .expect("present"),
        );
        io.configure_output(projected, None);
        assert_eq!(
            io.out().schema().present_names(),
            ["file", "lines", "is_total"],
            "the port carries the mask describe() settled on"
        );
        // What the port says, and what `run` would then count and set.
        let compute = crate::schema::compute(&all, io.out().schema());
        assert_eq!(
            compute,
            Show {
                lines: true,
                ..Show::default()
            },
            "the projection leaves one count"
        );
        let mut ctx = gvnix_applet_api::RunCtx::new(
            ".".into(),
            Default::default(),
            0,
            Arc::new(std::sync::atomic::AtomicBool::new(false)),
        );
        let input = io.input(0);
        let (got, err) = count_input(&compute, false, false, &mut ctx, input);
        assert!(err.is_none());
        assert_eq!(
            (
                got.lines,
                got.words,
                got.chars,
                got.bytes,
                got.max_line_length
            ),
            (2, 0, 0, 0, 0),
            "only the projected count is computed"
        );
        assert_eq!(
            emit(&mut io, &compute, Some(OsStr::new("a.txt")), &got, false),
            Flow::Continue
        );
        let _ = io.out().flush();
        // The core's default rendering of the row: the present fields, tab-separated. This is
        // not `wc`'s text (the columns of the text are the flags', and this run has none of
        // that formatter left); `tests/golden/structured.yaml` pins the query's output.
        assert_eq!(buf.text(), "a.txt\t2\tfalse\n");
        // A port that presents everything (no projection) narrows nothing, so the text path
        // of G4/G5/G7 counts exactly what its flags say.
        let full = crate::schema::schema(&all, None).expect("schema");
        assert_eq!(crate::schema::compute(&all, &full), all);
    }

    /// A sink whose bytes the test can read back: with no formatter, `Output` renders a row
    /// as the present fields of its schema.
    #[derive(Clone, Default)]
    struct Buf(Arc<std::sync::Mutex<Vec<u8>>>);

    impl io::Write for Buf {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            self.0
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl Buf {
        fn text(&self) -> String {
            String::from_utf8(self.0.lock().unwrap_or_else(|p| p.into_inner()).clone())
                .expect("utf-8")
        }
    }

    /// 04 §2.2's first rule, at the function level: what the pushed terms say about the
    /// `file` value of a *total* row decides whether this run skips anything. The two term
    /// shapes are the two the contract names — `file = 'a.txt'`, which is unknown for a NULL
    /// name and therefore never keeps the total, and `file = 'a.txt' OR file IS NULL`, which
    /// does — over every way a total row can or cannot appear: `--total`'s four values, one
    /// operand and two, no operand (the input no operand names, which is one input), a
    /// preloaded list, and a list that is still streaming, where the number of names is not
    /// known yet and the answer is the conservative one.
    #[test]
    fn the_total_row_decides_whether_anything_is_skipped() {
        // `Some(x)` below is what the run reports for that name: does its row reach the work?
        let only_a: fn() -> FileTest = || Box::new(|v: &Value| *v == Value::from("a.txt"));
        let a_or_no_name: fn() -> FileTest =
            || Box::new(|v: &Value| *v == Value::from("a.txt") || *v == Value::Null);
        let argv = |names: &[&str]| Walk::Argv {
            operands: names.iter().map(OsString::from).collect(),
            at: 0,
        };
        let preloaded = |names: &[&str]| Walk::Preloaded {
            names: names
                .iter()
                .map(|n| Ok(OsString::from(n)))
                .collect::<std::collections::VecDeque<_>>(),
            list: OsString::from("list"),
        };
        let streaming = || Walk::StdinList {
            names: StdinNames::new(),
        };
        for (case, flags, walk, term, want) in [
            // A term the total row cannot survive: skipping is allowed wherever a total row
            // would be dropped by the query anyway.
            (
                "never/2",
                &["--total=never"][..],
                argv(&["a.txt", "b.txt"]),
                only_a,
                (true, false, false),
            ),
            (
                "auto/1",
                &[],
                argv(&["a.txt"]),
                only_a,
                (true, false, false),
            ),
            (
                "auto/2",
                &[],
                argv(&["a.txt", "b.txt"]),
                only_a,
                (true, false, false),
            ),
            (
                "always/1",
                &["--total=always"],
                argv(&["a.txt"]),
                only_a,
                (true, false, false),
            ),
            (
                "only/2",
                &["--total=only"],
                argv(&["a.txt", "b.txt"]),
                only_a,
                (true, false, false),
            ),
            (
                "preload/2",
                &["--files0-from=list"],
                preloaded(&["a.txt", "missing.txt"]),
                only_a,
                (true, false, false),
            ),
            (
                "stream/unknown",
                &["--files0-from=-"],
                streaming(),
                only_a,
                (true, false, false),
            ),
            // A term that keeps the NULL name of the total row: a run that may write one
            // reads everything, because its total is computed from those rows.
            (
                "always/no-operand",
                &["--total=always"],
                argv(&[]),
                a_or_no_name,
                (true, true, true),
            ),
            (
                "auto/2",
                &[],
                argv(&["a.txt", "b.txt"]),
                a_or_no_name,
                (true, true, true),
            ),
            (
                "stream/unknown",
                &["--files0-from=-"],
                streaming(),
                a_or_no_name,
                (true, true, true),
            ),
            // …but only where a total row is possible: `--total=never` writes none, and one
            // named input (including the unnamed one) makes `auto` write none either.
            (
                "never/2",
                &["--total=never"],
                argv(&["a.txt", "b.txt"]),
                a_or_no_name,
                (true, false, true),
            ),
            (
                "auto/no-operand",
                &[],
                argv(&[]),
                a_or_no_name,
                (true, false, true),
            ),
            (
                "auto/1",
                &[],
                argv(&["a.txt"]),
                a_or_no_name,
                (true, false, true),
            ),
        ] {
            let a = wc_args(flags);
            let e = early_decide(&a, &walk, Some(term()));
            assert_eq!(
                (
                    e.keeps(Some(OsStr::new("a.txt"))),
                    e.keeps(Some(OsStr::new("b.txt"))),
                    e.keeps(None),
                ),
                want,
                "{case}"
            );
        }
    }

    /// The value the terms are tested against is the value the row carries: the name as
    /// given, `-` as the literal name it is in a list, NULL for the input no operand named
    /// and for the total. And no terms — nothing pushed, or the rule above withdrawing them
    /// — keeps every row.
    #[test]
    fn the_terms_are_tested_against_the_value_the_row_carries() {
        assert_eq!(file_value(Some(OsStr::new("a.txt"))), Value::from("a.txt"));
        assert_eq!(file_value(Some(OsStr::new("-"))), Value::from("-"));
        assert_eq!(file_value(Some(OsStr::new(""))), Value::from(""));
        assert_eq!(file_value(None), Value::Null);
        // Nothing pushed: every name reaches its work, whatever the `--total` mode or the
        // number of inputs.
        for flags in [&[][..], &["--total=always"][..], &["--total=only"][..]] {
            let e = early(
                &wc_args(flags),
                &Walk::Argv {
                    operands: vec![],
                    at: 0,
                },
                None,
            );
            for name in [None, Some("-"), Some("a.txt"), Some("anything at all")] {
                assert!(e.keeps(name.map(OsStr::new)), "{flags:?} {name:?}");
            }
        }
    }

    /// How many inputs a run names, which is what `--total=auto` decides with: known for an
    /// operand list and a list read whole, not known for one that streams.
    #[test]
    fn the_number_of_named_inputs_is_known_except_for_a_streaming_list() {
        assert_eq!(
            named_inputs(&Walk::Argv {
                operands: vec![],
                at: 0
            }),
            Some(1)
        );
        assert_eq!(
            named_inputs(&Walk::Argv {
                operands: vec![OsString::from("a"), OsString::from("b")],
                at: 0,
            }),
            Some(2)
        );
        assert_eq!(
            named_inputs(&Walk::Preloaded {
                names: [Ok(OsString::from("a"))].into_iter().collect(),
                list: OsString::from("list"),
            }),
            Some(1)
        );
        assert_eq!(
            named_inputs(&Walk::FileList {
                names: Box::new(std::iter::empty()),
                list: OsString::from("big-list"),
            }),
            None
        );
        assert_eq!(
            named_inputs(&Walk::StdinList {
                names: StdinNames::new(),
            }),
            None
        );
    }

    fn wc_args(flags: &[&str]) -> crate::args::WcArgs {
        crate::args::parse(
            &crate::args::matches_for(flags),
            &crate::args::ctx_for(flags),
        )
        .expect("parse")
    }

    #[test]
    fn help_and_version_print_and_stop_without_reading() {
        let out = run_(&["--help"], b"ignored\n");
        assert!(out.stdout.starts_with(b"Usage: wc [OPTION]... [FILE]...\n"));
        let out = run_(
            &["--version"],
            b"ignored
",
        );
        let first = String::from_utf8_lossy(&out.stdout)
            .lines()
            .next()
            .unwrap()
            .to_string();
        // The version is `Cargo.toml`'s (`AppletMeta.version` is `env!("CARGO_PKG_VERSION")`),
        // so the assertion does not have to be edited at every release.
        assert_eq!(
            first,
            String::from("wc (gvnix, GNU coreutils compatible) 9.4")
        );
    }
}
