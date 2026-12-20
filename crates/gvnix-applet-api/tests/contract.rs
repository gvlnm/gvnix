//! C1.4 acceptance: the contract surface used the way applets use it (prelude only).

use gvnix_applet_api::prelude::*;
use gvnix_applet_api::{InputSource, OutputTarget};
use std::io::{self, Write};
use std::sync::Mutex;

define_schema! {
    pub LS = "test.ls" @ 1 {
        name : Path [Free] "file name",
        size : U64  [Stat] "size in bytes",
        mode : Mode [Stat] "permission bits" ; platforms = UNIX,
        owner.name : Str [Lookup] "owner user name",
    }
}

// A field named after a Rust keyword is spelled as a raw identifier (api-0.70).
define_schema! {
    pub KW = "test.kw" @ 1 {
        r#type : U64 [Stat] "a keyword as a field name",
        r#fn.r#in : Str [Free] "keywords in a dotted path",
    }
}

#[test]
fn a_raw_identifier_names_a_keyword_field() {
    let names: Vec<&str> = KW.fields.iter().map(|f| &*f.path).collect();
    assert_eq!(names, ["type", "fn.in"]);
    assert_eq!((KW::TYPE, KW::FN_IN), (0u32, 1u32));
}

#[derive(Clone, Default)]
struct Mem(Arc<Mutex<Vec<u8>>>);
impl io::Write for Mem {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
impl Mem {
    fn text(&self) -> String {
        String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
    }
}

fn reader(s: &str) -> InputSource {
    InputSource::Reader(Box::new(io::Cursor::new(s.as_bytes().to_vec())), None)
}

fn writer(m: &Mem) -> OutputTarget {
    OutputTarget::Writer {
        w: Box::new(m.clone()),
        eager: false,
        meta: None,
        probe: None,
        sigpipe: false,
    }
}

fn ctx(dir: &Path) -> RunCtx {
    RunCtx::new(dir.to_path_buf(), Default::default(), 0, Default::default())
}

#[test]
fn define_schema_generates_ids_and_schema() {
    assert_eq!((LS::NAME, LS::SIZE, LS::MODE, LS::OWNER_NAME), (0, 1, 2, 3));
    assert_eq!(LS.id.to_string(), "test.ls@1");
    assert_eq!(LS.fields[3].path.as_ref(), "owner.name");
    assert_eq!(LS.fields[2].platforms, PlatformSet::UNIX);
    assert_eq!(LS.fields[1].cost, FieldCost::Stat);
    assert_eq!(LS.present_names().len(), 4);
    assert!(Arc::ptr_eq(&LS, &LS::schema()));
}

struct Fmt;
impl TextFormatter for Fmt {
    fn row(&mut self, r: &RowRef<'_>, w: &mut TextWriter<'_>) -> io::Result<()> {
        let name = r.get(LS::NAME).as_str().unwrap_or("?");
        writeln!(w, "{name} {}", r.get(LS::SIZE).as_u64().unwrap_or(0))
    }
}

#[test]
fn rows_render_through_the_formatter_at_the_text_boundary() {
    let out = Mem::default();
    let mut io = StageIo::wire("t", vec![], writer(&out), OutputTarget::Null);
    let schema = Arc::new(LS.with_present(&["name", "size"]).unwrap());
    io.configure_output(schema, Some(Box::new(Fmt)));
    assert_eq!(
        io.out().row().set(LS::NAME, "a").set(LS::SIZE, 3u64).emit(),
        Flow::Continue
    );
    io.finish(Status::OK);
    assert_eq!(out.text(), "a 3\n");
}

#[test]
#[should_panic(expected = "not present")]
fn setting_an_absent_field_is_caught_in_debug_builds() {
    let mut io = StageIo::wire("t", vec![], OutputTarget::Null, OutputTarget::Null);
    io.configure_output(Arc::new(LS.with_present(&["name"]).unwrap()), None);
    let _ = io.out().row().set(LS::SIZE, 1u64).emit();
}

#[test]
fn operands_open_lazily_report_soft_errors_and_share_stdin() {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("a"), "A\n").unwrap();
    let (out, err) = (Mem::default(), Mem::default());
    let mut io = StageIo::wire(
        "cat",
        vec![("in".into(), reader("S\n"))],
        writer(&out),
        writer(&err),
    );
    io.set_applet("cat");
    let c = ctx(d.path());
    let files: Vec<OsString> = ["a", "nope", "-", "-"].iter().map(OsString::from).collect();
    for op in io.open_operands(&c, &files) {
        match op {
            Ok(mut o) => {
                let mut chunks = o.input.chunks();
                while let Some(ch) = chunks.next_chunk() {
                    let _ = io.out().bytes(ch.unwrap());
                }
            }
            Err(e) => {
                let _ = io.soft_error(e.path(), e.io());
            }
        }
    }
    assert_eq!(io.status(), Status::code(1));
    io.finish(Status::code(1));
    assert_eq!(out.text(), "A\nS\n", "second `-` sees EOF");
    assert_eq!(err.text(), "cat: nope: No such file or directory\n");
}

/// Drains `open_files`/`open_operands` like `cat`, returning (stdout, stderr, is_stdin flags).
fn drain(dir: &std::path::Path, files: &[&str], literal_dash: bool) -> (String, String, Vec<bool>) {
    let (out, err) = (Mem::default(), Mem::default());
    let mut io = StageIo::wire(
        "rev",
        vec![("in".into(), reader("S\n"))],
        writer(&out),
        writer(&err),
    );
    io.set_applet("rev");
    let c = ctx(dir);
    let files: Vec<OsString> = files.iter().map(OsString::from).collect();
    let ops = if literal_dash {
        io.open_files(&c, &files)
    } else {
        io.open_operands(&c, &files)
    };
    let mut stdin_flags = Vec::new();
    for op in ops {
        match op {
            Ok(mut o) => {
                stdin_flags.push(o.is_stdin());
                let mut chunks = o.input.chunks();
                while let Some(ch) = chunks.next_chunk() {
                    let _ = io.out().bytes(ch.unwrap());
                }
            }
            Err(e) => {
                let _ = io.soft_error(e.path(), e.io());
            }
        }
    }
    let st = io.status();
    io.finish(st);
    (out.text(), err.text(), stdin_flags)
}

#[test]
fn open_files_treats_dash_as_a_file_name() {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("a"), "A\n").unwrap();
    // No file called `-`: an open error, and the stage input is not read.
    let (o, e, f) = drain(d.path(), &["-", "a"], true);
    assert_eq!(o, "A\n");
    assert_eq!(e, "rev: -: No such file or directory\n");
    assert_eq!(f, [false]);
    // A file called `-` is read instead of the stage input.
    std::fs::write(d.path().join("-"), "D\n").unwrap();
    let (o, e, f) = drain(d.path(), &["-"], true);
    assert_eq!((o.as_str(), e.as_str()), ("D\n", ""));
    assert_eq!(f, [false]);
    // No operands still means the stage input, in both modes.
    for literal in [true, false] {
        let (o, _, f) = drain(d.path(), &[], literal);
        assert_eq!(o, "S\n");
        assert_eq!(f, [true]);
    }
    // `open_operands` is unchanged: `-` is the stage input even when a file `-` exists.
    let (o, _, f) = drain(d.path(), &["-"], false);
    assert_eq!(o, "S\n");
    assert_eq!(f, [true]);
}

/// A two-input demo applet in the style of `paste`: `lockstep`.
fn paste2(io: &mut StageIo) {
    let mut lines = Vec::new();
    {
        let mut ls = io.lockstep(&["left", "right"], b'\n');
        while let Some(step) = ls.next_step() {
            let step = step.unwrap();
            let cols: Vec<String> = step
                .into_iter()
                .map(|c| String::from_utf8(c.unwrap_or_default()).unwrap())
                .collect();
            lines.push(cols.join("\t"));
        }
    }
    for l in lines {
        let _ = io.out().line(l.as_bytes());
    }
}

#[test]
fn two_input_lockstep() {
    let out = Mem::default();
    let mut io = StageIo::wire(
        "paste2",
        vec![
            ("left".into(), reader("1\n2\n3\n")),
            ("right".into(), reader("a\nb\n")),
        ],
        writer(&out),
        OutputTarget::Null,
    );
    paste2(&mut io);
    io.finish(Status::OK);
    assert_eq!(out.text(), "1\ta\n2\tb\n3\t\n");
    assert_eq!(io.input_names(), &["left".to_string(), "right".to_string()]);
}

#[test]
fn two_input_select_is_fair() {
    let mut io = StageIo::wire(
        "merge",
        vec![
            ("in0".into(), reader("a1\na2\na3\n")),
            ("in1".into(), reader("b1\n")),
        ],
        OutputTarget::Null,
        OutputTarget::Null,
    );
    let mut got = Vec::new();
    let mut s = io.select(b'\n');
    while let Some(item) = s.next_item() {
        let (i, l) = item.unwrap();
        got.push(format!("{i}:{}", String::from_utf8(l).unwrap()));
    }
    assert_eq!(got, vec!["0:a1", "1:b1", "0:a2", "0:a3"]);
}

#[test]
fn split_reads_input_while_writing_output() {
    let out = Mem::default();
    let mut io = StageIo::wire(
        "rev",
        vec![("in".into(), reader("ab\ncd\n"))],
        writer(&out),
        OutputTarget::Null,
    );
    {
        let (input, o) = io.split(0);
        let mut lines = input.lines(b'\n');
        while let Some(l) = lines.next_line() {
            let mut r = l.unwrap().to_vec();
            r.reverse();
            let _ = o.line(&r);
        }
    }
    io.finish(Status::OK);
    assert_eq!(out.text(), "ba\ndc\n");
}

#[test]
fn named_and_missing_inputs_read_empty() {
    let mut io = StageIo::wire("x", vec![], OutputTarget::Null, OutputTarget::Null);
    assert!(io.input_named("nope").lines(b'\n').next_line().is_none());
    assert!(io.input(7).chunks().next_chunk().is_none());
}

#[test]
fn rows_cross_an_in_process_edge() {
    // Producer stage writes rows to a port; consumer reads them as rows and as text.
    let (tx, rx) = gvnix_ports::InProc::pair(8);
    let mut prod = StageIo::wire(
        "p",
        vec![],
        OutputTarget::Port {
            port: Box::new(tx),
            rows: true,
        },
        OutputTarget::Null,
    );
    prod.configure_output(Arc::new(LS.with_present(&["name", "size"]).unwrap()), None);
    for (n, s) in [("a", 1u64), ("b", 2)] {
        let _ = prod.out().row().set(LS::NAME, n).set(LS::SIZE, s).emit();
    }
    prod.finish(Status::OK);
    let out = Mem::default();
    let mut cons = StageIo::wire(
        "c",
        vec![("in".into(), InputSource::Port(Box::new(rx)))],
        writer(&out),
        OutputTarget::Null,
    );
    let mut sizes = Vec::new();
    {
        let mut rows = cons.input(0).rows();
        while let Some(r) = rows.next_row() {
            sizes.push(r.unwrap().get(LS::SIZE).as_u64().unwrap());
        }
    }
    assert_eq!(sizes, vec![1, 2]);
    assert_eq!(cons.input(0).schema().unwrap().id.applet, "test.ls");
}

#[test]
fn rows_reach_a_text_consumer_in_the_producers_text_rendering() {
    // `gvnix p | cat`: the consumer reads text, so the producer's TextFormatter renders, as at
    // a terminal or file; the consumer must not see the default tab-separated fields.
    let (tx, rx) = gvnix_ports::InProc::pair(8);
    let mut prod = StageIo::wire(
        "p",
        vec![],
        OutputTarget::Port {
            port: Box::new(tx),
            rows: false,
        },
        OutputTarget::Null,
    );
    prod.configure_output(
        Arc::new(LS.with_present(&["name", "size"]).unwrap()),
        Some(Box::new(Fmt)),
    );
    for (n, s) in [("a", 1u64), ("b", 2)] {
        let _ = prod.out().row().set(LS::NAME, n).set(LS::SIZE, s).emit();
    }
    prod.finish(Status::OK);
    let mut cons = StageIo::wire(
        "c",
        vec![("in".into(), InputSource::Port(Box::new(rx)))],
        OutputTarget::Null,
        OutputTarget::Null,
    );
    let mut got = Vec::new();
    {
        let mut ch = cons.input(0).chunks();
        while let Some(c) = ch.next_chunk() {
            got.extend_from_slice(c.unwrap());
        }
    }
    assert_eq!(String::from_utf8(got).unwrap(), "a 1\nb 2\n");
}

/// The `rev` example from docs/08 §5, verbatim apart from `reverse_chars`: it must compile.
fn playbook_rev(
    files: &[OsString],
    zero: bool,
    ctx: &mut RunCtx,
    io: &mut StageIo,
) -> Result<Status, RunError> {
    let term = if zero { 0u8 } else { b'\n' };
    let mut buf = Vec::new();
    for src in io.open_operands(ctx, files) {
        let mut op = match src {
            Ok(o) => o,
            Err(e) => {
                io.soft_error(e.path(), e.io());
                continue;
            }
        };
        let mut lines = op.input.lines(term);
        while let Some(line) = lines.next_line() {
            let line = match line {
                Ok(l) => l,
                Err(e) => {
                    io.soft_error(Path::new(&op.name), &e);
                    break;
                }
            };
            if ctx.cancelled() {
                return Ok(Status::cancelled());
            }
            buf.clear();
            buf.extend(line.iter().rev());
            let flow = if lines.terminated() {
                io.out().line_with(&buf, term)
            } else {
                io.out().bytes(&buf)
            };
            if flow == Flow::Stop {
                return Ok(Status::OK);
            }
        }
    }
    Ok(io.status())
}

#[test]
fn playbook_example_runs() {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("a"), "ab\ncd").unwrap();
    let out = Mem::default();
    let mut io = StageIo::wire(
        "rev",
        vec![("in".into(), reader(""))],
        writer(&out),
        OutputTarget::Null,
    );
    let mut c = ctx(d.path());
    let st = playbook_rev(
        &[OsString::from("a"), OsString::from("nope")],
        false,
        &mut c,
        &mut io,
    )
    .unwrap();
    io.finish(st);
    assert_eq!(out.text(), "ba\ndc");
    assert_eq!(st, Status::code(1));
}

/// api-0.3: a `VERBATIM_ARGS` applet sees its arguments in `ParseCtx::args`, including a
/// leading `--` that clap removes from the matches (echo, printf).
struct Verbatim;

#[derive(Clone, Debug)]
struct VerbatimArgs(Vec<OsString>);

impl AppletImpl for Verbatim {
    type Args = VerbatimArgs;
    const META: AppletMeta = AppletMeta {
        name: "test-verbatim",
        version: "0.1.0",
        gnu_ref: "none",
        upstream: "fresh",
        kind: AppletKind::Source,
        input: InputKind::None,
        platforms: PlatformSet::ALL,
        bounded_memory: true,
        inputs: &[],
        outputs: &[PortDef::OUT, PortDef::ERR],
    };
    const VERBATIM_ARGS: bool = true;
    fn command() -> clap::Command {
        clap::Command::new("test-verbatim")
            .trailing_var_arg(true)
            .allow_hyphen_values(true)
            .disable_help_flag(true)
            .disable_version_flag(true)
            .arg(clap::Arg::new("s").action(clap::ArgAction::Append))
    }
    fn parse(_: &clap::ArgMatches, c: &ParseCtx) -> Result<Self::Args, UsageError> {
        Ok(VerbatimArgs(c.args.clone()))
    }
    fn manifest() -> &'static [ActionDef] {
        &[]
    }
    fn actions(_: &Self::Args, _: &PlanCtx) -> Vec<Action> {
        Vec::new()
    }
    fn describe(
        _: &Self::Args,
        _: &[Arc<Schema>],
        _: &Requirements,
        _: &PlanCtx,
    ) -> Result<Described, PlanError> {
        Ok(Described::text_source())
    }
    fn run(a: &Self::Args, _: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
        for s in &a.0 {
            io.out().line(s.as_encoded_bytes());
        }
        Ok(io.status())
    }
}

register_applet!(Verbatim);

#[test]
fn verbatim_applets_see_a_leading_double_dash() {
    let d = tempfile::tempdir().unwrap();
    let out = Mem::default();
    let mut io = StageIo::wire(
        "test-verbatim",
        vec![("in".into(), reader(""))],
        writer(&out),
        OutputTarget::Null,
    );
    let argv = ["test-verbatim", "--", "--", "-x", "a"]
        .map(OsString::from)
        .to_vec();
    let code =
        gvnix_applet_api::find("test-verbatim")
            .unwrap()
            .main(argv, &mut ctx(d.path()), &mut io);
    assert_eq!(code, 0);
    assert_eq!(out.text(), "--\n--\n-x\na\n");
}

#[test]
fn an_error_record_follows_the_output_before_it() {
    // One stream for both ports, like `2>&1`: glibc's error() flushes stdout first.
    let both = Mem::default();
    let mut io = StageIo::wire("t", vec![], writer(&both), writer(&both));
    let _ = io.out().bytes(b"before\n");
    let _ = io.err_record(ErrRecord::new("t", "oops".to_string()));
    let _ = io.out().bytes(b"after\n");
    io.finish(Status::code(1));
    assert_eq!(both.text(), "before\nt: oops\nafter\n");
}

#[test]
fn a_shared_file_input_is_left_after_the_bytes_used() {
    use std::io::{Read, Seek};
    let mut f = tempfile::tempfile().unwrap();
    f.write_all(b"l1\nl2\nl3\n").unwrap();
    f.rewind().unwrap();
    let mut probe = f.try_clone().unwrap();
    let mut io = StageIo::wire(
        "t",
        vec![("in".into(), InputSource::File(f, None))],
        OutputTarget::Null,
        OutputTarget::Null,
    );
    {
        let mut it = io.input(0).chunks();
        let c = it.next_chunk().unwrap().unwrap();
        assert_eq!(c, b"l1\nl2\nl3\n");
        it.unread(6); // used "l1\n": hand back "l2\nl3\n"
    }
    io.finish(Status::OK);
    let mut rest = String::new();
    probe.read_to_string(&mut rest).unwrap();
    assert_eq!(rest, "l2\nl3\n");
}

#[test]
fn an_operand_file_can_be_read_backwards() {
    // api-0.19: GNU `tail FILE` — `skip_sized` to the end, then `unread` and read again.
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("f"), "l1\nl2\nl3\n").unwrap();
    let out = Mem::default();
    let mut io = StageIo::wire("t", vec![], writer(&out), OutputTarget::Null);
    let c = ctx(d.path());
    let files = vec![OsString::from("f")];
    for op in io.open_operands(&c, &files) {
        let mut o = op.unwrap();
        let mut it = o.input.chunks();
        assert_eq!(it.skip_sized(), 9);
        assert_eq!(it.unread(6), 6);
        assert_eq!(it.next_chunk().unwrap().unwrap(), b"l2\nl3\n");
    }
}

/// C4.8: a two-input applet in the G7 diamond harness. `--drain` reads `left` to the end
/// before `right` (what 02 §2.4 rule 2 forbids); otherwise it reads them in lockstep.
struct Pair;

#[derive(Clone, Debug)]
struct PairArgs {
    drain: bool,
}

const PAIR_INPUTS: &[PortDef] = &[
    PortDef {
        name: "left",
        doc: "left input",
        variadic: false,
    },
    PortDef {
        name: "right",
        doc: "right input",
        variadic: false,
    },
];

impl AppletImpl for Pair {
    type Args = PairArgs;
    const META: AppletMeta = AppletMeta {
        name: "test-pair",
        version: "0.1.0",
        gnu_ref: "none",
        upstream: "fresh",
        kind: AppletKind::Transform,
        input: InputKind::Bytes,
        platforms: PlatformSet::ALL,
        bounded_memory: true,
        inputs: PAIR_INPUTS,
        outputs: &[PortDef::OUT, PortDef::ERR],
    };
    fn command() -> clap::Command {
        clap::Command::new("test-pair").arg(
            clap::Arg::new("drain")
                .long("drain")
                .action(clap::ArgAction::SetTrue),
        )
    }
    fn parse(m: &clap::ArgMatches, _: &ParseCtx) -> Result<Self::Args, UsageError> {
        Ok(PairArgs {
            drain: m.get_flag("drain"),
        })
    }
    fn manifest() -> &'static [ActionDef] {
        &[]
    }
    fn actions(_: &Self::Args, _: &PlanCtx) -> Vec<Action> {
        Vec::new()
    }
    fn describe(
        _: &Self::Args,
        _: &[Arc<Schema>],
        _: &Requirements,
        _: &PlanCtx,
    ) -> Result<Described, PlanError> {
        Ok(Described::text_transform())
    }
    fn run(a: &Self::Args, _: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
        let mut n = [0u64; 2];
        if a.drain {
            for (k, name) in ["left", "right"].into_iter().enumerate() {
                let mut it = io.input_named(name).lines(b'\n');
                while let Some(l) = it.next_line() {
                    l?;
                    n[k] += 1;
                }
            }
        } else {
            let mut st = io.lockstep(&["left", "right"], b'\n');
            while let Some(step) = st.next_step() {
                for (k, l) in step?.iter().enumerate() {
                    n[k] += u64::from(l.is_some());
                }
            }
        }
        io.out().line(format!("{} {}", n[0], n[1]).as_bytes());
        Ok(io.status())
    }
}

register_applet!(Pair);

fn pair_data() -> Vec<u8> {
    // 4 MiB: far more than a 16-message bounded edge holds
    (0..65536)
        .flat_map(|i| format!("{i:063}\n").into_bytes())
        .collect()
}

#[test]
fn diamond_harness_spill_edges_finish_either_way() {
    use gvnix_applet_api::testing::{DiamondEdges, run_diamond};
    let t = std::time::Duration::from_secs(60);
    for args in [&[][..], &["--drain"][..]] {
        let r = run_diamond::<Pair>(
            args,
            &pair_data(),
            &["left", "right"],
            DiamondEdges::Spill,
            t,
        );
        assert_eq!(
            (r.code, r.stdout.as_slice()),
            (0, &b"65536 65536\n"[..]),
            "{args:?}"
        );
    }
    let r = run_diamond::<Pair>(
        &[],
        &pair_data(),
        &["left", "right"],
        DiamondEdges::Bounded,
        t,
    );
    assert_eq!(r.stdout, b"65536 65536\n");
}

#[test]
#[should_panic(expected = "deadlock")]
fn diamond_harness_catches_a_drain_first_reader_on_bounded_edges() {
    use gvnix_applet_api::testing::{DiamondEdges, run_diamond};
    run_diamond::<Pair>(
        &["--drain"],
        &pair_data(),
        &["left", "right"],
        DiamondEdges::Bounded,
        std::time::Duration::from_secs(2),
    );
}

/// api-0.37: `RunCtx::rng()` repeats for one seed and differs between seeds.
#[test]
fn seeded_rng_repeats() {
    let dir = std::env::temp_dir();
    let draw = |seed: Option<u64>| {
        let c = RunCtx::new(dir.clone(), Default::default(), 0, Default::default()).with_seed(seed);
        assert_eq!(c.seed(), seed);
        let r = c.rng();
        (0..4).map(|_| r.next_u64()).collect::<Vec<_>>()
    };
    assert_eq!(draw(Some(7)), draw(Some(7)));
    assert_ne!(draw(Some(7)), draw(Some(8)));
    assert_ne!(draw(None), draw(None));
}

// ---- usage_note (api-0.53) ----------------------------------------------------------------

/// Adds a note for an argument like GNU rm's `diagnose_leading_hyphen`.
struct Note;

#[derive(Clone, Debug)]
struct NoteArgs;

impl AppletImpl for Note {
    type Args = NoteArgs;
    const META: AppletMeta = AppletMeta {
        name: "test-note",
        version: "0.1.0",
        gnu_ref: "none",
        upstream: "fresh",
        kind: AppletKind::Transform,
        input: InputKind::Bytes,
        platforms: PlatformSet::ALL,
        bounded_memory: true,
        inputs: &[PortDef::IN],
        outputs: &[PortDef::OUT, PortDef::ERR],
    };
    fn command() -> clap::Command {
        clap::Command::new("test-note")
            .arg(
                clap::Arg::new("v")
                    .short('v')
                    .action(clap::ArgAction::SetTrue),
            )
            .arg(clap::Arg::new("files").num_args(0..))
    }
    fn parse(m: &clap::ArgMatches, _: &ParseCtx) -> Result<Self::Args, UsageError> {
        if m.get_many::<String>("files").is_none() {
            return Err(UsageError::new("missing operand"));
        }
        Ok(NoteArgs)
    }
    fn usage_note(args: &[std::ffi::OsString], ctx: &ParseCtx) -> Option<String> {
        args.iter()
            .find(|a| a.to_string_lossy().starts_with("-z"))
            .map(|a| {
                format!(
                    "note: {} in {}\n",
                    a.to_string_lossy(),
                    !ctx.prog.is_empty()
                )
            })
    }
    fn manifest() -> &'static [ActionDef] {
        &[]
    }
    fn actions(_: &Self::Args, _: &PlanCtx) -> Vec<Action> {
        Vec::new()
    }
    fn describe(
        _: &Self::Args,
        _: &[Arc<Schema>],
        _: &Requirements,
        _: &PlanCtx,
    ) -> Result<Described, PlanError> {
        Ok(Described::text_transform())
    }
    fn run(_: &Self::Args, _: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
        Ok(io.status())
    }
}

register_applet!(Note);

/// The note goes between an option error and the "Try" line, and only for option errors:
/// GNU rm calls `diagnose_leading_hyphen` from getopt's `default:` case alone.
#[test]
fn usage_note_follows_option_errors_only() {
    let o = gvnix_applet_api::testing::run::<Note>(&["-zap"], b"");
    assert_eq!(o.code, 1);
    assert_eq!(
        String::from_utf8_lossy(&o.stderr),
        "test-note: invalid option -- 'z'\nnote: -zap in true\n\
         Try 'test-note --help' for more information.\n"
    );
    // parse()'s own error: no note, even with the same argument present after `--`
    let o = gvnix_applet_api::testing::run::<Note>(&["-v"], b"");
    assert_eq!(
        String::from_utf8_lossy(&o.stderr),
        "test-note: missing operand\nTry 'test-note --help' for more information.\n"
    );
    // no matching argument: no note
    let o = gvnix_applet_api::testing::run::<Note>(&["-q"], b"");
    assert_eq!(
        String::from_utf8_lossy(&o.stderr),
        "test-note: invalid option -- 'q'\nTry 'test-note --help' for more information.\n"
    );
}

/// api-0.62: an applet `RunCtx::run_applet` nests (`env APPLET`): rows of its own schema,
/// its own formatter, and it reports the environment and directory it was given.
#[derive(Clone, Debug)]
struct NestedArgs {
    count: u64,
    fail: bool,
}

struct Nested;

struct NestedFmt;
impl TextFormatter for NestedFmt {
    fn row(&mut self, r: &RowRef<'_>, w: &mut TextWriter<'_>) -> io::Result<()> {
        let name = r.get(LS::NAME).as_str().unwrap_or("?");
        writeln!(w, "<{name}>")
    }
}

impl AppletImpl for Nested {
    type Args = NestedArgs;
    const META: AppletMeta = AppletMeta {
        name: "test-nested",
        version: "0.1.0",
        gnu_ref: "none",
        upstream: "fresh",
        kind: AppletKind::Source,
        input: InputKind::None,
        platforms: PlatformSet::ALL,
        bounded_memory: true,
        inputs: &[],
        outputs: &[PortDef::OUT, PortDef::ERR],
    };
    const USAGE_EXIT: u8 = 9;
    const FAILURE_EXIT: u8 = 7;
    fn command() -> clap::Command {
        clap::Command::new("test-nested")
            .arg(
                clap::Arg::new("count")
                    .long("count")
                    .value_parser(clap::value_parser!(u64)),
            )
            .arg(
                clap::Arg::new("fail")
                    .long("fail")
                    .action(clap::ArgAction::SetTrue),
            )
    }
    fn parse(m: &clap::ArgMatches, c: &ParseCtx) -> Result<Self::Args, UsageError> {
        // the default comes from the environment the nested run was given
        let count = match m.get_one::<u64>("count") {
            Some(n) => *n,
            None => c
                .env_str("NESTED_COUNT")
                .and_then(|v| v.parse().ok())
                .unwrap_or(1),
        };
        Ok(NestedArgs {
            count,
            fail: m.get_flag("fail"),
        })
    }
    fn manifest() -> &'static [ActionDef] {
        &[]
    }
    fn actions(_: &Self::Args, _: &PlanCtx) -> Vec<Action> {
        Vec::new()
    }
    fn describe(
        _: &Self::Args,
        _: &[Arc<Schema>],
        _: &Requirements,
        _: &PlanCtx,
    ) -> Result<Described, PlanError> {
        Ok(Described::rows(Arc::new(LS.with_present(&["name"]).unwrap())).build())
    }
    fn text_formatter(_: &Self::Args, _: &Arc<Schema>) -> Option<Box<dyn TextFormatter>> {
        Some(Box::new(NestedFmt))
    }
    fn run(a: &Self::Args, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
        let tag = ctx
            .env("NESTED_TAG")
            .map(|v| v.to_string_lossy().into_owned())
            .unwrap_or_default();
        let dir = ctx.cwd().display().to_string();
        for i in 0..a.count {
            io.out()
                .row()
                .set(LS::NAME, format!("{tag}{i}@{dir}"))
                .emit();
        }
        if a.fail {
            return Err(RunError::Other("it failed".into()));
        }
        Ok(io.status())
    }
}

register_applet!(Nested);

#[test]
fn run_applet_runs_the_nested_applet_as_its_own_stage() {
    let run = |dir: &str, args: &[&str], env: EnvDelta| {
        let (out, err) = (Mem::default(), Mem::default());
        let mut io = StageIo::wire("outer", vec![], writer(&out), writer(&err));
        let mut base = std::collections::BTreeMap::new();
        base.insert("NESTED_TAG".into(), "t".into());
        let ctx = RunCtx::new("/".into(), base, 0, Default::default());
        let ctx = ctx.with_cwd(Path::new(dir));
        let args: Vec<OsString> = args.iter().map(OsString::from).collect();
        let st = ctx.run_applet("test-nested", &args, &env, &mut io).unwrap();
        let st = gvnix_applet_api::finish_run("outer", 125, Ok(st), &mut io);
        (st.as_u8(), out.text(), err.text())
    };
    // its own formatter renders its own rows, in the directory `with_cwd` gave it
    assert_eq!(
        run("usr", &["--count", "2"], EnvDelta::default()),
        (0, "<t0@/usr>\n<t1@/usr>\n".into(), String::new())
    );
    // the changed environment reaches both its parse and its run
    let env = EnvDelta {
        clear: true,
        unset: vec![],
        set: vec![("NESTED_COUNT".into(), "3".into())],
    };
    assert_eq!(run(".", &[], env).1, "<0@/.>\n<1@/.>\n<2@/.>\n");
    // a usage error is its own, with its own status
    let (code, out, err) = run(".", &["--bogus"], EnvDelta::default());
    assert_eq!((code, out.as_str()), (9, ""));
    assert!(err.starts_with("test-nested: "), "{err}");
    // an error it returns is reported under its name, with its FAILURE_EXIT
    let (code, out, err) = run(".", &["--fail"], EnvDelta::default());
    assert_eq!(
        (code, out.as_str(), err.as_str()),
        (7, "<t0@/.>\n", "test-nested: it failed\n")
    );
}

/// api-0.62: an in-process consumer that reads rows gets the nested applet's rows as its
/// text — the stage was planned as the outer applet's text, not the nested schema.
#[test]
fn run_applet_renders_its_rows_for_a_row_reading_consumer() {
    let (tx, rx) = gvnix_ports::InProc::pair(16);
    let mut io = StageIo::wire(
        "outer",
        vec![],
        OutputTarget::Port {
            port: Box::new(tx),
            rows: true,
        },
        OutputTarget::Null,
    );
    let ctx = RunCtx::new("/".into(), Default::default(), 0, Default::default());
    let args = vec![OsString::from("--count"), OsString::from("2")];
    let st = ctx
        .run_applet("test-nested", &args, &EnvDelta::default(), &mut io)
        .unwrap();
    let _ = gvnix_applet_api::finish_run("outer", 1, Ok(st), &mut io);
    drop(io);
    let mut consumer = StageIo::wire(
        "next",
        vec![("in".into(), InputSource::Port(Box::new(rx)))],
        OutputTarget::Null,
        OutputTarget::Null,
    );
    let mut lines = Vec::new();
    let mut it = consumer.input(0).lines(b'\n');
    while let Some(l) = it.next_line() {
        lines.push(String::from_utf8(l.unwrap().to_vec()).unwrap());
    }
    assert_eq!(lines, ["<0@/>", "<1@/>"]);
}

/// api-0.80: `OPTIONS_IN_ORDER`. Two applets with one parser: `-n N` is checked while the
/// options are read (GNU `head -n x`), a missing operand after them. Only the first opts in.
fn inorder_command(name: &'static str) -> clap::Command {
    clap::Command::new(name)
        .arg(clap::Arg::new("n").short('n').action(clap::ArgAction::Set))
        .arg(clap::Arg::new("c").short('c').action(clap::ArgAction::Set))
        .arg(
            clap::Arg::new("files")
                .action(clap::ArgAction::Append)
                .value_parser(clap::value_parser!(OsString)),
        )
}

fn inorder_parse(c: &ParseCtx) -> Result<(), UsageError> {
    let mut it = c.args.iter();
    let mut operands = 0;
    while let Some(a) = it.next() {
        match a.to_str() {
            Some("-n") => {
                let v = it.next().map(|v| v.to_string_lossy().into_owned());
                let v = v.unwrap_or_default();
                if v.parse::<u64>().is_err() {
                    return Err(UsageError::fatal(format!("invalid number: '{v}'"), 1));
                }
            }
            Some("-c") => {
                it.next();
            }
            _ => operands += 1,
        }
    }
    if operands == 0 && !c.options_cut {
        return Err(UsageError::new("missing operand"));
    }
    Ok(())
}

macro_rules! inorder_applet {
    ($ty:ident, $name:literal, $in_order:literal) => {
        struct $ty;
        impl AppletImpl for $ty {
            type Args = ();
            const META: AppletMeta = AppletMeta {
                name: $name,
                version: "0.1.0",
                gnu_ref: "none",
                upstream: "fresh",
                kind: AppletKind::Source,
                input: InputKind::None,
                platforms: PlatformSet::ALL,
                bounded_memory: true,
                inputs: &[],
                outputs: &[PortDef::OUT, PortDef::ERR],
            };
            const OPTIONS_IN_ORDER: bool = $in_order;
            fn command() -> clap::Command {
                inorder_command($name)
            }
            fn parse(_: &clap::ArgMatches, c: &ParseCtx) -> Result<(), UsageError> {
                inorder_parse(c)
            }
            fn manifest() -> &'static [ActionDef] {
                &[]
            }
            fn actions(_: &(), _: &PlanCtx) -> Vec<Action> {
                Vec::new()
            }
            fn describe(
                _: &(),
                _: &[Arc<Schema>],
                _: &Requirements,
                _: &PlanCtx,
            ) -> Result<Described, PlanError> {
                Ok(Described::text_source())
            }
            fn run(_: &(), _: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
                Ok(io.status())
            }
        }
        register_applet!($ty);
    };
}

inorder_applet!(InOrder, "test-inorder", true);
inorder_applet!(AnyOrder, "test-anyorder", false);

/// stderr and the exit code of one run.
fn inorder_run(name: &'static str, args: &[&str]) -> (String, u8) {
    let d = tempfile::tempdir().unwrap();
    let err = Mem::default();
    let mut io = StageIo::wire(name, vec![], OutputTarget::Null, writer(&err));
    let mut argv = vec![OsString::from(name)];
    argv.extend(args.iter().map(OsString::from));
    let code = gvnix_applet_api::find(name)
        .unwrap()
        .main(argv, &mut ctx(d.path()), &mut io);
    (err.text(), code)
}

#[test]
fn an_option_checked_in_order_reports_before_a_later_getopt_error() {
    let p = "test-inorder";
    let try_ = "Try 'test-inorder --help' for more information.\n";
    // The value before the bad option is checked first, as GNU's loop does.
    for args in [
        &["-n", "x", "-c"][..],
        &["-n", "x", "-Q"],
        &["f", "-n", "x", "--bogus"],
    ] {
        assert_eq!(
            inorder_run(p, args),
            (format!("{p}: invalid number: 'x'\n"), 1),
            "{args:?}"
        );
    }
    // Nothing wrong before it: the getopt error, and never a check GNU makes after its
    // option loop (no operand is given in the cut arguments).
    assert_eq!(
        inorder_run(p, &["-n", "5", "-c"]),
        (
            format!("{p}: option requires an argument -- 'c'\n{try_}"),
            1
        )
    );
    assert_eq!(
        inorder_run(p, &["-Q", "-n", "x"]),
        (format!("{p}: invalid option -- 'Q'\n{try_}"), 1)
    );
    // Without a getopt error nothing changes.
    assert_eq!(
        inorder_run(p, &["-n", "x", "f"]),
        (format!("{p}: invalid number: 'x'\n"), 1)
    );
    assert_eq!(
        inorder_run(p, &["-n", "5"]),
        (format!("{p}: missing operand\n{try_}"), 1)
    );
    assert_eq!(inorder_run(p, &["-n", "5", "f"]), (String::new(), 0));
}

#[test]
fn without_options_in_order_the_getopt_error_comes_first() {
    let p = "test-anyorder";
    assert_eq!(
        inorder_run(p, &["-n", "x", "-c"]),
        (
            format!(
                "{p}: option requires an argument -- 'c'\nTry '{p} --help' for more information.\n"
            ),
            1
        )
    );
}

/// api-0.81: messages GNU prints while its option loop goes on. `-n N` is checked in the
/// loop and the error is deferred (`error (0, 0, …); ok = false;`); `-f F` is fatal at once
/// (`error (EXIT_FAILURE, …)`); a missing operand is checked after the loop. `test-cont`
/// also goes on after getopt errors (du, nl); `test-defer` stops at the first one.
fn cont_command(name: &'static str) -> clap::Command {
    // as GNU, a repeated option is read again (the applets declare the same)
    inorder_command(name)
        .args_override_self(true)
        .arg(clap::Arg::new("f").short('f').action(clap::ArgAction::Set))
        .arg(
            clap::Arg::new("p")
                .short('p')
                .action(clap::ArgAction::SetTrue),
        )
}

fn cont_parse(c: &ParseCtx) -> Result<(), UsageError> {
    let mut it = c.args.iter();
    let mut operands = 0;
    let mut errors = Vec::new();
    while let Some(a) = it.next() {
        let s = a.to_string_lossy();
        // `-pn x` too: a flag cluster ending in a valued option
        let s = s
            .strip_prefix("-p")
            .map(|r| format!("-{r}"))
            .unwrap_or(s.into());
        match s.as_str() {
            "-n" | "-f" => {
                let v = it.next().map(|v| v.to_string_lossy().into_owned());
                let v = v.unwrap_or_default();
                if v.parse::<u64>().is_err() {
                    if s == "-f" {
                        errors.push(UsageError::fatal(format!("invalid field: '{v}'"), 1));
                        return Err(UsageError::chain(errors).unwrap());
                    }
                    errors.push(UsageError::deferred(format!("invalid number: '{v}'")));
                }
            }
            "-c" => {
                it.next();
            }
            "-" | "--help" => {}
            _ => operands += 1,
        }
    }
    if let Some(e) = UsageError::chain(errors) {
        return Err(e);
    }
    if operands == 0 && !c.options_cut {
        return Err(UsageError::new("missing operand"));
    }
    Ok(())
}

macro_rules! cont_applet {
    ($ty:ident, $name:literal, $continues:literal) => {
        struct $ty;
        impl AppletImpl for $ty {
            type Args = ();
            const META: AppletMeta = AppletMeta {
                name: $name,
                version: "0.1.0",
                gnu_ref: "none",
                upstream: "fresh",
                kind: AppletKind::Source,
                input: InputKind::None,
                platforms: PlatformSet::ALL,
                bounded_memory: true,
                inputs: &[],
                outputs: &[PortDef::OUT, PortDef::ERR],
            };
            const OPTIONS_IN_ORDER: bool = true;
            const GETOPT_CONTINUES: bool = $continues;
            fn command() -> clap::Command {
                cont_command($name)
            }
            fn parse(_: &clap::ArgMatches, c: &ParseCtx) -> Result<(), UsageError> {
                cont_parse(c)
            }
            fn manifest() -> &'static [ActionDef] {
                &[]
            }
            fn actions(_: &(), _: &PlanCtx) -> Vec<Action> {
                Vec::new()
            }
            fn describe(
                _: &(),
                _: &[Arc<Schema>],
                _: &Requirements,
                _: &PlanCtx,
            ) -> Result<Described, PlanError> {
                Ok(Described::text_source())
            }
            fn run(_: &(), _: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
                Ok(io.status())
            }
        }
        register_applet!($ty);
    };
}

cont_applet!(Continues, "test-cont", true);
cont_applet!(Defers, "test-defer", false);

/// stdout, stderr and the exit code of one run.
fn full_run(name: &'static str, args: &[&str]) -> (String, String, u8) {
    let d = tempfile::tempdir().unwrap();
    let (out, err) = (Mem::default(), Mem::default());
    let mut io = StageIo::wire(name, vec![], writer(&out), writer(&err));
    let mut argv = vec![OsString::from(name)];
    argv.extend(args.iter().map(OsString::from));
    let code = gvnix_applet_api::find(name)
        .unwrap()
        .main(argv, &mut ctx(d.path()), &mut io);
    (out.text(), err.text(), code)
}

/// The messages of a run, one per line (stdout must be empty).
fn lines(name: &'static str, args: &[&str]) -> (Vec<String>, u8) {
    let (out, err, code) = full_run(name, args);
    assert_eq!(out, "", "{args:?}");
    (err.lines().map(str::to_string).collect(), code)
}

#[test]
fn a_loop_that_goes_on_reports_every_error_in_order() {
    let p = "test-cont";
    let try_ = format!("Try '{p} --help' for more information.");
    let m = |s: &str| format!("{p}: {s}");
    let x = m("invalid number: 'x'");
    let y = m("invalid number: 'y'");
    let q = m("invalid option -- 'Q'");
    let w = m("invalid option -- 'W'");
    let bogus = m("unrecognized option '--bogus'");
    let c_ = m("option requires an argument -- 'c'");
    let cases: Vec<(&[&str], Vec<String>)> = vec![
        // GNU nl/du: a deferred value error, then the getopt error, one Try line
        (&["-n", "x", "-Q"], vec![x.clone(), q.clone(), try_.clone()]),
        (
            &["-n", "x", "-c"],
            vec![x.clone(), c_.clone(), try_.clone()],
        ),
        // every getopt error, in order
        (&["-Q", "-W", "f"], vec![q.clone(), w.clone(), try_.clone()]),
        (&["-Q", "-n", "x"], vec![q.clone(), x.clone(), try_.clone()]),
        (
            &["-n", "x", "-n", "y", "-Q"],
            vec![x.clone(), y.clone(), q.clone(), try_.clone()],
        ),
        (
            &["--bogus", "-n", "x", "-QW", "-n", "y"],
            vec![
                bogus.clone(),
                x.clone(),
                q.clone(),
                w.clone(),
                y.clone(),
                try_.clone(),
            ],
        ),
        // a bad character inside a cluster: the rest of the cluster is still read
        (&["-pQn", "x"], vec![q.clone(), x.clone(), try_.clone()]),
        // deferred errors alone: all of them, then Try (no getopt error)
        (
            &["-n", "x", "-n", "y", "f"],
            vec![x.clone(), y.clone(), try_.clone()],
        ),
        // a fatal value error ends the loop: no Try line, nothing after it
        (
            &["-n", "x", "-Q", "-f", "z", "-W"],
            vec![x.clone(), q.clone(), m("invalid field: 'z'")],
        ),
        // nothing after `--` is an option
        (&["-Q", "--", "-W"], vec![q.clone(), try_.clone()]),
    ];
    for (args, want) in cases {
        assert_eq!(lines(p, args), (want, 1), "{args:?}");
    }
    // nothing wrong: unchanged
    assert_eq!(
        full_run(p, &["-n", "5", "f"]),
        (String::new(), String::new(), 0)
    );
    assert_eq!(
        lines(p, &["-n", "5"]),
        (vec![m("missing operand"), try_.clone()], 1)
    );
}

#[test]
fn a_help_after_errors_still_prints_and_exits_0() {
    for p in ["test-cont", "test-defer"] {
        let (help, _, _) = full_run(p, &["--help"]);
        assert!(help.contains("Usage:"), "{help}");
        // GNU `nl -b x --help`: the deferred error, then the help
        let (out, err, code) = full_run(p, &["-n", "x", "--help"]);
        assert_eq!(
            (out.as_str(), err, code),
            (help.as_str(), format!("{p}: invalid number: 'x'\n"), 0)
        );
        // GNU `du --threshold=x --help`: a fatal value error ends the loop before the help
        assert_eq!(
            full_run(p, &["-n", "x", "-f", "z", "--help"]),
            (
                String::new(),
                format!("{p}: invalid number: 'x'\n{p}: invalid field: 'z'\n"),
                1
            )
        );
        // GNU `nl -b x -- --help`: after `--` it is an operand, not the option
        let try_ = format!("Try '{p} --help' for more information.");
        assert_eq!(
            lines(p, &["-n", "x", "--", "--help"]),
            (vec![format!("{p}: invalid number: 'x'"), try_], 1)
        );
    }
    // GNU `du -Q --help`: the getopt error, then the help
    let p = "test-cont";
    let (help, _, _) = full_run(p, &["--help"]);
    let (out, err, code) = full_run(p, &["-Q", "-n", "x", "--help"]);
    assert_eq!(
        (out.as_str(), err, code),
        (
            help.as_str(),
            format!("{p}: invalid option -- 'Q'\n{p}: invalid number: 'x'\n"),
            0
        )
    );
}

#[test]
fn a_loop_that_stops_prints_its_deferred_errors_then_the_first_getopt_error() {
    let p = "test-defer";
    let try_ = format!("Try '{p} --help' for more information.");
    let m = |s: &str| format!("{p}: {s}");
    assert_eq!(
        lines(p, &["-n", "x", "-n", "y", "-Q", "-W"]),
        (
            vec![
                m("invalid number: 'x'"),
                m("invalid number: 'y'"),
                m("invalid option -- 'Q'"),
                try_.clone()
            ],
            1
        )
    );
    assert_eq!(
        lines(p, &["-Q", "-n", "x"]),
        (vec![m("invalid option -- 'Q'"), try_.clone()], 1)
    );
    assert_eq!(
        lines(p, &["-n", "x", "-f", "z", "-Q"]),
        (vec![m("invalid number: 'x'"), m("invalid field: 'z'")], 1)
    );
}

#[test]
fn check_all_goes_on_the_way_glibc_does() {
    use gvnix_applet_api::getopt::OptTable;
    let t = OptTable::new(&cont_command("t"));
    let os = |v: &[&str]| v.iter().map(OsString::from).collect::<Vec<_>>();
    let c = t.check_all(&os(&["-pQn", "x", "--bogus=1", "f", "-W", "-c"]));
    let msgs: Vec<&str> = c.faults.iter().map(|f| f.message.as_str()).collect();
    assert_eq!(
        msgs,
        [
            "invalid option -- 'Q'",
            "unrecognized option '--bogus=1'",
            "invalid option -- 'W'",
            "option requires an argument -- 'c'"
        ]
    );
    assert_eq!(c.faults[0].before, os(&["-p"]));
    assert_eq!(c.faults[1].before, os(&["-pn", "x"]));
    assert_eq!(c.faults[3].before, os(&["-pn", "x", "f"]));
    assert_eq!(c.clean, os(&["-pn", "x", "f"]));
    assert!(!c.ends);
    let c = t.check_all(&os(&["-Q", "--help", "-W"]));
    assert_eq!((c.faults.len(), c.ends), (1, true));
    assert_eq!(c.clean, os(&["--help"]));
}

/// api-0.87 (cut §2, sha256sum §3): `testing::run_rows` wires the applet's output as an
/// in-process rows edge and feeds bytes or row batches. `test-rowcount` reads its input
/// as rows and writes one LS row per input row (`name` = the row's first value as text),
/// then a last row with the count; `ROWCOUNT_EARLY` makes it stop at a closed output.
struct RowCount;

impl AppletImpl for RowCount {
    type Args = ();
    const META: AppletMeta = AppletMeta {
        name: "test-rowcount",
        version: "0.1.0",
        gnu_ref: "none",
        upstream: "fresh",
        kind: AppletKind::Transform,
        input: InputKind::Either,
        platforms: PlatformSet::ALL,
        bounded_memory: true,
        inputs: &[PortDef::IN],
        outputs: &[PortDef::OUT, PortDef::ERR],
    };
    fn command() -> clap::Command {
        clap::Command::new("test-rowcount")
    }
    fn parse(_: &clap::ArgMatches, _: &ParseCtx) -> Result<(), UsageError> {
        Ok(())
    }
    fn manifest() -> &'static [ActionDef] {
        &[]
    }
    fn actions(_: &(), _: &PlanCtx) -> Vec<Action> {
        Vec::new()
    }
    fn describe(
        _: &(),
        _: &[Arc<Schema>],
        _: &Requirements,
        _: &PlanCtx,
    ) -> Result<Described, PlanError> {
        Ok(Described::rows(Arc::new(LS.with_present(&["name", "size"]).unwrap())).build())
    }
    fn run(_: &(), ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
        let early = ctx.env("ROWCOUNT_EARLY").is_some();
        let mut names = Vec::new();
        {
            let mut it = io.input(0).rows();
            while let Some(r) = it.next_row() {
                let r = r?;
                names.push(match r.get(0) {
                    Value::Str(s) => s.to_string(),
                    v => format!("{v:?}"),
                });
            }
        }
        let n = names.len() as u64;
        for name in names {
            if io
                .out()
                .row()
                .set(LS::NAME, name)
                .set(LS::SIZE, 0u64)
                .emit()
                == Flow::Stop
                && early
            {
                return Ok(io.status());
            }
        }
        let _ = io
            .out()
            .row()
            .set(LS::NAME, "total")
            .set(LS::SIZE, n)
            .emit();
        Ok(io.status())
    }
}

register_applet!(RowCount);

#[test]
fn run_rows_reads_the_rows_an_applet_writes() {
    use gvnix_applet_api::testing::{Feed, run_rows};
    let got = run_rows::<RowCount>(&[], Feed::Bytes(b"a\nb\n"), &[], None);
    assert_eq!(
        got.run.code,
        0,
        "{}",
        String::from_utf8_lossy(&got.run.stderr)
    );
    let names: Vec<String> = got
        .rows
        .iter()
        .map(|(s, r)| {
            assert_eq!(s.id, LS.id);
            format!("{:?}", r[LS::NAME as usize])
        })
        .collect();
    assert_eq!(names.len(), 3, "{names:?}");
    assert!(
        names[0].contains('a') && names[2].contains("total"),
        "{names:?}"
    );
    assert_eq!(got.rows[2].1[LS::SIZE as usize], Value::U64(2));
    assert_eq!(got.schemas.len(), 1);
    assert_eq!(got.eos, Some(Status::OK));
    assert!(got.bytes.is_empty());
}

#[test]
fn run_rows_feeds_row_batches_and_can_close_the_output_early() {
    use gvnix_applet_api::testing::{Batch, Feed, run_rows};
    let schema = LS.clone();
    let batch = |names: &[&str]| {
        Batch::new(
            schema.clone(),
            names
                .iter()
                .map(|n| vec![Value::from(*n), Value::U64(1), Value::Absent, Value::Absent])
                .collect(),
        )
    };
    let got = run_rows::<RowCount>(
        &[],
        Feed::Rows(vec![batch(&["x", "y"]), batch(&["z"])]),
        &[],
        None,
    );
    assert_eq!(got.rows.last().unwrap().1[LS::SIZE as usize], Value::U64(3));
    // A reader that stops after one row: the applet sees a closed output (Flow::Stop).
    let early = (0..40).map(|i| format!("r{i}\n")).collect::<String>();
    let got = run_rows::<RowCount>(
        &[],
        Feed::Bytes(early.as_bytes()),
        &[("ROWCOUNT_EARLY", "1")],
        Some(1),
    );
    assert_eq!(got.rows.len(), 1);
    assert_eq!(got.eos, None, "the reader left before the end");
}

/// api-0.87 (rm's CONTRACT_REQUEST §3): a usage hint may ask whether a name exists.
#[test]
fn parse_ctx_says_whether_a_name_exists() {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("-f"), b"").unwrap();
    let c = ParseCtx {
        cwd: d.path().to_path_buf(),
        ..ParseCtx::default()
    };
    assert!(c.exists(Path::new("-f")));
    assert!(!c.exists(Path::new("-g")));
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("nowhere", d.path().join("dangling")).unwrap();
        assert!(
            c.exists(Path::new("dangling")),
            "a dangling link exists (lstat)"
        );
    }
}

/// api-0.100: the network calls answer from a recording under `GVNIX_TEST_NETLINK`
/// (relative to the stage's directory), and `ip_names` reads `GVNIX_TEST_IPROUTE2_DIR`.
#[cfg(target_os = "linux")]
#[test]
fn network_calls_answer_from_a_recording_and_names_from_a_directory() {
    use gvnix_applet_api::net::{self, SockWant};
    let d = tempfile::tempdir().unwrap();
    let mut rec = Vec::new();
    gvnix_sys::net::record(&mut rec).unwrap();
    std::fs::write(d.path().join("rec.txt"), &rec).unwrap();
    std::fs::create_dir(d.path().join("ip2")).unwrap();
    std::fs::write(d.path().join("ip2/rt_tables"), "100 vpn\n").unwrap();
    let mut env = std::collections::BTreeMap::new();
    env.insert("GVNIX_TEST_NETLINK".into(), "rec.txt".into());
    env.insert("GVNIX_TEST_IPROUTE2_DIR".into(), "ip2".into());
    let c = RunCtx::new(d.path().to_path_buf(), env, 0, Default::default());
    let links = c.links().unwrap();
    assert!(links.iter().any(|l| l.name == "lo"));
    let names = net::ifnames(&links);
    let lo = links.iter().find(|l| l.name == "lo").unwrap();
    let v = net::link_values(lo, Some(&names), Some(&c.ip_names()));
    assert_eq!(v.len(), net::LINK::schema().fields.len());
    assert!(!c.routes().unwrap().is_empty());
    assert!(!c.addrs().unwrap().is_empty());
    c.sockets(SockWant::ALL).unwrap();
    assert_eq!(c.ip_names().table(100), "vpn");
    assert_eq!(c.ip_names().table(254), "main");
    // the recording, not the live system: an empty one has no links
    std::fs::write(d.path().join("rec.txt"), "# gvnix netlink recording 1\n").unwrap();
    assert!(c.links().unwrap().is_empty());
}
