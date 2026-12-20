use crate::args::{Display, Invocation, TsortArgs};
use crate::upstream::graph::{Graph, Sink, Stopped};
use crate::upstream::parser::Tokens;
use gvnix_applet_api::prelude::*;
use std::ffi::OsString;
use std::io;

/// `tsort`: read the pairs of tokens of one operand (or of the stage input) and print a
/// total order consistent with them, reporting every loop GNU reports. The reading and the
/// pairing are here; the order itself is `upstream::graph::Graph::toposort`, which is
/// `tsort.c`'s Algorithm T.
pub fn run(a: &TsortArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    match a {
        // `--help`/`--version`: print and succeed. glibc does this from inside the option
        // loop, before the operand is opened or the input read (04 §2 keeps that order;
        // `args::parse` says which option won).
        TsortArgs::Display(d) => {
            let text = match d {
                Display::Help => crate::args::help_text(),
                Display::Version => crate::args::version_text(),
            };
            io.out().bytes(text.as_bytes());
            Ok(io.status())
        }
        TsortArgs::Run(inv) => sort(inv, ctx, io),
    }
}

fn sort(inv: &Invocation, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    // One operand at most (`args::parse` refuses a second), so this loop runs once; it is
    // written as `open_operands` hands them out so that "no operand" means the stage input
    // and a failed open is reported the same way as in every other applet.
    for op in io.open_operands(ctx, &inv.operands) {
        if ctx.cancelled() {
            return Ok(Status::cancelled());
        }
        let mut op = match op {
            // `tsort.c`: `error (EXIT_FAILURE, errno, "%s", quotef (file))` — the path, in
            // `quotef` style, and the strerror text; which is what `soft_error` renders.
            Ok(o) => o,
            Err(e) => {
                let _ = io.soft_error(e.path(), e.io());
                continue;
            }
        };
        // The whole graph is held: `tsort` cannot print anything before it has seen the last
        // token (spec card: `bounded_memory: false`).
        let mut g = Graph::new();
        let mut tokens = Tokens::default();
        let mut read_error: Option<io::Error> = None;
        {
            let mut chunks = op.input.chunks();
            loop {
                match chunks.next_chunk() {
                    None => break,
                    Some(Err(e)) => {
                        read_error = Some(e);
                        break;
                    }
                    Some(Ok(buf)) => tokens.feed(buf, |t| g.add_token(t)),
                }
                if ctx.cancelled() {
                    return Ok(Status::cancelled());
                }
            }
        }
        let name = op.name.clone();
        drop(op);
        if let Some(e) = read_error {
            // `error (EXIT_FAILURE, errno, _("%s: read error"), quotef (file))`. A directory
            // operand is reported here, not at the open: `fopen` allows it, `read` does not.
            report(io, &name, &format!("read error: {}", error_text(&e)));
            return Ok(io.status());
        }
        tokens.finish(|t| g.add_token(t));
        if g.odd_tokens() {
            // `error (EXIT_FAILURE, 0, _("%s: input contains an odd number of tokens"),
            // quotef (file))`: nothing has been printed and nothing will be.
            report(io, &name, "input contains an odd number of tokens");
            return Ok(io.status());
        }
        // The names are all interned: the lookup table is not needed any more (upstream's
        // `finish_interning`).
        g.finish_interning();

        let mut sink = StageSink {
            io,
            ctx,
            name,
            cancelled: false,
        };
        match g.toposort(&mut sink) {
            Err(Stopped) if sink.cancelled => return Ok(Status::cancelled()),
            // The reader of our output went away (04 §9): the bytes already written stand,
            // and there is nothing to report — `rev/src/run.rs` answers a `Flow::Stop` the
            // same way. Both stop paths (out at a node, err at a loop member) are driven by
            // the `a_sink_that_stops…` tests of `upstream::graph`; the harness here cannot
            // drive them, because `GVNIX_TEST_MAX_OUTPUT_BYTES` is read from the *process*
            // environment once per process (`gvnix-applet-api/src/testing.rs`) and would cap
            // every other test of this binary.
            Err(Stopped) => return Ok(io.status()),
            Ok(()) => {}
        }
    }
    Ok(io.status())
}

/// One of the reports that name the input file: `<applet>: <quotef file>: <message>`. All
/// of them are `error (EXIT_FAILURE, …)`, and `err_record` marks the run failed with 1.
fn report(io: &mut StageIo, name: &OsStr, message: &str) {
    let text = format!("{}: {}", quote_name(name, QuoteStyle::ShellEscape), message);
    io.err_record(ErrRecord::new(crate::Tsort::META.name, text));
}

/// The graph's output, port by port: the nodes to `:out`, the loop report to `:err`.
struct StageSink<'a> {
    io: &'a mut StageIo,
    ctx: &'a RunCtx,
    /// The operand as given, `-` for the stage input: what GNU puts in front of its own
    /// message.
    name: OsString,
    cancelled: bool,
}

impl Sink for StageSink<'_> {
    fn node(&mut self, name: &[u8]) -> bool {
        if self.ctx.cancelled() {
            self.cancelled = true;
            return false;
        }
        // `puts (head->str)`: the name, and the newline `puts` adds. A name is the bytes of
        // a token, so it goes out as it came in.
        self.io.out().line(name) != Flow::Stop
    }

    fn loop_reported(&mut self) {
        // `error (0, 0, _("%s: input contains a loop:"), quotef (file))`, and `ok = false`,
        // which is the exit status 1 the run ends with.
        let text = format!(
            "{}: input contains a loop:",
            quote_name(self.name.as_os_str(), QuoteStyle::ShellEscape)
        );
        self.io
            .err_record(ErrRecord::new(crate::Tsort::META.name, text));
        self.io.set_failed(1);
    }

    fn loop_member(&mut self, name: &[u8]) -> bool {
        if self.ctx.cancelled() {
            self.cancelled = true;
            return false;
        }
        // `error (0, 0, "%s", (loop->str))`: the name as it came in, after the `tsort: `
        // prefix and with nothing else. It is not a message about a file, and it is not
        // necessarily text, so it goes to the error port as bytes rather than into an
        // `ErrRecord`, whose message is a `String`.
        let mut line = Vec::with_capacity(crate::Tsort::META.name.len() + name.len() + 3);
        line.extend_from_slice(crate::Tsort::META.name.as_bytes());
        line.extend_from_slice(b": ");
        line.extend_from_slice(name);
        line.push(b'\n');
        self.io.err().bytes(&line) != Flow::Stop
    }
}

#[cfg(test)]
mod tests {
    use gvnix_applet_api::testing::{RunOutput, run, run_env};

    /// An in-process run of the whole chain: the core's option check, `parse`, `describe`,
    /// `run` and the byte path (04 §9.1).
    fn r(args: &[&str], stdin: &[u8]) -> RunOutput {
        run::<crate::Tsort>(args, stdin)
    }

    /// The same bytes through the row path, so the two can never drift (04 §9.1).
    fn rows(args: &[&str], stdin: &[u8]) -> RunOutput {
        run_env::<crate::Tsort>(args, stdin, &[("GVNIX_TEST_FORCE_ROWS", "1")])
    }

    /// stdout and exit code of a run that must not fail on stderr.
    fn out(args: &[&str], stdin: &[u8]) -> Vec<u8> {
        let o = r(args, stdin);
        assert_eq!(
            o.code,
            0,
            "{args:?} {:?}: {}",
            stdin,
            String::from_utf8_lossy(&o.stderr)
        );
        o.stdout
    }

    /// `<stdout, stderr, code>` as text, for the cases where all three matter.
    fn trio(args: &[&str], stdin: &[u8]) -> (String, String, u8) {
        let o = r(args, stdin);
        (
            String::from_utf8_lossy(&o.stdout).into_owned(),
            String::from_utf8_lossy(&o.stderr).into_owned(),
            o.code,
        )
    }

    /// Spec card §7 pitfall 2: GNU's order, which is the node order of its tree and not the
    /// order the pairs were read.
    #[test]
    fn the_order_is_gnu_s() {
        assert_eq!(out(&[], b"a b\nb c\n"), b"a\nb\nc\n");
        assert_eq!(out(&[], b"x y\nz w\n"), b"x\nz\ny\nw\n");
        assert_eq!(out(&[], b"a b c d\nb e\n"), b"a\nc\nb\nd\ne\n");
        assert_eq!(out(&[], b"z y\nx w\n"), b"x\nz\nw\ny\n");
    }

    #[test]
    fn the_row_path_prints_the_same_bytes() {
        for (args, stdin) in [
            (vec![], b"a b\nb c\n".to_vec()),
            (vec![], b"a\tx\ny  z\n".to_vec()),
            (vec!["-"], b"a a\n".to_vec()),
        ] {
            let text = out(&args, &stdin);
            let o = rows(&args, &stdin);
            assert_eq!(o.stdout, text, "{args:?} {stdin:?}");
            assert_eq!(o.code, 0);
        }
    }

    /// Pitfall 1: spaces, tabs and newlines separate; nothing else does.
    #[test]
    fn only_space_tab_and_newline_separate() {
        assert_eq!(out(&[], b"a\tb\n  c   d\n"), b"a\nc\nb\nd\n");
        // a carriage return is a name byte, so CRLF input is names ending in \r
        assert_eq!(out(&[], b"a\r b\r\n"), b"a\r\nb\r\n");
        assert_eq!(out(&[], b"a\x0bb\x0cc\x01d e\n"), b"a\x0bb\x0cc\x01d\ne\n");
    }

    /// An empty input is an empty output; so is input that is only separators.
    #[test]
    fn empty_input_prints_nothing() {
        for stdin in [b"".to_vec(), b"\n".to_vec(), b" \t\n ".to_vec()] {
            let o = r(&[], &stdin);
            assert_eq!(
                (o.code, o.stdout.as_slice(), o.stderr.as_slice()),
                (0, &b""[..], &b""[..]),
                "{stdin:?}"
            );
        }
    }

    /// Pitfall 3: a self-pair is a node, not a loop.
    #[test]
    fn a_self_pair_is_not_a_loop() {
        let (o, e, c) = trio(&[], b"a a\n");
        assert_eq!((o.as_str(), e.as_str(), c), ("a\n", "", 0));
    }

    /// Pitfall 4: the loop report on stderr, every node on stdout, exit 1.
    #[test]
    fn a_loop_is_reported_after_the_nodes_printed_so_far() {
        let (o, e, c) = trio(&[], b"b a\na b\nc c\n");
        assert_eq!(o, "c\na\nb\n");
        assert_eq!(e, "tsort: -: input contains a loop:\ntsort: a\ntsort: b\n");
        assert_eq!(c, 1);
    }

    #[test]
    fn a_loop_inside_a_bigger_graph_keeps_the_upstream_shape() {
        // the upstream fixture's cycle, given as tokens across lines
        let (o, e, c) = trio(&[], b"a b b c c d c b\n");
        assert_eq!(o, "a\nb\nc\nd\n");
        assert_eq!(e, "tsort: -: input contains a loop:\ntsort: b\ntsort: c\n");
        assert_eq!(c, 1);
    }

    #[test]
    fn two_loops_are_reported_in_separate_rounds() {
        let (o, e, c) = trio(&[], b"a b b c c b b d d b\n");
        assert_eq!(o, "a\nb\nd\nc\n");
        assert_eq!(
            e,
            "tsort: -: input contains a loop:\ntsort: b\ntsort: c\n\
             tsort: -: input contains a loop:\ntsort: b\ntsort: d\n"
        );
        assert_eq!(c, 1);
    }

    /// The file's name stands where `-` does for the stage input, in `quotef` style.
    #[test]
    fn the_report_names_the_operand() {
        let dir = scratch("tsort-named");
        std::fs::write(dir.join("in.txt"), b"a b\nb a\n").expect("write");
        std::fs::write(dir.join("odd.txt"), b"a\n").expect("write");
        std::fs::write(dir.join("sp ace"), b"a\n").expect("write");
        let mut seen = Vec::new();
        for f in ["in.txt", "odd.txt", "sp ace"] {
            // the `--` ends option processing; the operand was already given
            let o = r(&[dir.join(f).to_str().expect("utf-8"), "--"], b"");
            let e = String::from_utf8_lossy(&o.stderr).into_owned();
            let e = e.replace(dir.to_str().expect("utf-8"), "DIR");
            seen.push((f, o.code, e));
        }
        std::fs::remove_dir_all(&dir).ok();
        assert_eq!(
            seen,
            vec![
                (
                    "in.txt",
                    1,
                    "tsort: DIR/in.txt: input contains a loop:\ntsort: a\ntsort: b\n".to_string()
                ),
                (
                    "odd.txt",
                    1,
                    "tsort: DIR/odd.txt: input contains an odd number of tokens\n".to_string()
                ),
                (
                    "sp ace",
                    1,
                    "tsort: 'DIR/sp ace': input contains an odd number of tokens\n".to_string()
                ),
            ]
        );
    }

    /// Pitfall 5: an odd token count reports and exits, printing nothing.
    #[test]
    fn an_odd_number_of_tokens_prints_nothing() {
        for stdin in [b"a\n".to_vec(), b"a b c\n".to_vec(), b"  a  ".to_vec()] {
            let o = r(&[], &stdin);
            assert_eq!(o.code, 1, "{stdin:?}");
            assert!(o.stdout.is_empty(), "{stdin:?}");
            assert_eq!(
                String::from_utf8_lossy(&o.stderr),
                "tsort: -: input contains an odd number of tokens\n",
                "{stdin:?}"
            );
        }
    }

    /// Pitfall 6: the second operand is named, in `quote()` style, with the Try line.
    #[test]
    fn a_second_operand_is_the_extra_operand() {
        for (args, want) in [
            (vec!["a", "b"], "tsort: extra operand ‘b’\n"),
            (vec!["-", "-"], "tsort: extra operand ‘-’\n"),
            (vec!["a", "b c"], "tsort: extra operand ‘b c’\n"),
        ] {
            let o = r(&args, b"a b\n");
            assert_eq!(o.code, 1, "{args:?}");
            assert!(o.stdout.is_empty(), "{args:?}");
            let e = String::from_utf8_lossy(&o.stderr).into_owned();
            assert!(e.starts_with(want), "{args:?}: {e}");
            assert!(e.contains("Try 'tsort --help'"), "{args:?}: {e}");
        }
    }

    /// A missing operand: the path and the strerror text, exit 1, no output.
    #[test]
    fn a_missing_operand_is_reported_with_its_path() {
        let o = r(&["definitely-not-there"], b"a b\n");
        assert_eq!(o.code, 1);
        assert!(o.stdout.is_empty());
        assert_eq!(
            String::from_utf8_lossy(&o.stderr),
            "tsort: definitely-not-there: No such file or directory\n"
        );
    }

    /// An operand that is a directory: `fopen` succeeds, the first `read` does not.
    #[test]
    fn a_directory_operand_is_a_read_error() {
        let dir = scratch("tsort-dir");
        let o = r(&[dir.to_str().expect("utf-8")], b"a b\n");
        assert_eq!(o.code, 1);
        assert!(o.stdout.is_empty());
        assert_eq!(
            String::from_utf8_lossy(&o.stderr),
            format!("tsort: {}: read error: Is a directory\n", dir.display())
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    /// `-` and no operand at all are the stage input.
    #[test]
    fn stdin_is_the_default_operand() {
        assert_eq!(out(&["-"], b"a b\nb c\n"), b"a\nb\nc\n");
        assert_eq!(out(&[], b"a b\nb c\n"), b"a\nb\nc\n");
        assert_eq!(out(&["--"], b"a b\nb c\n"), b"a\nb\nc\n");
        // after `--` a `-` is still the stage input, because open_operands says so
        assert_eq!(out(&["--", "-"], b"a b\n"), b"a\nb\n");
    }

    /// A real operand, read from the file rather than the stage input.
    #[test]
    fn an_operand_is_read_instead_of_the_stage_input() {
        let dir = scratch("tsort-file");
        std::fs::write(dir.join("graph"), b"z y\nx w\n").expect("write");
        let o = r(&[dir.join("graph").to_str().expect("utf-8")], b"ignored\n");
        std::fs::remove_dir_all(&dir).ok();
        assert_eq!(o.code, 0, "{}", String::from_utf8_lossy(&o.stderr));
        assert_eq!(o.stdout, b"x\nz\nw\ny\n");
    }

    #[test]
    fn help_and_version_print_and_succeed() {
        let h = r(&["--help"], b"a b\n");
        assert_eq!(h.code, 0, "stderr: {:?}", h.stderr);
        assert!(h.stderr.is_empty());
        let text = String::from_utf8(h.stdout.clone()).expect("utf-8");
        assert!(text.contains("Usage: tsort [OPTION] [FILE]"), "{text}");
        assert!(text.contains("--help"), "{text}");
        assert!(text.contains("--version"), "{text}");
        let v = r(&["--version"], b"");
        assert_eq!(v.code, 0);
        assert!(
            String::from_utf8(v.stdout)
                .expect("utf-8")
                .starts_with("tsort (gvnix, GNU coreutils compatible) 9.4\n")
        );
        // glibc stops at the option: the operand behind it is never looked at
        assert_eq!(r(&["--help", "a", "b"], b"").code, 0);
        assert_eq!(r(&["--version", "-w"], b"").code, 0);
    }

    /// GNU has no short options at all.
    #[test]
    fn short_options_are_refused_like_gnu_s() {
        for (args, want) in [
            (vec!["-w"], "tsort: invalid option -- 'w'\n"),
            (vec!["-h"], "tsort: invalid option -- 'h'\n"),
            (vec!["-V"], "tsort: invalid option -- 'V'\n"),
            (
                vec!["--definitely-invalid"],
                "tsort: unrecognized option '--definitely-invalid'\n",
            ),
        ] {
            let o = r(&args, b"a b\n");
            assert_eq!(o.code, 1, "{args:?}");
            assert!(o.stdout.is_empty(), "{args:?}");
            let e = String::from_utf8_lossy(&o.stderr).into_owned();
            assert!(e.starts_with(want), "{args:?}: {e}");
            assert!(e.contains("Try 'tsort --help'"), "{args:?}: {e}");
        }
    }

    /// The name is the bytes up to the first NUL (`tsort.c` keeps a C string), so a pair of
    /// NUL-carrying tokens that agree before the NUL is a self-pair.
    #[test]
    fn a_name_ends_at_a_nul() {
        assert_eq!(&out(&[], b"a\0b a\0c\n"), b"a\n");
        assert_eq!(&out(&[], b"a\0b c\n"), b"a\nc\n");
    }

    /// A loop whose member's name is not text: the report is the bytes of the name, as
    /// GNU's `%s` prints them.
    #[test]
    fn a_loop_member_keeps_its_bytes() {
        let o = r(&[], b"\xff\xfe \x80\x81\n\x80\x81 \xff\xfe\n");
        assert_eq!(o.code, 1);
        assert_eq!(o.stdout, vec![0x80u8, 0x81, b'\n', 0xff, 0xfe, b'\n']);
        let mut want: Vec<u8> = b"tsort: -: input contains a loop:\ntsort: ".to_vec();
        want.extend_from_slice(&[0x80, 0x81]);
        want.extend_from_slice(b"\ntsort: ");
        want.extend_from_slice(&[0xff, 0xfe]);
        want.push(b'\n');
        assert_eq!(o.stderr, want);
    }

    /// Names are bytes end to end: nothing here is UTF-8 and nothing is changed.
    #[test]
    fn names_are_bytes() {
        assert_eq!(
            out(&[], b"\xff\xfe \x80\x81\n"),
            vec![0xff, 0xfe, b'\n', 0x80, 0x81, b'\n']
        );
    }

    /// The card's §9 shape, at a size no unit test of a corner case needs.
    #[test]
    fn a_thousand_node_chain_comes_out_in_order() {
        let mut input = Vec::new();
        for i in 0..1000u32 {
            input.extend_from_slice(format!("n{i} n{}\n", i + 1).as_bytes());
        }
        let o = r(&[], &input);
        assert_eq!(o.code, 0);
        let text = String::from_utf8(o.stdout).expect("utf-8");
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 1001);
        assert_eq!(lines[0], "n0");
        assert_eq!(lines[1], "n1");
        assert_eq!(lines[1000], "n1000");
    }

    fn scratch(name: &str) -> std::path::PathBuf {
        let d =
            std::env::temp_dir().join(format!("gvnix-tsort-unit-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&d).expect("scratch dir");
        d
    }
}
