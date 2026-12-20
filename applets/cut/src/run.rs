use crate::args::{CutArgs, Display, Mode};
use crate::stream::{ByteStream, FieldStream};
use crate::upstream::{ExactMatcher, cut_fields_newline_char_delim};
use gvnix_applet_api::prelude::*;
use gvnix_applet_api::{Input, Output};

/// `cut`: print the selected bytes/characters or fields of every line of the operands
/// (or of the stage input).
///
/// The cutting itself is upstream's code (`src/upstream/`); what this file owns is the
/// stage: operands opened lazily and authorized, one output line built per input line,
/// errors reported as GNU reports them (a soft error per operand, then the next operand),
/// `Flow::Stop` ending the run, and cancellation checked per line (spec card §5, §7).
pub fn run(a: &CutArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    // `--help`/`--version`: glibc prints from inside the option loop and exits, so
    // nothing else runs. The text is ours (G11 asks for the option list, not GNU's bytes).
    if let Some(d) = a.display {
        let text = match d {
            Display::Help => crate::args::help_text(),
            Display::Version => crate::args::version_text(),
        };
        io.out().bytes(text.as_bytes());
        return Ok(io.status());
    }

    // A `-f` list of field names is the gvnix extension (spec card §4): `describe` only
    // allows it for a structured upstream, where the fields are the projection.
    if a.names.is_some() {
        return cut_projection(a, ctx, io);
    }

    for op in io.open_operands(ctx, &a.operands) {
        if ctx.cancelled() {
            return Ok(Status::cancelled());
        }
        let mut op = match op {
            Ok(o) => o,
            Err(e) => {
                // `cut.c` reports the failed `open` and goes on with the next file.
                let _ = io.soft_error(e.path(), e.io());
                continue;
            }
        };
        let r = match a.mode {
            Mode::Bytes | Mode::Characters => cut_bytes(a, &mut op.input, io.out(), ctx),
            Mode::Fields => cut_fields(a, &mut op.input, io.out(), ctx),
        };
        match r {
            Ok(()) => {}
            // Downstream closed: stop everything; that is not an error (04 §4).
            Err(CutError::Stopped) => return Ok(Status::OK),
            Err(CutError::Cancelled) => return Ok(Status::cancelled()),
            // A read error: `cut.c` reports it with the file name and moves on, status 1.
            Err(CutError::Io(e)) => {
                let _ = io.soft_error(op.path(), &e);
            }
        }
    }
    Ok(io.status())
}

/// How a line loop ended. `Io` is the operand's error, which is reported and survived;
/// the other two end the run.
#[derive(Debug)]
enum CutError {
    Io(std::io::Error),
    Stopped,
    Cancelled,
}

/// `-b`/`-c`: the selected byte ranges of every line.
/// upstream: src/uu/cut/src/cut.rs (`cut_bytes`) as the streaming machine in
/// `crate::stream` — the same selection, one chunk at a time, so a line that does not
/// fit in memory still works (review follow-up 1, point 3). Note that the reference
/// terminates *every* line it prints, including one the input left unterminated
/// (`printf abc | cut -b 1` prints `a\n`, measured); `ByteStream::finish` does that.
fn cut_bytes(
    a: &CutArgs,
    input: &mut Input,
    out: &mut Output,
    ctx: &RunCtx,
) -> Result<(), CutError> {
    let term = terminator(a);
    let (out_delim, explicit) = match &a.out_delim {
        // upstream: `let out_delim = opts.out_delimiter.unwrap_or(b"\\t");` — with no
        // `--output-delimiter` there is no delimiter between byte ranges at all; the TAB
        // default is only ever used when one was asked for.
        Some(d) => (d.as_slice(), true),
        None => (b"\t".as_slice(), false),
    };
    let mut st = ByteStream::new(&a.ranges, out_delim, explicit, term);
    stream(input, out, ctx, &mut st)
}

/// `-f`: the selected fields of every line.
/// upstream: src/uu/cut/src/cut.rs (`cut_fields`) as the streaming machine in
/// `crate::stream`, including its choice between the explicit-output-delimiter and the
/// implicit one (which must not double a delimiter the input already has), `cut.c`'s
/// `buffer_first_field` buffering, and `cut_fields_newline_char_delim` for a delimiter
/// that is also the record terminator.
fn cut_fields(
    a: &CutArgs,
    input: &mut Input,
    out: &mut Output,
    ctx: &RunCtx,
) -> Result<(), CutError> {
    let term = terminator(a);
    let m = ExactMatcher::new(&a.field.delimiter);

    // The delimiter is the record separator: the whole input is one record whose fields
    // are its lines, so it cannot be walked a line at a time. That path is already
    // streaming (one record held, never the input) and its answers are pinned by the
    // `cut-*-newline-delim` cases.
    if a.field.delimiter == [term] {
        let mut lines = input.lines(term);
        let mut record: Vec<u8> = Vec::new();
        let out_delim = match &a.out_delim {
            Some(d) => d.as_slice(),
            None => a.field.delimiter.as_slice(),
        };
        let emitted =
            cut_fields_newline_char_delim(&mut lines, &mut record, &a.ranges, &a.field, out_delim)
                .map_err(CutError::Io)?;
        if emitted && out.line_with(&record, term) == Flow::Stop {
            return Err(CutError::Stopped);
        }
        return if ctx.cancelled() {
            Err(CutError::Cancelled)
        } else {
            Ok(())
        };
    }

    let mut st = FieldStream::new(
        &a.ranges,
        &m,
        &a.field.delimiter,
        a.out_delim.as_deref(),
        a.field.only_delimited,
        term,
    );
    stream(input, out, ctx, &mut st)
}

/// Drives one of the `upstream::stream` machines over the stage input, chunk by chunk:
/// no record is ever held whole (except the field-1 buffer, which is `cut.c`'s),
/// a closed downstream ends the run, and cancellation is checked per chunk (04 §9).
fn stream<M: ChunkMachine>(
    input: &mut Input,
    out: &mut Output,
    ctx: &RunCtx,
    st: &mut M,
) -> Result<(), CutError> {
    let mut chunks = input.chunks();
    while let Some(c) = chunks.next_chunk() {
        let c = c.map_err(CutError::Io)?;
        if st.push(c, out) == Flow::Stop {
            return Err(CutError::Stopped);
        }
        if ctx.cancelled() {
            return Err(CutError::Cancelled);
        }
    }
    if st.finish(out) == Flow::Stop {
        return Err(CutError::Stopped);
    }
    Ok(())
}

/// What [`stream`] drives: a machine that takes input chunks and writes the cut ones.
pub(crate) trait ChunkMachine {
    fn push(&mut self, chunk: &[u8], out: &mut Output) -> Flow;
    fn finish(&mut self, out: &mut Output) -> Flow;
}

impl ChunkMachine for ByteStream<'_> {
    fn push(&mut self, chunk: &[u8], out: &mut Output) -> Flow {
        ByteStream::push(self, chunk, out)
    }

    fn finish(&mut self, out: &mut Output) -> Flow {
        ByteStream::finish(self, out)
    }
}

impl<M: crate::upstream::Matcher> ChunkMachine for FieldStream<'_, M> {
    fn push(&mut self, chunk: &[u8], out: &mut Output) -> Flow {
        FieldStream::push(self, chunk, out)
    }

    fn finish(&mut self, out: &mut Output) -> Flow {
        FieldStream::finish(self, out)
    }
}

/// The record separator: NUL with `-z`, newline without.
/// upstream: uucore's `LineEnding::from_zero_flag(a.zero)`.
fn terminator(a: &CutArgs) -> u8 {
    if a.zero { 0 } else { b'\n' }
}

/// An option that describes delimited *text*, asked for with a list of field names.
/// Rows have no field delimiter, no undelimited records and no NUL-terminated lines, and the
/// columns of a projected row are written by the core's default row rendering (spec card
/// §4.1) — so there is nothing for these to do, and ignoring one silently is the one answer
/// that is not allowed. `--complement` is different in kind: it selects fields, and a row
/// edge has a fixed field set to complement over, so it is honoured (`FieldNames::select`).
///
/// Refused here, on the row path, and not in `parse` or `describe`:
///
/// - `parse` does not know what the edge carries, and for a *text* input this very list is
///   what the reference refuses — `cut -d, -f input FILE` must keep GNU's `invalid field
///   value`, which nine rows of `tests/gnu-diff.yaml` pin.
/// - `describe` knows, but its answer to the row question is used as a boolean: the runner
///   calls it with `input_rows = true` and asks whether the lowering reads fields
///   (`crates/gvnix-runner/src/exec.rs:259-269`). An error there means "text", so a refusal
///   of the row case would be thrown away and the text-mode message printed instead — the
///   opposite of what a refusal is for. (`run` is the first place whose answer is not used
///   that way; NOTES.md "Open questions" 3 asks whether the probe should be able to say so.)
///
/// The usage hint is spelled out here because the core prints a `RunError` as
/// `<prog>: <message>` with no hint of its own — as `FieldNames::message` does for a plan
/// error (CONTRACT_REQUEST.md §3).
fn not_for_names(o: crate::args::TextOnly) -> RunError {
    let name = match o {
        crate::args::TextOnly::Delimiter => {
            "\u{2018}-d\u{2019} (\u{2018}--delimiter\u{2019})".to_string()
        }
        crate::args::TextOnly::OnlyDelimited => {
            "\u{2018}-s\u{2019} (\u{2018}--only-delimited\u{2019})".to_string()
        }
        crate::args::TextOnly::OutputDelimiter => "\u{2018}--output-delimiter\u{2019}".to_string(),
        crate::args::TextOnly::ZeroTerminated => {
            "\u{2018}-z\u{2019} (\u{2018}--zero-terminated\u{2019})".to_string()
        }
    };
    RunError::Other(format!(
        "option {name} does not apply to a list of field names\n\
         Try 'cut --help' for more information."
    ))
}

/// `-f name,…` on a structured upstream: the projection itself (spec card §4.1–§4.3).
///
/// Fresh code: there is nothing upstream to copy — uutils has no structured input. The core
/// sends rows to this stage because `describe` lowered to `PlanFragment::project_fields`
/// (api-0.24, C3.2), and it may already have applied the same projection upstream (04 §2.2).
/// Which fields the list asks for is `FieldNames::select` — the same call `describe` made,
/// so the columns cannot disagree with the plan.
fn cut_projection(a: &CutArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    // Reached only from `run()`'s `a.names.is_some()` branch; an `Option` that contradicts
    // its own caller is a bug, not an input.
    let names = a
        .names
        .as_ref()
        .ok_or_else(|| RunError::Other("internal: no field-name list to project".into()))?;
    // A row edge has nothing for the delimited-text options to describe; the first one in
    // the order `build()` declares them is what gets named (`parse` recorded the list — it
    // is the only place that can tell `-d` from the default TAB).
    if let Some(o) = names.text_only.first() {
        return Err(not_for_names(*o));
    }
    for op in io.open_operands(ctx, &a.operands) {
        if ctx.cancelled() {
            return Ok(Status::cancelled());
        }
        let mut op = match op {
            Ok(o) => o,
            Err(e) => {
                let _ = io.soft_error(e.path(), e.io());
                continue;
            }
        };
        let path = op.path().to_path_buf();
        // This stage's output schema: the upstream's fields, in the order asked for
        // (`plan::describe` built it). The ids to *read* by belong to the schema a row
        // arrives with, and that is not necessarily one schema for the whole stream:
        // a producer may put rows of another schema in it (api-0.24's `Output::side_row` —
        // `ls`'s directory-group rows, which are structure for its formatter, not data).
        // So nothing is resolved from the first frame: the pairs come from the first row
        // that carries this projection's schema, and rows of any other schema are dropped.
        // Dropping is what a projection does to what it was not asked to keep, and it is
        // what the core's own query stage does with side rows
        // (docs/CHANGELOG.md, api-0.24).
        let ours = io.out().schema().clone();
        let mut cols: Option<Vec<(FieldId, FieldId)>> = None;
        let mut rows = op.input.rows();
        while let Some(row) = rows.next_row() {
            let row = match row {
                Ok(r) => r,
                Err(e) => {
                    let _ = io.soft_error(&path, &e);
                    break;
                }
            };
            // A row of another schema is not data of this projection: `side_row` (api-0.24)
            // puts a producer's structure-for-its-formatter rows in the same stream — ls's
            // directory groups arrive before, between and after its entries. They carry
            // fields this projection never asked for, and reading them by position instead
            // of by name is what turned ls's `end` event into a file name.
            if row.schema().id != ours.id {
                continue;
            }
            if cols.is_none() {
                cols = Some(match names.select(row.schema()) {
                    Ok(fields) => fields
                        .iter()
                        .filter_map(|(f, src)| Some((*src, ours.field_id(f)?)))
                        .collect(),
                    // `describe` checked every name against this same schema
                    Err(f) => {
                        return Err(RunError::Other(format!(
                            "internal: field {} is not in the input schema",
                            quote_arg(&f)
                        )));
                    }
                });
            }
            let Some(cols) = cols.as_ref() else {
                continue;
            };
            let flow = {
                let mut b = io.out().row();
                for (src, dst) in cols {
                    b = b.set(*dst, row.get(*src).clone());
                }
                b.emit()
            };
            if flow == Flow::Stop {
                return Ok(Status::OK);
            }
            if ctx.cancelled() {
                return Ok(Status::cancelled());
            }
        }
    }
    Ok(io.status())
}

#[cfg(test)]
mod tests {
    use super::*;
    use gvnix_applet_api::testing::run as in_process;

    fn go(argv: &[&str], stdin: &[u8]) -> gvnix_applet_api::testing::RunOutput {
        in_process::<crate::Cut>(argv, stdin)
    }

    /// The parse a `describe` would be asked about; here, only to build the arguments.
    fn parsed(args: &[&str]) -> crate::args::CutArgs {
        let argv: Vec<OsString> = args.iter().map(OsString::from).collect();
        let m = crate::args::command()
            .try_get_matches_from(
                std::iter::once(OsString::from("cut")).chain(argv.iter().cloned()),
            )
            .expect("args");
        crate::args::parse(
            &m,
            &ParseCtx {
                prog: "cut".into(),
                args: argv,
                ..Default::default()
            },
        )
        .expect("parse")
    }

    /// The row path's refusals, as a table: which option a request names, and in what
    /// order. The row edge itself is reachable only through the pipeline goldens (the
    /// in-process harness feeds bytes — CONTRACT_REQUEST.md §2), so this pins the decision
    /// and the wording; `cut-names-delimiter-refused` pins the plumbing.
    #[test]
    fn a_name_list_with_a_text_only_option_names_the_first_one() {
        let hint = "\nTry 'cut --help' for more information.";
        let cases: &[(&[&str], &str)] = &[
            (
                &["-f", "name", "-d", ","],
                "\u{2018}-d\u{2019} (\u{2018}--delimiter\u{2019})",
            ),
            (
                &["-f", "name", "-s", "-z"],
                "\u{2018}-s\u{2019} (\u{2018}--only-delimited\u{2019})",
            ),
            (
                &["-f", "name", "--output-delimiter=|"],
                "\u{2018}--output-delimiter\u{2019}",
            ),
            // `-d` first, because that is the order the options are declared in
            (
                &["-f", "name", "-z", "-d", ","],
                "\u{2018}-d\u{2019} (\u{2018}--delimiter\u{2019})",
            ),
        ];
        for (args, want) in cases {
            let names = parsed(args).names.expect("names");
            let got = match not_for_names(*names.text_only.first().expect("recorded")) {
                RunError::Other(m) => m,
                e => panic!("not an Other: {e:?}"),
            };
            assert_eq!(
                got,
                format!("option {want} does not apply to a list of field names{hint}"),
                "{args:?}"
            );
        }
        // and a name list without any of them has nothing to refuse
        assert!(
            parsed(&["-f", "name"])
                .names
                .expect("names")
                .text_only
                .is_empty()
        );
    }

    fn out(argv: &[&str], stdin: &[u8]) -> Vec<u8> {
        let o = go(argv, stdin);
        assert_eq!(o.code, 0, "{}", String::from_utf8_lossy(&o.stderr));
        o.stdout
    }

    #[test]
    fn fields_default_to_tab() {
        assert_eq!(out(&["-f1"], b"a\tb\tc\n"), b"a\n");
        assert_eq!(out(&["-f2"], b"a\tb\tc\n"), b"b\n");
        assert_eq!(out(&["-f", "1-"], b"a\tb\n"), b"a\tb\n");
    }

    #[test]
    fn the_three_fields_of_a_csv_line() {
        assert_eq!(out(&["-d,", "-f1,3"], b"a,b,c\nx,y,z\n"), b"a,c\nx,z\n");
        assert_eq!(out(&["-d,", "-f-2"], b"a,b,c\n"), b"a,b\n");
        assert_eq!(out(&["-d,", "-f2-"], b"a,b,c\n"), b"b,c\n");
    }

    #[test]
    fn a_line_without_the_delimiter_is_printed_whole() {
        // spec card §7.2
        assert_eq!(out(&["-f1"], b"plain\na\tb\n"), b"plain\na\n");
        assert_eq!(out(&["-f1", "-s"], b"plain\na\tb\n"), b"a\n");
    }

    #[test]
    fn selection_is_printed_in_input_order() {
        // spec card §7.1
        assert_eq!(out(&["-f3,1"], b"a\tb\tc\n"), b"a\tc\n");
        assert_eq!(out(&["-b3,1"], b"abcd\n"), b"ac\n");
    }

    #[test]
    fn bytes_are_bytes() {
        assert_eq!(out(&["-b", "2-4"], b"abcdef\n"), b"bcd\n");
        assert_eq!(out(&["-c", "2-4"], b"abcdef\n"), b"bcd\n");
        // the reference treats -c as a byte list, so the multi-byte case is byte-wise
        // the reference's own row: `cut -c 2-4` on "aéb€x" gives the bytes c3 a9 62
        assert_eq!(
            out(&["-c", "2-4"], "a\u{e9}b\u{20ac}x\n".as_bytes()),
            b"\xc3\xa9b\n"
        );
        assert_eq!(
            out(&["-n", "-c", "2"], "a\u{e9}b\n".as_bytes()),
            &[0xc3, b'\n']
        );
    }

    #[test]
    fn complement_and_only_delimited() {
        assert_eq!(
            out(&["--complement", "-f2"], b"a\tb\tc\nplain\n"),
            b"a\tc\nplain\n"
        );
        assert_eq!(
            out(&["--complement", "-f2", "-s"], b"a\tb\tc\nplain\n"),
            b"a\tc\n"
        );
        assert_eq!(out(&["--complement", "-b2"], b"abcdef\n"), b"acdef\n");
    }

    #[test]
    fn output_delimiter_between_ranges() {
        assert_eq!(
            out(&["-f1,2", "--output-delimiter=:"], b"a\tb\tc\n"),
            b"a:b\n"
        );
        // in byte mode a delimiter appears only between separate ranges
        assert_eq!(
            out(&["-b1,3", "--output-delimiter=:"], b"abcdef\n"),
            b"a:c\n"
        );
        assert_eq!(
            out(&["-b1-2,3", "--output-delimiter=:"], b"abcdef\n"),
            b"ab:c\n"
        );
        // an overlapping pair is one range, so nothing separates them
        assert_eq!(
            out(&["-b1-2,2-3", "--output-delimiter=:"], b"abcdef\n"),
            b"abc\n"
        );
        assert_eq!(out(&["-b1,2", "--output-delimiter=:"], b"abcd\n"), b"a:b\n");
    }

    #[test]
    fn zero_terminated_records() {
        assert_eq!(out(&["-z", "-f2"], b"a\tb\tc\0d\te\0"), b"b\0e\0");
        assert_eq!(
            out(&["-z", "-b1"], b"a\0b"),
            b"a\0b\0",
            "the last record is terminated too"
        );
    }

    #[test]
    fn an_unterminated_last_line_is_still_terminated_out() {
        // measured against the reference for every mode
        assert_eq!(out(&["-b1"], b"abc"), b"a\n");
        assert_eq!(out(&["-f1"], b"a\tb"), b"a\n");
        assert_eq!(out(&["-f2"], b"a\tb"), b"b\n");
    }

    #[test]
    fn a_delimiter_of_nul_from_an_empty_argument() {
        assert_eq!(out(&["-f2", "-d", ""], b"a\0b\nc\td\n"), b"b\nc\td\n");
        assert_eq!(out(&["-z", "-f2", "-d", ""], b"a\0b\0c\0"), b"b\0");
    }

    #[test]
    fn a_newline_delimiter_makes_one_record_of_the_input() {
        assert_eq!(out(&["-f2", "-d", "\n"], b"a\nb\nc\n"), b"b\n");
        assert_eq!(out(&["-f1,3", "-d", "\n"], b"a\nb\n"), b"a\n");
        assert_eq!(out(&["-f2", "-d", "\n", "-s"], b"abc"), b"");
        assert_eq!(
            out(&["-f2", "-d", "\n"], b"abc"),
            b"abc\n",
            "no delimiter: print it all"
        );
    }

    #[test]
    fn s_drops_only_a_record_of_one_field_when_the_delimiter_is_the_separator() {
        // Review follow-up 2, row by row. `-s` suppresses a record with exactly one field;
        // a record that had a delimiter but holds no selected field is still emitted, empty
        // and with its terminator (GNU 9.4 cut.c:414-415). With this delimiter the last
        // separator before EOF is not a delimiter (cut.c:400-408), which is why `a\n` is one
        // field and `a\nb` is two.
        let rows: &[(&[&str], &[u8], &[u8])] = &[
            (&["-d", "\n", "-f", "3", "-s"], b"a\nb", b"\n"),
            (&["-d", "\n", "-f", "3", "-s"], b"a\nb\n", b"\n"),
            (&["-d", "\n", "-f", "4-", "-s"], b"\na", b"\n"),
            (&["-z", "-d", "", "-f", "3", "-s"], b"a\0b", b"\0"),
            (&["-z", "-d", "", "-f", "3", "-s"], b"a\0b\0", b"\0"),
            // the final separator is not a delimiter: this record has one field, so -s drops
            // it — and dropping it means no terminator either
            (&["-d", "\n", "-f", "2", "-s"], b"a\n", b""),
            (&["-d", "\n", "-f", "3", "-s"], b"a", b""),
            // without -s the same record is emitted
            (&["-d", "\n", "-f", "3"], b"a\nb", b"\n"),
            // neighbours: a selected field is printed and the record is never suppressed
            (&["-d", "\n", "-f", "1", "-s"], b"a\n", b"a\n"),
            (&["-z", "-d", "", "-f", "1", "-s"], b"a\0", b"a\0"),
            (&["-z", "-d", "", "-f", "1", "-s"], b"a\0b\0", b"a\0"),
            (&["-z", "-d", "", "-f", "2", "-s"], b"a\0b\0", b"b\0"),
            (
                &["-d", "\n", "-s", "-f", "2", "--output-delimiter=|"],
                b"a\nb\nc\n",
                b"b\n",
            ),
            (
                &["--complement", "-d", "\n", "-f", "3", "-s"],
                b"a\nb",
                b"a\nb\n",
            ),
        ];
        for (args, input, want) in rows {
            assert_eq!(
                out(args, input),
                *want,
                "-s on the delimiter==separator path: {args:?} {input:?}"
            );
        }
    }

    #[test]
    fn repeated_stdin_reads_on_where_the_first_stopped() {
        // the whole input is consumed per operand, so the second `-` sees EOF — which is
        // what the reference does by skipping the repeated `-` outright
        assert_eq!(out(&["-f1", "-", "-"], b"a\tb\n"), b"a\n");
    }

    #[test]
    fn the_last_line_without_its_terminator_prints_the_tail_once() {
        // review follow-up 1, bug 1. Two ranges that only touch (`1-7` and `8`) are kept
        // apart by `merge`, an output delimiter was asked for (without it the other writer
        // runs and was already right), and the line has no terminator: after the last
        // field of the line there is nothing left to print.
        assert_eq!(
            out(&["-d:", "-f", "-7,8", "--output-delimiter=X"], b"f:g:h"),
            b"fXgXh\n"
        );
        assert_eq!(
            out(&["-d:", "-f", "-7,8", "--output-delimiter=X"], b"f:g:"),
            b"fXgX\n"
        );
        assert_eq!(
            out(&["-d:", "-f", "3,8,-7", "--output-delimiter=:"], b":"),
            b":\n"
        );
        // the same lists with a terminated line, and without an output delimiter
        assert_eq!(
            out(&["-d:", "-f", "-7,8", "--output-delimiter=X"], b"f:g:h\n"),
            b"fXgXh\n"
        );
        assert_eq!(out(&["-d:", "-f", "-7,8"], b"f:g:h"), b"f:g:h\n");
        // an empty selected field still takes its part of the join
        assert_eq!(
            out(&["-d:", "-f", "1,2", "--output-delimiter=X"], b"a:"),
            b"aX\n"
        );
    }

    #[test]
    fn a_last_record_ending_at_its_delimiter_loses_its_nul() {
        // review follow-up 1, bug 2 — `cut.c`'s test at end of input:
        // `c == line_delim || prev_c != line_delim || delim == line_delim`. Resolving
        // the buffered field 1 resets `c`, so with `-z` (line_delim = 0) a record that
        // ends right at a delimiter is not terminated at all.
        assert_eq!(out(&["-z", "-d:", "-f", "2"], b"x:"), b"");
        assert_eq!(out(&["-z", "-d:", "-f", "1", "-s"], b"x:"), b"x");
        assert_eq!(out(&["-z", "-d:", "-f", "5"], b"q\0x:"), b"q\0");
        assert_eq!(out(&["-z", "-d:", "-f", "1", "-s"], b""), b"");
        // the same shapes where the rule does not bite: field 1 is not buffered, the
        // record does not end at its delimiter, it *is* terminated, or the terminator is
        // a newline (0 is not `\n`)
        assert_eq!(out(&["-z", "-d:", "-f", "1,2"], b"x:"), b"x:\0");
        assert_eq!(out(&["-z", "-d:", "-f", "2"], b"x:y"), b"y\0");
        assert_eq!(out(&["-z", "-d:", "-f", "2"], b"x:y:"), b"y\0");
        assert_eq!(out(&["-z", "-d:", "-f", "2"], b"x:\0"), b"\0");
        assert_eq!(out(&["-d:", "-f", "2"], b"x:"), b"\n");
        assert_eq!(out(&["-z", "-d:", "-f2"], b"x::"), b"\0");
        // `-d ''` makes the delimiter the terminator: the input is one record whose
        // fields are its lines, and the third clause of the test holds. Measured:
        // `printf 'a\0' | cut -z -d '' -f2` answers a lone NUL (the second field is
        // empty and the record is terminated by the input's own NUL).
        assert_eq!(out(&["-z", "-d", "", "-f", "2"], b"a\0"), b"\0");
        assert_eq!(out(&["-z", "-d", "", "-f", "2"], b"a\0b"), b"b\0");
    }

    #[test]
    fn a_missing_operand_is_reported_and_the_run_continues() {
        let o = go(&["-f1", "nope"], b"");
        assert_eq!(o.code, 1);
        assert_eq!(o.stderr, b"cut: nope: No such file or directory\n");
        assert_eq!(o.stdout, b"");
    }

    #[test]
    fn a_bad_list_is_one_line_and_the_usage_hint() {
        let o = go(&["-f", "x"], b"");
        assert_eq!(o.code, 1);
        assert_eq!(
            o.stderr,
            "cut: invalid field value \u{2018}x\u{2019}\nTry 'cut --help' for more information.\n"
                .as_bytes()
        );
    }

    #[test]
    fn no_list_is_an_error() {
        let o = go(&[], b"a\n");
        assert_eq!(o.code, 1);
        assert_eq!(
            o.stderr,
            b"cut: you must specify a list of bytes, characters, or fields\nTry 'cut --help' for more information.\n"
        );
    }

    #[test]
    fn help_and_version_go_to_stdout() {
        let o = go(&["--help"], b"");
        assert_eq!(o.code, 0);
        assert!(o.stdout.starts_with(b"Usage: cut OPTION... [FILE]..."));
        let o = go(&["--version"], b"");
        assert_eq!(o.code, 0);
        assert!(
            o.stdout
                .starts_with(b"cut (gvnix, GNU coreutils compatible) 9.4\n")
        );
    }

    #[test]
    fn a_huge_range_allocates_nothing() {
        // 08 §2: cost follows the data, never the number
        assert_eq!(out(&["-b", "1-18446744073709551614"], b"abc\n"), b"abc\n");
        assert_eq!(out(&["-f", "18446744073709551614"], b"a\tb\n"), b"\n");
    }

    #[test]
    fn an_empty_input_produces_nothing() {
        assert_eq!(out(&["-f1"], b""), b"");
        assert_eq!(out(&["-b1"], b""), b"");
        assert_eq!(out(&["-f1", "-d", "\n"], b""), b"");
    }

    #[test]
    fn empty_fields_are_fields() {
        assert_eq!(out(&["-f2"], b"a\t\tc\n"), b"\n");
        assert_eq!(out(&["-f1,3"], b"a\t\tc\n"), b"a\tc\n");
        assert_eq!(out(&["-f1"], b"\ta\n"), b"\n");
        assert_eq!(out(&["-f", "1", "-d", "."], b"...\n"), b"\n");
    }
}
