//! The format loop: `print_formatted`, `print_direc` and `print_quoted` of GNU 9.4
//! `src/printf.c`, plus the format reuse of its `main`.
//!
//! Fresh code, line for line against the C (NOTES.md records the places where the detail
//! matters). Everything the C reports through `error()` comes back as an [`Event`], so the
//! caller decides how it is worded and where it goes.

use crate::flt;
use crate::numfmt::{self, Field, Spec};
use crate::spec::{self, FieldKind};
use crate::value::{self, Diag, Kind, Ld};
use gvnix_applet_api::prelude::*;

/// What a run produced beyond the bytes: the messages, in the order GNU prints them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// `printf: ‘x’: …` for an argument a numeric conversion could not take.
    Numeric { arg: Vec<u8>, kind: Diag },
    /// `printf: warning: x: character(s) following character constant have been ignored`
    CharConst { rest: Vec<u8> },
    /// `printf: %…: invalid conversion specification`
    InvalidSpec { direc: Vec<u8> },
    /// `printf: invalid field width: ‘x’` or `printf: invalid precision: ‘x’`
    InvalidField { which: &'static str, arg: Vec<u8> },
    /// `printf: missing hexadecimal number in escape`, `printf: invalid universal character
    /// name \ud9d0`: the text comes from the API's own `EscapeError` display, which is
    /// GNU's wording (coreutils 9.4 src/printf.c:268, 304-306).
    Escape { text: String },
    /// `printf: warning: ignoring excess arguments, starting with ‘x’`
    Excess { arg: Vec<u8> },
    /// `printf: write error` — the field was past glibc's limit, or the write failed.
    WriteError,
}

impl Event {
    /// Whether this message makes GNU exit 1. Only the two warnings do not: the character
    /// constant one (src/printf.c:191) and "ignoring excess arguments" (src/printf.c:719-722)
    /// both leave `exit_status` alone.
    pub fn fails(&self) -> bool {
        match self {
            Event::Numeric { .. } => true,
            Event::CharConst { .. } | Event::Excess { .. } => false,
            Event::InvalidSpec { .. }
            | Event::InvalidField { .. }
            | Event::Escape { .. }
            | Event::WriteError => true,
        }
    }

    /// The text of the message, without the `printf: ` prefix.
    pub fn text(&self) -> String {
        match self {
            Event::Numeric { arg, kind } => match kind {
                Diag::Range => format!(
                    "{}: {}",
                    crate::platform::quote_bytes(arg),
                    error_text(&erange())
                ),
                Diag::ExpectedNumeric => format!(
                    "{}: expected a numeric value",
                    crate::platform::quote_bytes(arg)
                ),
                Diag::NotConverted => {
                    format!(
                        "{}: value not completely converted",
                        crate::platform::quote_bytes(arg)
                    )
                }
            },
            // Both of these echo bytes the reference echoes with `%s` / `%.*s` straight out
            // of argv, which is why the text they carry is the argument's own bytes. The
            // message pipeline is text (04 §5), so a byte that is not a character of the
            // locale shows up as a substitution; `cargo xtask` refuses a non-UTF-8 argv, so
            // no reference case can reach it.
            // lint: allow(lossy) echoing argv inside a message; see applets/printf/NOTES.md
            Event::CharConst { rest } => format!(
                "warning: {}: character(s) following character constant have been ignored",
                String::from_utf8_lossy(rest)
            ),
            // lint: allow(lossy) echoing a directive's bytes inside a message; NOTES.md
            Event::InvalidSpec { direc } => format!(
                "{}: invalid conversion specification",
                String::from_utf8_lossy(direc)
            ),
            Event::InvalidField { which, arg } => {
                format!("invalid {which}: {}", crate::platform::quote_bytes(arg))
            }
            Event::Escape { text } => text.clone(),
            Event::Excess { arg } => format!(
                "warning: ignoring excess arguments, starting with {}",
                crate::platform::quote_bytes(arg)
            ),
            Event::WriteError => "write error".to_string(),
        }
    }
}

/// `errno` as glibc sets it for an out-of-range numeric conversion.
fn erange() -> std::io::Error {
    std::io::Error::from_raw_os_error(crate::platform::ERANGE)
}

/// The one environment fact that changes what GNU prints here. `run` builds this from
/// `RunCtx::env`; nothing else in here looks outside its arguments. (The locale is not one
/// of them: gvnix reads no locale — approved deviation 3, NOTES.md — so a character constant
/// always decodes as UTF-8.)
#[derive(Clone, Copy, Debug, Default)]
pub struct Env {
    /// `POSIXLY_CORRECT` is set: the "character(s) following character constant" warning is
    /// suppressed (coreutils 9.4 src/printf.c:191).
    pub posixly_correct: bool,
}

/// What a run asks of its caller, in the order GNU does it: emit output bytes, or report a
/// message *at the moment it happens*.
///
/// The second half is not a detail. glibc's `error()` flushes stdout and then writes to
/// stderr (`stage.rs:275` `err_record` copies the same two steps for the core's own
/// errors), so on a terminal or a merged `2>&1` pipe every message follows the output that
/// came before it. Collecting the messages and writing them once the format is done puts
/// them all at the start of that stream instead.
pub enum Sink<'a> {
    /// Output bytes. The callback returns false once the output is broken.
    Bytes(&'a [u8]),
    /// A message, reported where it belongs in the byte stream. Its return is not used.
    Message(&'a Event),
}

/// The sink plus the messages so far: they are reported as they happen *and* kept, because
/// the exit status is what the whole run decided, not any one message (see [`Outcome`]).
pub struct Out<'a> {
    sink: &'a mut dyn FnMut(Sink<'_>) -> bool,
    events: &'a mut Vec<Event>,
}

impl Out<'_> {
    fn bytes(&mut self, b: &[u8]) -> bool {
        (self.sink)(Sink::Bytes(b))
    }

    /// Report the message now, then keep it for the status.
    fn say(&mut self, e: Event) {
        (self.sink)(Sink::Message(&e));
        self.events.push(e);
    }
}

/// Runs the program: the format, then the same format again for as long as a pass used an
/// argument (GNU's `do … while (args_used > 0 && argc > 0)`).
///
/// `sink` receives the output bytes as they are produced and returns false once the output
/// is broken; the first false ends the run, as `outc` does.
pub fn run(
    format: &[u8],
    args: &[Vec<u8>],
    env: Env,
    sink: &mut dyn FnMut(Sink<'_>) -> bool,
) -> Outcome {
    let mut events = Vec::new();
    let mut argv = 0usize;
    let mut argc = args.len();
    let mut stopped = false;
    let mut ended = Ended::Normal;
    let mut wide = false;
    {
        let o = &mut Out {
            sink,
            events: &mut events,
        };
        loop {
            let p = pass(format, &args[argv..], env, o, &mut wide);
            if p.stop {
                // a fatal directive, a broken write or a `\c`: GNU leaves that function and
                // never reaches the excess-arguments check in `main`
                stopped = true;
                ended = if p.at_c { Ended::Stop } else { Ended::Normal };
                break;
            }
            argc -= p.used;
            argv += p.used;
            if p.used == 0 || argc == 0 {
                break;
            }
        }
        if argc > 0 && !stopped {
            o.say(Event::Excess {
                arg: args[argv].clone(),
            });
        }
        // A field over glibc's limit leaves the stream's error flag set, which `close_stdout`
        // reports once at exit — after every other message — and exits 1 even through a `\c`
        // (measured: `printf 'a%2147483646db\n' 1 2` writes "ab\nab\n" and reports
        // `write error` once). A real failed write already reported it.
        if wide && !o.events.iter().any(|e| matches!(e, Event::WriteError)) {
            o.say(Event::WriteError);
        }
    }
    Outcome { events, ended }
}

/// How the run ended, which is what decides whether the messages decide the status.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    /// The format ran out, or a fatal directive or a broken output stopped it: `main`
    /// falls through and exits 1 if anything was reported.
    Normal,
    /// A `\c`. `print_esc_char`'s `'c'` case is `exit (EXIT_SUCCESS)`
    /// (src/printf.c:220-222), so the diagnostics printed before it never reach the
    /// status; the only thing that can still set one is a failed write, which
    /// `close_stdout` reports at exit (src/printf.c:672).
    Stop,
}

/// What a run produced: its messages, and how it ended.
pub struct Outcome {
    pub events: Vec<Event>,
    pub ended: Ended,
}

impl Outcome {
    /// Whether any message sets the exit status, given how the run ended.
    pub fn failed(&self) -> bool {
        self.events
            .iter()
            .any(|e| e.fails() && (self.ended != Ended::Stop || matches!(e, Event::WriteError)))
    }
}

/// One pass over the format string.
struct Pass {
    used: usize,
    /// Ends the whole run: a fatal error, a broken output, or a `\c`.
    stop: bool,
    /// The run ended at a `\c` (see `Ended::Stop`).
    at_c: bool,
}

fn pass(format: &[u8], args: &[Vec<u8>], env: Env, o: &mut Out, wide: &mut bool) -> Pass {
    let mut used = 0usize;
    let mut f = 0usize;
    let dec = EscapeDecoder::printf();
    while f < format.len() {
        let c = format[f];
        if c != b'%' {
            // A literal stretch, up to the next `%` or the end: GNU emits it byte by
            // byte, resolving each `\` escape as it goes.
            let mut end = f;
            while end < format.len() && format[end] != b'%' {
                end += 1;
            }
            let seg = dec.decode(&format[f..end]);
            if !seg.bytes.is_empty() && !o.bytes(&seg.bytes) {
                return fail(o, Event::WriteError);
            }
            if let Some(err) = seg.error {
                o.say(Event::Escape {
                    text: err.to_string(),
                });
                return Pass {
                    used,
                    stop: true,
                    at_c: false,
                };
            }
            if seg.stop {
                // `\c`: GNU prints nothing further and exits 0.
                return Pass {
                    used,
                    stop: true,
                    at_c: true,
                };
            }
            f = end;
            continue;
        }
        f += 1;
        // A `%` at the end of the format is a directive with no conversion character:
        // GNU's `ok['\\0']` is 0, and it reports `%: invalid conversion specification`.
        match format.get(f).copied().unwrap_or(0) {
            b'%' => {
                if !o.bytes(b"%") {
                    return fail(o, Event::WriteError);
                }
                f += 1;
                continue;
            }
            b'b' | b'q' => {
                // Taken before the flags, so any flag makes these invalid (`%7b` reaches
                // the table below as the conversion `b`, which is not in it).
                let quoted = format[f] == b'q';
                f += 1;
                if used >= args.len() {
                    continue; // GNU: `if (argc > 0)` — with no argument, nothing is printed
                }
                let arg = args[used].clone();
                used += 1;
                let out = if quoted {
                    crate::quoting::shell_quoted(&arg)
                } else {
                    let d = EscapeDecoder::printf_b().decode(&arg);
                    // An escape error in the *argument* is as fatal as one in the format:
                    // `%b` runs the argument through `print_esc_string` (src/printf.c:518,
                    // 322-328), which reaches `print_esc` — and that reports through
                    // `error (EXIT_FAILURE, 0, …)`: at 268 for `\x` with no digits, at 295
                    // for a short `\u`/`\U`, at 302 for a surrogate. The bytes decoded so far
                    // have already gone out through `putchar`, and the process ends there: no
                    // further format, no excess-arguments warning.
                    if let Some(err) = d.error {
                        let b = d.bytes;
                        if !b.is_empty() && !o.bytes(&b) {
                            return fail(o, Event::WriteError);
                        }
                        o.say(Event::Escape {
                            text: err.to_string(),
                        });
                        return Pass {
                            used,
                            stop: true,
                            at_c: false,
                        };
                    }
                    if d.stop {
                        let b = d.bytes;
                        if !b.is_empty() && !o.bytes(&b) {
                            return fail(o, Event::WriteError);
                        }
                        return Pass {
                            used,
                            stop: true,
                            at_c: true,
                        };
                    }
                    d.bytes
                };
                if !out.is_empty() && !o.bytes(&out) {
                    return fail(o, Event::WriteError);
                }
                continue;
            }
            _ => {}
        }
        // A conversion specification.
        let raw = spec::scan(format, f);
        // `*` takes its value from the next argument, converted as an integer first — and
        // that conversion reports its own diagnostics before the range check does. The
        // reference scans the whole specification before it consults `ok[]`
        // (src/printf.c:542-631, then the `ok[]` test at 636-639), so an invalid directive consumes and
        // reports the arguments its `*` named: `%*z x` gives the argument's own report,
        // then `%*z: invalid conversion specification`.
        let mut resolved: [Option<i64>; 2] = [None, None];
        for (slot, want) in [
            (0usize, raw.width.as_ref()),
            (1usize, raw.precision.as_ref()),
        ] {
            if want.map(FieldKind::kind) != Some(FieldKind::Star) {
                continue;
            }
            // With no argument left the field is 0 and nothing is consumed, converted or
            // reported (`else field_width = 0;`, src/printf.c:580-581) — the `*` only takes an
            // argument when there is one, which is also what keeps the run's argument count
            // from going negative.
            let arg: &[u8] = match args.get(used) {
                Some(s) => s.as_slice(),
                None => {
                    resolved[slot] = Some(0);
                    continue;
                }
            };
            let got = take_int(arg, Kind::Signed, env, o);
            used += 1;
            let v = got.value.signed64();
            // GNU's own range check, which differs by field: a width must fit an `int`,
            // while a negative precision is legal and means "no precision" (src/printf.c:
            // 566-572, 588-597).
            let bad = if slot == 0 {
                v < i64::from(i32::MIN) || v > i64::from(i32::MAX)
            } else {
                v > i64::from(i32::MAX)
            };
            if bad {
                o.say(Event::InvalidField {
                    which: if slot == 0 {
                        "field width"
                    } else {
                        "precision"
                    },
                    arg: arg.to_vec(),
                });
                return Pass {
                    used,
                    stop: true,
                    at_c: false,
                };
            }
            resolved[slot] = Some(v);
        }
        if !spec::allowed(raw.have_precision, raw.flags, raw.conv) {
            o.say(Event::InvalidSpec {
                direc: raw.text.clone(),
            });
            return Pass {
                used,
                stop: true,
                at_c: false,
            };
        }
        let sp = Spec::resolve(&raw, resolved[0], resolved[1]);
        f = raw.end;
        // Every conversion takes an argument, defaulting to the empty string — GNU's
        // `(argc <= 0 ? "" : (argc--, *argv++))`.
        let arg: &[u8] = match args.get(used) {
            Some(s) => {
                used += 1;
                s.as_slice()
            }
            None => b"",
        };
        let field = match sp.conv {
            b'd' | b'i' | b'o' | b'u' | b'x' | b'X' => {
                let k = if matches!(sp.conv, b'd' | b'i') {
                    Kind::Signed
                } else {
                    Kind::Unsigned
                };
                let n = take_int(arg, k, env, o);
                numfmt::render_int(&sp, n.value)
            }
            b'f' | b'F' | b'e' | b'E' | b'g' | b'G' | b'a' | b'A' => {
                let n = take_float(arg, env, o);
                flt::render(&sp, n.value)
            }
            b'c' => Field::bytes(vec![arg.first().copied().unwrap_or(b'\0')]),
            b's' => numfmt::render_bytes(&sp, arg),
            _ => {
                o.say(Event::InvalidSpec {
                    direc: raw.text.clone(),
                });
                return Pass {
                    used,
                    stop: true,
                    at_c: false,
                };
            }
        };
        match emit(o, &sp, &field) {
            Emitted::WriteFailed => return fail(o, Event::WriteError),
            // the field is dropped and the run goes on; the report comes at the end, as
            // `close_stdout` would make it
            Emitted::TooWide => *wide = true,
            Emitted::Done => {}
        }
    }
    Pass {
        used,
        stop: false,
        at_c: false,
    }
}

fn fail(o: &mut Out, e: Event) -> Pass {
    o.say(e);
    Pass {
        used: 0,
        stop: true,
        at_c: false,
    }
}

/// Writes a field with its width. Returns false when the field is past the size glibc
/// will produce, which GNU reports as a write error.
/// What writing a field produced. `TooWide` is not a broken output: glibc refuses to build
/// a single field over `MAX_FIELD`, marks the stream's error flag, and carries on with the
/// rest of the format (see `run`).
enum Emitted {
    Done,
    TooWide,
    WriteFailed,
}

fn emit(o: &mut Out, sp: &Spec, f: &Field) -> Emitted {
    // glibc refuses a single field over `MAX_FIELD`, and it computes the padding in
    // `int` arithmetic first (see `Spec::pad`): no padding at all, or a wrapped
    // negative, is not a refusal.
    if f.len > numfmt::MAX_FIELD {
        return Emitted::TooWide;
    }
    let pad = sp.pad(f.len);
    if pad > 0 && f.len + pad as u64 > numfmt::MAX_FIELD {
        return Emitted::TooWide;
    }
    let pad = pad.max(0) as u64;
    let left = sp.flags.minus || sp.width < 0;
    let zero = sp.zero_pad() && !f.no_zero_pad;
    // glibc puts the sign and prefix after space padding but before zero padding
    // (`%5d` of -3 is "   -3", `%05d` is "-0003").
    if !left && !zero && !repeat(o, b' ', pad) {
        return Emitted::WriteFailed;
    }
    if !o.bytes(&f.head) {
        return Emitted::WriteFailed;
    }
    if !left && zero && !repeat(o, b'0', pad) {
        return Emitted::WriteFailed;
    }
    for p in &f.body {
        match p {
            numfmt::Piece::Bytes(b) => {
                if !o.bytes(b) {
                    return Emitted::WriteFailed;
                }
            }
            numfmt::Piece::Repeat(c, n) => {
                if !repeat(o, *c, *n) {
                    return Emitted::WriteFailed;
                }
            }
        }
    }
    if left && !repeat(o, b' ', pad) {
        return Emitted::WriteFailed;
    }
    Emitted::Done
}

/// A run of one byte, chunked so a two gigabyte field costs nothing extra.
fn repeat(o: &mut Out, c: u8, n: u64) -> bool {
    const CHUNK: usize = 8192;
    let buf = [c; CHUNK];
    let mut rest = n;
    while rest > 0 {
        let step = rest.min(CHUNK as u64) as usize;
        if !o.bytes(&buf[..step]) {
            return false;
        }
        rest -= step as u64;
    }
    true
}

/// The numeric conversions, recording what GNU would say about the argument. A character
/// constant is part of those conversions (coreutils 9.4 src/printf.c:161-201), including
/// the warning about what follows it, which `POSIXLY_CORRECT` suppresses.
fn take_int(arg: &[u8], kind: Kind, env: Env, o: &mut Out) -> value::Num<value::IntValue> {
    let n = value::parse_int(arg, kind);
    note(&n, arg, env, o);
    n
}

fn take_float(arg: &[u8], env: Env, o: &mut Out) -> value::Num<Ld> {
    let n = value::parse_float(arg);
    note(&n, arg, env, o);
    n
}

fn note(n: &value::Num<impl Copy>, arg: &[u8], env: Env, o: &mut Out) {
    if let Some(rest) = &n.char_rest {
        if !env.posixly_correct {
            o.say(Event::CharConst { rest: rest.clone() });
        }
    } else if let Some(d) = n.diag(arg) {
        o.say(Event::Numeric {
            arg: arg.to_vec(),
            kind: d,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msgs(format: &[u8], args: Vec<Vec<u8>>) -> Vec<String> {
        run(format, &args, Env::default(), &mut |_| true)
            .events
            .iter()
            .map(|e| e.text())
            .collect::<Vec<_>>()
    }

    /// coreutils reports the offending argument through `quote (s)` (src/printf.c:148),
    /// which is quotearg's shell style: a byte that is not part of the locale's characters
    /// becomes an octal escape, and the argument is not dropped or replaced. The reference
    /// harness refuses a non-UTF-8 argv ("xtask cases are UTF-8 text"), so this is pinned
    /// in process. Only the escape is asserted: the quotation marks are the locale's.
    #[test]
    fn an_undecodable_argument_is_quoted_as_its_bytes() {
        let m = msgs(b"%d", vec![vec![0xffu8]]);
        assert_eq!(m.len(), 1);
        assert!(m[0].contains(r"\377"), "{}", m[0]);
        assert!(!m[0].contains("<invalid>"), "{}", m[0]);
    }

    /// `verify_numeric`'s three reports, in the reference's order (src/printf.c:146-157).
    #[test]
    fn the_numeric_reports_and_their_order() {
        // The quotation marks and strerror's case belong to the locale and the C library,
        // so the golden cases (`printf-err-*`) are what pin those byte for byte; what is
        // ours is which report is chosen, with which argument, and in what order.
        let one = |arg: &[u8]| msgs(b"%d", vec![arg.to_vec()]);
        assert_eq!(one(b"99999999999999999999").len(), 1);
        assert!(one(b"99999999999999999999")[0].contains("range"));
        assert!(one(b"xy")[0].ends_with("expected a numeric value"));
        // no `warning:` prefix here, unlike the character-constant report below: the
        // reference passes this one to `error (0, 0, …)` without it (src/printf.c:156)
        assert!(one(b"12abc")[0].ends_with("value not completely converted"));
        // a format that is reused for every argument is not an error ...
        assert_eq!(
            msgs(b"%d", vec![b"1".to_vec(), b"2".to_vec()]),
            Vec::<String>::new()
        );
        // ... and what is left over when a pass uses nothing is
        assert!(msgs(b"x", vec![b"1".to_vec()])[0].contains("ignoring excess arguments"));
        // and the report is for the argument that failed, not the next one
        assert!(msgs(b"%d%d", vec![b"1".to_vec(), b"q".to_vec()])[0].contains('q'));
    }

    /// What one merged stream (`2>&1`, or a terminal) would show: the output bytes with each
    /// message inserted where it was reported. glibc's `error()` flushes stdout first, so a
    /// message follows the output that came before it, and `run.rs` replays exactly this
    /// sequence onto the two ports. Both harnesses compare stdout and stderr separately, so the
    /// order can only be pinned here; every expectation is the reference's merged bytes.
    fn merged(format: &[u8], args: Vec<Vec<u8>>) -> Vec<u8> {
        let mut out = Vec::new();
        run(format, &args, Env::default(), &mut |s| {
            match s {
                Sink::Bytes(b) => out.extend_from_slice(b),
                Sink::Message(e) => {
                    out.extend_from_slice(format!("printf: {}\n", e.text()).as_bytes())
                }
            }
            true
        });
        out
    }

    /// r2 part A (Claude's second round): an escape error in a `%b` ARGUMENT is fatal, exactly
    /// as one in the format. `%b` runs the argument through `print_esc_string`
    /// (src/printf.c:518, 322-328), which calls `print_esc` — and that reports through
    /// `error (EXIT_FAILURE, 0, …)`: :268 for a `\x` with no hex digits, :295 for a `\u`/`\U`
    /// that is too short, :302 for a surrogate. What was decoded before the error is printed;
    /// nothing after it is, and the process ends: no format reuse, no excess-arguments
    /// warning. Before the fix we dropped the error, printed the rest and exited 0.
    /// Expectations from `cargo xtask gnu-run printf -- FMT ARGS`.
    #[test]
    fn an_escape_error_in_a_b_argument_ends_the_run() {
        for (fmt, args, want_bytes, want_msgs) in [
            (
                "%b|\\n".as_bytes(),
                vec!["\\x".as_bytes()],
                "",
                vec!["missing hexadecimal number in escape"],
            ),
            (
                "A%bB".as_bytes(),
                vec!["\\x".as_bytes(), "ok".as_bytes()],
                "A",
                vec!["missing hexadecimal number in escape"],
            ),
            (
                "%b|\\n".as_bytes(),
                vec!["\\xg".as_bytes()],
                "",
                vec!["missing hexadecimal number in escape"],
            ),
            (
                "%b|\\n".as_bytes(),
                vec!["\\u".as_bytes()],
                "",
                vec!["missing hexadecimal number in escape"],
            ),
            (
                "%b|\\n".as_bytes(),
                vec!["\\u12".as_bytes()],
                "",
                vec!["missing hexadecimal number in escape"],
            ),
            (
                "%b|\\n".as_bytes(),
                vec!["\\u00".as_bytes()],
                "",
                vec!["missing hexadecimal number in escape"],
            ),
            (
                "%b|\\n".as_bytes(),
                vec!["\\U".as_bytes()],
                "",
                vec!["missing hexadecimal number in escape"],
            ),
            (
                "%b|\\n".as_bytes(),
                vec!["\\U1234".as_bytes()],
                "",
                vec!["missing hexadecimal number in escape"],
            ),
            (
                "%b|\\n".as_bytes(),
                vec!["\\U0000004".as_bytes()],
                "",
                vec!["missing hexadecimal number in escape"],
            ),
            (
                "%b|\\n".as_bytes(),
                vec!["\\ud800".as_bytes()],
                "",
                vec!["invalid universal character name \\ud800"],
            ),
            (
                "%b|\\n".as_bytes(),
                vec!["\\uDFFF".as_bytes()],
                "",
                vec!["invalid universal character name \\udfff"],
            ),
            (
                "%b|\\n".as_bytes(),
                vec!["\\U0000D800".as_bytes()],
                "",
                vec!["invalid universal character name \\U0000d800"],
            ),
            // the byte decoded before the error is printed; the rest of the format is not
            (
                "%b|\\n".as_bytes(),
                vec!["\\x41\\x".as_bytes()],
                "A",
                vec!["missing hexadecimal number in escape"],
            ),
            (
                "%b%s".as_bytes(),
                vec!["\\x".as_bytes(), "y".as_bytes()],
                "",
                vec!["missing hexadecimal number in escape"],
            ),
            (
                "%s%b".as_bytes(),
                vec!["y".as_bytes(), "\\x".as_bytes()],
                "y",
                vec!["missing hexadecimal number in escape"],
            ),
            // both reports, in order: the numeric one does not end the run, the escape one does
            (
                "%d%b".as_bytes(),
                vec!["x".as_bytes(), "\\x".as_bytes()],
                "0",
                vec![
                    "‘x’: expected a numeric value",
                    "missing hexadecimal number in escape",
                ],
            ),
        ] {
            let a: Vec<Vec<u8>> = args.iter().map(|s| s.to_vec()).collect();
            let (bytes, got) = both(fmt, a);
            assert_eq!(
                String::from_utf8_lossy(&bytes),
                want_bytes,
                "{fmt:?} {args:?}"
            );
            assert_eq!(got, want_msgs, "{fmt:?} {args:?}");
        }
    }

    /// r2 part B: each message comes after the output that preceded it. These are the merged
    /// `2>&1` bytes of the reference, one per row of the review's r2.txt.
    #[test]
    fn the_order_a_merged_stream_would_show() {
        for (fmt, args, want) in [
            (
                "%d\\n".as_bytes(),
                vec!["1".as_bytes(), "x".as_bytes(), "2".as_bytes()],
                "1\nprintf: ‘x’: expected a numeric value\n0\n2\n",
            ),
            (
                "%d\\n".as_bytes(),
                vec!["1".as_bytes(), "2".as_bytes(), "x".as_bytes()],
                "1\n2\nprintf: ‘x’: expected a numeric value\n0\n",
            ),
            (
                "%s\\n%d\\n".as_bytes(),
                vec!["a".as_bytes(), "x".as_bytes()],
                "a\nprintf: ‘x’: expected a numeric value\n0\n",
            ),
            (
                "%La\\n".as_bytes(),
                vec!["1".as_bytes(), "4e-4950".as_bytes(), "2".as_bytes()],
                "0x8p-3\nprintf: ‘4e-4950’: Numerical result out of range\n\
                 0x0.00000000000000bp-16385\n0x8p-2\n",
            ),
            (
                "a\\n\\x".as_bytes(),
                vec![],
                "a\nprintf: missing hexadecimal number in escape\n",
            ),
            (
                "a\\n%b\\n".as_bytes(),
                vec!["\\x".as_bytes()],
                "a\nprintf: missing hexadecimal number in escape\n",
            ),
            (
                "%s\\n%*d\\n".as_bytes(),
                vec!["a".as_bytes(), "x".as_bytes(), "1".as_bytes()],
                "a\nprintf: ‘x’: expected a numeric value\n1\n",
            ),
            (
                "%s\\n%Q".as_bytes(),
                vec!["a".as_bytes()],
                "a\nprintf: %Q: invalid conversion specification\n",
            ),
            (
                "%d %d\\n".as_bytes(),
                vec![
                    "1".as_bytes(),
                    "x".as_bytes(),
                    "2".as_bytes(),
                    "y".as_bytes(),
                    "3".as_bytes(),
                ],
                "1 printf: ‘x’: expected a numeric value\n0\n\
                 2 printf: ‘y’: expected a numeric value\n0\n3 0\n",
            ),
        ] {
            let a: Vec<Vec<u8>> = args.iter().map(|s| s.to_vec()).collect();
            assert_eq!(String::from_utf8_lossy(&merged(fmt, a)), want, "{fmt:?}");
        }
    }

    /// Both what a run wrote and what it reported, for the two-part expectations below.
    fn both(format: &[u8], args: Vec<Vec<u8>>) -> (Vec<u8>, Vec<String>) {
        let mut bytes = Vec::new();
        let o = run(format, &args, Env::default(), &mut |s| match s {
            Sink::Bytes(b) => {
                bytes.extend_from_slice(b);
                true
            }
            Sink::Message(_) => true,
        });
        (bytes, o.events.iter().map(|e| e.text()).collect::<Vec<_>>())
    }

    /// A field over glibc's `MAX_FIELD` is not a broken output: that one directive
    /// produces nothing, the run carries on (format reuse included), and `close_stdout`
    /// reports it once at the end — which is also why it exits 1 through a `\c`.
    #[test]
    fn a_field_over_the_limit_is_dropped_and_reported_at_exit() {
        let (bytes, msgs) = both(b"a%2147483646db\n", vec![b"1".to_vec(), b"2".to_vec()]);
        assert_eq!(bytes, b"ab\nab\n");
        assert_eq!(msgs, vec!["write error".to_string()]);
        // the argument is still consumed, and a report about it comes first
        let (bytes, msgs) = both(b"%2147483646d", vec![b"xyz".to_vec()]);
        assert_eq!(bytes, b"");
        assert_eq!(msgs.len(), 2, "{msgs:?}");
        assert!(msgs[0].contains("expected a numeric value"), "{msgs:?}");
        assert_eq!(msgs[1], "write error");
        // a `*` width reaches the same limit, and two dropped fields report once
        let (bytes, msgs) = both(b"a%*db\n", vec![b"2147483646".to_vec(), b"1".to_vec()]);
        assert_eq!(bytes, b"ab\n");
        assert_eq!(msgs, vec!["write error".to_string()]);
        let (_, msgs) = both(
            b"%2147483646d %2147483646d\n",
            vec![b"1".to_vec(), b"2".to_vec()],
        );
        assert_eq!(msgs, vec!["write error".to_string()]);
        // a precision over the limit is the same refusal
        let (bytes, msgs) = both(b"%.2147483646f", vec![b"0".to_vec()]);
        assert_eq!(bytes, b"");
        assert_eq!(msgs, vec!["write error".to_string()]);
        // and one byte below it, nothing is refused: the whole field is written. Counted,
        // not kept: 2 GiB in one Vec is over the test-runner's 2 GB cap (docs/06).
        let mut n = 0usize;
        let o = run(
            b"%2147483645d",
            &[b"1".to_vec()],
            Env::default(),
            &mut |s| {
                if let Sink::Bytes(b) = s {
                    n += b.len();
                }
                true
            },
        );
        assert_eq!(n, 2147483645);
        assert_eq!(
            o.events.iter().map(|e| e.text()).collect::<Vec<_>>(),
            Vec::<String>::new()
        );
    }

    /// `print_esc_char`'s `'c'` case is `exit (EXIT_SUCCESS)` (src/printf.c:220-222): the
    /// program leaves `main` through that call, so a diagnostic printed before it never
    /// reaches the status. A failed write still does, because `close_stdout` runs at exit
    /// (src/printf.c:672).
    #[test]
    fn a_c_stop_leaves_the_status_to_the_output() {
        let o = run(b"%d\\c", &[b"x".to_vec()], Env::default(), &mut |_| true);
        assert_eq!(o.ended, Ended::Stop);
        assert_eq!(o.events.len(), 1, "the numeric report is still printed");
        assert!(!o.failed(), "exit 0");

        // the same run with a broken output exits 1
        let o = run(
            b"%d\\c",
            &[b"x".to_vec()],
            Env::default(),
            &mut |s| match s {
                Sink::Bytes(b) => b.is_empty(),
                Sink::Message(_) => true,
            },
        );
        assert!(o.failed(), "a failed write is reported at exit");

        // a `%b` argument's `\c` is the same exit, and without any `\c` the same
        // diagnostic leaves status 1
        let o = run(
            b"%d%b",
            &[b"x".to_vec(), b"y\\c".to_vec()],
            Env::default(),
            &mut |_| true,
        );
        assert_eq!(o.ended, Ended::Stop);
        assert!(!o.failed());
        assert!(run(b"%d", &[b"x".to_vec()], Env::default(), &mut |_| true).failed());
    }

    /// The reference scans flags, width and precision before it consults `ok[]`, so the
    /// argument a `*` names is converted and reported first, and only then does the
    /// directive get called invalid (src/printf.c:542-631, then :636-639).
    #[test]
    fn an_invalid_directive_still_reads_its_stars() {
        let m = msgs(b"%*z", vec![b"x".to_vec()]);
        assert_eq!(m.len(), 2, "{m:?}");
        assert!(
            m[0].contains("x") && m[0].contains("expected a numeric value"),
            "{m:?}"
        );
        assert_eq!(m[1], "%*z: invalid conversion specification");

        // a `*` out of range stops the run before any invalid-spec report
        let m = msgs(b"%*z", vec![b"99999999999999999999".to_vec()]);
        assert_eq!(m.len(), 2, "{m:?}");
        assert!(m[0].contains("out of range"), "{m:?}");
        assert!(m[1].contains("invalid field width"), "{m:?}");
        assert!(m[1].contains("99999999999999999999"), "{m:?}");

        // both stars are read
        let m = msgs(b"%*.*b", vec![b"x".to_vec(), b"y".to_vec()]);
        assert_eq!(m.len(), 3, "{m:?}");
        assert_eq!(m[2], "%*.*b: invalid conversion specification");

        // a fixed precision is not a star, so nothing reads the argument
        assert_eq!(
            msgs(b"%.2*z", vec![b"abc".to_vec()]),
            vec!["%.2*: invalid conversion specification".to_string()]
        );
    }

    #[test]
    fn a_star_with_no_argument_left_uses_none() {
        assert_eq!(msgs(b"%*a*a", vec![]), Vec::<String>::new());
        let mut out = Vec::new();
        run(b"%*d|%*d|", &[], Env::default(), &mut |s| match s {
            Sink::Bytes(b) => {
                out.extend_from_slice(b);
                true
            }
            Sink::Message(_) => true,
        });
        assert_eq!(String::from_utf8(out).unwrap(), "0|0|");
        // with an argument the `*` does take it: width 5, then no value left
        let mut out = Vec::new();
        run(
            b"%*d|",
            &[b"5".to_vec()],
            Env::default(),
            &mut |s| match s {
                Sink::Bytes(b) => {
                    out.extend_from_slice(b);
                    true
                }
                Sink::Message(_) => true,
            },
        );
        assert_eq!(String::from_utf8(out).unwrap(), "    0|");
    }
}
