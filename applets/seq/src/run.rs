use crate::args::{Display, Invocation, Render, SeqArgs};
use crate::num::Num;
use gvnix_applet_api::Output;
use gvnix_applet_api::prelude::*;

// upstream: src/uu/seq/src/seq.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`uumain`'s
// tail, `print_seq`, `fast_print_seq`), adapted (08 §1.1 approach 2): the writing goes to
// `io.out()` instead of a `BufWriter` on stdout, the loop stops on `Flow::Stop` and on
// `ctx.cancelled()` (spec card §7.7 — `seq 1 inf | head`), and upstream's broken-pipe /
// SIGPIPE handling is the core's, not ours. The two code paths are upstream's: the
// digit-incrementing fast path for integers (`fast_inc`) and the general one over the
// exact decimal values.
//
// What goes to the core is one value at a time, by one of two routes, chosen once at the
// start of the sequence (04 §9.1):
//
// - rows: `n`, the number, and `line`, the text GNU prints for that value — after `-f` and
//   `-w`, without the separator and without the final newline (spec card §4). The value is
//   formatted once, here, by this run's [`crate::numfmt::HexCtx`]; the stage's formatter
//   only puts the separator between the rows it is handed (`text::SeqText::row`). A `-f`
//   width of a billion makes one `line` of a billion bytes: that is the data the consumer
//   asked for (08 §"Don't let memory scale with a numeric argument" costs memory in
//   proportion to the data, and GNU itself builds one 2 GB printf row).
// - text: when `io.out().renders_text()` says the consumer would only have our own formatter
//   render those rows again — a terminal, a file, a non-gvnix program — the same bytes go
//   straight to the port, one value at a time and with every run of padding streamed rather
//   than built. A row costs an allocation per number, which at `seq 10000000` is ~35 ns
//   against GNU's ~4 ns for the same loop and fails G10 by itself; NOTES.md has the numbers.
//
// Both routes ask the same [`crate::args::Render`] for one value, in its in-memory and its
// streaming form, and both end with `text::SeqText::write_footer`. G4 and G7 run every case
// on both paths (`GVNIX_TEST_FORCE_ROWS=1`, "[rows path]") and need identical bytes: that is
// what pins the two forms against each other.
pub fn run(a: &SeqArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    match a {
        // `--help`/`--version`: print and succeed; nothing about the operands is looked at
        // (glibc exits from inside the option loop). The text is ours — see NOTES.md.
        SeqArgs::Display(d) => {
            let text = match d {
                Display::Help => crate::args::help_text(),
                Display::Version => crate::args::version_text(),
            };
            io.out().bytes(text.as_bytes());
            Ok(io.status())
        }
        // A `-f` that does not compile. GNU reports this without the `Try 'seq --help'`
        // line the core adds to a usage error, and with no output, so it is an error
        // record here rather than a `UsageError` from `parse()`.
        SeqArgs::BadFormat { error, .. } => {
            let m = match error {
                crate::numfmt::FmtError::BadFormat(m) => m.clone(),
            };
            io.err_record(ErrRecord::new(crate::Seq::META.name, m));
            io.set_failed(1);
            Ok(io.status())
        }
        SeqArgs::Seq(inv) => sequence(inv, ctx, io),
    }
}

fn sequence(inv: &Invocation, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    if ctx.cancelled() {
        return Ok(Status::cancelled());
    }
    let render = inv.render();
    if render.too_large() {
        // glibc's printf refuses a width or precision above INT_MAX with EOVERFLOW, and
        // GNU reports it as a write error with nothing written.
        io.err_record(ErrRecord::new(
            crate::Seq::META.name,
            "write error: Value too large for defined data type",
        ));
        io.set_failed(1);
        return Ok(io.status());
    }
    // The integer fast path (upstream's `fast_allowed` + `to_biguint` test): print the
    // first value's digits and increment the *string* from there, with no formatting per
    // value at all. Which route the values take is decided once, here, and the port is
    // borrowed for as long as that decision lives.
    let mut out = Emitter::choose(inv, io.out());
    let early = if let Some((first, inc, last)) = inv.fast_path() {
        fast_sequence(inv, &first, inc, &last, ctx, &mut out)
    } else {
        general_sequence(inv, ctx, &mut out)
    };
    if out.exhausted() {
        return Ok(memory_exhausted(io));
    }
    match early {
        Some(s) => Ok(s),
        None => Ok(io.status()),
    }
}

/// The stage's answer to a row whose field it could not reserve: the reference's words, and
/// status 1 (`err_record` sets it). The rows stop there — a value whose field does not fit is
/// not a value this run can hand on, and the sequence does not restart after it.
///
/// The words are gnulib's `xalloc_die` (`seq: memory exhausted`), which is what the project
/// asked for. Measured, the reference for this case says
/// `seq: write error: Cannot allocate memory` — the allocation that fails there is glibc's
/// `printf` buffer, and coreutils reports its failure as a write error (`seq
/// -f %.2147483646f 1 1` under `ulimit -v 1000000`, exit 1). Same status, same empty output
/// after the message, different words: recorded in NOTES.md for review, not resolved here.
fn memory_exhausted(io: &mut StageIo) -> Status {
    io.err_record(ErrRecord::new(crate::Seq::META.name, "memory exhausted"));
    io.set_failed(1);
    io.status()
}

/// Where the two sequence loops hand a value. [`Emitter`] is the real thing; the row-path
/// unit tests implement it over a `Vec` — the core builds every `Output` (04 §2.2), so a
/// test reads rows only through the loop that makes them. Generic rather than `dyn`: the
/// loops run ten million times, and which sink one runs is known at compile time anyway.
trait Sink {
    /// A value of the general path.
    fn value(&mut self, v: &Num) -> Flow;
    /// A value of the integer fast path, from the buffer it is printed in: `buf[start..]` is
    /// the printed field (`-w`'s zeros included), `pad` is `-w`'s width — which the text
    /// route pads for itself, streaming the zeros rather than building them — and `approx`
    /// is the loop's running number, for a value too wide for an `i64`.
    fn digits(&mut self, buf: &[u8], start: usize, pad: usize, approx: f64) -> Flow;
    /// The end of the stream.
    fn finish(&mut self);
    /// Whether the sequence ended because a row's field could not be reserved rather than
    /// because a reader stopped. Only the row route can answer true; the default is what the
    /// text route and the test sinks get.
    fn exhausted(&mut self) -> bool {
        false
    }
}

/// Writes the general sequence. `None` means it ran to its end and the caller reports the
/// stage status; `Some(status)` is an early end: downstream closed (which is success), or
/// cancelled.
fn general_sequence(inv: &Invocation, ctx: &mut RunCtx, out: &mut impl Sink) -> Option<Status> {
    let n = &inv.numbers;
    let values = crate::upstream::seq::SeqValues::new(
        n.first.number.clone(),
        n.increment.number.clone(),
        n.last.number.clone(),
    );
    for v in values {
        if out.value(&v) == Flow::Stop {
            return Some(Status::OK);
        }
        if ctx.cancelled() {
            // what was already produced is still ended as a line, exactly as the rows route
            // leaves the core to end it
            out.finish();
            return Some(Status::cancelled());
        }
    }
    out.finish();
    None
}

/// Which route the values take, and the state that goes with it: 04 §9.1. The port is held
/// for the emitter's whole life, so handing over one value touches local state only — at ten
/// million rows, per-value re-borrowing and re-dispatch is what fails `seq-1`.
enum Emitter<'a> {
    // boxed: both routes carry a run's worth of number state (a `HexCtx`), and an enum is
    // as big as its largest arm
    Rows(Box<RowsOut<'a>>),
    Text(Box<crate::text::TextOut<'a>>),
}

impl Sink for Emitter<'_> {
    /// A value from the general path. The row carries its formatted text; the text route has
    /// the number itself and renders it into the port.
    fn value(&mut self, v: &Num) -> Flow {
        match self {
            Emitter::Text(t) => t.value(v),
            Emitter::Rows(r) => r.value(v),
        }
    }

    fn digits(&mut self, buf: &[u8], start: usize, pad: usize, approx: f64) -> Flow {
        match self {
            Emitter::Text(t) => t.digits(digits_of(buf, start, pad)),
            Emitter::Rows(r) => r.digits(&buf[start..], approx),
        }
    }

    /// The end of the stream: the terminator, and whatever is still buffered handed over. On
    /// the rows route the core writes the terminator through the formatter; here we do not.
    fn finish(&mut self) {
        match self {
            Emitter::Text(t) => {
                t.finish();
            }
            Emitter::Rows(_) => {}
        }
    }

    fn exhausted(&mut self) -> bool {
        match self {
            Emitter::Text(_) => false,
            Emitter::Rows(r) => r.exhausted(),
        }
    }
}

/// What one run formats with: the format the arguments ask for, the `%a` state of the
/// sequence, and the answer to "is every row's `n` an `i64`". One per route, never one per
/// value — a `%a` sequence that re-folded its value per row is quadratic in the operand
/// (NOTES.md, fuzz finding 8), and `n`'s type is a property of the arguments (spec card §4):
/// the same `Invocation::n_type` `plan::describe` announces.
struct Fmt {
    render: Render,
    hex: crate::numfmt::HexCtx,
    int_n: bool,
}

impl Fmt {
    fn of(inv: &Invocation) -> Fmt {
        Fmt {
            render: inv.render(),
            hex: crate::numfmt::HexCtx::new(),
            int_n: inv.n_type() == LogicalType::I64,
        }
    }

    /// The two values of one general-path row, in schema order: `n`, and `line` as the
    /// format makes it. This is the one place a value is formatted on the row route; the
    /// stage's formatter only puts the separator between the rows it is given
    /// (`text::SeqText::row`).
    ///
    /// `Err` means the field could not be reserved — see [`crate::numfmt::Exhausted`] for why
    /// that is asked rather than allowed to abort, and `spare` for why it is asked twice.
    fn row(&mut self, v: &Num) -> Result<[Value; 2], crate::numfmt::Exhausted> {
        let line = self.render.try_value_with(v, &mut self.hex)?;
        // The row's `line` is the field, and the value the core carries is a second copy of
        // it (`Value::Str`/`Value::Bytes` build their own buffer). Ask for that copy here,
        // while the answer is still ours to report, and hand the reservation back so the
        // core's copy can take the memory: otherwise a format whose field fits but whose
        // *row* does not still dies of an abort, in the core this time.
        spare(line.len())?;
        let n = match (self.int_n, v.decimal().and_then(crate::dec::Dec::to_i64)) {
            (true, Some(n)) => Value::I64(n),
            // The second test is the same rule applied to one value, and it is the one that
            // carries the cases the run-wide answer cannot bound: an `inf`, a NaN, or an
            // integer past `i64::MAX` (spec card §7.1). `n_type` says `I64` only when both
            // ends of the sequence fit one, so for such a run this arm is unreachable —
            // `run::tests::the_announced_type_and_the_rows_agree` is what keeps that
            // reachable-in-principle claim checked rather than assumed. The nearest `f64`
            // is what spec card §4's "F64" means for a value that is not an integer.
            _ => Value::F64(v.to_f64()),
        };
        Ok([n, Value::from(line.as_slice())])
    }

    /// The two values of one fast-path row: the field, which is what GNU prints (`-w`'s
    /// zeros included), and the number those digits spell. The fast path's field is a
    /// machine-word count of digits, never an argument-sized allocation, so it needs no
    /// reservation of its own beyond the row's copy.
    fn row_digits(
        &self,
        field: &[u8],
        approx: f64,
    ) -> Result<[Value; 2], crate::numfmt::Exhausted> {
        spare(field.len())?;
        Ok([self.n_of_digits(field, approx), Value::from_bytes(field)])
    }

    /// The row's `n` on the integer fast path, from the field being printed: the fast path
    /// only ever runs on integer operands, so those digits *are* the value (leading `-w`
    /// zeros parse away). `int_n` is `Invocation::n_type` — the same question [`Fmt::row`]
    /// answers for the general path and `plan::describe` announces — so one column never
    /// carries two types: a run whose range leaves `i64` takes the running sum for every
    /// row (the fast path reaches exact integers past `i64::MAX` by design — spec card §7.1
    /// asks for those exactly in `line`, and `n` is the nearest `f64`).
    ///
    /// Reading them back is a parse per row, which the text route never pays: it has the
    /// number itself and does not need one, and a row already costs an allocation.
    fn n_of_digits(&self, field: &[u8], approx: f64) -> Value {
        let spelled = std::str::from_utf8(field)
            .ok()
            .and_then(|s| s.parse::<i64>().ok());
        match (self.int_n, spelled) {
            (true, Some(n)) => Value::I64(n),
            _ => Value::F64(approx),
        }
    }
}

/// Reserve `n` bytes and release them again: the question "can this process hold another `n`
/// bytes?", asked at a point where a `no` can still be turned into the reference's report
/// instead of an abort. Rust's global allocator does not fail — it aborts the process
/// (`Aborted (core dumped)`, status 134).
fn spare(n: usize) -> Result<(), crate::numfmt::Exhausted> {
    let mut hold = Vec::<u8>::new();
    if hold.try_reserve_exact(n).is_err() {
        return Err(crate::numfmt::Exhausted);
    }
    drop(hold);
    Ok(())
}

/// The row route: one `coreutils.seq@1` row per value, `line` holding the text exactly as
/// GNU prints it. The formatting happens here, once per value, with the run's `HexCtx` — not
/// again in the formatter, which would need a second `%a` state to keep in step with this
/// one and would pay for the same field twice (04 §9.1, spec card §4).
struct RowsOut<'a> {
    out: &'a mut Output,
    fmt: Fmt,
    /// A row whose field could not be reserved. It ends the sequence (`Flow::Stop`) and is
    /// reported by `sequence`, which is the only place that can reach the error port.
    exhausted: bool,
}

impl RowsOut<'_> {
    fn value(&mut self, v: &Num) -> Flow {
        match self.fmt.row(v) {
            Ok(row) => self.emit(row),
            Err(_) => {
                self.exhausted = true;
                Flow::Stop
            }
        }
    }

    fn digits(&mut self, field: &[u8], approx: f64) -> Flow {
        match self.fmt.row_digits(field, approx) {
            Ok(row) => self.emit(row),
            Err(_) => {
                self.exhausted = true;
                Flow::Stop
            }
        }
    }

    fn exhausted(&mut self) -> bool {
        self.exhausted
    }

    fn emit(&mut self, [n, line]: [Value; 2]) -> Flow {
        self.out
            .row()
            .set(crate::schema::SEQ::N, n)
            .set(crate::schema::SEQ::LINE, line)
            .emit()
    }
}

impl<'a> Emitter<'a> {
    fn choose(inv: &Invocation, out: &'a mut Output) -> Emitter<'a> {
        if out.renders_text() {
            Emitter::Text(Box::new(crate::text::TextOut::new(inv, out)))
        } else {
            Emitter::Rows(Box::new(RowsOut {
                out,
                fmt: Fmt::of(inv),
                exhausted: false,
            }))
        }
    }
}

/// upstream's `fast_print_seq`: the same buffer of digits, stepped by `fast_inc` instead
/// of formatting each value. Upstream keeps the separator inside the buffer because it
/// writes one line per value plus a separator; here a value is handed over on its own, the
/// separator is text `SeqText` adds, and what the buffer holds is the field the value is
/// printed in — its own digits, `-w`'s zeros in front when `-w` was given.
fn fast_sequence(
    inv: &Invocation,
    first: &crate::upstream::seq::FastInt,
    inc: u64,
    last: &crate::upstream::seq::FastInt,
    ctx: &mut RunCtx,
    out: &mut impl Sink,
) -> Option<Status> {
    let count = crate::upstream::seq::fast_count(first, inc, last);
    if count == 0 {
        return None;
    }
    // The buffer is the widest number that will be printed, padded out to `-w`'s width;
    // `start` walks right as the numbers grow, exactly as upstream's does.
    let width = last
        .digits()
        .len()
        .max(inv.padding())
        .max(first.digits().len());
    let mut buf = vec![b'0'; width];
    let mut start = width - first.digits().len();
    // `FastInt` keeps digit *values*; the buffer (and `fast_inc`) works on ASCII digits.
    for (i, d) in first.digits().iter().enumerate() {
        buf[start + i] = b'0' + d;
    }
    // Upstream's corner case: if `-w` asks for a wider field than the first number is,
    // start further left so the leading zeros are printed.
    let pad = inv.padding();
    start = start.min(width - pad);
    let inc_str = inc.to_string();
    let inc_bytes = inc_str.as_bytes();
    // `n`, the row's number: a running sum, not a re-parse of the buffer — this loop is a
    // memcpy plus an increment, and at ten million rows anything per row is the cost. The
    // fast path's exact integers are read off the field by the row route (`n_of_digits`);
    // this is the value itself for anything too wide for an `i64`.
    let mut n = 0f64;
    for d in first.digits() {
        n = n * 10.0 + *d as f64;
    }
    let inc_n = inc as f64;
    // Upstream bounds the loop by `u64::MAX` because it takes hundreds of years to write
    // that many numbers; the cancellation check is ours (the sequence may be endless).
    for i in 0..count {
        if out.digits(&buf, start, pad, n) == Flow::Stop {
            return Some(Status::OK);
        }
        n += inc_n;
        if i & 0x3ff == 0x3ff && ctx.cancelled() {
            out.finish(); // what was already produced is still ended as a line
            return Some(Status::cancelled());
        }
        if i + 1 == count {
            break; // the buffer holds exactly the widest value: do not step past it
        }
        crate::upstream::fast_inc::fast_inc(&mut buf, &mut start, width, inc_bytes);
    }
    out.finish();
    None
}

/// Where a value's own digits begin — what the text route hands the formatter, which pads
/// them again with `-w`'s zeros without ever building them. The fast path's values are
/// non-negative integers, so skipping the leading zeros — and keeping one of them for zero
/// itself — is the value's digits. A row takes the whole field instead (`Sink::digits`):
/// `line` is the text GNU prints, `-w`'s zeros included.
fn digits_of(buf: &[u8], start: usize, pad: usize) -> &[u8] {
    if pad == 0 {
        return &buf[start..];
    }
    let mut k = start;
    while k + 1 < buf.len() && buf[k] == b'0' {
        k += 1;
    }
    &buf[k..]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An in-process run through the whole stage: `parse` → rows/text.
    /// Every expectation here is what the pinned GNU prints for the same arguments
    /// (`cargo xtask gnu-run seq -- …`), and the same cases are recorded as golden.
    fn r(args: &[&str]) -> gvnix_applet_api::testing::RunOutput {
        gvnix_applet_api::testing::run::<crate::Seq>(args, b"")
    }

    fn so(args: &[&str]) -> Vec<u8> {
        let out = r(args);
        assert_eq!(out.code, 0, "{args:?} stderr: {:?}", out.stderr);
        assert!(out.stderr.is_empty(), "{args:?} stderr: {:?}", out.stderr);
        out.stdout
    }

    fn fail(args: &[&str]) -> (u8, String) {
        let out = r(args);
        (out.code, String::from_utf8_lossy(&out.stderr).to_string())
    }

    /// Spec card §7, one assertion per pitfall.
    #[test]
    fn the_pitfalls_of_the_spec_card() {
        // §7.1 integers are exact past u64
        assert_eq!(
            so(&["18446744073709551615", "18446744073709551617"]),
            b"18446744073709551615\n18446744073709551616\n18446744073709551617\n"
        );
        // §7.2 the precision of the output is the greatest precision of the operands
        assert_eq!(so(&["1", "0.5", "2"]), b"1.0\n1.5\n2.0\n");
        // §7.3 a sequence that cannot start prints nothing, and succeeds
        assert_eq!(r(&["5", "1"]).code, 0);
        assert!(r(&["5", "1"]).stdout.is_empty());
        assert!(r(&["5", "1"]).stderr.is_empty());
        // §7.4 a zero increment is an error
        assert_eq!(
            fail(&["5", "0", "1"]).1,
            "seq: invalid Zero increment value: ‘0’\nTry 'seq --help' for more information.\n"
        );
        assert_eq!(fail(&["5", "0", "1"]).0, 1);
        // §7.5 `-w` pads with zeros, and a negative sign counts in the width
        assert_eq!(so(&["-w", "8", "11"]), b"08\n09\n10\n11\n");
        assert_eq!(so(&["-w", "-3", "3"]), b"-3\n-2\n-1\n00\n01\n02\n03\n");
        // §7.6 `-s` separates; the newline at the end is the line terminator
        assert_eq!(so(&["-s", ",", "1", "3"]), b"1,2,3\n");
        assert_eq!(so(&["-s", "", "1", "3"]), b"123\n");
        assert_eq!(so(&["-s", ";;", "1", "3"]), b"1;;2;;3\n");
        // an empty sequence with a separator still writes nothing
        assert!(r(&["-s", ",", "5", "1"]).stdout.is_empty());
    }

    /// §2 `-f`: the prefix and suffix belong to every value, and the separator goes
    /// between them (which is why `-f '%g\n'` prints blank lines).
    #[test]
    fn formats_and_separators_together() {
        assert_eq!(so(&["-f", "%.3f", "1", "3"]), b"1.000\n2.000\n3.000\n");
        assert_eq!(so(&["-f", "x%gy", "1", "2"]), b"x1y\nx2y\n");
        assert_eq!(
            so(&["-f", "%g\n", "1", "2"]),
            b"1\n\n2\n\n",
            "the format's own newline is inside the text"
        );
        assert_eq!(so(&["-s", "|", "-f", "[%g]", "1", "3"]), b"[1]|[2]|[3]\n");
    }

    /// §7.5 again, from the outside: the width `-w` pads to is the wider of FIRST and LAST,
    /// never the increment's. Every expectation here is what the pinned reference prints
    /// (`cargo xtask gnu-run seq -- …`); the first five rows are the ones review measured,
    /// where the old code — uutils 0.12.0's rule — printed `001`, `08`…`00`, `000`, `002.0`
    /// and `-0000000000000000004`. The rest of the table turns each condition the wrong way:
    /// a step far wider than either end, a step wider at one end than the other, a negative
    /// first, a negative last, and a step whose *precision* does raise the width (the only
    /// thing the increment contributes in GNU's `get_default_format`).
    #[test]
    fn equal_width_pads_to_the_ends_not_to_the_step() {
        assert_eq!(so(&["-w", "1", "124", "11"]), b"01\n");
        assert_eq!(so(&["-w", "8", "-1", "0"]), b"8\n7\n6\n5\n4\n3\n2\n1\n0\n");
        assert_eq!(so(&["-w", "0", "182", "7"]), b"0\n");
        assert_eq!(so(&["-w", "2.0", "-18", "-2"]), b"02.0\n");
        assert_eq!(
            so(&["-w", "-4", "18446744073709551616", "5."]),
            b"-4\n",
            "a 20-digit step does not widen a one-digit sequence"
        );
        // the step is the widest thing in the run, and nothing
        assert_eq!(so(&["-w", "1", "100000", "100002"]), b"000001\n100001\n");
        assert_eq!(so(&["-w", "1", "1000000", "2"]), b"1\n");
        // first wider than last, and last wider than first
        assert_eq!(so(&["-w", "1000", "-1", "998"]), b"1000\n0999\n0998\n");
        assert_eq!(so(&["-w", "9999", "1", "10000"]), b"09999\n10000\n");
        // both ends negative, one of them wider
        assert_eq!(
            so(&["-w", "--", "-10", "1", "0"]),
            b"-10\n-09\n-08\n-07\n-06\n-05\n-04\n-03\n-02\n-01\n000\n"
        );
        assert_eq!(
            so(&["-w", "0", "-1", "-10"]),
            b"000\n-01\n-02\n-03\n-04\n-05\n-06\n-07\n-08\n-09\n-10\n"
        );
        // what the increment *does* decide: the precision, and with it the point and digits
        assert_eq!(
            so(&["-w", "1", "0.25", "2"]),
            b"1.00\n1.25\n1.50\n1.75\n2.00\n"
        );
        assert_eq!(
            so(&["-w", "9", "0.5", "10"]),
            b"09.0\n09.5\n10.0\n",
            "the width follows last (2), not the step (3): 4 columns"
        );
    }

    /// Spec card §4: **what a row carries.** `line` is the text GNU prints for the value —
    /// after `-f`, after `-w`, without the separator and without the final newline — and `n`
    /// is an I64 when every operand is an integer and the run's range stays inside one
    /// (`Invocation::n_type`, the type `describe()` announces), and the nearest `f64` when it
    /// is not.
    ///
    /// `text::SeqText::row` adds only the separator and the terminator, so joining the rows
    /// of a run with `-s` and ending them with one newline is what `seq` prints: checked
    /// against the same invocation through the text route, which is the property G4's two
    /// paths depend on and the one `--sql`'s `WHERE line = '09'` rests on.
    #[test]
    fn a_row_carries_the_printed_text_and_the_number() {
        // an all-integer invocation: the fast path, and `n` is an integer
        check(
            &["3"],
            &[
                (&Value::I64(1), &b"1"[..]),
                (&Value::I64(2), &b"2"[..]),
                (&Value::I64(3), &b"3"[..]),
            ],
        );
        // `-w`: the zeros are part of the row, and the number is still 8, not 08
        check(
            &["-w", "8", "10"],
            &[
                (&Value::I64(8), &b"08"[..]),
                (&Value::I64(9), &b"09"[..]),
                (&Value::I64(10), &b"10"[..]),
            ],
        );
        // `-f`: the field is the text; the operands are still integers, so `n` is too
        check(
            &["-f", "%.1f", "1", "3"],
            &[
                (&Value::I64(1), &b"1.0"[..]),
                (&Value::I64(2), &b"2.0"[..]),
                (&Value::I64(3), &b"3.0"[..]),
            ],
        );
        // `-s`: the separator is never part of a row (and never a line ending)
        check(
            &["-s", ",", "1", "3"],
            &[
                (&Value::I64(1), &b"1"[..]),
                (&Value::I64(2), &b"2"[..]),
                (&Value::I64(3), &b"3"[..]),
            ],
        );
        // a format whose own text contains the separator and a newline: still one row per
        // value, and `n` unchanged by the format
        check(
            &["-s", "|", "-f", "[%g\n]", "1", "2"],
            &[
                (&Value::I64(1), &b"[1\n]"[..]),
                (&Value::I64(2), &b"[2\n]"[..]),
            ],
        );
        // a fractional operand: `n` is a real, and `line` is the operand-derived precision
        check(
            &["1", "0.5", "2"],
            &[
                (&Value::F64(1.0), &b"1.0"[..]),
                (&Value::F64(1.5), &b"1.5"[..]),
                (&Value::F64(2.0), &b"2.0"[..]),
            ],
        );
        // integers that take the general path (a negative operand is outside the fast path):
        // still I64, sign included
        check(
            &["-w", "-3", "3"],
            &[
                (&Value::I64(-3), &b"-3"[..]),
                (&Value::I64(-2), &b"-2"[..]),
                (&Value::I64(-1), &b"-1"[..]),
                (&Value::I64(0), &b"00"[..]),
                (&Value::I64(1), &b"01"[..]),
                (&Value::I64(2), &b"02"[..]),
                (&Value::I64(3), &b"03"[..]),
            ],
        );
        // an exact integer past `i64::MAX` (spec card §7.1) has no I64 to carry: the field
        // is exact, the number is the nearest `f64`
        check(
            &["18446744073709551615", "18446744073709551616"],
            &[
                (
                    &Value::F64(1.8446744073709552e19),
                    &b"18446744073709551615"[..],
                ),
                (
                    &Value::F64(1.8446744073709552e19),
                    &b"18446744073709551616"[..],
                ),
            ],
        );
    }

    /// The rows of an invocation, read through the very loops `run` uses — and the bytes the
    /// formatter makes from them, which must be what `seq` prints.
    fn check(args: &[&str], want: &[(&Value, &[u8])]) {
        let inv = invocation(args);
        let rows = rows_of(&inv);
        let got = rows
            .iter()
            .map(|[n, line]| (n, line.as_bytes().unwrap_or(b"")))
            .collect::<Vec<_>>();
        assert_eq!(got, want, "{args:?}: n's variant and line's bytes");
        let mut printed = Vec::new();
        for (i, [_, line]) in rows.iter().enumerate() {
            if i > 0 {
                printed.extend_from_slice(&inv.separator);
            }
            printed.extend_from_slice(line.as_bytes().unwrap_or(b""));
        }
        if !printed.is_empty() {
            printed.push(b'\n'); // the terminator, and the only newline `seq` writes
        }
        assert_eq!(
            so(args),
            printed,
            "{args:?}: a row's text is what seq prints"
        );
        // the same invocation on the row path (`GVNIX_TEST_FORCE_ROWS=1`, which is how G4 and
        // G7 run every case): the rows go to the port, `text::SeqText::row` writes their
        // text with the separator between them, and the bytes do not change
        assert_eq!(
            so_rows(args),
            printed,
            "{args:?}: the row path prints what a row carries, and nothing else"
        );
    }

    /// `testing::run` with the row path forced — `renders_text()` false, so `run` emits
    /// rows and the core renders them through this stage's formatter.
    fn so_rows(args: &[&str]) -> Vec<u8> {
        let out = gvnix_applet_api::testing::run_env::<crate::Seq>(
            args,
            b"",
            &[("GVNIX_TEST_FORCE_ROWS", "1")],
        );
        assert_eq!(out.code, 0, "{args:?} stderr: {:?}", out.stderr);
        assert!(out.stderr.is_empty(), "{args:?} stderr: {:?}", out.stderr);
        out.stdout
    }

    /// Every row an invocation emits, in order: the same `fast_sequence`/`general_sequence`
    /// `run` calls, into a `Vec`. The core builds every `Output` (04 §2.2), so this is how a
    /// unit test reads a row — with the run's own `Fmt`, so `%a` and the derived precision
    /// behave exactly as they do in a real stage.
    fn rows_of(inv: &Invocation) -> Vec<[Value; 2]> {
        let (rows, early) = read_rows(inv, None);
        assert!(early.is_none(), "the rows ended the sequence early");
        rows
    }

    /// The first `n` rows of a sequence that never ends (`seq 1 inf`): the same loops,
    /// stopped by the reader as a closed downstream stops them — `Stop`, not a shorter
    /// sequence.
    fn rows_of_upto(inv: &Invocation, n: usize) -> Vec<[Value; 2]> {
        let (rows, early) = read_rows(inv, Some(n));
        assert_eq!(
            early,
            Some(Status::OK),
            "the reader stopped at {n} rows, not the sequence"
        );
        rows
    }

    fn read_rows(inv: &Invocation, stop_at: Option<usize>) -> (Vec<[Value; 2]>, Option<Status>) {
        let mut ctx = RunCtx::new(".".into(), Default::default(), 0, Default::default());
        let mut sink = RowReader {
            fmt: Fmt::of(inv),
            rows: Vec::new(),
            stop_at,
        };
        let early = match inv.fast_path() {
            Some((first, inc, last)) => fast_sequence(inv, &first, inc, &last, &mut ctx, &mut sink),
            None => general_sequence(inv, &mut ctx, &mut sink),
        };
        (sink.rows, early)
    }

    /// A [`Sink`] that keeps the rows instead of handing them to a port, and stops at a row
    /// count when one is given.
    struct RowReader {
        fmt: Fmt,
        rows: Vec<[Value; 2]>,
        stop_at: Option<usize>,
    }

    impl RowReader {
        fn gave(&mut self, row: [Value; 2]) -> Flow {
            self.rows.push(row);
            match self.stop_at {
                Some(n) if self.rows.len() >= n => Flow::Stop,
                _ => Flow::Continue,
            }
        }
    }

    impl Sink for RowReader {
        fn value(&mut self, v: &Num) -> Flow {
            let row = self.fmt.row(v).expect("a row this process can hold");
            self.gave(row)
        }

        fn digits(&mut self, buf: &[u8], start: usize, _pad: usize, approx: f64) -> Flow {
            let row = self
                .fmt
                .row_digits(&buf[start..], approx)
                .expect("a row this process can hold");
            self.gave(row)
        }

        fn finish(&mut self) {}
    }

    /// The type `plan::describe` announces for `n`, through the same call the core makes.
    fn announced(inv: &Invocation) -> LogicalType {
        crate::plan::describe(
            &SeqArgs::Seq(Box::new(inv.clone())),
            &[],
            &Requirements::default(),
            &PlanCtx::default(),
        )
        .expect("describe")
        .schema
        .fields[crate::schema::SEQ::N as usize]
            .ty
    }

    /// **The two halves cannot drift.** An announced `I64` is a promise: every row of that
    /// run carries an `i64`. `F64` is the general type, so a run announced `F64` may still
    /// carry integers — the endless and past-`i64` cases below are exactly why the promise
    /// only goes one way, and why `describe()` must not announce `I64` for them.
    #[test]
    fn the_announced_type_and_the_rows_agree() {
        for (args, want) in [
            (&["3"][..], "I64"),
            (&["-w", "8", "10"], "I64"),
            (&["-f", "%.1f", "1", "3"], "I64"),
            (&["-3", "3"], "I64"),
            (&["1e3", "1e3", "3e3"], "I64"),
            (&["0x10", "0x12"], "I64"),
            (&["1", "inf", "3"], "I64"),
            (&["1", "0.5", "2"], "F64"),
            (&["9223372036854775806", "9223372036854775808"], "F64"),
            (&["18446744073709551615", "18446744073709551616"], "F64"),
            (&["--", "-inf", "-1"], "F64"),
        ] {
            let inv = invocation(args);
            assert_eq!(format!("{:?}", announced(&inv)), want, "{args:?}");
            let rows = if want == "I64" {
                // every row of the run: an announced I64 promises all of them
                rows_of(&inv)
            } else {
                // a general run may be endless (`seq -- -inf -1`): read what it starts with
                read_rows(&inv, Some(8)).0
            };
            assert!(
                !rows.is_empty(),
                "{args:?}: these arguments print something"
            );
            for [n, _] in &rows {
                assert!(
                    matches!(n, Value::I64(_) | Value::F64(_)),
                    "{args:?}: n is a number, never text: {n:?}"
                );
                if want == "I64" {
                    assert!(matches!(n, Value::I64(_)), "{args:?}: promised I64: {n:?}");
                }
            }
        }
        // An endless sequence of integers: the announcement is `F64` (there is no LAST to
        // bound the run), and the rows follow it — even the values that would fit an `i64`,
        // because a column has one type. Read with a sink that stops: the sequence does not.
        for args in &[&["1", "inf"][..], &["1", "1", "inf"], &["0", "1", "inf"]] {
            let inv = invocation(args);
            assert_eq!(announced(&inv), LogicalType::F64, "{args:?}");
            let rows = rows_of_upto(&inv, 4);
            assert_eq!(rows.len(), 4, "{args:?}");
            for [n, line] in &rows {
                assert!(matches!(n, Value::F64(_)), "{args:?}: {n:?}");
                // the text is unaffected: an endless integer sequence still prints integers
                assert!(
                    String::from_utf8_lossy(line.as_bytes().unwrap())
                        .parse::<i64>()
                        .is_ok(),
                    "{args:?}: {line:?} is still an integer in text"
                );
            }
        }
        // and a run that crosses `i64::MAX` carries an f64 for **every** row, not a mix:
        // the exact digits stay in `line`, and one column has one type. (Before this round
        // the same run carried two integers and one real under an announced `F64` — the
        // drift the shared decision removes.)
        let rows = rows_of(&invocation(&["9223372036854775806", "9223372036854775808"]));
        assert_eq!(
            rows.iter()
                .map(|[n, _]| match n {
                    Value::I64(_) => "I64",
                    Value::F64(_) => "F64",
                    _ => "other",
                })
                .collect::<Vec<_>>(),
            ["F64", "F64", "F64"],
            "one type per column, the announced one"
        );
        assert_eq!(
            rows.iter()
                .map(|[_, line]| String::from_utf8_lossy(line.as_bytes().unwrap()).into_owned())
                .collect::<Vec<_>>(),
            [
                "9223372036854775806",
                "9223372036854775807",
                "9223372036854775808"
            ],
            "the text is still the exact digits (spec card §7.1)"
        );
    }

    /// The row route's answer to a field it cannot reserve. Actually running out of memory
    /// needs a process with a memory limit, and the golden harness has no such case field
    /// (`xtask`'s cases carry args, env, a timeout and a signal — no `rlimit`, and I did not
    /// add one), so this asserts the two halves the applet controls: that the question is
    /// asked where a `no` is still reportable (`spare`, and the builder in
    /// `numfmt::tests::a_field_that_cannot_be_reserved_is_an_answer_not_an_abort`), and that
    /// a `no` ends the rows and marks the run instead of aborting the process — which is what
    /// `Aborted (core dumped)`, status 134, was before.
    #[test]
    fn a_row_that_cannot_be_reserved_stops_the_rows_and_marks_the_run() {
        assert_eq!(spare(4096), Ok(()), "a row this process can hold");
        assert_eq!(
            spare(usize::MAX),
            Err(crate::numfmt::Exhausted),
            "a row it cannot: an answer, not an abort"
        );
        let mut io = StageIo::new(
            Box::new(std::io::empty()),
            Box::new(std::io::sink()),
            Box::new(std::io::sink()),
        );
        // `%.*f` with the largest precision the format type can hold: 2 GiB of zeros, which
        // is what the review's `-f %.2147483646f` asks for.
        let huge = crate::numfmt::FloatFmt {
            variant: crate::numfmt::Variant::Decimal,
            upper: false,
            force_decimal: false,
            width: 0,
            sign: crate::numfmt::Sign::None,
            align: crate::numfmt::Align::Left,
            precision: Some(usize::MAX),
        };
        let mut rows = RowsOut {
            out: io.out(),
            fmt: Fmt {
                render: Render::Default(huge),
                hex: crate::numfmt::HexCtx::new(),
                int_n: true,
            },
            exhausted: false,
        };
        assert_eq!(
            rows.value(&Num::Dec(crate::dec::Dec::one())),
            Flow::Stop,
            "the sequence ends at the row that does not fit"
        );
        assert!(rows.exhausted(), "and the run knows why");
    }

    /// The report: the reference's words, status 1, and nothing written to stdout by the
    /// report itself.
    #[test]
    fn the_row_that_does_not_fit_says_memory_exhausted() {
        let (out_buf, err_buf) = (Buf::default(), Buf::default());
        let mut io = StageIo::new(
            Box::new(std::io::empty()),
            Box::new(out_buf.clone()),
            Box::new(err_buf.clone()),
        );
        assert_eq!(memory_exhausted(&mut io).as_u8(), 1, "GNU's exit status");
        assert_eq!(err_buf.text(), "seq: memory exhausted\n");
        assert_eq!(out_buf.text(), "", "the report writes nothing to stdout");
    }

    /// A sink a test can read back, for the ports of a `StageIo` built by hand.
    #[derive(Clone, Default)]
    struct Buf(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

    impl std::io::Write for Buf {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl Buf {
        fn text(&self) -> String {
            String::from_utf8(self.0.lock().unwrap_or_else(|p| p.into_inner()).clone())
                .expect("utf-8")
        }
    }

    fn invocation(args: &[&str]) -> Invocation {
        match crate::args::parse(&crate::args::matches_for(args), &crate::args::ctx_for(args))
            .expect("parse")
        {
            SeqArgs::Seq(i) => *i,
            other => panic!("{args:?} → {other:?}"),
        }
    }

    /// The integer fast path must print exactly what the general path prints. Both sides
    /// are computed here; the values against GNU are in the golden and gnu-diff sets.
    #[test]
    fn the_fast_path_agrees_with_the_general_one() {
        for args in [
            vec!["1", "9"],
            vec!["1", "2", "9"],
            vec!["0", "3", "10"],
            vec!["0", "0"], // one row from a zero first: the case the fuzzer found
            vec!["0", "9"],
            vec!["99999", "100001"],
            vec!["18446744073709551616", "18446744073709551619"],
            vec!["1", "1000"],
            vec!["-w", "8", "11"],
            vec!["-w", "1", "2"],
            vec!["-s", ",", "1", "4"],
        ] {
            let fast = so(&args);
            let inv = invocation(&args);
            assert!(inv.fast_path().is_some(), "{args:?} should be fast");
            // the same sequence through the general path: the exact decimal values, the
            // same derived format (precision and `-w` width included)
            let fmt = inv.render();
            let mut general = Vec::new();
            for v in crate::upstream::seq::SeqValues::new(
                inv.numbers.first.number.clone(),
                inv.numbers.increment.number.clone(),
                inv.numbers.last.number.clone(),
            ) {
                if !general.is_empty() {
                    general.extend_from_slice(&inv.separator);
                }
                general.extend_from_slice(&fmt.value(&v));
            }
            if !general.is_empty() {
                general.push(b'\n');
            }
            assert_eq!(fast, general, "{args:?}");
        }
    }

    /// `-w` with a huge `-f`-less width and an endless sequence are still correct: the
    /// row stream is what ends, not the format.
    #[test]
    fn decimals_never_take_the_fast_path() {
        assert_eq!(so(&["0.1", "0.1", "0.4"]), b"0.1\n0.2\n0.3\n0.4\n");
        assert_eq!(so(&["-w", "0.5", "0.5", "1.5"]), b"0.5\n1.0\n1.5\n");
        assert_eq!(so(&["1", "1e-1", "1.3"]), b"1.0\n1.1\n1.2\n1.3\n");
    }

    /// A `-f` GNU's printf refuses is a write error with no output and no `Try` line;
    /// a `-f` GNU cannot compile is reported the same way (both recorded from GNU).
    #[test]
    fn the_two_format_failures_read_differently() {
        assert_eq!(
            fail(&["-f", "%d", "1", "2"]),
            (1, "seq: format ‘%d’ has unknown %d directive\n".to_string())
        );
        assert_eq!(
            fail(&["-f", "%.2147483648f", "1", "2"]),
            (
                1,
                "seq: write error: Value too large for defined data type\n".to_string()
            )
        );
    }

    /// `--help` and `--version` write to stdout and succeed; `-h` is not one of them.
    #[test]
    fn display_options_write_to_stdout() {
        eprintln!(
            "PROBE LLVM_PROFILE_FILE={:?}",
            std::env::var_os("LLVM_PROFILE_FILE")
        );
        for args in ["--help", "--version"] {
            let out = r(&[args]);
            assert_eq!(out.code, 0, "{args}");
            assert!(out.stderr.is_empty(), "{args}");
            assert!(
                String::from_utf8_lossy(&out.stdout).contains("seq"),
                "{args}"
            );
        }
        assert_eq!(r(&["-h"]).code, 1);
    }

    /// 2000 rows of the deepest hexadecimal operand through `%A`, out the text route: one
    /// `SeqText`, one [`crate::numfmt::HexCtx`], the values stepped on their limbs.
    ///
    /// This is the shape NOTES.md "Found while fuzzing" 8 records. The operand is ten
    /// characters and its exact value is eleven and a half thousand decimal digits, so a row
    /// may cost a pass over those digits and nothing more: folding them into binary limbs
    /// again per row is quadratic in them, and the endless form of this sequence never
    /// finished inside G9's five-second fuzz timeout.
    ///
    /// Like `numfmt::a_deep_scale_does_not_make_a_row_expensive`, the bound is a hang guard,
    /// not a benchmark: measured on the reference host at these same 2000 rows, 3.4 s in a debug build and
    /// 0.34 s in a release one, against 15 s debug for the fold this replaces. Four times the
    /// debug measurement, so a loaded machine does not fail it.
    ///
    /// That rule is stated for the build it is calibrated on, and this test is compiled two
    /// ways. Asked for on its own — plain debug, or `cargo llvm-cov`'s instrumented build —
    /// these 2000 rows take the same 3.9 s in either (measured: 3.88 s and 3.86 s). Run the
    /// way G3 runs it — the whole suite in parallel, inside the instrumented binary, on a
    /// machine the rest of the day is also using — the same code measures 15–18 s: four
    /// times its own bound, for a reason that has nothing to do with this applet. So the
    /// bound follows the run, at the *ratio* the guard is stated in rather than at the
    /// seconds: the fold it guards against costs 4.4× what the current code costs, in either
    /// build (NOTES.md "Found while fuzzing" 8: 15 s against 3.4 s for these rows), and four
    /// times the measurement separates that from the code as it is in both.
    #[test]
    fn a_hex_sequence_of_the_deepest_operand_stays_linear() {
        use std::time::Instant;
        let start = Instant::now();
        let out = so(&["-f", "%A", "0x8p-16382", "0x8p-16382", "0x7D0p-16379"]);
        let took = start.elapsed();
        let lines = String::from_utf8(out).expect("utf-8").lines().count();
        assert_eq!(lines, 2000, "the row count GNU agrees on");
        // set for the test process by cargo-llvm-cov, which is how G3 — and so CI's
        // `cargo xtask gate seq` — runs the unit tests
        let under_coverage = std::env::var_os("LLVM_PROFILE_FILE").is_some();
        let limit = if under_coverage { 60 } else { 15 };
        assert!(
            took < std::time::Duration::from_secs(limit),
            "{took:?}, bound {limit}s"
        );
    }
}
