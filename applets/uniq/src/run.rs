use crate::args::{Display, UniqArgs};
use crate::schema::{SEP, UNIQ, counts_wanted};
use crate::text::{Renderer, terminator};
use crate::upstream::{
    Delimiters, Meta, build_meta, keys_are_equal, prints_group_end, should_print_delimiter,
};
use gvnix_applet_api::WriteHandle;
use gvnix_applet_api::prelude::*;
use std::io;

/// `uniq`: compare each line with the line before it and print what the flags select (spec
/// card §1-§10).
///
/// ## The two sinks, one renderer (04 §9, §9.1)
///
/// The rows carry no formatting: the count prefix, the blank-line separators and the
/// `-z` terminators are the TEXT. This run therefore writes bytes — produced by the same
/// `Renderer` the `UniqText` formatter calls — to the stage port or to the OUTPUT operand,
/// and emits rows only when the reader wants rows (`--emit`, `--select`, `--sql`). `as_rows`
/// is `!io.out().renders_text()`, the rule every applet with a text fast path uses (`cat`,
/// `nl`, `fold`); G4 and G7 run every case twice (`GVNIX_TEST_FORCE_ROWS=1`) so the two
/// paths cannot drift.
///
/// ## The one line held
///
/// The comparison holds the PREVIOUS line, its key bounds and how many times it has matched
/// — never a whole group, and never the file (pitfall 5, G7's bounded-memory case). Like
/// GNU, a line is printed when the line after it is read (or at end of input), which is
/// what makes the selection at a group's end observable while memory stays at one line.
/// Lines longer than the 128 KiB stage chunk are joined by `LineSplit`, as `wc` does.
///
/// ## The exit code is the walk's
///
/// `return Ok(io.status())`: the core's status is what `gvnix-core` exits with (04 §4).
/// Read and write errors are reported where they happen, as `closefiles` and GNU's
/// `write_error` do (uniq.c:311-312, 461-462).
pub fn run(a: &UniqArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    // `--help`/`--version`: glibc printed and exited inside its option loop
    // (uniq.c:632-633); the text is ours, and nothing is read or written.
    if let Some(d) = a.display {
        let text = match d {
            Display::Help => crate::args::help_text(),
            Display::Version => crate::args::version_text(),
        };
        io.out().bytes(text.as_bytes());
        // The text is buffered, so a failed write only appears when it is flushed.
        if io.out().flush() == Flow::Stop {
            return Ok(Status::OK);
        }
        return Ok(io.status());
    }

    // INPUT first, then OUTPUT (uniq.c:325-329): an INPUT that will not open ends the
    // run there and creates no output file. `open_operands` authorizes the path, reads
    // `-` as the stage input, and with no operand reads the stage input (04 §4).
    let input: Vec<OsString> = if a.operands.is_empty() {
        Vec::new()
    } else {
        vec![a.operands[0].clone()]
    };
    let opened = io.open_operands(ctx, &input).next();
    let mut op = match opened {
        None => return Ok(io.status()),
        Some(Err(e)) => {
            // `error (EXIT_FAILURE, errno, "%s", quotef (infile))` (uniq.c:325-326):
            // measured `uniq: nosuchfile.txt: No such file or directory`, exit 1. The
            // record carries the errno for `--err_*` routing (api-0.32, pitfall 7).
            // A DIRECTORY is the exception: the reference's `freopen` opens one, so its
            // failure is the read's, and the words are `closefiles`' (uniq.c:461-462) —
            // measured `uniq: error reading '/tmp': Is a directory`, exit 1.
            if e.io().kind() == io::ErrorKind::IsADirectory {
                error_reading(io, e.path(), e.io());
            } else {
                let _ = io.soft_error(e.path(), e.io());
            }
            return Ok(io.status());
        }
        Some(Ok(o)) => o,
    };

    // The OUTPUT operand, truncated, opened before a byte is read (pitfall 4: `uniq
    // /dev/null out.txt` creates the file; a failed INPUT open does not).
    // Open the OUTPUT operand before reading, as GNU does (`freopen` at uniq.c:329). A
    // failed open is the reference's `error (EXIT_FAILURE, errno, "%s", quotef (outfile))`
    // — the core's record for an OUTPUT that cannot be created, and the run stops.
    // `-` as OUTPUT names the stage output: GNU's `freopen (outfile, "w", stdout)` is
    // skipped for it (uniq.c:329, `STREQ (outfile, "-") ||`), so the run writes through
    // the port exactly as with no OUTPUT at all.
    let mut file: Option<WriteHandle> = None;
    if a.operands.len() == 2 && a.operands[1] != "-" {
        let path = Path::new(a.operands[1].as_os_str());
        match ctx.fs().open_write(path, WriteOpts::truncate()) {
            Err(e) => {
                let _ = io.soft_error(path, &e);
                return Ok(io.status());
            }
            Ok(h) => {
                file = Some(h);
            }
        }
    }

    // Which fields this run computes: the settled mask of the output port, not the
    // arguments (spec card §4.3, 04 §2.2, api-0.21).
    let counts = counts_wanted(io.out().schema());
    // Rows only for a row reader, and never for an OUTPUT operand (which gets bytes).
    let as_rows = file.is_none() && !io.out().renders_text();

    run_input(
        &mut Sink {
            io,
            r: Renderer::new(a),
            buf: Vec::new(),
            file,
            as_rows,
            counts,
        },
        ctx,
        a,
        &mut op,
    )
}

/// Where a group separator goes: the separator state of GNU's `check_file`, kept over the
/// lines the run READS.
///
/// In GNU a group starts at every line that differs from the line before it, printed or
/// not, and the method decides whether a separator goes before it (uniq.c:375-379 in its
/// first branch, uniq.c:431-443 in its second). So `a a b a a` with
/// `--all-repeated=separate` separates the two groups although the line between them is
/// never printed — and the four equal lines a formatter is left with are exactly the lines
/// `a a a a` leaves it with, which take no separator. Nothing in the rows tells the two
/// apart, so the decision is made here, once, and both output paths carry it: as an
/// argument to `Renderer::emit`, and as a side row (`schema::SEP`) for a reader that gets
/// rows. A renderer that decided it from the printed lines instead would put the
/// separator in the wrong place for the first and miss it for the second.
///
/// The two states are GNU's two branches, selected by the same test that selects them.
enum Sep {
    /// No separator mode: plain `uniq`, `-c`, `-d`, `-D`, `-u`, and runs that only change
    /// what is compared. The question does not exist (the reference's `match_count` here
    /// counts the group for the selection and `-c`, never for separators).
    Off,
    /// `--group[=METHOD]`, GNU's first branch (uniq.c:353-395): `first_group_printed`,
    /// whether anything has been printed yet. Only `--group` reaches this branch, because
    /// `--group` is mutually exclusive with -c/-d/-D/-u (uniq.c:642-646) and so keeps
    /// `output_unique && output_first_repeated && countmode == count_none`.
    Group { d: Delimiters, printed: bool },
    /// `-D=METHOD` / `--all-repeated[=METHOD]` (uniq.c:431-443): `first_delimiter`, false
    /// from the end of the first group of two or more lines on. `Append` and `Both` cannot
    /// appear here: those methods belong to `--group`, which never reaches this branch.
    Repeated { d: Delimiters, first: bool },
}

impl Sep {
    /// Which model the settled flags ask for. `every_line` is `run_input`'s answer to the
    /// C's `if (output_unique && output_first_repeated && countmode == count_none)`
    /// (uniq.c:353) for a run that has a separator mode at all.
    fn for_run(a: &UniqArgs, every_line: bool) -> Sep {
        match a.delimiters {
            Delimiters::None => Sep::Off,
            d if every_line => Sep::Group { d, printed: false },
            d => Sep::Repeated { d, first: true },
        }
    }

    /// One more line was read, whether or not it matched: GNU's `if (delimit_groups !=
    /// DM_NONE)` block, which runs before any print and for every line (uniq.c:431-436).
    /// The only thing it changes is `first_delimiter`, off once a group of two or more has
    /// ended — which is all that makes a later separator not the first one.
    fn read(&mut self, matched: bool, matches: usize) {
        if let Sep::Repeated { first, .. } = self
            && !matched
            && matches > 0
        {
            *first = false;
        }
    }

    /// Whether a separator goes before the line the caller is about to print.
    ///
    /// `starts` answers whether that line starts a group — `new_group` for the line just
    /// read, the only line the first branch prints (uniq.c:342-344). In the other branch
    /// the line about to be printed is the group's first line and the group has just been
    /// seen to have a second one: `match && match_count == 1` (uniq.c:437), and the
    /// question is `first_delimiter` rather than `first_group_printed`. `should_print_
    /// delimiter` is the same rule for both (upstream's; see its note on the two C sites).
    fn before_print(&self, starts: bool, matched: bool, matches: usize) -> bool {
        match self {
            Sep::Off => false,
            Sep::Group { d, printed } => should_print_delimiter(*d, starts, *printed),
            Sep::Repeated { d, first } => {
                should_print_delimiter(*d, matched && matches == 1, !*first)
            }
        }
    }

    /// A line was printed: `first_group_printed = true` (uniq.c:385). Only the first
    /// branch reads it; in the other one nothing is needed, because `first_delimiter`
    /// already records what has been seen of the input.
    fn printed(&mut self) {
        if let Sep::Group { printed, .. } = self {
            *printed = true;
        }
    }
}

/// Where a run hands its printed lines: the rows of the stage port, or the bytes the
/// ONE `Renderer` writes, to the OUTPUT operand or to the port. Bundled because `run_input`
/// and both of its print sites need all of it at once (G2: as a function, `emit_line`
/// would take eight arguments).
struct Sink<'a> {
    io: &'a mut StageIo,
    r: Renderer,
    buf: Vec<u8>,
    file: Option<WriteHandle>,
    as_rows: bool,
    counts: bool,
}

impl Sink<'_> {
    /// Hands one printed line over: as a row (only the fields the settled mask carries, 04
    /// §2.2), or as the bytes the formatter would write (04 §9.1 — the same `Renderer`).
    /// `sep` is the run's answer to where a group separator goes (`Sep`): on the byte path
    /// it goes straight to the renderer, and on the row path it travels as a side row of
    /// `schema::SEP`, because the rows cannot carry it. False when the sink is closed,
    /// which ends the run.
    fn emit(&mut self, line: &[u8], count: usize, sep: bool) -> bool {
        if self.as_rows {
            if sep && self.io.out().side_row(&SEP, vec![Value::Bool(true)]) == Flow::Stop {
                return false;
            }
            let mut b = self.io.out().row().set(UNIQ::LINE, line_value(line));
            if self.counts {
                b = b.set(UNIQ::COUNT, count as u64);
            }
            return b.emit() != Flow::Stop;
        }
        self.buf.clear();
        self.r.emit(&mut self.buf, line, count as u64, sep);
        self.write_buf() != Flow::Stop
    }

    /// The buffer, to the OUTPUT operand or to the port.
    fn write_buf(&mut self) -> Flow {
        if let Some(h) = self.file.as_mut() {
            if let Err(e) = h.write_all(self.buf.as_slice()) {
                // The reference's `write_error` (uniq.c:311-312): measured `uniq: write error:
                // No space left on device`, status 1. The core says the same for a failed
                // write to the stage's own output (04 §4), so both are answered in the
                // reference's words here.
                report_write_error(self.io, &e);
                return Flow::Stop;
            }
            return Flow::Continue;
        }
        self.io.out().bytes(self.buf.as_slice())
    }

    /// The OUTPUT operand's pending bytes, flushed where a failure is reported.
    fn flush_out(&mut self) {
        if let Some(h) = self.file.as_mut()
            && let Err(e) = h.flush()
        {
            report_write_error(self.io, &e);
        }
    }
}

/// The comparison over one operand's input: GNU's `check_file` loop (uniq.c:399-462),
/// one line held.
fn run_input(
    sink: &mut Sink,
    ctx: &mut RunCtx,
    a: &UniqArgs,
    op: &mut Operand,
) -> Result<Status, RunError> {
    // GNU takes its "print every line" branch when neither -u/-d/-D/-c asks otherwise
    // (uniq.c:362, `output_unique && output_first_repeated && countmode == count_none`
    // with a grouping asked for); then the flags only decide where the separators go.
    let every_line =
        a.delimiters != Delimiters::None && a.which.unique && a.which.first_repeated && !a.count;
    // The operand's name, taken before the stage input is borrowed for reading: a failed
    // read names it (spec card §9), and `op.input` is borrowed by `lines`.
    let name = op_path(op);
    let mut lines = op.input.lines(terminator(a));
    // `prev` holds the group's first line — the one that is printed — and is the only line
    // that needs owning: GNU's two `linebuffer`s are the model, so a line is copied exactly
    // once, when it is promoted to `prev` (G10 measures a million lines). The held line is
    // the group's FIRST, so a match leaves `prev` where it is.
    let mut prev: Vec<u8> = Vec::new();
    let mut pm = Meta::zero();
    let mut have_prev = false;
    let mut matches = 0;
    // The separator state of the C's `check_file`, over the lines read (`Sep`).
    let mut sep = Sep::for_run(a, every_line);
    // Whether the line now held STARTS a group: the C's `new_group` for the line just read
    // (uniq.c:342-344), remembered here because this loop prints a line one iteration
    // after reading it. The first line of a file starts a group.
    let mut starts = true;

    while let Some(raw) = lines.next_line() {
        if ctx.cancelled() {
            return Ok(Status::cancelled());
        }
        let l: &[u8] = match raw {
            Err(e) => {
                // GNU's `closefiles` (uniq.c:461-462): `error reading %s` naming the
                // operand, then the run stops: GNU `goto closefiles` and returns. The
                // record carries the errno (spec card pitfall 7).
                error_reading(sink.io, &name, &e);
                break;
            }
            Ok(v) => v, // already chomped by `lines`
        };
        let mut nm = Meta::zero();
        build_meta(&a.keys, l, &mut nm);
        let matched = have_prev && keys_are_equal(a.keys.ignore_case, prev.as_slice(), &pm, l, &nm);
        if matched {
            matches += 1;
        }
        // Where separators go advances with every line read, printed or not: this is the
        // C's `if (delimit_groups != DM_NONE)` block, which sits before the print (uniq.c:431-436).
        sep.read(matched, matches);

        // GNU prints the HELD line when the next line differs, or whenever a flag asks
        // for later lines of a group (uniq.c:440-448, `if (!match || output_later_repeated)`).
        // Nothing has been held yet on the first line: the reference reads the first
        // line into `prevline` before its loop (uniq.c:399-401), so only a line that
        // was actually read is ever printed.
        if !matched || a.which.later_repeated || every_line {
            let want = sep.before_print(starts, matched, matches);
            if have_prev && take_line(a, matched, matches, every_line) {
                if !sink.emit(prev.as_slice(), matches + 1, want) {
                    return Ok(sink.io.status());
                }
                sep.printed();
            }
            prev.clear();
            prev.extend_from_slice(l);
            pm = nm;
            have_prev = true;
            if !matched {
                matches = 0;
            }
            starts = !matched;
        }
    }

    // The line still held when the input ends (uniq.c:462: `writeline (prevline, false,
    // match_count)`) — an unterminated final line is still a line (spec card §7). The
    // second argument says the group ended at the input's end, which is what makes
    // `--all-repeated` ask no separator here: its separator belongs to the group's first
    // line, printed a whole iteration earlier.
    if have_prev
        && take_line(a, false, matches, every_line)
        && !sink.emit(
            prev.as_slice(),
            matches + 1,
            sep.before_print(starts, false, matches),
        )
    {
        return Ok(sink.io.status());
    }

    // The trailing delimiter of `--group=append`/`both` (uniq.c:393). For the row path
    // the output port's own `UniqText.footer` answers it (04 §9).
    if !sink.as_rows {
        sink.buf.clear();
        sink.r.finish(&mut sink.buf);
        if sink.write_buf() == Flow::Stop {
            return Ok(sink.io.status());
        }
    }
    sink.flush_out();
    Ok(sink.io.status())
}

/// Whether this line prints (uniq.c:318-324, `writeline`): a group's first line asks
/// `output_unique` when nothing matched and `output_first_repeated` when it is the end of
/// a matched group; the lines after it ask `output_later_repeated`. `every_line` is the
/// reference's first branch, where every line prints and the flags only move separators.
fn take_line(a: &UniqArgs, matched: bool, matches: usize, every_line: bool) -> bool {
    if every_line {
        return true;
    }
    if matched {
        // The second and later lines of a group (uniq.c:322, `output_later_repeated`).
        return a.which.later_repeated;
    }
    // A group's first line, printed as it is read (`-u`) or when its group ends: the
    // reference asks `output_unique` for a group of one and `output_first_repeated`
    // otherwise (uniq.c:318-324).
    prints_group_end(&a.which, matches + 1)
}

/// `closefiles`' diagnostic (uniq.c:461-462): `error (EXIT_FAILURE, errno, _("error
/// reading %s"), quoteaf (infile))`. `soft_error` renders `<prog>: <path>: <strerror>`
/// and has no room for the `error reading` label (head's CONTRACT_REQUEST.md asks for
/// one), so the message is ours — with the same `errno`/`code` through `ErrRecordExt::io`
/// so `--err_Missing="errno = 'EISDIR'"` still routes it.
fn error_reading(io: &mut StageIo, path: &Path, e: &io::Error) {
    let _ = io.err_record(
        ErrRecord::new(
            "uniq",
            format!(
                "error reading {}: {}",
                quote_name(path.as_os_str(), QuoteStyle::ShellEscapeAlways),
                error_text(e),
            ),
        )
        .path(path)
        .io(e),
    );
}

/// GNU's `write_error` (uniq.c:311-312).
fn report_write_error(io: &mut StageIo, e: &io::Error) {
    let _ = io.err_record(ErrRecord::new(
        "uniq",
        format!("write error: {}", error_text(e)),
    ));
}

/// The line as the `line` field: text when it is UTF-8, raw bytes otherwise. Never a
/// lossy conversion (04 §7): GNU's `linebuffer` holds bytes, and the edge cases — invalid
/// UTF-8, NUL bytes — must come out unchanged.
fn line_value(line: &[u8]) -> Value {
    Value::from_bytes(line)
}

/// The path of the operand being read, for a diagnostic: `Operand.name` is the operand as
/// given, and `-` for the stage input, which is what GNU names there (`file[0] = "-"`,
/// uniq.c:491).
fn op_path(op: &Operand) -> PathBuf {
    PathBuf::from(op.name.as_os_str())
}

#[cfg(test)]
mod tests {
    use gvnix_applet_api::testing::run as in_process;

    /// One run of the applet, in process (04 §4: the same `main` the dispatcher calls).
    fn go(argv: &[&str], stdin: &[u8]) -> gvnix_applet_api::testing::RunOutput {
        in_process::<crate::Uniq>(argv, stdin)
    }

    /// A scratch tree under `target/scratch`, removed when the test ends (06 §7: a test
    /// leaves nothing behind, and the gate says so when a stage does).
    struct Scratch {
        dir: std::path::PathBuf,
    }

    impl Scratch {
        fn new(name: &str) -> Scratch {
            let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../target/scratch")
                .join(format!("uniq-{name}"));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("the scratch tree");
            Scratch { dir }
        }
        fn path(&self, name: &str) -> std::path::PathBuf {
            self.dir.join(name)
        }
        fn write(&self, name: &str, bytes: &[u8]) -> std::path::PathBuf {
            let p = self.path(name);
            std::fs::write(&p, bytes).expect("the scratch file");
            p
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    /// The text of a stdout, for the assertions below.
    fn out(o: &gvnix_applet_api::testing::RunOutput) -> String {
        String::from_utf8_lossy(&o.stdout).into_owned()
    }

    fn err(o: &gvnix_applet_api::testing::RunOutput) -> String {
        String::from_utf8_lossy(&o.stderr).into_owned()
    }

    #[test]
    fn adjacent_duplicates_merge_and_the_run_is_over_stdin() {
        // spec card §1, pitfall 3: only ADJACENT duplicates
        let o = go(&[], b"a\na\nb\na\n");
        assert_eq!(o.code, 0, "{}", err(&o));
        assert_eq!(out(&o), "a\nb\na\n");
    }

    #[test]
    fn the_count_prefix_and_the_selection_flags() {
        // -c / -d / -D / -u (spec card §2), each against the reference's bytes
        let input = b"a\na\nb\nc\nc\nc\n";
        let o = go(&["-c"], input);
        assert_eq!(out(&o), "      2 a\n      1 b\n      3 c\n");
        let o = go(&["-d"], input);
        assert_eq!(out(&o), "a\nc\n");
        let o = go(&["-D"], input);
        assert_eq!(out(&o), "a\na\nc\nc\nc\n");
        let o = go(&["-u"], input);
        assert_eq!(out(&o), "b\n");
        let o = go(&["-d", "-c"], input);
        assert_eq!(out(&o), "      2 a\n      3 c\n");
    }

    #[test]
    fn the_group_and_all_repeated_separators() {
        // `--group` prints every line and separates the groups (uniq.c:321-369); the
        // `every_line` branch of the reference's `check_file` is what this exercises.
        let input = b"a\na\nb\n";
        for (argv, want) in [
            (vec!["--group"], "a\na\n\nb\n"),
            (vec!["--group=prepend"], "\na\na\n\nb\n"),
            (vec!["--group=append"], "a\na\n\nb\n\n"),
            (vec!["--group=both"], "\na\na\n\nb\n\n"),
            (vec!["--all-repeated=separate"], "a\na\n"),
            (vec!["--all-repeated=prepend"], "\na\na\n"),
        ] {
            let o = go(&argv, input);
            assert_eq!(o.code, 0, "{argv:?}: {}", err(&o));
            assert_eq!(out(&o), want, "{argv:?}");
        }
    }

    #[test]
    fn a_group_boundary_the_output_never_shows() {
        // The separator question is answered about the lines READ (uniq.c:431-443 keeps
        // `first_delimiter` over them, `uniq.c:342-344` computes `new_group`), so the `b`
        // below divides the two groups although `--all-repeated` never prints it. What does
        // reach the output is the four lines of `a\na\na\na`, which takes no separator: a
        // renderer working from the printed lines cannot tell the two inputs apart, and got
        // the first one wrong (review 1). Every expectation is `cargo xtask gnu-run`.
        let input = b"a\na\nb\na\na\n";
        for (argv, want) in [
            (vec!["--all-repeated=separate"], "a\na\n\na\na\n"),
            (vec!["--all-repeated=prepend"], "\na\na\n\na\na\n"),
            // `-d` asks for the same lines and changes nothing; `-u` drops the groups' first
            // lines, and the second group is still separated from the first.
            (vec!["-d", "--all-repeated=separate"], "a\na\n\na\na\n"),
            (vec!["-u", "--all-repeated=separate"], "a\n\na\n"),
            // no METHOD: the same lines with no separator anywhere; `-D` does not print the
            // unique `b` either.
            (vec!["-D"], "a\na\na\na\n"),
            // `--group` prints every line, so its separators sit around the `b` too: here a
            // printed line and a read line are the same line, which is why this family was
            // never wrong.
            (vec!["--group=separate"], "a\na\n\nb\n\na\na\n"),
            // equal only by key: the same answer once the keys are what is compared
            (vec!["-w1", "--all-repeated=separate"], "a\na\n\na\na\n"),
        ] {
            let o = go(&argv, input);
            assert_eq!(o.code, 0, "{argv:?}: {}", err(&o));
            assert_eq!(out(&o), want, "{argv:?}");
        }
        // the review's `-w1` shape, where only the keys divide: `aX`/`aX`, `bY`, `aZ`/`aZ`
        let o = go(&["-w1", "--all-repeated=separate"], b"aX\naX\nbY\naZ\naZ\n");
        assert_eq!(out(&o), "aX\naX\n\naZ\naZ\n");
        // `-z`: NUL records, NUL separators
        let o = go(&["-z", "--all-repeated=separate"], b"a\0a\0b\0a\0a\0");
        assert_eq!(out(&o), "a\0a\0\0a\0a\0");
    }

    #[test]
    fn the_comparison_options_select_what_is_compared() {
        // -f / -s / -w / -i, alone and combined (spec card §9's matrix rows)
        // the key starts after the first field, at its separator: `a b` and `x b` share
        // the key ` b`, `a b` and `a c` do not (GNU's `find_field`, uniq.c:255-279)
        let o = go(&["-f1"], b"a b\nx b\n");
        assert_eq!(out(&o), "a b\n");
        let o = go(&["-f1"], b"a b\na c\n");
        assert_eq!(out(&o), "a b\na c\n");
        let o = go(&["-s2"], b"ab\nac\n");
        assert_eq!(out(&o), "ab\n");
        let o = go(&["-w1"], b"ab\nac\n");
        assert_eq!(out(&o), "ab\n");
        let o = go(&["-i"], b"A\na\n");
        assert_eq!(out(&o), "A\n");
        let o = go(&["-f1", "-s1"], b"a b1\nx b1\n");
        assert_eq!(out(&o), "a b1\n", "fields are skipped before chars");
        let o = go(&["-f1", "-s1"], b"a b1\na b2\n");
        assert_eq!(
            out(&o),
            "a b1\na b2\n",
            "the skipped chars are part of the key"
        );
        let o = go(&["-f1", "-w1"], b"a x\na y\n");
        assert_eq!(out(&o), "a x\n");
        // `-f` past the end of the line: every such line has an empty key, so they match
        let o = go(&["-f3"], b"a\nb\n");
        assert_eq!(out(&o), "a\n");
    }

    #[test]
    fn zero_terminated_records() {
        // `-z`: NUL separates records, and a newline inside one is ordinary data
        // the records are `a`, `a\nb`, `a`: the middle one differs from both, so all
        // three come back (measured against the reference)
        let o = go(&["-z"], b"a\0a\nb\0a\0");
        assert_eq!(o.code, 0, "{}", err(&o));
        assert_eq!(out(&o), "a\0a\nb\0a\0");
        let o = go(&["-z"], b"a\0a\0b\0");
        assert_eq!(out(&o), "a\0b\0");
        let o = go(&["-z", "-c"], b"a\0a\0");
        assert_eq!(out(&o), "      2 a\0");
    }

    #[test]
    fn an_unterminated_last_line_is_still_a_line() {
        // spec card §7 pitfall 1: the reference's linebuffer appends the delimiter
        let o = go(&[], b"a\na");
        assert_eq!(out(&o), "a\n");
        let o = go(&["-c"], b"a\na");
        assert_eq!(out(&o), "      2 a\n");
        let o = go(&[], b"");
        assert_eq!(out(&o), "");
        assert_eq!(o.code, 0);
    }

    #[test]
    fn state_carried_across_the_chunk_boundary() {
        // 06 §5: a duplicate pair that straddles the 128 KiB stage chunk, and a line
        // longer than the chunk (the reviewer fuzzes both)
        let long = "x".repeat(200_000);
        let input = format!("{long}\n{long}\ny\n");
        let o = go(&["-c"], input.as_bytes());
        assert_eq!(o.code, 0, "{}", err(&o));
        let text = out(&o);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2);
        assert!(lines[0].starts_with("      2 "));
        assert_eq!(lines[0][8..], long);
        assert_eq!(lines[1], "      1 y");
    }

    #[test]
    fn a_second_operand_is_the_output_file() {
        // spec card §7 pitfall 4: OUTPUT is opened (truncated) before the input is read
        let s = Scratch::new("output");
        let input = s.write("in.txt", b"a\na\nb\n");
        let output = s.path("out.txt");
        let (i, outp) = (input.to_str().unwrap(), output.to_str().unwrap());
        let o = go(&[i, outp], b"ignored");
        assert_eq!(o.code, 0, "{}", err(&o));
        assert_eq!(out(&o), "", "nothing goes to the stage output");
        assert_eq!(std::fs::read_to_string(&output).expect("OUTPUT"), "a\nb\n");

        // an existing OUTPUT is truncated, not appended to
        std::fs::write(&output, b"old content\n").expect("the pre-existing OUTPUT");
        let o = go(&[i, outp], b"");
        assert_eq!(o.code, 0, "{}", err(&o));
        assert_eq!(std::fs::read_to_string(&output).expect("OUTPUT"), "a\nb\n");
    }

    #[test]
    fn a_missing_input_is_reported_and_no_output_is_created() {
        // uniq.c:325-326 (`error (EXIT_FAILURE, errno, "%s", quotef (infile))`), exit 1;
        // the record carries the errno for `--err_*` routing (spec card pitfall 7).
        let s = Scratch::new("missing");
        let missing = s.path("nope.txt");
        let output = s.path("out.txt");
        let o = go(
            &[missing.to_str().unwrap(), output.to_str().unwrap()],
            b"a\n",
        );
        assert_eq!(o.code, 1);
        assert!(err(&o).contains("nope.txt"), "{:?}", err(&o));
        assert!(
            err(&o).contains("No such file or directory"),
            "{:?}",
            err(&o)
        );
        assert!(
            !output.exists(),
            "the reference opens OUTPUT only after INPUT succeeded",
        );
    }

    #[test]
    fn an_output_that_cannot_be_opened_ends_the_run() {
        let s = Scratch::new("bad-output");
        let input = s.write("in.txt", b"a\n");
        let dir = s.path("adir");
        std::fs::create_dir(&dir).expect("a directory as OUTPUT");
        let o = go(&[input.to_str().unwrap(), dir.to_str().unwrap()], b"");
        assert_eq!(o.code, 1, "{:?}", out(&o));
        assert!(err(&o).contains("adir"), "{:?}", err(&o));
    }

    #[test]
    fn a_failed_read_names_the_operand() {
        // GNU's `closefiles` (uniq.c:461-462): `error reading %s`, exit 1
        let s = Scratch::new("read-error");
        let dir = s.path("adir");
        std::fs::create_dir(&dir).expect("a directory operand");
        let o = go(&[dir.to_str().unwrap()], b"");
        assert_eq!(o.code, 1);
        assert!(err(&o).contains("error reading"), "{:?}", err(&o));
        assert!(err(&o).contains("Is a directory"), "{:?}", err(&o));
    }

    #[test]
    fn a_dash_operand_is_the_stage_input() {
        // `file[0] = "-"` (uniq.c:491): `-` reads the stage input, and a second `-`
        // reads what is left of it
        let o = go(&["-"], b"a\na\nb\n");
        assert_eq!(o.code, 0, "{}", err(&o));
        assert_eq!(out(&o), "a\nb\n");
        let o = go(&["-", "-"], b"a\na\n");
        assert_eq!(o.code, 0, "{}", err(&o));
    }

    #[test]
    fn a_dash_output_is_the_stage_output() {
        // `uniq in -` writes to standard output (uniq.c:329 skips `freopen` for "-"),
        // and `uniq - -` reads the stage input and writes the stage output
        let s = Scratch::new("dash-output");
        let input = s.write("in.txt", b"a\na\nb\n");
        let i = input.to_str().unwrap();
        let o = go(&[i, "-"], b"");
        assert_eq!(o.code, 0, "{}", err(&o));
        assert_eq!(out(&o), "a\nb\n");
        let o = go(&["-", "-"], b"a\na\nb\n");
        assert_eq!(o.code, 0, "{}", err(&o));
        assert_eq!(out(&o), "a\nb\n");
        assert!(!s.path("-").exists(), "no file named `-` is created");
    }

    #[test]
    fn help_and_version_print_and_read_nothing() {
        // uniq.c:629-631: glibc's own exit point; the text is ours (G11)
        let o = go(&["--help"], b"a\na\n");
        assert_eq!(o.code, 0);
        assert!(
            out(&o).starts_with("Usage: uniq [OPTION]... [INPUT [OUTPUT]]"),
            "{:?}",
            out(&o)
        );
        for f in [
            "-c",
            "-d",
            "-D",
            "--all-repeated",
            "--group",
            "-f",
            "-s",
            "-w",
            "-i",
            "-u",
            "-z",
        ] {
            assert!(out(&o).contains(f), "the help text must list {f} (G11)");
        }
        assert_eq!(err(&o), "");
        let o = go(&["--version"], b"a\na\n");
        assert_eq!(o.code, 0);
        assert!(
            out(&o).starts_with("uniq (gvnix, GNU coreutils compatible) 9.4\n"),
            "{:?}",
            out(&o)
        );
        // the applet's own version is --gvnix-version's (08 §2, api-0.137), not here
        assert!(out(&o).contains("Tested against GNU coreutils 9.4"));
    }

    #[test]
    fn a_usage_error_exits_one_without_reading() {
        let o = go(&["-Q"], b"a\n");
        assert_eq!(o.code, 1);
        assert!(err(&o).contains("invalid option -- 'Q'"), "{:?}", err(&o));
        let o = go(&["-c", "-D"], b"a\n");
        assert_eq!(o.code, 1);
        assert!(
            err(&o).contains("printing all duplicated lines and repeat counts is meaningless"),
            "{:?}",
            err(&o),
        );
    }
}
