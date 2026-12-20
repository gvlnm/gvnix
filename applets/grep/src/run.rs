//! `run()` — `grep.c`'s `grep()`/`grepbuf()`/`prtext()` line machine (grep.c:1366-1650).
//!
//! The reference reads a buffer (`INITIAL_BUFSIZE` 96 KiB of new data, grep.c:886),
//! decides whether that buffer is binary *before* scanning it (grep.c:1554-1566), and
//! then works through that buffer a line at a time: `grepbuf` asks `execute` for the next
//! match from where it stands (grep.c:1468) and is handed a whole *line*, not the match
//! (`match = ptr; len = end - ptr` with `beg`/`end` the line's ends, dfasearch.c:514-518,
//! and `*match_size = len` at 596-599). So this loop groups
//! the stage's chunks into those same 96 KiB windows, keeps the incomplete tail, and
//! hands whole lines to `one_line`; the window boundary is what decides where a file
//! becomes "binary", and NOTES.md records the cases where the window can grow.
//!
//! What grep.c keeps in file globals (`outleft`, `pending`, `lastout`, `totalnl`,
//! `nlines_first_null`) is a [`File`] here; what it keeps across files (`used`,
//! `errseen`, `out_file`) is a [`Searcher`] field. Output is rows for [`crate::text`]
//! to render, with the 04 §9.1 fast path writing that same formatter's bytes.

use crate::args::{BinMode, Display, GrepArgs, ListMode, PatSrc, PrefixMode};
use crate::exclude::Exclude;
use crate::matcher::{Engine, Pattern, Verdict};
use gvnix_applet_api::prelude::*;

/// How much the 04 §9.1 fast path collects before one port write.
const BATCH: usize = 1 << 16;

/// New bytes per reference buffer: `INITIAL_BUFSIZE` (grep.c:886) — on 4 KiB pages
/// every `fillbuf` read (grep.c:947-1040) hands the scan exactly 96 KiB of new data, so
/// the binary decision falls on file offsets that are multiples of this.
const GNU_WINDOW: u64 = 96 * 1024;

/// The reference's `zap_nuls` (grep.c:1440-1457): NULs become line ends, so the matcher
/// sees a binary file's data as text lines.
fn zap_nuls(buf: &mut [u8], to: u8) {
    let mut i = 0;
    while let Some(j) = memchr::memchr(0, &buf[i..]) {
        buf[i + j] = to;
        i += j + 1;
    }
}

/// What `input_filename()` answers for the stage input with no `--label`
/// (grep.c:652-658).
const STDIN_NAME: &str = "(standard input)";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Match,
    Context,
    Separator,
}

impl Kind {
    fn text(self) -> &'static str {
        match self {
            Kind::Match => "match",
            Kind::Context => "context",
            Kind::Separator => "separator",
        }
    }
}

/// One line of output, before it becomes a row or its bytes.
struct Row<'a> {
    file: &'a [u8],
    lineno: u64,
    byte_offset: u64,
    line: &'a [u8],
    part: &'a [u8],
    kind: Kind,
    count: u64,
}

/// The rows of one run: through the core's formatter when a consumer reads rows, through
/// that same formatter's bytes when they would only be rendered back (04 §9.1).
struct Sink<'a> {
    io: &'a mut StageIo,
    fmt: crate::text::GrepText,
    text: bool,
    /// A terminal, or `--line-buffered`: hand over each row at once (04 §9.1, api-0.78).
    flush_each: bool,
    /// Which fields the settled mask asks for (04 §2.2).
    present: Vec<bool>,
    vals: Vec<Value>,
    batch: Vec<u8>,
    tmp: Vec<u8>,
}

impl Sink<'_> {
    fn new<'x>(io: &'x mut StageIo, a: &GrepArgs, out_file: bool) -> Sink<'x> {
        let mut fmt = crate::text::GrepText::new(a);
        fmt.out_file = out_file;
        let present = io.out().schema().present.clone();
        let flush_each = io.out().is_terminal() || a.line_buffered;
        let text = io.out().renders_text();
        Sink {
            io,
            fmt,
            text,
            flush_each,
            present,
            vals: Vec::new(),
            batch: Vec::new(),
            tmp: Vec::new(),
        }
    }

    /// The values of one row, in schema order: what `GrepText::write_row` reads.
    fn fill(&mut self, r: &Row<'_>) {
        self.vals.clear();
        self.vals.push(Value::from_bytes(r.file));
        self.vals.push(Value::U64(r.lineno));
        self.vals.push(Value::U64(r.byte_offset));
        self.vals.push(Value::from_bytes(r.line));
        self.vals.push(Value::from_bytes(r.part));
        self.vals.push(Value::Str(r.kind.text().into()));
        self.vals.push(Value::U64(r.count));
    }

    fn emit(&mut self, r: &Row<'_>) -> Flow {
        self.fill(r);
        if !self.text {
            let mut b = self.io.out().row();
            for (id, want) in self.present.iter().enumerate() {
                if *want {
                    b = b.set(id as u32, self.vals[id].clone());
                }
            }
            let f = b.emit();
            if f == Flow::Continue && self.flush_each {
                return self.io.out().flush();
            }
            return f;
        }
        self.tmp.clear();
        // A `Vec` never fails; the port's own write error is the core's to report.
        let _ = self.fmt.write_row(&self.vals, &mut self.tmp);
        self.batch.extend_from_slice(&self.tmp);
        if self.flush_each || BATCH <= self.batch.len() {
            return self.drain();
        }
        Flow::Continue
    }

    /// Hand the collected bytes to the port.
    fn drain(&mut self) -> Flow {
        if self.batch.is_empty() {
            return Flow::Continue;
        }
        let f = self.io.out().bytes(&self.batch);
        self.batch.clear();
        f
    }
}

/// The state of one file: grep.c's `grep()` locals (grep.c:1502-1650).
struct File {
    /// `totalnl` and the buffer position: the 1-based number of the next line.
    lineno: u64,
    /// `totalcc`: the byte offset of the next line.
    off: u64,
    /// `nlines`: the selected lines so far.
    count: u64,
    /// `outleft`: the selected lines still allowed. `grep.c` keeps it as an `intmax_t`
    /// set from `max_count` (1525), so a negative `-m` leaves it negative and it counts
    /// down through zero — see `one_line` for what each of those means.
    outleft: i64,
    /// `outleft < 0` with `-v`: the lines `-v` selects still reach `prtext`, but none of
    /// them is printed there (1411 fails `n < outleft` with `n = 0`) while 1430-1431 still
    /// owe their context and mark the group used — a hidden run. Set from `max_count`
    /// where `outleft` is (`grep()` 1525); see `one_line`.
    hidden: bool,
    /// `pending`: trailing context lines still owed.
    pending: u64,
    /// The lines a new group would print as leading context: start, end, line number, text.
    before: std::collections::VecDeque<(u64, u64, u64, Vec<u8>)>,
    /// The lines after `lastout`, oldest first: what a trailing-context print would put
    /// out. `prpending` (grep.c:1352
    /// -1362) prints trailing context from `lastout`, not from the line after the match, and
    /// a line the encoding check refused leaves `lastout` where it was — so those lines are
    /// still owed. An ordinary run needs `out_after` of them; a hidden run (`one_line`) can
    /// owe a print to a line further back, so its window is not capped.
    after: std::collections::VecDeque<(u64, u64, u64, Vec<u8>)>,
    /// The start of this line and the `out_before` before it, oldest first: `p` in `prtext`
    /// walks back over them (grep.c:1376-1382) to find where a group begins.
    starts: std::collections::VecDeque<u64>,
    /// `bufbeg`: the first byte the current scan pass can reach. A pass keeps nothing but
    /// the `out_before` whole lines before where it stopped (the walk at grep.c:1607-1612),
    /// so nothing older is reachable by a later group's walk or trailing-context print —
    /// see [`Searcher::end_pass`].
    floor: u64,
    /// The end of the last line this run selected, to tell a continuing one from a new one.
    /// With `-v`, `grepbuf` hands `prtext` the whole run of non-matching lines at once
    /// (`prbeg = out_invert ? p : b`, grep.c:1484-1486), so that run is one group and only
    /// its first line is compared against the previous output.
    run_prev: Option<u64>,
    /// `lastout`: the offset just after the last line printed.
    lastout: Option<u64>,
    /// `nlines_first_null`: the count when the file was found binary, -1 for never.
    first_null: i64,
    /// The file is read as binary: its NULs are line ends (`zap_nuls`).
    binary: bool,
    /// A binary file's lines are not printed and its first selected line ends the scan
    /// (`done_on_match = out_quiet = true`, grep.c:1561) — unless `-c` counts them.
    quiet: bool,
    done: bool,
    /// `encoding_error_output`.
    encoding_error: bool,
}

impl File {
    fn new(max_count: Option<i64>) -> File {
        File {
            lineno: 1,
            off: 0,
            count: 0,
            outleft: max_count.unwrap_or(i64::MAX),
            hidden: false,
            pending: 0,
            before: std::collections::VecDeque::new(),
            after: std::collections::VecDeque::new(),
            starts: std::collections::VecDeque::new(),
            floor: 0,
            run_prev: None,
            lastout: None,
            first_null: -1,
            binary: false,
            quiet: false,
            done: false,
            encoding_error: false,
        }
    }
}

/// One thing to search.
enum Target {
    /// The stage input.
    Stdin,
    /// An operand, or the `.` that `-r` with no operand searches.
    Given(OsString),
}

/// One run: the arguments, the compiled patterns, and the state that outlives a file.
struct Searcher<'a> {
    a: &'a GrepArgs,
    ctx: &'a RunCtx,
    sink: Sink<'a>,
    engine: Engine,
    /// `-v`, and the `-w`/`-x` the empty-pattern rule of grep.c:2842-2849 drops.
    invert: bool,
    word: bool,
    line_match: bool,
    /// `-l`/`-L` and `-c` after grep.c:2895-2902: `-q` overrides the list modes, which
    /// both override `-c`.
    list: ListMode,
    count: bool,
    /// `dev_null_output` (grep.c:1104, 2876-2891): this run's stdout is /dev/null. It
    /// joins `-q` in turning the list modes and `-c` off and in setting `done_on_match`
    /// for every file (grep.c:2895-2902): none of that output could be read back.
    dev_null: bool,
    /// `excluded_patterns` / `excluded_directory_patterns` (grep.c:2770-2812).
    ex: Exclude,
    exdir: Exclude,
    /// `out_before` / `out_after`; -1 is "no context" (grep.c:2904-2907).
    out_before: i64,
    out_after: i64,
    /// `used` in `prtext` (grep.c:1367): a `static`, so it spans files.
    used: bool,
    /// `errseen`.
    errseen: bool,
    /// Some file ended with a selected line: the other half of the exit code
    /// (grep.c:1930, `status = !count`, ORed over the files — a binary verdict of
    /// `--binary-files=without-match` resets its file's count, so lines printed
    /// before the NUL do not count as a match).
    any_matched: bool,
    /// The name of the file being read, as the reference prints it.
    name: OsString,
    /// Whether a row's `file` is blanked (see [`Searcher::set_out_file`]).
    blank_file: bool,
    /// `out_file == -1`: `-r` with at most one operand has not seen a file yet.
    undecided_file: bool,
    /// `omit_dot_slash` (grep.c:3008).
    omit_dot_slash: bool,
    /// `-q` found its match: the run ends with 0 (grep.c:1490).
    quiet_done: bool,
}

/// `dev_null_output` (grep.c:2876-2891): is this run's stdout /dev/null? GNU's test is
/// `fstat (STDOUT_FILENO)` → `S_ISCHR` → `stat ("/dev/null")` → `SAME_INODE` (the pair
/// `st_ino`, `st_dev`: same-inode.h:24-27). Here: the output port's own metadata (04 §9
/// `Output::target_meta`, which is `None` for a port with no OS file behind it — a pipe
/// to another stage, an in-process edge — just as GNU's `fstat` of a pipe is not a
/// character device), and one `stat` of `/dev/null` through the stage's file system. A
/// run whose stdout is /dev/null writes bytes nobody can read back, so grep skips
/// producing them: see [`Searcher::dev_null`].
fn dev_null_output(io: &mut StageIo, ctx: &RunCtx) -> bool {
    let Some(m) = io.out().target_meta() else {
        return false;
    };
    if m.kind != FileKind::Char {
        return false;
    }
    let Some(id) = m.identity() else {
        return false;
    };
    // grep.c:2885: a `/dev/null` that cannot be stated leaves the flag false.
    ctx.fs()
        .metadata(Path::new("/dev/null"), true)
        .ok()
        .and_then(|n| n.identity())
        == Some(id)
}

/// gnulib fts_open trims two or more trailing slashes down to one (lib/fts.c): the walk's
/// root path is `d/`, never `d//`. As there, only a name longer than two bytes is trimmed
/// (`if (2 < len && v[len - 1] == '/') while (1 < len && v[len - 2] == '/') --len;`), so
/// `//` stays `//` (GNU prints `//home/…`) and `///` becomes `/`. The operand's own name in
/// messages is left alone.
fn fts_trim(s: &OsStr) -> std::borrow::Cow<'_, OsStr> {
    let b = s.as_encoded_bytes();
    let mut len = b.len();
    if 2 < len && b[len - 1] == b'/' {
        while 1 < len && b[len - 2] == b'/' {
            len -= 1;
        }
    }
    if len == b.len() {
        return std::borrow::Cow::Borrowed(s);
    }
    std::borrow::Cow::Owned(crate::platform::os_from_bytes(&b[..len]))
}

pub fn run(a: &GrepArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    // `--version`/`--help` are acted on after the option loop (grep.c:2827-2840) and end
    // the run with status 0; an unrecognised `--color=WHEN` sets the same flag.
    if let Some(d) = a.display {
        let text = match d {
            Display::Help => crate::args::help_text(),
            Display::Version => crate::args::version_text(),
        };
        io.out().bytes(text.as_bytes());
        return Ok(Status::OK);
    }

    let ctx_ref: &RunCtx = ctx;
    let mut s = Searcher::new(a, ctx_ref, io);

    // The patterns, in the order the options gave them. `-f FILE` is read here, where the
    // reference reads it (grep.c:2614-2650): a file it cannot open is
    // `die (EXIT_TROUBLE, errno, "%s", optarg)` — one message and status 2.
    // `keys` was given but holds no pattern (`-f /dev/null`): grep.c:2842-2849 inverts
    // the match, drops `-w`/`-x` and leaves the empty pattern, which matches every line —
    // together, "match nothing". The shortcut below is grep.c:2910-2915's.
    let mut pats = match s.pattern_list() {
        Ok(p) => p,
        Err(()) => return Ok(s.finish()),
    };
    if !a.pats.is_empty() && pats.is_empty() {
        s.invert = !s.invert;
        s.word = false;
        s.line_match = false;
        pats.push(Pattern {
            bytes: Vec::new(),
            file: None,
            line: 1,
        });
    }

    // "If it is easy to see that matching cannot succeed (e.g., 'grep -f /dev/null'),
    // fail without reading the input" (grep.c:2910-2915). It comes before the patterns
    // are compiled (2977-2979), so `-m 0` and an all-empty `-v` pattern list end the run
    // with 1 and no message whatever the patterns are — `grep -m 0 -E '('` prints
    // nothing (REVIEW.md finding 5; `args::parse` skips compiling them for the same
    // reason).
    let all_empty = pats.iter().all(|p| p.bytes.is_empty());
    if (a.max_count == Some(0) || (all_empty && s.invert && !s.line_match && !s.word))
        && s.list != ListMode::NonMatching
    {
        return Ok(s.finish());
    }

    // Compiling is the reference's last step before any file is read (grep.c:2977-2979).
    // Every pattern it refuses gets its own message, in pattern order, and then the run
    // ends with status 2 (`dfasearch.c:264-266` reports each, 279-280 exits).
    s.engine = Engine::build(a, &pats);
    if !s.engine.err.is_empty() {
        for msg in s.engine.err.clone() {
            s.err_record(msg);
        }
        return Ok(s.finish());
    }
    // With every pattern compiled, `dfasearch.c:329` parses the whole pattern buffer
    // with the dfa, which warns for each operator it drops (`dfawarn`, dfasearch.c:
    // 57-60: `error (0, 0, "warning: %s", …)` — one line per operator of each distinct
    // pattern, in pattern order, before any file is read; `remove_duplicates`,
    // grep.c:157-190, drops a repeated pattern before the parse, so it warns once).
    // The note leaves the status alone, `-s` does not silence it, and `-q` still
    // hears it: `error (0, 0, …)` is not a `suppressible_error`.
    for w in s.engine.warnings.clone() {
        s.note(format!("warning: {w}"));
    }

    for t in s.targets() {
        if ctx_ref.cancelled() {
            return Ok(Status::cancelled());
        }
        match s.search_target(&t) {
            // `Ok(true)`: `-q` found its match. `Err(_)`: the output closed, and what was
            // written is written (04 §4).
            Ok(false) => {}
            _ => break,
        }
    }
    let _ = s.sink.drain();
    if s.quiet_done {
        return Ok(Status::OK);
    }
    Ok(s.finish())
}

impl Searcher<'_> {
    fn new<'b>(a: &'b GrepArgs, ctx: &'b RunCtx, io: &'b mut StageIo) -> Searcher<'b> {
        let len = |n: u64| i64::try_from(n).unwrap_or(i64::MAX);
        // `-C N` is the default an unset `-A`/`-B` falls back to (grep.c:2904-2907).
        let ctx_def = a.ctx_default.map(len);
        let out_before = a.ctx_before.map(len).or(ctx_def).unwrap_or(-1);
        let out_after = a.ctx_after.map(len).or(ctx_def).unwrap_or(-1);
        // grep.c:2878: `-q` never reaches the /dev/null test (`! exit_on_match`), and
        // needs none of it: the settings below are the same with `-q` alone.
        let dev_null = !a.quiet && dev_null_output(io, ctx);
        // `out_file` follows the arguments, except for `-r` with at most one operand,
        // which grep.c:1846-1848 settles on the first file's type.
        let undecided = a.prefix == PrefixMode::Unset && a.operands.len() <= 1 && a.recursive;
        let out_file = crate::text::out_file(a) && !(undecided && a.operands.is_empty());
        let mut ex = Exclude::default();
        // one list, in option order: `--exclude` first means a name matching neither list
        // is kept (`exclude.c:495-505`, measured against GNU)
        for (p, kind) in &a.file_patterns {
            ex.add_kind(p, *kind);
        }
        let mut exdir = Exclude::default();
        for p in &a.exclude_dir {
            exdir.add(p, false);
        }
        // grep.c:2895-2901: `-q` or a /dev/null stdout overrides the list modes, and
        // each of `-q`, the /dev/null stdout and a list mode overrides `-c`.
        let list = if a.quiet || dev_null {
            ListMode::No
        } else {
            a.list
        };
        let count = a.count && !(a.quiet || dev_null || a.list != ListMode::No);
        Searcher {
            a,
            ctx,
            sink: Sink::new(io, a, out_file),
            list,
            count,
            dev_null,
            engine: Engine::empty(),
            invert: a.invert,
            word: a.word,
            line_match: a.line_match,
            ex,
            exdir,
            out_before,
            out_after,
            used: false,
            errseen: false,
            any_matched: false,
            name: OsString::new(),
            blank_file: false,
            undecided_file: undecided,
            omit_dot_slash: a.recursive && a.operands.is_empty(),
            quiet_done: false,
        }
    }

    /// grep.c:3032: `return errseen ? EXIT_TROUBLE : status`, where `status` is "no file
    /// had a selected line". A `-q` match leaves earlier (grep.c:1490).
    fn finish(&self) -> Status {
        if self.errseen {
            Status::code(2)
        } else if self.any_matched {
            Status::OK
        } else {
            Status::code(1)
        }
    }

    // ------------------------------------------------------------------------ patterns

    /// The pattern list, reading every `-f` FILE in option order. grep.c:163-205 splits
    /// the joined buffer at each newline, and grep.c:2602-2611 ends every `-e` value with
    /// one — so `-e 'a\n'` is the two patterns `a` and the empty one.
    fn pattern_list(&mut self) -> Result<Vec<Pattern>, ()> {
        let mut out: Vec<Pattern> = Vec::new();
        for src in &self.a.pats {
            match src {
                PatSrc::Inline(v) => {
                    for (i, one) in v.split(|&b| b == b'\n').enumerate() {
                        out.push(Pattern {
                            bytes: one.to_vec(),
                            file: None,
                            line: i + 1,
                        });
                    }
                }
                PatSrc::File(f) => {
                    let body = self.read_pattern_file(f)?;
                    if body.is_empty() {
                        continue;
                    }
                    // grep.c:2658-2660: a file that ends without a newline is read as if it
                    // had one, so its last line is a pattern too: the split leaves a
                    // trailing empty element only when the file ended with a newline.
                    let mut pats: Vec<Vec<u8>> =
                        body.split(|&b| b == b'\n').map(|s| s.to_vec()).collect();
                    if pats.last() == Some(&Vec::new()) {
                        pats.pop();
                    }
                    for (i, one) in pats.into_iter().enumerate() {
                        out.push(Pattern {
                            bytes: one,
                            file: Some(f.clone()),
                            line: i + 1,
                        });
                    }
                }
            }
        }
        Ok(out)
    }

    /// The bytes of a `-f` FILE; `-` is the stage input.
    fn read_pattern_file(&mut self, f: &OsStr) -> Result<Vec<u8>, ()> {
        let mut ops = self.sink.io.open_operands(self.ctx, &[OsString::from(f)]);
        let mut op = match ops.next() {
            None => return Err(()),
            Some(Ok(o)) => o,
            Some(Err(e)) => {
                self.io_error(f.as_encoded_bytes(), e.io());
                return Err(());
            }
        };
        let mut buf: Vec<u8> = Vec::new();
        let mut chunks = op.input.chunks();
        while let Some(c) = chunks.next_chunk() {
            match c {
                Ok(b) => buf.extend_from_slice(b),
                Err(e) => {
                    self.io_error(f.as_encoded_bytes(), &e);
                    return Err(());
                }
            }
        }
        Ok(buf)
    }

    // ------------------------------------------------------------------------- targets

    /// What to search: the operands, or `.` with `-r` and none, or the stage input
    /// (grep.c:3003-3025).
    fn targets(&self) -> Vec<Target> {
        if !self.a.operands.is_empty() {
            return self.a.operands.iter().cloned().map(Target::Given).collect();
        }
        if self.a.recursive {
            return vec![Target::Given(OsString::from("."))];
        }
        vec![Target::Stdin]
    }

    /// One command-line target: the stage input, a directory to walk, or a file. True
    /// ends the run.
    fn search_target(&mut self, t: &Target) -> Result<bool, Flow> {
        let (path, display): (OsString, OsString) = match t {
            Target::Stdin => (OsString::from("-"), OsString::from(self.stdin_name())),
            Target::Given(o) if o == "-" => {
                (OsString::from("-"), OsString::from(self.stdin_name()))
            }
            Target::Given(o) => (o.clone(), o.clone()),
        };
        if path == "-" {
            self.set_out_file(false);
            return self.search_file(OsStr::new("-"), &display);
        }
        let md = match self.ctx.fs().metadata(Path::new(&path), true) {
            Ok(m) => m,
            Err(e) => {
                self.io_error(display.as_encoded_bytes(), &e);
                return Ok(false);
            }
        };
        self.set_out_file(md.kind == FileKind::Dir);
        if md.kind == FileKind::Dir && self.a.recursive {
            // A command-line directory is checked against `--exclude-dir`, unanchored,
            // before it is walked (grep.c:845-858, 1841-1844).
            if !self.omit_dot_slash && self.exdir.excludes(display.as_encoded_bytes(), true) {
                return Ok(false);
            }
            // fts starts the ancestor chain with the operand itself (find.c:204-206).
            let mut anc = Vec::new();
            if let (Some(dev), Some(ino)) = (md.dev, md.inode) {
                anc.push((dev, ino));
            }
            return self.walk(Path::new(&path), &display, &anc);
        }
        // A command-line operand is checked against `--include`/`--exclude` too; a
        // directory without `-r` is opened and fails to read, as grep's is.
        if md.kind != FileKind::Dir && self.ex.excludes(display.as_encoded_bytes(), true) {
            return Ok(false);
        }
        self.search_file(&path, &display)
    }

    /// The name the reference prints for the stage input: `--label`, else
    /// `(standard input)` (grep.c:652-658, 1943).
    fn stdin_name(&self) -> String {
        match &self.a.label {
            Some(l) => l.to_string_lossy().into_owned(), // lint: allow(lossy) a name in a message
            None => STDIN_NAME.to_string(),
        }
    }

    /// grep.c:1846-1848: with the prefix undecided, the first file that can be stated
    /// decides it for the whole run. The text formatter is built from the arguments,
    /// which always ask for a prefix with `-r`, so a run that decided otherwise blanks
    /// the `file` field of its rows; the formatter prints nothing for a blank name.
    fn set_out_file(&mut self, is_dir: bool) {
        if !self.undecided_file {
            return;
        }
        self.undecided_file = false;
        self.sink.fmt.out_file = is_dir;
        self.blank_file = !is_dir;
    }

    /// The `-r`/`-R` walk. `fts` opens each entry in its parent; the names printed are
    /// the path as given, with the `./` of the implicit `.` dropped (grep.c:1665-1670).
    /// `ancestors` is the `(st_dev, st_ino)` of the directories on the way down, the same
    /// chain `fts` compares against to recognise a loop (`fts.c:623-637`).
    fn walk(
        &mut self,
        path: &Path,
        display: &OsStr,
        ancestors: &[(u64, u64)],
    ) -> Result<bool, Flow> {
        let dir = match self.ctx.fs().open_dir(path, true) {
            Ok(d) => d,
            Err(e) => {
                self.io_error(display.as_encoded_bytes(), &e);
                return Ok(false);
            }
        };
        let follow = self.a.deref_recursive;
        // fts_open trims two or more trailing slashes down to one (lib/fts.c), so the
        // walk's names never double the slash; messages about the operand itself keep
        // what the user wrote (grep: `d//`: No such file or directory).
        let base = fts_trim(display);
        let (entries, list_err) = dir.entries();
        for e in entries {
            if self.ctx.cancelled() {
                return Err(Flow::Stop);
            }
            let child = self.child(&base, &e.name);
            // `skipped_file (ent->fts_name, false, …)` comes first (grep.c:1662-1668),
            // before the entry is opened or its type looked at, so a name the globs skip
            // is never stat-ed and never reported (REVIEW.md finding 7). `skipped_file`
            // chooses its list by the type (lib/exclude.c:479-491): the `--exclude-dir`
            // patterns for a directory, the `--include`/`--exclude` pair for anything
            // else — including an entry whose type cannot be had, which fts reports as
            // FTS_NS and grep.c:1692-1695 turns into an error only for an entry that
            // passed. So the type is read without complaining, and its error is given
            // only once the filters have kept the entry.
            // The type is asked of the entry itself where readdir is definite about it,
            // but a directory and a followed link are stat-ed as fts does: the first for
            // the `(st_dev, st_ino)` the loop check needs, the second for what it points
            // at. `-r` leaves a link alone without looking (grep.c:1731-1734).
            let need_stat = match e.kind {
                None => true,
                Some(FileKind::Dir) => true,
                Some(FileKind::Symlink) => follow,
                Some(_) => false,
            };
            let mut meta_err = None;
            let mut id = None;
            let kind = if need_stat {
                match dir.metadata_at(&e.name, follow) {
                    Ok(m) => {
                        if let (Some(dev), Some(ino)) = (m.dev, m.inode) {
                            id = Some((dev, ino));
                        }
                        Some(m.kind)
                    }
                    Err(err) => {
                        meta_err = Some(err);
                        None
                    }
                }
            } else {
                e.kind
            };
            if kind == Some(FileKind::Dir) {
                // A directory found in the tree is tested by its own component.
                if self.exdir.excludes(e.name.as_encoded_bytes(), false) {
                    continue;
                }
            } else if self.ex.excludes(e.name.as_encoded_bytes(), false) {
                continue;
            }
            if let Some(err) = meta_err {
                self.io_error(child.as_encoded_bytes(), &err);
                continue;
            }
            match kind {
                Some(FileKind::Dir) => {
                    // A directory already on the way down is a loop: `fts` compares the
                    // entry's `(st_dev, st_ino)` with the directories it is inside
                    // (fts.c:623-637) and answers FTS_DC, and grep.c:1684-1687 prints
                    // `<name>: warning: recursive directory loop` without entering it
                    // (REVIEW.md finding 8). `error (0, 0, …)` does not set `errseen`, so
                    // the status is untouched; `-s` hides the warning (1685).
                    if let Some(i) = id {
                        if ancestors.contains(&i) {
                            if !self.a.suppress_errors {
                                self.note(format!(
                                    "{}: warning: recursive directory loop",
                                    child.to_string_lossy() // lint: allow(lossy) a name in a message
                                ));
                            }
                            continue;
                        }
                        let mut deeper = ancestors.to_vec();
                        deeper.push(i);
                        if self.walk(Path::new(&child), &child, &deeper)? {
                            return Ok(true);
                        }
                    } else if self.walk(Path::new(&child), &child, ancestors)? {
                        return Ok(true);
                    }
                }
                // `-r` leaves a link found in the tree alone (grep.c:1731-1734 skips
                // `FTS_SL`; grep.c:1757-1765 makes an `O_NOFOLLOW` open of one silent).
                Some(FileKind::Symlink) if !follow => continue,
                Some(FileKind::File) => {
                    if self.search_file(&child, &child)? {
                        return Ok(true);
                    }
                }
                // Devices, FIFOs and sockets are not read inside a tree (the default
                // `--devices=read-command-line`, grep.c:1697-1712). `-R` is the exception:
                // grep.c:3007-3008 turns that default into `read` whenever `FTS_LOGICAL`
                // is set, so GNU opens a FIFO found in the tree and blocks there. We do not
                // (NOTES.md, Known differences): a stage that blocks on a FIFO never ends.
                _ => continue,
            }
        }
        if let Some(e) = list_err {
            self.io_error(display.as_encoded_bytes(), &e);
        }
        Ok(false)
    }

    /// The name of a directory entry, as the reference prints it: the parent's name plus
    /// the component, without the `./` of the implicit `.` (grep.c:1665-1670). The `/` is
    /// appended only when the parent's name does not already end in one (NAPPEND,
    /// lib/fts.c): an operand `d/` keeps its own slash.
    fn child(&self, display: &OsStr, name: &OsStr) -> OsString {
        let mut s = OsString::new();
        if !(self.omit_dot_slash && display == OsStr::new(".")) {
            s.push(display);
            if !display.as_encoded_bytes().ends_with(b"/") {
                s.push("/");
            }
        }
        s.push(name);
        s
    }

    // ------------------------------------------------------------------------ one file

    /// Read one file (or the stage input) and select its lines. True ends the run.
    fn search_file(&mut self, path: &OsStr, display: &OsStr) -> Result<bool, Flow> {
        self.name = OsString::from(display);
        let mut ops = self
            .sink
            .io
            .open_operands(self.ctx, &[OsString::from(path)]);
        let mut op = match ops.next() {
            None => return Ok(false),
            Some(Ok(o)) => o,
            Some(Err(e)) => {
                self.io_error(display.as_encoded_bytes(), e.io());
                return Ok(false);
            }
        };
        let term = if self.a.null_data { 0u8 } else { b'\n' };
        let mut f = File::new(self.a.max_count);
        // grep.c:1525 `outleft = max_count`: a negative `-m` is kept as a negative
        // `outleft`, and 1411 (`n < outleft`) then prints none of the lines `-v` selects
        // while 1430-1431 still owe their context and mark the group used — a hidden run
        // (REVIEW.md round 2 follow-up 5). Without `-v` the matched line is printed by
        // 1421-1428 with no such test, so nothing is hidden there.
        f.hidden = self.invert && self.a.max_count.is_some_and(|m| m < 0);
        let mut carry: Vec<u8> = Vec::new();
        let mut region: Vec<u8> = Vec::new();
        let mut read_err: Option<std::io::Error> = None;
        let mut stop = false;
        {
            let mut chunks = op.input.chunks();
            while !stop {
                // One of the reference's read buffers: what the previous buffer left
                // behind, plus `GNU_WINDOW` new bytes (grep.c:886, 947-1040). The
                // reference decides "binary" per buffer, before it scans the buffer
                // (grep.c:1554-1566), so the stage's chunks are grouped into those same
                // windows: a NUL in window K stops the line output from window K on.
                // Each window is one pass of the reference's scan, and a pass ends by
                // paying what it owes and forgetting what its next buffer does not keep:
                // see `end_pass`, called where a window is scanned.
                // The core's stream reads start small (16 KiB, doubling), so a window
                // is filled from as many reads as it takes.
                let chunk = match chunks.next_chunk_max(GNU_WINDOW as usize) {
                    None => break, // EOF
                    Some(Err(e)) => {
                        read_err = Some(e);
                        break;
                    }
                    Some(Ok(c)) => c,
                };
                if self.ctx.cancelled() {
                    return Err(Flow::Stop);
                }
                if carry.is_empty() && chunk.len() == GNU_WINDOW as usize {
                    // A whole window in one chunk, no carry: decide and scan in place.
                    if self.binary_decision(self.window_has_nul(&f, chunk), &mut f)? {
                        stop = true;
                        break;
                    }
                    let scan: &[u8] = if f.binary {
                        // A binary file has its NULs replaced, which the core's buffer is
                        // not ours to change: that copy goes through `region`.
                        region.clear();
                        region.extend_from_slice(chunk);
                        zap_nuls(&mut region[..], term);
                        &region[..]
                    } else {
                        chunk
                    };
                    if self.scan_lines(scan, &mut f, &mut carry)? {
                        stop = true;
                        break;
                    }
                    let lim = f.off;
                    self.end_pass(&mut f, lim)?;
                } else if !carry.is_empty() && chunk.len() == GNU_WINDOW as usize && !f.binary {
                    // A carry and a whole window in one chunk. Only the line the carry
                    // began needs the two pieces joined; the lines after it lie whole in
                    // this chunk, so the buffer is searched where it lies — copying the
                    // chunk into `region` would read the file's bytes twice.
                    // The join is what `region` did implicitly: that one line is the only
                    // one whose bytes are in two places, and it goes to the per-line
                    // question, as a buffer search must not be asked about a line it
                    // cannot see whole.
                    // The window of the binary decision is still the carry plus this
                    // chunk: the carry's bytes were looked at by the previous window, so
                    // asking only about the chunk is the same question (grep.c:1554-1566).
                    if self.binary_decision(self.window_has_nul(&f, chunk), &mut f)? {
                        stop = true;
                        break;
                    }
                    match memchr::memchr(term, chunk) {
                        // Still no whole line: the carry keeps growing, as in `region`.
                        None => carry.extend_from_slice(chunk),
                        Some(i) => {
                            let mut line = std::mem::take(&mut carry);
                            line.extend_from_slice(&chunk[..i]);
                            if self.one_line(&line, 1, &mut f, None)? {
                                stop = true;
                                break;
                            }
                            if self.scan_lines(&chunk[i + 1..], &mut f, &mut carry)? {
                                stop = true;
                                break;
                            }
                            let lim = f.off;
                            self.end_pass(&mut f, lim)?;
                        }
                    }
                } else {
                    // A carry or a short read: the window goes through `region`, topped
                    // up to a full `GNU_WINDOW` of new bytes.
                    region.clear();
                    region.extend_from_slice(&carry);
                    region.extend_from_slice(chunk);
                    let mut new_bytes = chunk.len() as u64;
                    'top: loop {
                        if new_bytes == GNU_WINDOW {
                            break 'top;
                        }
                        match chunks.next_chunk_max((GNU_WINDOW - new_bytes) as usize) {
                            None => break 'top, // EOF
                            Some(Err(e)) => {
                                read_err = Some(e);
                                break 'top;
                            }
                            Some(Ok(c)) => {
                                region.extend_from_slice(c);
                                new_bytes += c.len() as u64;
                            }
                        }
                    }
                    if read_err.is_some() {
                        break;
                    }
                    if self.binary_decision(self.window_has_nul(&f, &region), &mut f)? {
                        stop = true;
                        break;
                    }
                    if f.binary {
                        zap_nuls(&mut region[..], term);
                    }
                    if self.scan_lines(&region[..], &mut f, &mut carry)? {
                        stop = true;
                        break;
                    }
                    let lim = f.off;
                    self.end_pass(&mut f, lim)?;
                }
            }
            if !stop && !carry.is_empty() {
                // The last line had no terminator; grep appends one and scans it in the
                // residue block, which pays what is still owed but resets nothing, the
                // pass before it having done that (grep.c:1635-1641).
                let l = std::mem::take(&mut carry);
                self.one_line(&l, 0, &mut f, None)?;
            }
        }
        if let Some(e) = read_err {
            self.io_error(display.as_encoded_bytes(), &e);
        }
        // grep.c:1637-1641, the residue block: a file whose last line has no terminator
        // has that line scanned on its own and pays the context still owed over it. Where
        // the file ends with a whole line there is nothing to pay here: `end_pass` paid it
        // at the end of the last pass, and `finish_grep` pays nothing.
        if !self.file_quiet(&f) {
            let lim = f.off;
            while f.pending > 0 {
                if !self.pending_token(&mut f, lim)? {
                    break;
                }
                f.pending -= 1;
            }
        }
        self.after_file(&mut f)?;
        if self.a.quiet && self.any_matched {
            self.quiet_done = true;
            return Ok(true);
        }
        Ok(false)
    }

    /// Whether a buffer holds a NUL, which is the first question the reference asks of it
    /// (grep.c:1554-1556). It is asked once per file: once `nlines_first_null` is set the
    /// file is binary and the buffers are no longer looked at for it (`nlines_first_null
    /// < 0` is part of the test there), and it is never asked when the NULs are ordinary
    /// bytes (`-a`, `-z`) or when the terminator is the NUL itself.
    fn window_has_nul(&self, f: &File, buf: &[u8]) -> bool {
        !self.binary_off() && !f.binary && memchr::memchr(0, buf).is_some()
    }

    /// Whether NUL bytes in the data are ordinary bytes (`-a`, `-z`).
    fn binary_off(&self) -> bool {
        self.a.binary == BinMode::Text || self.a.null_data
    }

    /// The per-buffer binary decision (grep.c:1554-1566): a NUL in this buffer makes
    /// the file binary before any of the buffer is scanned; from here on no line is
    /// printed, though the matches are still counted (the note, the exit status).
    /// Returns whether the search stops here.
    fn binary_decision(&self, has_nul: bool, f: &mut File) -> Result<bool, Flow> {
        let term = if self.a.null_data { 0u8 } else { b'\n' };
        if !self.binary_off() && term != 0 && !f.binary && has_nul {
            if self.a.binary == BinMode::WithoutMatch {
                // `--binary-files=without-match`: the file has no matches at all
                // (grep.c:1567).
                f.count = 0;
                return Ok(true);
            }
            f.binary = true;
            f.first_null = f.count as i64;
            if !self.count {
                f.quiet = true;
                f.done = true;
            }
        }
        Ok(false)
    }

    /// The whole lines of a scanned buffer (grep.c:1577-1586): the tail, waiting for
    /// the next buffer, goes into `carry`. Returns whether the search stops here.
    fn scan_lines(&mut self, scan: &[u8], f: &mut File, carry: &mut Vec<u8>) -> Result<bool, Flow> {
        let term = if self.a.null_data { 0u8 } else { b'\n' };
        carry.clear();
        let cut = memchr::memrchr(term, scan).map_or(0, |i| i + 1);
        if cut < scan.len() {
            carry.extend_from_slice(&scan[cut..]);
        }
        // The reference asks its matcher about the *buffer*, not the line: `grepbuf`
        // passes `execute` everything from the current position to `lim` (grep.c:1468),
        // `EGexecute` searches that range and answers with one line (dfasearch.c:596-599),
        // and the caller continues at the line after it (grep.c:1463) — or stops, when the
        // search says there is no candidate left (grep.c:1470-1474). The same division
        // here (matcher.rs, `Scan`): one search of the buffer with the `M` forms of the
        // patterns answers for whole stretches of lines at once — a line with no candidate
        // in it cannot match, a line holding a whole match does match, and only a line
        // whose candidate reaches past its end is judged one by one, exactly as before.
        // Where that search cannot stand in for the per-line question (`--null-data`, a
        // `\``/`\'` pattern, a pattern the engine will not build twice) every line is
        // judged, as it was.
        let mut sc = self.engine.scan();
        let mut pos = 0usize;
        while pos < cut {
            let end = memchr::memchr(term, &scan[pos..cut]).map_or(cut, |i| pos + i);
            // grep.c:1599: past `-m` the matcher is not asked again, so neither is the
            // buffer search.
            let selectable = f.outleft != 0;
            let known = if !selectable {
                Some(false)
            } else {
                match sc.as_mut() {
                    None => None,
                    Some(c) => match c.verdict(scan, pos, end) {
                        Verdict::No => Some(false),
                        Verdict::Yes => Some(true),
                        Verdict::Maybe => None,
                    },
                }
            };
            if known == Some(false) && self.walk_free(f) {
                // This line holds no candidate, and nothing this run does depends on the
                // lines that cannot match — so go to the line that holds the next
                // candidate, or to the end of what this buffer can walk, in one step. The
                // reference walks to the next matching line the same way (`p = endp`,
                // grep.c:1463) and leaves the rest of the buffer unexamined when its
                // search reports none (grep.c:1470-1474); this reads nothing, and only
                // counts lines where a line number can reach the output.
                let next = match sc.as_mut().and_then(|c| c.after(scan, pos)) {
                    Some(p) if p < cut => p,
                    _ => cut,
                };
                let stop = match memchr::memrchr(term, &scan[pos..next]) {
                    Some(i) => pos + i + 1,
                    None => pos,
                };
                if stop > pos {
                    f.off += (stop - pos) as u64;
                    if self.wants_lineno() {
                        f.lineno += memchr::memchr_iter(term, &scan[pos..stop]).count() as u64;
                    }
                    pos = stop;
                    if pos >= cut {
                        // grep.c:1602-1604: with `-m` spent and the trailing context
                        // printed, the file is over.
                        return Ok(f.outleft == 0 && f.pending == 0);
                    }
                    continue;
                }
            }
            if self.one_line(&scan[pos..end], 1, f, known)? {
                return Ok(true);
            }
            pos = end + 1;
        }
        Ok(false)
    }

    /// Whether a line number can reach the output at all: text shows one only with `-n`
    /// (`text.rs`), and a stage output only for the column the settled mask asks for
    /// (04 §2.2). Where it cannot, passing over lines does not have to count them.
    fn wants_lineno(&self) -> bool {
        self.sink.text && self.a.line_number
            || !self.sink.text && self.sink.present.get(1) == Some(&true)
    }

    /// Whether the rest of a buffer can be passed over rather than walked: the search has
    /// run out of candidates, and nothing this run would do with a line that cannot match
    /// — no `-v` (it selects every one of them), no context option at all (`-A`/`-B`/`-C`)
    /// and no trailing context owed (`f.pending`).
    ///
    /// "No context option" means `out_before`/`out_after` at their `-1` ("none"), not `0`:
    /// with any of them in effect — even `-A 0` — the lines between two groups decide the
    /// group separator (`row()` reads `f.lastout`) and `-B` keeps a ring of them
    /// (`f.before`); a walk that steps over lines cannot answer either.
    fn walk_free(&self, f: &File) -> bool {
        !self.invert && !self.has_context() && f.pending == 0 && f.before.is_empty()
    }

    /// `out_quiet = count_matches | done_on_match` (grep.c:2902), and the same for one
    /// file once it was found binary (grep.c:1561).
    fn out_quiet(&self) -> bool {
        self.count || self.a.quiet || self.dev_null || self.list != ListMode::No
    }

    fn file_quiet(&self, f: &File) -> bool {
        self.out_quiet() || f.quiet
    }

    /// `done_on_match`: `-l`, `-L`, `-q` and a /dev/null stdout stop at the first
    /// selected line of the file (grep.c:2897-2901). It is per file: `grep()` keeps the
    /// value it had and restores it at `finish_grep` (grep.c:1511, 1602-1604, 1646), so
    /// the next file is opened, read and reported on as ever.
    fn done_on_match(&self) -> bool {
        self.a.quiet || self.dev_null || self.list != ListMode::No
    }

    fn file_done(&self, f: &File) -> bool {
        self.done_on_match() || f.done
    }

    /// One input line of `len` bytes whose terminator was `term_len` bytes: select it,
    /// print it, or hold it as context. True ends the file. `known` is what the buffer
    /// search settles about this line — that a match lies in it, or that none can start in
    /// it — and the per-line judge is then not asked; `None` means it must be.
    fn one_line(
        &mut self,
        line: &[u8],
        term_len: usize,
        f: &mut File,
        known: Option<bool>,
    ) -> Result<bool, Flow> {
        let (off, lineno) = (f.off, f.lineno);
        if self.out_before > 0 {
            f.starts.push_back(off);
            // `saturating`: a context of INT64_MAX is a real value (`-C 99999999999999999999`),
            // and its `+ 1` is not.
            while f.starts.len() as i64 > self.out_before.saturating_add(1) {
                f.starts.pop_front();
            }
        }
        f.off += line.len() as u64 + term_len as u64;
        f.lineno += 1;
        // The window `prpending` prints from: `out_after` lines is enough while every
        // group prints a line of itself, because that line moves `lastout` up to it. A
        // hidden run prints none of its own, so `lastout` stays behind and the lines a
        // later print needs are already behind us — keep them too (grep.c:1354-1361
        // prints from `lastout`; REVIEW.md round 2 follow-up 5). `reached_output` drops
        // what `lastout` has passed, so the window is never more than the lines that
        // could still be printed from it.
        if self.out_after > 0 && ((f.after.len() as i64) < self.out_after || f.hidden) {
            f.after.push_back((off, f.off, lineno, line.to_vec()));
        }
        // grep.c:1599 (`if (outleft)`) and 1601: once the count is used up the matcher is
        // not run again; only the trailing context is still printed.
        // A negative `-m` has not used its count up: `outleft` stays non-zero, so the
        // scan goes on (grep.c:1599 `if (outleft)`, 1602).
        let selectable = f.outleft != 0;
        let matched = known.unwrap_or_else(|| self.engine.matches(line));
        // `prtext` prints the lines of a rejected run under `n < outleft` (1409-1419) and
        // a matched line unconditionally (1421-1430), so a negative `-m` selects none of
        // the lines `-v` would print, and all of the ones it would not: `-v -m -1 Q f`
        // prints nothing and leaves 1, `-c -v -m -1 Q f` answers `0`, `-m -1 Q f` prints
        // every match (REVIEW.md finding 6). What it does not hide is the *finding*: a
        // rejected run still reaches `prtext` (1482-1485), and right after it
        // `done_on_match` — which `-q` sets along with `exit_on_match` (2897-2900) —
        // ends the whole run at 1487-1490 with `exit (errseen ? exit_failure :
        // EXIT_SUCCESS)`, before any count is weighed: `-q -v -m -1 Q f` exits 0
        // (REVIEW.md round 2 finding 3; `-C 2`, `-m -2` change nothing).
        // Nor does it hide the run's *context*: `n = 0` leaves `outleft` negative
        // (1432 `outleft -= n`, so 1487 and 1639 never end the scan and 1640 leaves the
        // count at 0), while 1430 still sets `pending = MAX (0, out_after)` and 1431
        // `used = true` — both outside the print loops, both keyed on `out_quiet` alone.
        // A rejected run with a context option in effect therefore prints the trailing
        // context the previous run left owed (1371-1372 and 1354-1361), the separator
        // (1389-1396) and its own leading context (1380-1386, 1398-1404): `grep -v -m -1
        // -A 1 Q f` prints `x`, `--`, `Q`, `--`, `y` over `x Q y Q z` and exits 1
        // (REVIEW.md round 2 follow-up 5; the `f.after` window and the end-of-file print
        // in `search_one` are what makes those lines reachable).
        let found = matched != self.invert;
        let selected = selectable && found && (!self.invert || 0 < f.outleft || self.a.quiet);
        // A hidden run's lines are a group just the same: `prtext` walks them, prints the
        // context owed and the separator, and sets `pending` and `used` (1371-1372,
        // 1389-1396, 1430-1431). Only its own lines are skipped, by the `n < outleft`
        // test of 1411 — which is also why they are not counted and use up nothing.
        let hidden = f.hidden && found && !selected;
        if selected || hidden {
            // A line that directly continues the run already being printed is part of that
            // group: with `-v` the reference prints the whole run in one `prtext` call
            // (grep.c:1484-1486), so it is never separated from itself (REVIEW.md finding 11
            // reached this through `-v1` over `invalid-utf8`).
            let continues = self.invert && f.run_prev == Some(off);
            // One `prtext` call covers a whole run (1484-1486), so what it owes is paid
            // once, at its start. A hidden run's continuation lines are inside that group:
            // paying or draining again at one of them would print the run's earlier lines
            // as context of themselves. A run whose lines are printed pays at every line,
            // and cannot owe one twice: the print moves `lastout` past the line before it,
            // and `lim <= s` in `pending_token` stops there.
            let owed = !(f.hidden && continues);
            f.run_prev = Some(f.off);
            if selected {
                f.count += 1;
                f.outleft = f.outleft.saturating_sub(1);
            }
            // `used = true` belongs to `prtext` (1431), which `grepbuf` has finished
            // before it consults `done_on_match` (1489-1493): a file whose lines are
            // never printed — one found binary (grep.c:1560 sets `out_quiet` on the
            // first NUL, and its first selected line is still handed to `prtext`), or a
            // quiet run — still marks a group used, and the *next* group is separated
            // (REVIEW.md round 2 finding 1: `-A 1` over a binary file, `--` before the
            // next file's match). Round 1's finding 10 set this below, after this
            // group's own separator check — `prtext` sets it too late to separate the
            // group that printed it; a quiet file returned here before reaching it.
            if self.file_quiet(f) {
                self.used = true;
                f.before.clear();
                return Ok(self.file_done(f));
            }
            // grep.c:1369-1370: before the group, `prtext` pays the trailing context it still
            // owes — from `lastout` up to this line, not from the line after the match.
            if owed {
                while f.pending > 0 {
                    if !self.pending_token(f, off)? {
                        break;
                    }
                    f.pending -= 1;
                }
            }
            let group = self.group_start(off, f);
            // Pitfall 3: the group separator goes between two groups that are not adjacent
            // in the file (grep.c:1385-1395).
            // `--no-group-separator` sets `group_separator = NULL`: the whole separator
            // line, its newline included, is skipped (grep.c:1391-1395).
            if self.has_context()
                && self.used
                && !continues
                && f.lastout != Some(group)
                && !self.a.sep_off
            {
                self.row(0, 0, b"", b"", Kind::Separator, 0)?;
            }
            // `used = true` belongs to `prtext`, not to a line that reached the output:
            // 1431 sets it after the print loops whatever `print_line_head` refused
            // (grep.c:1159-1168 drops a line the encoding check rejects), so a group of
            // suppressed lines still marks one as used and the next group is separated
            // (REVIEW.md finding 10). (A quiet file set it above, before its early
            // return; `prtext` has no third way out.)
            self.used = true;
            if owed {
                let held: Vec<(u64, u64, u64, Vec<u8>)> = f.before.drain(..).collect();
                for (s, e, n, ctx) in &held {
                    if self.line_row(ctx, *s, *n, Kind::Context, f)? {
                        self.reached_output(f, *e);
                    }
                }
            }
            // `prline` returns at 1304 when `print_line_head` refuses the line, before the
            // `lastout = lim` of 1348: a line dropped by the encoding check is not the end
            // of a group, so the next group is separated from what came before it
            // (REVIEW.md finding 10).
            // A hidden run's own line never reaches `prline`: the loop that would print it
            // is guarded by `n < outleft` (grep.c:1411), which a negative `outleft` fails
            // (REVIEW.md round 2 follow-up 5). It is not `Kind::Match` with an empty text:
            // that would be a row, and a row is an output.
            if hidden {
                // Its lines are not in the output, so they stay available as the leading
                // context of a later run: `prtext` walks back over up to `out_before`
                // lines from the run's start (1381-1385) whatever those lines matched
                // (REVIEW.md round 2 follow-up 5: `-v -m -1 -B 2` over `x Q Q Q y Q z`
                // prints the rejected `y`).
                self.keep_before(f, off, lineno, line);
                f.pending = if self.out_after >= 0 {
                    self.out_after as u64
                } else {
                    0
                };
                return Ok(self.file_done(f));
            }
            if self.line_row(line, off, lineno, Kind::Match, f)? {
                self.reached_output(f, f.off);
            }
            f.pending = if self.out_after >= 0 {
                self.out_after as u64
            } else {
                0
            };
            return Ok(self.file_done(f) || f.outleft == 0 && f.pending == 0);
        }
        if f.pending > 0 {
            // One token of the trailing context owed. The reference pays it in one loop at
            // the next match or at the end of the buffer; paying it as the lines come to us
            // gives the same output, in the same order, and the same count.
            if !self.file_quiet(f) && self.pending_token(f, f.off)? {
                f.pending -= 1;
            }
            // This line is still owed as leading context by a later group, unless the print
            // above put it in the output: `f.lastout` is at its end exactly then.
            if f.hidden && f.lastout != Some(f.off) {
                self.keep_before(f, off, lineno, line);
            }
            return Ok(false);
        }
        self.keep_before(f, off, lineno, line);
        Ok(f.outleft == 0 && f.pending == 0)
    }

    /// The `-B` window: the last `out_before` lines, which a later group walks back over
    /// for its leading context (`p` in `prtext`, grep.c:1381-1385, bounded by `bp`). A line
    /// that reached the output is not kept there: `lastout` is past it, the walk cannot
    /// reach it, and printing it again would repeat a line already in the output.
    fn keep_before(&self, f: &mut File, off: u64, lineno: u64, line: &[u8]) {
        if self.out_before > 0 {
            f.before.push_back((off, f.off, lineno, line.to_vec()));
            while f.before.len() as i64 > self.out_before {
                f.before.pop_front();
            }
        }
    }

    /// The end of a scan pass — one of the reference's read buffers (grep.c:1596-1617).
    /// A pass scans up to the last whole line of its buffer (`lim`) and ends by paying the
    /// trailing context it still owes over that line and the ones before it (1600-1601),
    /// then keeping only what the next buffer needs: the `out_before` whole lines before
    /// that point, plus the incomplete line that follows it (1607-1617). Everything older
    /// is out of reach: the next pass walks back no further than `bufbeg`, and a
    /// trailing-context print starts there (`bp = lastout ? lastout : bufbeg`, 1378;
    /// `prpending` 1354-1357). So a hidden run's unread context dies at a pass boundary,
    /// and a group that starts on the far side of one is a new group: the next `grepbuf`
    /// call hands `prtext` a run of its own (1482-1485).
    ///
    /// This is where the reference's read windows show through in the output. Over a file
    /// of 48-byte lines, `grep -v -m -1 -A 1 Q edgeA` prints the second line, then the
    /// three lines after the 98304th byte — the first line of the next buffer — and
    /// nothing between them, because the hidden run's owed context was paid in the pass
    /// that read it (REVIEW.md round 2 follow-up 5). `lim` is where its last whole line
    /// ended; a file whose last line has no terminator ends its last pass there, and that
    /// line is scanned in the residue block, which pays but does not reset (1635-1641).
    fn end_pass(&mut self, f: &mut File, lim: u64) -> Result<(), Flow> {
        // 1596-1601: a pass with whole lines to scan pays what it still owes over them
        // before it ends. A group's own print cannot have paid it — a hidden run prints no
        // line of itself, so its `pending` is still owed here, and the lines it would
        // print are in this pass, not the next one: `grep -v -m -1 -A 1 Q nt8` over
        // `x Q z y` prints `x`, `--`, `Q`, `--`, `y`.
        if lim > f.floor && !self.file_quiet(f) {
            while f.pending > 0 {
                if !self.pending_token(f, lim)? {
                    break;
                }
                f.pending -= 1;
            }
        }
        // 1607-1612: where the retained region begins — the same walk `group_start` does,
        // bounded by the last line that reached the output.
        let bound = f.lastout.unwrap_or(f.floor);
        let mut steps = self.out_before.max(0) as usize;
        let mut keep = lim;
        for &s in f.starts.iter().rev() {
            if steps == 0 || keep <= bound || s < bound {
                break;
            }
            if lim <= s {
                continue;
            }
            keep = s;
            steps -= 1;
        }
        f.floor = keep;
        // 1614: only a print that ends exactly where the retained region begins carries
        // over; anything older is gone, and with it the adjacency test of the next group.
        if f.lastout != Some(keep) {
            f.lastout = None;
        }
        f.run_prev = None;
        while f.after.front().is_some_and(|n| n.0 < keep) {
            f.after.pop_front();
        }
        while f.before.front().is_some_and(|n| n.0 < keep) {
            f.before.pop_front();
        }
        Ok(())
    }

    /// A line reached the output: `prline`'s `lastout = lim` (grep.c:1348). The lines that
    /// end at or before it are no longer owed as trailing context.
    fn reached_output(&self, f: &mut File, end: u64) {
        f.lastout = Some(end);
        while f.after.front().is_some_and(|n| n.1 <= end) {
            f.after.pop_front();
        }
        // A hidden run keeps lines it has not printed in both windows (see `keep_before`);
        // once one of them is printed it is out of the walk's reach as well.
        while f.before.front().is_some_and(|n| n.1 <= end) {
            f.before.pop_front();
        }
    }

    /// One token of `prpending` (grep.c:1354-1361): print the line at `lastout` — the start
    /// of the current pass when nothing has reached the output — and move past it only if
    /// reached the output: one the encoding check refuses is tried again by the next token,
    /// so a whole context can be spent on it. `lim` is where the reference stops: the start
    /// of the selected line, or the end of what has been read. True if a line was tried
    /// (REVIEW.md finding 10).
    fn pending_token(&mut self, f: &mut File, lim: u64) -> Result<bool, Flow> {
        f.lastout = Some(f.lastout.unwrap_or(f.floor));
        let Some(front) = f.after.front() else {
            return Ok(false);
        };
        let (s, e, n) = (front.0, front.1, front.2);
        if lim <= s {
            return Ok(false); // `lastout < lim`
        }
        let text = front.3.clone();
        if self.line_row(&text, s, n, Kind::Context, f)? {
            self.reached_output(f, e);
        }
        Ok(true)
    }

    fn has_context(&self) -> bool {
        0 <= self.out_before || 0 <= self.out_after
    }

    /// `p` in `prtext` (grep.c:1375-1382): where the group about to be printed begins. The
    /// reference walks back from the selected line over up to `out_before` lines, never
    /// before `bp` — `lastout`, or the start of the buffer when nothing has been printed —
    /// and the separator at 1386-1396 stands unless that walk lands on `lastout`. A line
    /// the encoding check refused is walked over like any other: it is in the text, only not
    /// in the output (REVIEW.md finding 10).
    fn group_start(&self, off: u64, f: &File) -> u64 {
        let bound = f.lastout.unwrap_or(f.floor);
        let mut steps = self.out_before.max(0) as usize;
        let mut p = off;
        for &s in f.starts.iter().rev() {
            if steps == 0 || p <= bound || s < bound {
                break;
            }
            if off <= s {
                continue; // this line itself, pushed by `one_line` before the walk
            }
            p = s;
            steps -= 1;
        }
        p
    }

    /// The rows for one input line. With `-o` each match is a row of its own
    /// (`print_line_middle`, grep.c:1208-1247); a selected line with `-v` has no match,
    /// so `-o` prints nothing for it, and a context line never does. True when the line
    /// reached the output (`prline` sets `lastout` only then, grep.c:1348).
    fn line_row(
        &mut self,
        line: &[u8],
        off: u64,
        lineno: u64,
        kind: Kind,
        f: &mut File,
    ) -> Result<bool, Flow> {
        if self.a.only_matching {
            if kind != Kind::Match {
                // Round 2 finding 2: under `-v` a context line is a *matching* line to
                // `prline`: `matching = (sep == SEP_CHAR_SELECTED) ^ out_invert` is true
                // for a rejected line (grep.c:1312), so it goes through
                // `print_line_middle` (1327-1333, 1208-1247), which prints only the
                // matched parts — each with its own `print_line_head`, at the part's
                // offset and with the line's own separator, `-` for context (1215-1224).
                // Without `-v` a context line matches nothing, and `-o` prints nothing
                // for it (1335: `only_matching` skips the tail) — but `prline` still
                // ends at 1348 setting `lastout`, hence the `Ok(true)`.
                if self.invert {
                    for (s, e) in self.engine.parts(line) {
                        let part = &line[s..e];
                        if self.encoding_bad(part, f) {
                            return Ok(false);
                        }
                        self.row(lineno, off + s as u64, line, part, kind, 0)?;
                    }
                }
                return Ok(true);
            }
            let parts = self.engine.parts(line);
            for (s, e) in parts {
                let part = &line[s..e];
                if self.encoding_bad(part, f) {
                    return Ok(false);
                }
                self.row(lineno, off + s as u64, line, part, Kind::Match, 0)?;
            }
            return Ok(true);
        }
        if self.encoding_bad(line, f) {
            return Ok(false);
        }
        self.row(lineno, off, line, b"", kind, 0)?;
        Ok(true)
    }

    /// `buf_has_encoding_errors` (grep.c:758-773, 1159-1168): in a multibyte codeset a
    /// line that is not a valid encoding is not printed, and the file is then reported
    /// as binary.
    fn encoding_bad(&self, line: &[u8], f: &mut File) -> bool {
        if self.a.binary == BinMode::Text || !self.a.utf8 || std::str::from_utf8(line).is_ok() {
            return false;
        }
        f.encoding_error = true;
        true
    }

    /// One row of output; its file is the one being read, blanked when the run prints no
    /// prefix (see [`Searcher::set_out_file`]).
    fn row(
        &mut self,
        lineno: u64,
        byte_offset: u64,
        line: &[u8],
        part: &[u8],
        kind: Kind,
        count: u64,
    ) -> Result<(), Flow> {
        let blank = self.blank_file;
        let r = Row {
            file: if blank {
                b""
            } else {
                self.name.as_encoded_bytes()
            },
            lineno,
            byte_offset,
            line,
            part,
            kind,
            count,
        };
        if self.sink.emit(&r) == Flow::Stop {
            return Err(Flow::Stop);
        }
        Ok(())
    }

    /// What the reference prints after a file: the `-c` count, the `-l`/`-L` name, and
    /// the `binary file matches` note (grep.c:1645-1651, 1902-1925).
    fn after_file(&mut self, f: &mut File) -> Result<(), Flow> {
        let matched = 0 < f.count;
        self.any_matched |= matched;
        if self.count {
            self.row(0, 0, b"", b"", Kind::Match, f.count)?;
        }
        let want_name = match self.list {
            ListMode::No => false,
            ListMode::Matching => matched,
            ListMode::NonMatching => !matched,
        };
        if want_name {
            // `-l`/`-L` name the file whatever the prefix rule is (grep.c:1931-1938).
            self.name_row()?;
        }
        // `%s: binary file matches` goes to stderr with the name unquoted, and only for
        // a run that would have printed the line (grep.c:1645-1651).
        if self.a.binary == BinMode::Auto
            && !self.out_quiet()
            && (f.encoding_error || (0 <= f.first_null && (f.first_null as u64) < f.count))
        {
            let msg = format!(
                "{}: binary file matches",
                self.name.to_string_lossy(), // lint: allow(lossy) a name in a message
            );
            self.note(msg);
        }
        Ok(())
    }

    /// The rows of `-l`/`-L`: the file name, never blanked. A /dev/null run never gets
    /// here: grep.c:2895-2896 leaves `list_files = LISTFILES_NONE` for one.
    fn name_row(&mut self) -> Result<(), Flow> {
        let r = Row {
            file: self.name.as_encoded_bytes(),
            lineno: 0,
            byte_offset: 0,
            line: b"",
            part: b"",
            kind: Kind::Match,
            count: 0,
        };
        if self.sink.emit(&r) == Flow::Stop {
            return Err(Flow::Stop);
        }
        Ok(())
    }

    // ------------------------------------------------------------------------ messages

    /// `<prog>: <name>: <strerror>` with the name as the reference prints it — unquoted
    /// (grep.c:661-667) — and the record's errno set (04 §8). `-s` keeps the message to
    /// itself but still sets `errseen` (grep.c:661-667, 2681-2683).
    fn io_error(&mut self, name: &[u8], e: &std::io::Error) {
        let msg = format!(
            "{}: {}",
            String::from_utf8_lossy(name), // lint: allow(lossy) a name in a message
            error_text(e)
        );
        self.errseen = true;
        if self.a.suppress_errors {
            return;
        }
        // `-q` is the one run where a file error must not touch the status: grep.c:1490
        // leaves with `exit (errseen ? exit_failure : EXIT_SUCCESS)` and grep.c:2702 sets
        // `exit_failure = 0` for `-q`, so a match after an error still gives 0. Writing
        // through the error port keeps it that way; `err_record` would raise the status.
        if self.a.quiet {
            let line = format!("{}: {}", crate::Grep::META.name, msg);
            let _ = self.sink.io.err().line(line.as_bytes());
            let _ = self.sink.io.err().flush();
            return;
        }
        let mut r = ErrRecord::new(crate::Grep::META.name, msg);
        r = r.io(e);
        self.sink.io.err_record(r);
    }

    /// A diagnostic that does not come from a file: a refused pattern. It sets
    /// `errseen`, which is what makes the status 2 (pitfall 1).
    fn err_record(&mut self, msg: String) {
        self.errseen = true;
        self.note(msg);
    }

    /// A diagnostic on stderr that leaves the status alone: grep.c:1645-1651's `error (0,
    /// 0, "%s: binary file matches", …)` does not set `errseen`.
    fn note(&mut self, msg: String) {
        // Not an error record: grep.c:1645-1651's `error (0, 0, …)` leaves the status
        // alone, and `StageIo::err_record` would raise it to 1. What was written to the
        // data port goes first, as glibc's `error()` flushes stdout too.
        let _ = self.sink.drain();
        let _ = self.sink.io.out().flush();
        let line = format!("{}: {}", crate::Grep::META.name, msg);
        let _ = self.sink.io.err().line(line.as_bytes());
        let _ = self.sink.io.err().flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gvnix_applet_api::Registration;
    use gvnix_applet_api::{InputSource, OutputTarget};
    use std::collections::BTreeMap;
    use std::path::PathBuf;
    use std::sync::atomic::AtomicBool;

    /// A scratch tree under the process's temp dir, named with the process id so other
    /// test processes don't clash with these names. `Drop` removes it (the hygiene rule:
    /// tests delete what they create).
    ///
    /// `name` is the identity of the tree *inside this process*: tests run in parallel, so
    /// two that ask for the same name share one directory, one of them empties it while
    /// the other is reading, and the loser's operand is gone (a missing file: no output,
    /// or exit 2 for a walk of `.`). One name per test.
    struct Scratch(PathBuf);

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

    fn dir(name: &str) -> Scratch {
        let d = std::env::temp_dir().join(format!("gvnix-grep-run-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).expect("scratch dir");
        Scratch(d)
    }

    fn file(d: &Scratch, rel: &str, data: &[u8]) {
        let p = d.join(rel);
        if let Some(parent) = p.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        std::fs::write(&p, data).expect("scratch file");
    }

    /// The run context inside `d`, in the locale the goldens run under.
    fn ctx_at(d: &Scratch) -> RunCtx {
        let mut env = BTreeMap::new();
        env.insert("LC_ALL".into(), "C.UTF-8".into());
        RunCtx::new(
            d.0.clone(),
            env,
            1_767_225_600_000_000,
            Arc::new(AtomicBool::new(false)),
        )
    }

    /// A shared byte sink (a stage's output is `Send` + `'static`, so a local `Vec`
    /// cannot be borrowed into it).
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

    /// The applet as the dispatcher runs it, with `d` as cwd (a file operand opens
    /// `d/<operand>`), `stdin` as the stage input: the bytes in, the code and the two
    /// output ports out.
    fn run_in(args: &[&str], stdin: &[u8], d: &Scratch) -> (u8, Vec<u8>, Vec<u8>) {
        let (o, e) = (Buf::default(), Buf::default());
        let mut io = StageIo::new(
            Box::new(std::io::Cursor::new(stdin.to_vec())),
            Box::new(o.clone()),
            Box::new(e.clone()),
        );
        let mut argv: Vec<OsString> = vec![OsString::from("grep")];
        argv.extend(args.iter().map(|a| OsString::from(*a)));
        let code = Registration::new::<crate::Grep>()
            .applet()
            .main(argv, &mut ctx_at(d), &mut io);
        drop(io);
        (
            code,
            o.0.lock().expect("not poisoned").clone(),
            e.0.lock().expect("not poisoned").clone(),
        )
    }

    /// The bytes a [`Buf`] received.
    fn taken(b: &Buf) -> Vec<u8> {
        b.0.lock().expect("not poisoned").clone()
    }

    /// A `StageIo` whose data port is a `Buf` whose target carries `meta`: the shape a
    /// process run gets, whose stdout sink is an `OutputTarget::Writer` with
    /// `meta: gvnix_sys::stream_metadata(Stream::Stdout)` (`crates/gvnix-runner`). A port
    /// with no OS file behind it — a pipe to another stage, an in-process edge — has
    /// `meta: None`, as a pipe's `fstat` is not a character device.
    fn stage_with_out_meta(stdin: &[u8], meta: Option<FileMeta>) -> (StageIo, Buf, Buf) {
        let (o, e) = (Buf::default(), Buf::default());
        let io = StageIo::wire(
            crate::Grep::META.name,
            vec![(
                "in".into(),
                InputSource::Reader(Box::new(std::io::Cursor::new(stdin.to_vec())), None),
            )],
            OutputTarget::Writer {
                w: Box::new(o.clone()),
                eager: false,
                meta,
                probe: None,
                sigpipe: false,
            },
            OutputTarget::Writer {
                w: Box::new(e.clone()),
                eager: true,
                meta: None,
                probe: None,
                sigpipe: false,
            },
        );
        (io, o, e)
    }

    /// The same as [`run_in`], with the output port's target metadata chosen: `Some(m)`
    /// says what the stage's stdout is.
    fn run_with_out_meta(
        args: &[&str],
        stdin: &[u8],
        d: &Scratch,
        meta: Option<FileMeta>,
    ) -> (u8, Vec<u8>, Vec<u8>) {
        let (mut io, o, e) = stage_with_out_meta(stdin, meta);
        let mut argv: Vec<OsString> = vec![OsString::from("grep")];
        argv.extend(args.iter().map(|a| OsString::from(*a)));
        let code = Registration::new::<crate::Grep>()
            .applet()
            .main(argv, &mut ctx_at(d), &mut io);
        drop(io);
        (code, taken(&o), taken(&e))
    }

    /// `/dev/null`'s metadata as the stage's own file system reports it: what a run whose
    /// stdout is `/dev/null` compares against. `None` where there is no `/dev/null` to
    /// state, which is the same answer the applet gets there.
    fn null_meta(d: &Scratch) -> Option<FileMeta> {
        ctx_at(d).fs().metadata(Path::new("/dev/null"), true).ok()
    }

    #[test]
    fn stdin_selects_lines() {
        let d = dir("stdin");
        let (c, o, _) = run_in(&["ab"], b"abc\nxyz\nabd\n", &d);
        assert_eq!((c, o), (0, b"abc\nabd\n".to_vec()));
        // -n and -b: the line number and byte offset, colon-separated
        let (_, o, _) = run_in(&["-n", "-b", "ab"], b"abc\nxyz\nabd\n", &d);
        assert_eq!(o, b"1:0:abc\n3:8:abd\n");
        // --label names the stage input
        let (_, o, _) = run_in(&["-H", "--label=QQ", "ab"], b"ab\n", &d);
        assert_eq!(o, b"QQ:ab\n");
        // -v inverts, -i matches case-insensitively
        let (_, o, _) = run_in(&["-v", "ab"], b"abc\nxyz\n", &d);
        assert_eq!(o, b"xyz\n");
        let (_, o, _) = run_in(&["-i", "AB"], b"aBc\n", &d);
        assert_eq!(o, b"aBc\n");
        // -w whole words, -x whole lines, -F fixed strings
        let (_, o, _) = run_in(&["-w", "ab"], b"abc\nab\nxab\n", &d);
        assert_eq!(o, b"ab\n");
        let (_, o, _) = run_in(&["-x", "ab"], b"abc\nab\n", &d);
        assert_eq!(o, b"ab\n");
        let (_, o, _) = run_in(&["-F", "a.c"], b"aXc\na.c\n", &d);
        assert_eq!(o, b"a.c\n");
        // -E extended, -G basic
        let (_, o, _) = run_in(&["-E", "ab+"], b"a\nab\nabb\n", &d);
        assert_eq!(o, b"ab\nabb\n");
    }

    /// A buffer search candidate may start on one line and end on the next (a negated
    /// bracket matches a newline). That buys no selection: the line holding its start is
    /// judged on its own, and the search goes on at the next line.
    #[test]
    fn a_candidate_spanning_two_lines_selects_nothing() {
        let d = dir("crossing");
        // `a[^x]b` matches "a\nb" across the two lines; neither line matches by itself
        // (measured: nothing, exit 1).
        let (c, o, e) = run_in(&["a[^x]b"], b"za\nbt\n", &d);
        assert_eq!((c, o, e), (1, Vec::new(), Vec::new()));
        // `-v`: neither line matches, so both are selected — a line the search rules out
        // is a line with no match, which is what `-v` asks for.
        let (c, o, _) = run_in(&["-v", "a[^x]b"], b"za\nbt\n", &d);
        assert_eq!((c, o), (0, b"za\nbt\n".to_vec()));
        // the line after such a candidate is still searched, from its own start
        let (c, o, _) = run_in(&["a[^x]b"], b"za\nbt\naXb\n", &d);
        assert_eq!((c, o), (0, b"aXb\n".to_vec()));
        // and the lines it skipped are still counted for `-n`/`-b`
        let (_, o, _) = run_in(&["-n", "a[^x]b"], b"za\nbt\naXb\n", &d);
        assert_eq!(o, b"3:aXb\n");
        let (_, o, _) = run_in(&["-b", "a[^x]b"], b"za\nbt\naXb\n", &d);
        assert_eq!(o, b"6:aXb\n");
        // a candidate that starts on one line does not hide a match on the same line
        let (_, o, _) = run_in(&["-o", "a[^x]b"], b"za\nbt\naXb\n", &d);
        assert_eq!(o, b"aXb\n");
    }

    /// The line that ends the input has no terminator; it is carried to the end and judged
    /// on its own, and `$` still means its end.
    #[test]
    fn the_last_line_without_a_newline_is_still_matched() {
        let d = dir("no-final-newline");
        let (c, o, _) = run_in(&["q"], b"x\nyq", &d);
        assert_eq!((c, o), (0, b"yq\n".to_vec()));
        let (_, o, _) = run_in(&["q$"], b"x\nyq", &d);
        assert_eq!(o, b"yq\n");
        let (_, o, _) = run_in(&["-c", "q"], b"x\nyq", &d);
        assert_eq!(o, b"1\n");
        // a line spanning two read windows (the reference's 96 KiB buffer): its start is
        // in the first, the match and the `$` in the second. Measured: the line, exit 0.
        let line: Vec<u8> = [vec![b'x'; 200_000], b"q".to_vec()].concat();
        let text = [line.as_slice(), b"\nnope\n"].concat();
        let (c, o, _) = run_in(&["xq$"], &text, &d);
        assert_eq!((c, o), (0, [line.as_slice(), b"\n"].concat()));
        let (_, o, _) = run_in(&["-c", "xq$"], &text, &d);
        assert_eq!(o, b"1\n");
    }

    /// A line of no bytes has one position, its start, and a pattern that matches nothing
    /// still matches there (measured: every line of `a\n\nb\n` is selected by `x*`, and
    /// `-c` counts three).
    #[test]
    fn an_empty_line_is_still_judged_by_a_pattern_that_matches_nothing() {
        let d = dir("empty-line");
        let (c, o, _) = run_in(&["x*"], b"a\n\nb\n", &d);
        assert_eq!((c, o), (0, b"a\n\nb\n".to_vec()));
        let (_, o, _) = run_in(&["-c", "x*"], b"a\n\nb\n", &d);
        assert_eq!(o, b"3\n");
        // and a pattern that needs a byte does not select it
        let (c, o, _) = run_in(&["x+"], b"a\n\nb\n", &d);
        assert_eq!((c, o), (1, Vec::new()));
    }

    #[test]
    fn max_count_and_only_matching() {
        let d = dir("maxcount");
        // -m stops after the given number of selected lines
        let (c, o, _) = run_in(&["-m", "2", "a"], b"a\nb\na\na\n", &d);
        assert_eq!((c, o), (0, b"a\na\n".to_vec()));
        // -m 0 selects nothing and reads nothing
        let (c, o, _) = run_in(&["-m", "0", "a"], b"a\n", &d);
        assert_eq!((c, o), (1, Vec::new()));
        // a negative -m is no limit (measured)
        let (_, o, _) = run_in(&["-m", "-1", "a"], b"a\nb\na\n", &d);
        assert_eq!(o, b"a\na\n");
        // -o prints each match as its own line
        let (_, o, _) = run_in(&["-o", "a."], b"abc\nab\n", &d);
        assert_eq!(o, b"ab\nab\n");
        // with -x the match is the whole line, so -o prints it once
        let (_, o, _) = run_in(&["-o", "-x", "ab"], b"ab\nabc\n", &d);
        assert_eq!(o, b"ab\n");
    }

    #[test]
    fn count_and_list_modes() {
        let d = dir("counts");
        file(&d, "f1", b"ab\nxx\n");
        file(&d, "f2", b"ab\nab\n");
        // -c prints the count per file; two operands, so the names are prefixed
        let (c, o, _) = run_in(&["-c", "ab", "f1", "f2"], b"", &d);
        assert_eq!((c, o), (0, b"f1:1\nf2:2\n".to_vec()));
        // -c with no match: a zero count, still exit 1
        let (c, o, _) = run_in(&["-c", "zz", "f1"], b"", &d);
        assert_eq!((c, o), (1, b"0\n".to_vec()), "one operand: the bare count");
        // -l / -L name the files with / without a match
        let (c, o, _) = run_in(&["-l", "ab", "f1", "f2"], b"", &d);
        assert_eq!((c, o), (0, b"f1\nf2\n".to_vec()));
        let (c, o, _) = run_in(&["-L", "zz", "f1", "f2"], b"", &d);
        assert_eq!((c, o), (1, b"f1\nf2\n".to_vec()));
        let (c, o, _) = run_in(&["-l", "zz", "f1", "f2"], b"", &d);
        assert_eq!((c, o), (1, Vec::new()));
        // -Z: the name is NUL-terminated
        let (_, o, _) = run_in(&["-Z", "-l", "ab", "f1", "f2"], b"", &d);
        assert_eq!(o, [b'f', b'1', 0, b'f', b'2', 0].to_vec());
        // -q prints nothing and stops at the first match
        let (c, o, e) = run_in(&["-q", "ab", "f1", "f2"], b"", &d);
        assert_eq!((c, o, e), (0, Vec::new(), Vec::new()));
    }

    /// grep.c:2876-2891 (`dev_null_output`) and 2895-2902: a stdout that is `/dev/null`
    /// turns the line output, the counts and the list modes off; the status is unchanged.
    /// Measured on GNU 3.11 in the reference container — `cargo xtask gnu-run` hands the
    /// command a pipe, so the `/dev/null` redirect has to happen inside the container:
    /// `grep ERROR log-1gb >/dev/null` prints nothing in 2 ms where
    /// `grep ERROR log-1gb | cat` prints the same line in 189 ms, and
    /// `grep -c ab f >/dev/null` prints no count at all.
    #[test]
    fn devnull_stdout_writes_nothing_at_all() {
        let d = dir("devnull-out");
        let Some(null) = null_meta(&d) else {
            println!("test skipped: this system has no /dev/null for the stage to state");
            return;
        };
        file(&d, "f", b"ab\nxx\nab2\n");
        file(&d, "g", b"zz\nab\n");
        // `-q` is quiet by itself and grep.c:2878 never runs the /dev/null test for it;
        // it is in the list to show the same answer from the other side.
        for args in [
            &["ab", "f"][..],
            &["-c", "ab", "f"][..],
            &["-c", "zz", "f"][..],
            &["-l", "ab", "f", "g"][..],
            &["-L", "zz", "f", "g"][..],
            &["-n", "-b", "ab", "f"][..],
            &["-B", "1", "-A", "1", "xx", "f"][..],
            &["-o", "ab", "f"][..],
            &["-c", "-l", "ab", "f"][..],
            &["-m", "1", "-c", "ab", "f"][..],
            &["-q", "ab", "f"][..],
        ] {
            let (code, out, _) = run_with_out_meta(args, b"", &d, None);
            let (code_null, out_null, _) = run_with_out_meta(args, b"", &d, Some(null.clone()));
            assert!(
                out_null.is_empty(),
                "{args:?}: a run whose stdout is /dev/null writes nothing, got {:?}",
                String::from_utf8_lossy(&out_null)
            );
            assert_eq!(code, code_null, "{args:?}: the status does not change");
            if args[0] != "-q" {
                assert!(
                    !out.is_empty(),
                    "{args:?}: the same run on a pipe does write"
                );
            }
        }
    }

    /// The other half of the rule: the *reading* stops too (grep.c:1602-1604, and the
    /// flag is the run's, not one file's: grep.c:1511, 1646), but the run goes on to the
    /// next operand and still reports its error (exit 2). A FIFO operand tells the two
    /// answers apart without a clock: the writer holds the write end open with far more
    /// data than a run that stops at its first selected line asks for, so a writer that
    /// sent everything means the file was read to the end.
    #[test]
    fn devnull_stdout_stops_reading_a_file_at_the_first_selected_line() {
        let d = dir("devnull-fifo");
        let Some(null) = null_meta(&d) else {
            println!("test skipped: this system has no /dev/null for the stage to state");
            return;
        };
        let w = fifo_writer(&d, "in");
        let (code, out, err) = run_with_out_meta(&["ab", "in", "missing"], b"", &d, Some(null));
        let wrote_all = w.join().expect("the FIFO writer");
        assert!(
            !wrote_all,
            "the run read the FIFO to its end: with /dev/null on stdout it stops at the \
             first selected line of the file"
        );
        assert_eq!(code, 2, "the operand after the match is still opened");
        assert!(out.is_empty(), "nothing reaches /dev/null");
        assert!(
            err.starts_with(b"grep: missing: "),
            "and its error is still reported: {}",
            String::from_utf8_lossy(&err)
        );

        // The same run with the output on a pipe: the file is read to the end and the
        // line is printed, with the name prefixed as with any two operands. That the
        // FIFO is only read to its first selected line is the /dev/null rule's doing.
        let w = fifo_writer(&d, "in2");
        let (code, out, _) = run_with_out_meta(&["ab", "in2", "missing"], b"", &d, None);
        let wrote_all = w.join().expect("the FIFO writer");
        assert!(
            wrote_all,
            "a pipe's output is generated, so the file is read to the end"
        );
        assert_eq!((code, out.as_slice()), (2, b"in2:ab\n".as_slice()));
    }

    /// A FIFO in `d` named `name`, and a thread filling it: `ab` on the first line, then
    /// 4.5 MiB of filler — more than one 96 KiB window (grep.c:886 `INITIAL_BUFSIZE`) and
    /// more than any pipe buffer. The return says whether the thread sent everything: a
    /// reader that stops closes the pipe, and the next write fails with `EPIPE`.
    fn fifo_writer(d: &Scratch, name: &str) -> std::thread::JoinHandle<bool> {
        let p = d.join(name);
        ctx_at(d)
            .fs()
            .mknod(&p, FileKind::Fifo, 0o600, 0)
            .expect("make a FIFO");
        std::thread::spawn(move || {
            let pad = "filler line with nothing in it\n".repeat(2000); // 76 KB
            let mut w = match std::fs::OpenOptions::new().write(true).open(&p) {
                Ok(w) => w,
                Err(e) => panic!("open {} for writing: {e}", p.display()),
            };
            for k in 0..60 {
                let data = if k == 0 {
                    format!("ab\n{pad}")
                } else {
                    pad.clone()
                };
                if w.write_all(data.as_bytes()).is_err() {
                    return false; // the reader stopped and closed the pipe
                }
            }
            true
        })
    }

    /// The predicate: what the output port has to be for the rule to apply — the
    /// `S_ISCHR` and `SAME_INODE` of grep.c:2882-2887 (`identity()` is that pair).
    #[test]
    fn only_the_real_devnull_device_counts_as_devnull_output() {
        let d = dir("devnull-pred");
        let Some(null) = null_meta(&d) else {
            println!("test skipped: this system has no /dev/null for the stage to state");
            return;
        };
        let is_null = |m: Option<FileMeta>| {
            let (mut io, _, _) = stage_with_out_meta(b"", m);
            dev_null_output(&mut io, &ctx_at(&d))
        };
        assert!(
            is_null(Some(null.clone())),
            "/dev/null's own character device"
        );
        assert!(!is_null(None), "a port with no OS file behind it is a pipe");
        let mut reg = null.clone();
        reg.kind = FileKind::File;
        assert!(
            !is_null(Some(reg)),
            "the same inode as a regular file is not the device"
        );
        let mut other = null.clone();
        other.inode = other.inode.map(|i| i + 1);
        assert!(
            !is_null(Some(other)),
            "another character device is not /dev/null"
        );
        let mut noid = null.clone();
        (noid.dev, noid.inode) = (None, None);
        assert!(
            !is_null(Some(noid)),
            "a device with no identity cannot be compared"
        );
    }

    #[test]
    fn context_groups_and_separators() {
        let d = dir("context");
        file(&d, "f", b"l1\nl2\nl3\nl4\nl5\nl6\nl7\nl8\n");
        // -A 1 -B 1: a group of context and match, one group per match
        let (_, o, _) = run_in(&["-B", "1", "-A", "1", "l3", "f"], b"", &d);
        assert_eq!(o, b"l2\nl3\nl4\n");
        // with -n the separators are `-` for context and `:` for the match
        let (_, o, _) = run_in(&["-n", "-B", "1", "-A", "1", "l[135]", "f"], b"", &d);
        assert_eq!(o, b"1:l1\n2-l2\n3:l3\n4-l4\n5:l5\n6-l6\n");
        // two operands: the name is prefixed, and the files' groups are separated
        let (_, o, _) = run_in(&["-B", "1", "-A", "1", "l3", "f", "f"], b"", &d);
        assert_eq!(o, b"f-l2\nf:l3\nf-l4\n--\nf-l2\nf:l3\nf-l4\n".to_vec());
        // -A 0 -B 0: a separator between non-adjacent matches
        let (_, o, _) = run_in(&["-A", "0", "-B", "0", "l[135]", "f"], b"", &d);
        assert_eq!(o, b"l1\n--\nl3\n--\nl5\n");
        // no context options: no separator at all
        let (_, o, _) = run_in(&["l[135]", "f"], b"", &d);
        assert_eq!(o, b"l1\nl3\nl5\n");
        // -m 1: stop after the first match, the context still printed
        let (_, o, _) = run_in(&["-n", "-m", "1", "-B", "2", "l5", "f"], b"", &d);
        assert_eq!(o, b"3-l3\n4-l4\n5:l5\n");
    }

    #[test]
    fn group_separator_options() {
        let d = dir("gsep");
        file(&d, "f", b"l1\nl2\nl3\n");
        // --group-separator=SEP replaces `--`; --no-group-separator disables it
        let (_, o, _) = run_in(&["--group-separator=|", "-A", "0", "l[13]", "f"], b"", &d);
        assert_eq!(o, b"l1\n|\nl3\n");
        let (c, o, e) = run_in(&["--no-group-separator", "-A", "0", "l[13]", "f"], b"", &d);
        assert_eq!((c, o), (0, b"l1\nl3\n".to_vec()));
        assert_eq!(e, Vec::<u8>::new());
    }

    /// The test of `walk_free`: stepping over the lines that cannot match is only taken
    /// where nothing else needs them. `-v` selects every one of them; any context option,
    /// `-A 0` included, decides its group separators by the lines between the groups (and
    /// `-B` keeps a ring of them). `out_before`/`out_after` mean "none" at `-1`, not `0`.
    #[test]
    fn walk_free_only_without_context_or_inversion() {
        let d = dir("walkfree");
        // A Searcher for the arguments, built as `run()` builds one but not run.
        let ask = |args: &[&str]| -> bool {
            let m = crate::args::matches_for(args);
            let a = crate::args::parse(&m, &crate::args::ctx_for(args)).expect("parse");
            let (o, e) = (Buf::default(), Buf::default());
            let mut io = StageIo::new(Box::new(std::io::empty()), Box::new(o), Box::new(e));
            let ctx = ctx_at(&d);
            Searcher::new(&a, &ctx, &mut io).walk_free(&File::new(a.max_count))
        };
        assert!(ask(&["b", "f"]));
        for a in [
            &["-v", "b", "f"][..],
            &["-A", "0", "b", "f"][..],
            &["-B", "0", "b", "f"][..],
            &["-C", "1", "b", "f"][..],
        ] {
            assert!(!ask(a), "{a:?} must keep walking its lines");
        }
    }

    /// What the walk does across the read windows: a step over the lines that cannot match
    /// must not lose a line, a byte offset or a line number, and the last line of a file
    /// without a terminator is still read. `-m` stops it in the middle of a window.
    #[test]
    fn the_free_walk_crosses_the_read_windows() {
        let d = dir("walkwindows");
        // lines that cannot match, in stretches far past one 96 KiB window, one hit in
        // each stretch, and a final line with no terminator
        let mut src = Vec::new();
        let mut hits: Vec<(u64, u64)> = Vec::new(); // (byte offset, line number) of each
        for w in 0..4 {
            for i in 0..3000 {
                src.extend_from_slice(format!("filler {w}-{i} of the stretch\n").as_bytes());
            }
            let off = src.len() as u64;
            let line = 3001 + 3001 * w;
            src.extend_from_slice(format!("hit {w}\n").as_bytes());
            hits.push((off, line));
        }
        src.extend_from_slice(b"no newline here hit 4");
        file(&d, "f", &src);
        let (_, o, _) = run_in(&["hit", "f"], b"", &d);
        assert_eq!(o, b"hit 0\nhit 1\nhit 2\nhit 3\nno newline here hit 4\n");
        // `-b`/`-n` count the bytes and lines the walk stepped over, not only the ones it
        // read a line at a time; the expected pairs are positions in the source above.
        let (_, o, _) = run_in(&["-n", "-b", "hit", "f"], b"", &d);
        let mut exp = Vec::new();
        for (w, (off, line)) in hits.iter().enumerate() {
            exp.extend_from_slice(format!("{line}:{off}:hit {w}\n").as_bytes());
        }
        let off = src.len() as u64 - b"no newline here hit 4".len() as u64;
        exp.extend_from_slice(format!("{}:{off}:no newline here hit 4\n", 4 * 3001 + 1).as_bytes());
        assert_eq!(o, exp);
        // `-c` sees the same matches, and `-m` stops the walk inside a window
        let (_, o, _) = run_in(&["-c", "hit", "f"], b"", &d);
        assert_eq!(o, b"5\n");
        let (_, o, _) = run_in(&["-m", "2", "hit", "f"], b"", &d);
        assert_eq!(o, b"hit 0\nhit 1\n");
    }

    #[test]
    fn files_and_prefixes() {
        let d = dir("files");
        file(&d, "f1", b"ab\nxx\n");
        file(&d, "f2", b"xx\nab\n");
        // one operand: no prefix (the reference prints the name only with two or more)
        let (_, o, _) = run_in(&["ab", "f1"], b"", &d);
        assert_eq!(o, b"ab\n");
        // two operands: the name is prefixed
        let (_, o, _) = run_in(&["ab", "f1", "f2"], b"", &d);
        assert_eq!(o, b"f1:ab\nf2:ab\n");
        // -h hides the prefix even with two operands
        let (_, o, _) = run_in(&["-h", "ab", "f1", "f2"], b"", &d);
        assert_eq!(o, b"ab\nab\n");
        // -H forces it even with one
        let (_, o, _) = run_in(&["-H", "ab", "f1"], b"", &d);
        assert_eq!(o, b"f1:ab\n");
        // a missing file: the stderr line and exit 2, the other file still searched
        let (c, o, e) = run_in(&["ab", "f1", "nosuch"], b"", &d);
        assert_eq!((c, o), (2, b"f1:ab\n".to_vec()));
        assert!(
            e.starts_with(b"grep: nosuch: "),
            "{}",
            String::from_utf8_lossy(&e)
        );
        // -s: the message is suppressed, the status is not
        let (c, _, e) = run_in(&["-s", "ab", "f1", "nosuch"], b"", &d);
        assert_eq!((c, e), (2, Vec::new()));
        // -q: the error does not change a match's status, but a bare error does
        let (c, o, e) = run_in(&["-q", "ab", "nosuch", "f1"], b"", &d);
        assert_eq!((c, o), (0, Vec::new()));
        assert!(e.starts_with(b"grep: nosuch: "));
        let (c, _, _) = run_in(&["-q", "ab", "nosuch"], b"", &d);
        assert_eq!(c, 2);
        // a directory operand without -r: the reference's error, exit 2
        let _ = std::fs::create_dir_all(d.join("subd"));
        let (c, _, e) = run_in(&["ab", "subd"], b"", &d);
        assert_eq!(c, 2);
        assert!(
            e.starts_with(b"grep: subd: "),
            "{}",
            String::from_utf8_lossy(&e)
        );
    }

    #[test]
    fn recursive_walk() {
        let d = dir("walktree");
        file(&d, "top", b"ab\n");
        file(&d, "sub/f1", b"ab\nzz\n");
        file(&d, "sub/deep/f2", b"zz\n");
        file(&d, "skip/f3", b"ab\n");
        std::os::unix::fs::symlink(d.join("top"), d.join("link")).expect("symlink");
        // -r: the tree under the operand, symlinks inside the tree skipped
        let (o, _) = {
            let (c, o, e) = run_in(&["-r", "ab", "."], b"", &d);
            assert_eq!(c, 0);
            assert_eq!(e, Vec::<u8>::new());
            (o, e)
        };
        let mut lines: Vec<&[u8]> = o.split(|b| *b == b'\n').filter(|l| !l.is_empty()).collect();
        lines.sort();
        assert_eq!(
            lines,
            vec![b"./skip/f3:ab" as &[u8], b"./sub/f1:ab", b"./top:ab"],
            "{}",
            String::from_utf8_lossy(&o)
        );
        let s = |o: &Vec<u8>| String::from_utf8_lossy(o).to_string();
        // --exclude-dir hides the whole tree
        let (_, o, _) = run_in(&["-r", "--exclude-dir=skip", "ab", "."], b"", &d);
        assert!(!s(&o).contains("skip"));
        // --include/--exclude by name: last matching group wins, the file's component
        let (_, o, _) = run_in(&["-r", "--exclude=f1", "ab", "."], b"", &d);
        assert!(!s(&o).contains("sub/f1"));
        assert!(s(&o).contains("./top:ab"));
        // -R follows the symlink too
        let (_, o, _) = run_in(&["-R", "ab", "."], b"", &d);
        assert!(s(&o).contains("link:ab"), "{}", s(&o));
    }

    #[test]
    fn fts_trim_is_gnulibs() {
        // lib/fts.c fts_open: only names longer than two bytes, down to one slash
        for (op, want) in [
            ("d", "d"),
            ("d/", "d/"),
            ("d//", "d/"),
            ("d///", "d/"),
            ("./", "./"),
            (".//", "./"),
            ("/", "/"),
            ("//", "//"),
            ("///", "/"),
        ] {
            assert_eq!(fts_trim(OsStr::new(op)), OsStr::new(want), "{op}");
        }
    }

    #[test]
    fn trailing_slash_operand() {
        // fts_open trims trailing slashes to one and NAPPEND does not double one that
        // is already there: `grep -r TODO d/` prints `d/x.py`, not `d//x.py`
        let d = dir("slshr");
        file(&d, "d/x.py", b"TODO\n");
        file(&d, "d/sub/y.py", b"TODO\n");
        let s = |o: &Vec<u8>| String::from_utf8_lossy(o).to_string();
        // every operand lists exactly the two files, with one slash only
        for op in ["d/", "d//", "./d/", "./d//", "d///"] {
            let (c, o, e) = run_in(&["-r", "TODO", op], b"", &d);
            assert!(e.is_empty(), "{op}: {}", String::from_utf8_lossy(&e));
            let base = op.trim_end_matches('/');
            let mut lines = s(&o).lines().map(str::to_string).collect::<Vec<String>>();
            lines.sort();
            assert_eq!(
                (c, lines),
                (
                    0,
                    vec![format!("{base}/sub/y.py:TODO"), format!("{base}/x.py:TODO")]
                )
            );
        }
        // -l names the files the same way
        let (c, o, _) = run_in(&["-rl", "TODO", "d//"], b"", &d);
        let mut lines = s(&o).lines().map(str::to_string).collect::<Vec<String>>();
        lines.sort();
        assert_eq!(
            (c, lines),
            (0, vec!["d/sub/y.py".to_string(), "d/x.py".to_string()])
        );
        // messages about the operand itself keep what the user wrote
        let (c, _, e) = run_in(&["-r", "TODO", "missing//"], b"", &d);
        assert_eq!(c, 2);
        assert!(s(&e).contains("missing//:"), "{}", s(&e));
    }

    #[test]
    fn include_exclude_option_order() {
        // `--include` and `--exclude` fill ONE list in the order they were given: a name
        // that matches no pattern is kept when the first of the two options was
        // `--exclude`, and skipped when it was `--include` (`exclude.c:495-505`). Measured
        // against GNU 3.11: `grep -r --exclude=zz --include=zz ab t1 t2` lists both files.
        let d = dir("incord");
        file(&d, "t1/a.txt", b"ab\n");
        file(&d, "t2/skip.bak", b"ab\n");
        let (c, o, _) = run_in(
            &["-r", "--exclude=zz", "--include=zz", "ab", "t1", "t2"],
            b"",
            &d,
        );
        assert_eq!(
            (c, String::from_utf8_lossy(&o).into_owned()),
            (0, "t1/a.txt:ab\nt2/skip.bak:ab\n".to_string())
        );
        let (c, o, _) = run_in(
            &["-r", "--include=zz", "--exclude=zz", "ab", "t1", "t2"],
            b"",
            &d,
        );
        assert_eq!((c, o), (1, Vec::new()));
        // a name both lists match: the later option's group decides (`exclude.c:451-478`)
        file(&d, "t3/x.bak", b"ab\n");
        let (c, o, _) = run_in(
            &["-r", "--exclude=*.bak", "--include=*.bak", "ab", "t3"],
            b"",
            &d,
        );
        assert_eq!(
            (c, String::from_utf8_lossy(&o).into_owned()),
            (0, "t3/x.bak:ab\n".to_string())
        );
        let (c, o, _) = run_in(
            &["-r", "--include=*.bak", "--exclude=*.bak", "ab", "t3"],
            b"",
            &d,
        );
        assert_eq!((c, o), (1, Vec::new()));
    }

    #[test]
    fn pattern_file() {
        let d = dir("pf");
        file(&d, "pats", b"p1\np2"); // no trailing newline: the last pattern still counts
        file(&d, "pf", b"xx\np1\np2yy\n");
        let (c, o, _) = run_in(&["-n", "-f", "pats", "pf"], b"", &d);
        assert_eq!((c, o), (0, b"2:p1\n3:p2yy\n".to_vec()));
        // an empty pattern file matches nothing (inverted, -w/-x dropped)
        file(&d, "empty", b"");
        let (c, o, _) = run_in(&["-f", "empty", "pf"], b"", &d);
        assert_eq!((c, o), (1, Vec::new()));
        // a missing pattern file: the reference's error, exit 2
        let (c, o, e) = run_in(&["-f", "nosuch", "pf"], b"", &d);
        assert_eq!((c, o), (2, Vec::new()));
        assert!(e.starts_with(b"grep: nosuch: "));
    }

    #[test]
    fn binary_and_encoding() {
        let d = dir("bin");
        file(&d, "bin", b"x\0y\nz\n");
        // a NUL in the first buffer: the lines are not printed, the note goes to stderr
        let (c, o, e) = run_in(&["x", "bin"], b"", &d);
        assert_eq!((c, o), (0, Vec::new()));
        assert_eq!(e, b"grep: bin: binary file matches\n");
        // -a forces text: the NUL is an ordinary byte
        let (_, o, _) = run_in(&["-a", "x", "bin"], b"", &d);
        assert_eq!(o, b"x\0y\n");
        // --binary-files=without-match / -I: the file is treated as matching nothing
        let (c, o, e) = run_in(&["--binary-files=without-match", "x", "bin"], b"", &d);
        assert_eq!((c, o, e), (1, Vec::new(), Vec::new()));
        let (c, o, e) = run_in(&["-I", "x", "bin"], b"", &d);
        assert_eq!((c, o, e), (1, Vec::new(), Vec::new()));
        // -c counts the lines whatever the bytes say
        let (c, o, e) = run_in(&["-c", "x", "bin"], b"", &d);
        assert_eq!((c, o), (0, b"1\n".to_vec()));
        assert_eq!(e, Vec::<u8>::new());
        // an invalid UTF-8 byte is what makes the file "binary" under a UTF-8 locale
        file(&d, "bad", b"caf\xc3(\nok\n");
        let (c, o, e) = run_in(&["caf", "bad"], b"", &d);
        assert_eq!((c, o), (0, Vec::new()));
        assert_eq!(e, b"grep: bad: binary file matches\n");
        let (_, o, _) = run_in(&["-a", "caf", "bad"], b"", &d);
        assert_eq!(o, b"caf\xc3(\n");
    }

    #[test]
    fn binary_window_boundary() {
        let d = dir("win");
        // 49152 lines of "a" = 98304 bytes: exactly one of the reference's 96 KiB
        // windows. A NUL in the second window keeps the first window's output intact.
        let mut a = Vec::new();
        for _ in 0..49152 {
            a.extend_from_slice(b"a\n");
        }
        // f1: NUL at byte 98305 — in the second window; the first window's lines
        // print, the second window's do not. Nothing matches after the NUL, so no note.
        let mut f1 = a.clone();
        f1.extend_from_slice(b"x\0y\n");
        file(&d, "f1", &f1);
        let (c, o, e) = run_in(&["a", "f1"], b"", &d);
        assert_eq!(c, 0);
        assert_eq!(o, a, "the first window's lines print, the rest does not");
        assert_eq!(e, Vec::<u8>::new(), "no match after the NUL: no note");
        // a pattern that matches only after the boundary: no lines, still the note
        let (c, o, e) = run_in(&["x", "f1"], b"", &d);
        assert_eq!((c, o), (0, Vec::new()));
        assert_eq!(e, b"grep: f1: binary file matches\n");
        // -c counts the matches whatever the window says
        let (c, o, e) = run_in(&["-c", "x", "f1"], b"", &d);
        assert_eq!((c, o, e), (0, b"1\n".to_vec(), Vec::new()));
        // -I: the first window's lines print, then the file claims no match
        let (c, o, e) = run_in(&["-I", "a", "f1"], b"", &d);
        assert_eq!(c, 1);
        assert_eq!(o, a);
        assert_eq!(e, Vec::<u8>::new());
        // f2: the NUL at byte 98304, exactly on the window boundary: same split
        let mut f2 = a.clone();
        f2.extend_from_slice(b"\0y\n");
        file(&d, "f2", &f2);
        let (c, o, e) = run_in(&["y", "f2"], b"", &d);
        assert_eq!((c, o), (0, Vec::new()));
        assert_eq!(e, b"grep: f2: binary file matches\n");
        let (c, o, e) = run_in(&["a", "f2"], b"", &d);
        assert_eq!(c, 0);
        assert_eq!(o, a);
        assert_eq!(e, Vec::<u8>::new(), "no match after the boundary: no note");
    }

    #[test]
    fn binary_window_large_file() {
        // The reference case of 300000 lines with a NUL near the end: every NUL from
        // byte 2555904 (window 27) to the end of the file suppresses the same lines, so
        // the first 296334 print and the note goes to stderr. Measured against GNU 3.11
        // (NUL at byte 2561886, 296334 lines, exit 0).
        let d = dir("big");
        let mut data = Vec::new();
        let mut line_start = 0usize;
        let mut nul_off = 0usize;
        for n in 1..=300000u32 {
            let s = format!("a {n}\n");
            if n == 297000 {
                nul_off = line_start;
            }
            line_start += s.len();
            data.extend_from_slice(s.as_bytes());
        }
        data[nul_off] = 0;
        file(&d, "big", &data);

        let mut prefix = 0usize;
        for n in 1..=296334u32 {
            prefix += format!("a {n}\n").len();
        }
        assert_eq!(prefix, 2555901, "the reference's window boundary");

        let (c, o, e) = run_in(&["a", "big"], b"", &d);
        assert_eq!(c, 0);
        assert_eq!(o, data[..prefix].to_vec());
        assert_eq!(e, b"grep: big: binary file matches\n");
        // -c counts the whole file past the boundary (the NUL line lost its match)
        let (c, o, e) = run_in(&["-c", "a", "big"], b"", &d);
        assert_eq!((c, o, e), (0, b"299999\n".to_vec(), Vec::new()));
        // -I prints the lines before the boundary, then claims no match
        let (c, o, e) = run_in(&["-I", "a", "big"], b"", &d);
        assert_eq!(c, 1);
        assert_eq!(o, data[..prefix].to_vec());
        assert_eq!(e, Vec::<u8>::new());
    }

    #[test]
    fn null_delimited_data() {
        let d = dir("null");
        file(&d, "z", b"ab\0cd\nab\n");
        // -z: the lines end at NUL, and the output does too
        let (c, o, _) = run_in(&["-z", "ab", "z"], b"", &d);
        assert_eq!((c, o), (0, b"ab\0cd\nab\n\0".to_vec()));
        // on the stage input
        let (c, o, _) = run_in(&["-z", "ab"], b"ab\0cd\nab\n", &d);
        assert_eq!((c, o), (0, b"ab\0cd\nab\n\0".to_vec()));
    }

    #[test]
    fn rejected_and_usage_errors() {
        let d = dir("usage");
        file(&d, "f", b"a\n");
        // a back-reference: the reference compiles it, gvnix does not (UPSTREAM.md)
        let (c, _, e) = run_in(&["(a)\\1", "f"], b"", &d);
        assert_eq!(c, 2);
        assert_eq!(e, b"grep: back-references are not supported by gvnix\n");
        // the refused options: exit 2 with the reference's words
        let cases: &[&[&str]] = &[
            &["-P", "x", "f"],
            &["-D", "read", "x", "f"],
            &["-d", "read", "x", "f"],
            &["--exclude-from", "pats", "x", "f"],
            &["-T", "\\t", "x", "f"],
            &["-U", "x", "f"],
            &["-u", "x", "f"],
            &["--color=always", "x", "f"],
            &["--binary-files=zz", "x", "f"],
            &["-A", "-1", "x", "f"],
            &["-A", "x", "x", "f"],
            &["-m", "x", "x", "f"],
        ];
        for argv in cases {
            let (c, o, e) = run_in(argv, b"", &d);
            assert_eq!(c, 2, "{:?}", argv);
            assert_eq!(o, Vec::<u8>::new(), "{:?}", argv);
            assert!(
                e.starts_with(b"grep: "),
                "no message for {:?}: {:?}",
                argv,
                String::from_utf8_lossy(&e)
            );
        }
        // an unrecognised --color=WHEN prints the full help, exit 0 (grep.c:2749-2768)
        let (c, o, _) = run_in(&["--color=zz", "x", "f"], b"", &d);
        assert_eq!(c, 0);
        assert!(
            o.starts_with(b"Usage: ") || o.starts_with(b"usage"),
            "{}",
            String::from_utf8_lossy(&o)
        );
        // no pattern at all: Usage and Try on the error port, exit 2
        let (c, o, e) = run_in(&[], b"", &d);
        assert_eq!((c, o), (2, Vec::<u8>::new()));
        assert!(
            e.starts_with(b"Usage: grep "),
            "{}",
            String::from_utf8_lossy(&e)
        );
        // --help / --version: exit 0
        let (c, o, _) = run_in(&["--help"], b"", &d);
        assert_eq!(c, 0);
        assert!(o.starts_with(b"Usage: "));
        let (c, o, _) = run_in(&["--version"], b"", &d);
        assert_eq!(c, 0);
        assert!(o.starts_with(b"grep "));
    }

    #[test]
    fn help_is_an_operand_and_the_in_loop_error_wins() {
        let d = dir("helpop");
        file(&d, "fh", b"--help\nx\n");
        // a `--help` after `--` is the pattern, not the help (api-0.86)
        let (c, o, _) = run_in(&["--", "--help", "fh"], b"", &d);
        assert_eq!((c, o), (0, b"--help\n".to_vec()));
        // as an option's value it is the pattern too
        let (c, o, _) = run_in(&["-e", "--help", "fh"], b"", &d);
        assert_eq!((c, o), (0, b"--help\n".to_vec()));
        // a fatal value error ends the run even when `--help` came first (GNU, measured:
        // the error, exit 2) — the core's getopt walk stops at `--help`, so gvnix prints
        // the help instead (NOTES.md, open question 4; CONTRACT_REQUEST.md).
        let (c, o, e) = run_in(&["--help", "-A", "x"], b"", &d);
        assert_eq!((c, e), (0, Vec::<u8>::new()));
        assert!(
            o.starts_with(b"Usage: grep "),
            "{}",
            String::from_utf8_lossy(&o)
        );
    }

    #[test]
    fn line_buffered_and_display() {
        let d = dir("buf");
        // --line-buffered: the same bytes, flushed after each line
        let (c, o, _) = run_in(&["--line-buffered", "a"], b"ab\ncd\nae\n", &d);
        assert_eq!((c, o), (0, b"ab\nae\n".to_vec()));
        // a match after the input ends without a newline
        let (c, o, _) = run_in(&["ab"], b"xx\nab", &d);
        assert_eq!((c, o), (0, b"ab\n".to_vec()));
        // -A with input ending mid-context
        let (c, o, _) = run_in(&["-A", "2", "ab"], b"ab\ncd\n", &d);
        assert_eq!((c, o), (0, b"ab\ncd\n".to_vec()));
    }

    #[test]
    fn dfa_warnings_invalid_and_dfa_semantics() {
        // Round 2 finding 4: the patterns compile with `PosixRegex::new_dfa`, its
        // warnings go to stderr as `grep: warning: <text>` before any output, once per
        // distinct pattern in pattern order (a repeated one is dropped by
        // `remove_duplicates`, grep.c:157-190, before the dfa parse), an invalid
        // pattern ends the run before any warning, and `PosixRegexError::Invalid`
        // speaks GNU's words. Measured against the reference container.
        let d = dir("warn");
        file(&d, "wa", b"*a\nab\n");
        let (c, o, e) = run_in(&["-E", "*a", "wa"], b"", &d);
        assert_eq!((c, &o[..]), (0, "*a\nab\n".as_bytes()));
        assert_eq!(e, b"grep: warning: * at start of expression\n");
        // once per pattern, not per option mentioning it
        let (c, o, e) = run_in(&["-E", "-e", "*a", "-e", "*a", "wa"], b"", &d);
        assert_eq!((c, &o[..]), (0, "*a\nab\n".as_bytes()));
        assert_eq!(e, b"grep: warning: * at start of expression\n");
        // in pattern order …
        let (c, _, e) = run_in(&["-E", "-e", "+p", "-e", "*a", "wa"], b"", &d);
        assert_eq!(
            &e[..],
            b"grep: warning: + at start of expression\ngrep: warning: * at start of expression\n"
        );
        assert_eq!(c, 0);
        // … and an invalid pattern leaves first, with no warning at all: the reference
        // exits on the failed compile (dfasearch.c:318-327) before `parse ();`
        // at 329 ever warns.
        let (c, o, e) = run_in(&["-E", "-e", "*a", "-e", "(", "wa"], b"", &d);
        assert_eq!(
            (c, &o[..], &e[..]),
            (2, &b""[..], &b"grep: Unmatched ( or \\(\n"[..])
        );
        // a pattern file warns for each of its patterns
        file(&d, "pf", b"*x\n+y\n");
        file(&d, "wf", b"x\ny\n");
        let (c, _, e) = run_in(&["-E", "-f", "pf", "wf"], b"", &d);
        assert_eq!(c, 0);
        assert_eq!(
            &e[..],
            b"grep: warning: * at start of expression\ngrep: warning: + at start of expression\n"
        );
        // `Invalid regular expression` (the lone `[` — NOTES' known-differences row for
        // it is gone), and the shared `Unmatched [` wording for `[bc`.
        file(&d, "br", b"[\nabc\n");
        let (c, _, e) = run_in(&["[", "br"], b"", &d);
        assert_eq!((c, &e[..]), (2, &b"grep: Invalid regular expression\n"[..]));
        let (c, _, e) = run_in(&["[bc", "br"], b"", &d);
        assert_eq!(
            (c, &e[..]),
            (2, &b"grep: Unmatched [, [^, [:, [., or [=\n"[..])
        );
        // the dfa's own readings: an incomplete interval is a literal …
        file(&d, "oi", b"a{1\na{11\nab\n");
        let (c, o, _) = run_in(&["-E", "a{1", "oi"], b"", &d);
        assert_eq!((c, &o[..]), (0, "a{1\na{11\n".as_bytes()));
        // … and what the core's repeated-anchor rule does for a quantified word-start
        // anchor (`b\\<*a`): the anchor repeated zero times is gone, so the `ba` lines
        // match. The reference never matches that pattern — NOTES.md and the
        // `grep-word-anchor-repeat` golden record where the two disagree; the applet
        // follows the core (REVIEW.md round 2, "Core follow-ups").
        file(&d, "qa", b"b\na\nba\nb a\n_ba\nba_\nab a\na b\nb<a\nb1a\n");
        let (c, o, _) = run_in(&["b\\<*a", "qa"], b"", &d);
        assert_eq!((c, &o[..]), (0, "ba\n_ba\nba_\n".as_bytes()));
    }

    #[test]
    fn binary_file_marks_the_group_used() {
        // Round 2 finding 1: a file reported as `binary file matches` marks a group
        // used as well — grep.c:1560 sets `out_quiet` on the first NUL, and the first
        // selected line still reaches `prtext`, whose 1431 sets `used` before
        // `grepbuf` weighs `done_on_match` (1489-1493). So with any context option,
        // even `-B 0`, the next file's group opens with `--`. Measured against the
        // reference, stdin as the second file included.
        let d = dir("bsep");
        file(&d, "bin", b"ab\0\nxx\nab\n");
        file(&d, "txt", b"ab\nq\n");
        let (c, o, e) = run_in(&["-A", "1", "ab", "bin", "txt"], b"", &d);
        assert_eq!(c, 0);
        assert_eq!(e, b"grep: bin: binary file matches\n");
        assert_eq!(o, b"--\ntxt:ab\ntxt-q\n".to_vec());
        let (c, o, e) = run_in(&["-B", "0", "ab", "bin", "txt"], b"", &d);
        assert_eq!(c, 0);
        assert_eq!(e, b"grep: bin: binary file matches\n");
        assert_eq!(o, b"--\ntxt:ab\n".to_vec());
        let (c, o, e) = run_in(&["-A", "1", "ab", "bin", "-"], b"ab\nq\n", &d);
        assert_eq!(c, 0);
        assert_eq!(e, b"grep: bin: binary file matches\n");
        assert_eq!(o, b"--\n(standard input):ab\n(standard input)-q\n".to_vec());
        // without a context option no group is ever open, so nothing is separated
        let (c, o, e) = run_in(&["ab", "bin", "txt"], b"", &d);
        assert_eq!(c, 0);
        assert_eq!(e, b"grep: bin: binary file matches\n");
        assert_eq!(o, b"txt:ab\n".to_vec());
    }

    #[test]
    fn only_matching_prints_parts_of_context_lines_under_v() {
        // Round 2 finding 2: with `-v` a context line is a *matching* line to `prline`
        // (`matching = (sep == SEP_CHAR_SELECTED) ^ out_invert`, grep.c:1312), so `-o`
        // prints its matched parts through `print_line_middle` (1208-1247), each with
        // the line's context separator. Measured against the reference.
        let d = dir("ov");
        file(&d, "ov", b"a\nb\na\nb\nb\nb\nb\nza\n");
        let (c, o, _) = run_in(&["-o", "-v", "-C", "1", "a", "ov"], b"", &d);
        assert_eq!((c, &o[..]), (0, "a\na\na\n".as_bytes()));
        let (c, o, _) = run_in(&["-o", "-v", "-b", "-A", "1", "a", "ov"], b"", &d);
        assert_eq!((c, &o[..]), (0, "4-a\n15-a\n".as_bytes()));
        let (c, o, _) = run_in(&["-o", "-v", "-n", "-B", "1", "a", "ov"], b"", &d);
        assert_eq!((c, &o[..]), (0, "1-a\n3-a\n".as_bytes()));
        // without context `-o -v` prints nothing, and `-c` counts the rejected lines
        let (c, o, _) = run_in(&["-o", "-v", "a", "ov"], b"", &d);
        assert_eq!((c, &o[..]), (0, &b""[..]));
        let (c, o, _) = run_in(&["-o", "-v", "-c", "a", "ov"], b"", &d);
        assert_eq!((c, &o[..]), (0, "5\n".as_bytes()));
    }

    #[test]
    fn quiet_with_negative_m() {
        // Round 2 finding 3: `-q` sets `done_on_match` along with `exit_on_match`
        // (grep.c:2897-2900); the rejected run of `-v` reaches `prtext` (1482-1485)
        // whatever `-m` left, and 1487-1490 then leaves the whole run with
        // `exit (errseen ? exit_failure : EXIT_SUCCESS)` before any count is weighed.
        // So one line the pattern does not match is enough for exit 0, with `-C 2` or
        // `-m -2` as well; a file whose every line matches still leaves 1. Measured.
        let d = dir("qm");
        file(&d, "f", b"x\ny\nQ\nz\n");
        for args in [
            vec!["-q", "-v", "-m", "-1", "Q", "f"],
            vec!["-q", "-v", "-m", "-1", "-C", "2", "Q", "f"],
            vec!["-q", "-v", "-m", "-2", "Q", "f"],
        ] {
            let (c, o, e) = run_in(&args, b"", &d);
            assert_eq!((c, &o[..], &e[..]), (0, &b""[..], &b""[..]));
        }
        file(&d, "all", b"Q\nQ\n");
        let (c, o, e) = run_in(&["-q", "-v", "-m", "-1", "Q", "all"], b"", &d);
        assert_eq!((c, &o[..], &e[..]), (1, &b""[..], &b""[..]));
    }

    #[test]
    fn negative_m_with_context() {
        // Review round 2, follow-up 5: a negative `-m` hides the lines `-v` selects, not
        // the run they belong to. `grepbuf` hands a rejected run to `prtext` as it hands
        // any run (grep.c:1482-1485); inside it, the context the previous run owes is
        // printed (1369-1372, 1376-1384), the group separator is printed (1386-1396), and
        // `pending` and `used` are set (1430-1431). None of that stands under the
        // `n < outleft` test of 1411, which a negative `outleft` fails at once: the run
        // prints no line of itself, `n` stays 0, and 1493 subtracts nothing, so no line
        // is counted and the exit status stays 1 (1914-1930). Every row here was measured
        // in the reference container; PR.md cites the same lines.
        let d = dir("negm-context");
        file(&d, "f", b"x\nQ\ny\nQ\nz\n");
        file(&d, "qq", b"x\nQ\nQ\nQ\ny\nQ\nz\n");
        file(&d, "s1", b"a\nQ\nb\n");
        file(&d, "all", b"Qa\nQb\nQc\nQd\nQe\n"); // a file where every line matches
        file(&d, "nt", b"x\nQ\ny"); // no final newline
        file(&d, "nt8", b"x\nQ\nz\ny");
        let rows: Vec<(Vec<&str>, &str)> = vec![
            // the cases the review names; `-m -2` is the same as `-m -1`
            (
                vec!["-v", "-m", "-1", "-A", "1", "Q", "f"],
                "x\n--\nQ\n--\ny\n",
            ),
            (
                vec!["-v", "-m", "-1", "-B", "1", "Q", "f"],
                "--\nQ\n--\nQ\n",
            ),
            (
                vec!["-v", "-m", "-1", "-C", "1", "Q", "f"],
                "x\nQ\ny\nQ\nz\n",
            ),
            (
                vec!["-v", "-m", "-2", "-A", "1", "Q", "f"],
                "x\n--\nQ\n--\ny\n",
            ),
            // with room for two every run prints the lines after it, and there is no later
            // run left to pay them with a separator in front
            (
                vec!["-v", "-m", "-1", "-A", "2", "-n", "Q", "f"],
                "1-x\n2-Q\n3-y\n4-Q\n5-z\n",
            ),
            (
                vec!["-v", "-m", "-1", "-A", "1", "-b", "Q", "f"],
                "0-x\n--\n2-Q\n--\n4-y\n",
            ),
            // a run that prints is not a match: the count and `-l` see nothing
            (vec!["-v", "-m", "-1", "-c", "-A", "1", "Q", "f"], "0\n"),
            (vec!["-v", "-m", "-1", "-l", "-A", "1", "Q", "f"], ""),
            // every line matches: no run reaches `prtext`, so nothing prints at all
            (vec!["-v", "-m", "-1", "-C", "2", "Q", "all"], ""),
            (vec!["-v", "-m", "-1", "-c", "-A", "1", "Q", "all"], "0\n"),
            // `-B` walks back over lines that only paid context, and over hidden ones
            (
                vec!["-v", "-m", "-1", "-B", "2", "-n", "Q", "qq"],
                "--\n3-Q\n4-Q\n5-y\n6-Q\n",
            ),
            (
                vec!["-v", "-m", "-1", "-C", "1", "-n", "Q", "qq"],
                "1-x\n--\n4-Q\n5-y\n6-Q\n7-z\n",
            ),
            (
                vec!["-v", "-m", "-1", "-A", "2", "-n", "Q", "qq"],
                "1-x\n2-Q\n--\n3-Q\n4-Q\n--\n5-y\n6-Q\n",
            ),
            // `-o` prints the matched part of the context lines a hidden run owes
            (
                vec!["-v", "-m", "-1", "-o", "-B", "1", "-n", "Q", "qq"],
                "--\n4-Q\n--\n6-Q\n",
            ),
            // one buffer holds both runs and the match between them, so `prtext` is called
            // once for a run that continues: one group, no separator (1380-1384)
            (
                vec!["-v", "-m", "-1", "-C", "1", "-n", "Q", "s1"],
                "1-a\n2-Q\n3-b\n",
            ),
            // The last line has no terminator, so the pass that read the file ended at the
            // line before it (1596): it paid what it owed over its own lines (1600-1601)
            // and kept nothing older for the next buffer (1607-1617). The run at `y` is
            // scanned on its own and prints as a group of its own; `Q`, behind that
            // boundary, is out of reach of its context.
            (
                vec!["-v", "-m", "-1", "-A", "1", "-n", "Q", "nt"],
                "1-x\n--\n3-y\n",
            ),
            (
                vec!["-v", "-m", "-1", "-A", "2", "-n", "Q", "nt"],
                "1-x\n2-Q\n3-y\n",
            ),
            (
                vec!["-v", "-m", "-1", "-B", "1", "-n", "Q", "nt"],
                "--\n2-Q\n",
            ),
            (
                vec!["-v", "-m", "-1", "-A", "1", "-n", "Q", "nt8"],
                "1-x\n--\n2-Q\n--\n4-y\n",
            ),
            (
                vec!["-v", "-m", "-1", "-C", "1", "-n", "Q", "nt8"],
                "1-x\n2-Q\n3-z\n4-y\n",
            ),
        ];
        for (args, want) in rows {
            let (c, o, e) = run_in(&args, b"", &d);
            assert_eq!(
                (c, &o[..], &e[..]),
                (1, want.as_bytes(), &b""[..]),
                "{args:?}"
            );
        }

        // The same over a file that spans two of the reference's read buffers (96 KiB,
        // grep.c:886, 1566): lines of exactly 48 bytes, so the boundary at 98304 is the
        // first byte of line 2049, with lines the pattern matches on both sides of it.
        // `-A 1` prints line 2, then the first line of the next buffer, and nothing
        // between: the hidden run paid its one owed line in the pass that read it, and the
        // pass boundary reset `lastout`, so the next `prpending` starts at that buffer's
        // first line. Every run reaches `prtext` on its own (the matching lines between
        // them end it), so each line printed arrives as a group with its own separator.
        let text = |i: u32| {
            let c = if [2046u32, 2048, 2052, 2055].contains(&i) {
                'Q'
            } else {
                'x'
            };
            let mut l = format!("{c}line {i:04} ");
            while l.len() < 47 {
                l.push('z');
            }
            l
        };
        let shown = |n: u32| format!("{n}-{}", text(n - 1));
        let groups = |g: Vec<Vec<String>>| {
            g.iter()
                .map(|x| x.join("\n"))
                .collect::<Vec<_>>()
                .join("\n--\n")
                + "\n"
        };
        let mut edge: Vec<u8> = Vec::new();
        for i in 0..3000u32 {
            edge.extend_from_slice(text(i).as_bytes());
            edge.push(b'\n');
        }
        file(&d, "edge", &edge);
        let want = groups(vec![
            vec![shown(1)],
            vec![shown(2)],
            vec![shown(2049)],
            vec![shown(2050)],
            vec![shown(2051)],
        ]);
        let (c, o, e) = run_in(&["-v", "-m", "-1", "-A", "1", "-n", "Q", "edge"], b"", &d);
        assert_eq!((c, &o[..], &e[..]), (1, want.as_bytes(), &b""[..]));
        // With `-C 1` the runs near the boundary are groups of their own, each with the
        // leading context the pass it stands in still holds.
        let want = groups(vec![
            vec![shown(1)],
            (2047..=2050).map(shown).collect(),
            vec![shown(2053), shown(2054)],
            vec![shown(2056), shown(2057)],
        ]);
        let (c, o, e) = run_in(&["-v", "-m", "-1", "-C", "1", "-n", "Q", "edge"], b"", &d);
        assert_eq!((c, &o[..], &e[..]), (1, want.as_bytes(), &b""[..]));
    }
}
