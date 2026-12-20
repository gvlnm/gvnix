use gvnix_applet_api::prelude::*;
use std::io;

use crate::num::Num;
use crate::numfmt::{FloatFmt, FmtError, ParsedFormat};
use crate::upstream::number::PreciseNumber;
use crate::upstream::numberparse::ParseNumberError;
use crate::upstream::seq::FastInt;

// In-scope flags (spec card §2), all of them:
//
//   LAST / FIRST LAST / FIRST INCREMENT LAST   operands: integers, decimals, exponents
//   -f, --format=FORMAT                        printf-style float format
//   -s, --separator=STRING                     separator (default newline)
//   -w, --equal-width                          pad with leading zeros
//
// upstream: src/uu/seq/src/seq.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`uu_app`),
// adapted (08 §1.1 approach 3): GNU's own help text instead of `uucore::translate!`, the
// long options in GNU's `longopts` order (format, separator, equal-width, help, version) so
// that any ambiguity wording would match glibc, no `-t/--terminator` (not a GNU coreutils
// 9.4 option — it is a uutils extension, out of scope per spec card §2/§3), `--help`/
// `--version` as long-only flags because GNU rejects `-h`/`-V`, and the value-taking
// options declared with `num_args(0..=1)` so that a missing value reaches `parse()`, which
// reports glibc's message (see the note on the getopt table below).
//
// Kept from upstream: `trailing_var_arg(true)`, `infer_long_args(true)`, the
// `allow_hyphen_values` operand list (GNU reads `seq -5` as one operand).

/// GNU's optstring is `"+:f:s:t:w"`: the leading `+` means option parsing stops at the
/// first operand (`seq 1 2 3 -w` has four operands), and the `:` means errors are reported
/// by the caller, in glibc's wording.
mod options {
    pub const FORMAT: &str = "format";
    pub const SEPARATOR: &str = "separator";
    pub const EQUAL_WIDTH: &str = "equal-width";
    pub const HELP: &str = "help";
    pub const VERSION: &str = "version";
    pub const NUMBERS: &str = "numbers";
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

/// What the arguments ask for. The three cases are what GNU's `main` ends in, in the order
/// its checks run: print the usage and stop, reject the operand count, reject the format
/// string, or print a sequence.
#[derive(Clone, Debug)]
pub enum SeqArgs {
    /// `--help` / `--version`: printed, exit 0, nothing else is looked at.
    Display(Display),
    /// `-f FORMAT` is not a valid printf format. GNU reports this *without* the
    /// `Try 'seq --help'` line, which the core adds to every `UsageError` — so it is
    /// reported by `run()` through the error port instead, and the operands are never
    /// parsed (which is GNU's order: `-f '' x` reports the format).
    BadFormat { format: Vec<u8>, error: FmtError },
    /// A sequence to print. Boxed: the arguments are cloned into every plan, and the
    /// format machinery inside is bigger than the rest of the enum.
    Seq(Box<Invocation>),
}

/// A valid operand triple: FIRST, INCREMENT, LAST, each with the digit counts its spelling
/// carries (they decide the default precision and `-w`'s width, spec card §7.2).
#[derive(Clone, Debug)]
pub struct Numbers {
    pub first: PreciseNumber,
    pub increment: PreciseNumber,
    pub last: PreciseNumber,
}

/// The whole invocation: which values, and how to write them.
#[derive(Clone, Debug)]
pub struct Invocation {
    pub numbers: Numbers,
    /// The separator between numbers (`-s`, default `\n`). The final newline is the
    /// output's line terminator, not part of the separator.
    pub separator: Vec<u8>,
    pub format: Option<ParsedFormat>,
    pub equal_width: bool,
}

/// How `run()` writes one value: the derived default format, or the `-f` one.
#[derive(Clone, Debug)]
pub enum Render {
    Default(FloatFmt),
    Format(ParsedFormat),
}

impl Render {
    /// Whether the print would fail with EOVERFLOW (see `FloatFmt::too_large`).
    pub fn too_large(&self) -> bool {
        match self {
            Render::Default(f) => f.too_large(),
            Render::Format(p) => p.fmt.too_large(),
        }
    }

    /// The text of one value, bytes exactly as GNU writes them, in memory. `write_text`
    /// below is the streaming form. The in-memory form is what a row carries (`run::Fmt::row`)
    /// and what the unit tests compare against; test-only for the second of those, since it
    /// answers a field it cannot hold by panicking.
    #[cfg(test)]
    pub fn value(&self, v: &Num) -> Vec<u8> {
        let mut hex = crate::numfmt::HexCtx::new();
        self.try_value_with(v, &mut hex)
            .expect("a field this process can hold")
    }

    /// The same, in memory, with the run's hexadecimal state ([`Render::write_text_with`]).
    /// This is what a row's `line` carries: the field of one value, handed over as one
    /// piece (`run::RowsOut`). Fallible where the streaming form is not: the field is one
    /// buffer, and its size is an argument.
    pub fn try_value_with(
        &self,
        v: &Num,
        hex: &mut crate::numfmt::HexCtx,
    ) -> Result<Vec<u8>, crate::numfmt::Exhausted> {
        match self {
            Render::Default(f) => f.try_render_with(v, hex),
            Render::Format(p) => p.try_render_with(v, hex),
        }
    }

    /// The text of one value into the core's text writer (04 §9): the rows this stage
    /// produces are rendered by `text::SeqText`, which is given a `Write`, not an
    /// `Output`. The format's prefix and suffix go around the number as separate writes
    /// rather than joined to it: a row can be hundreds of megabytes (`-f '%.758580200f'`,
    /// `-f '%01483782086A'`) and joining it would need a second one — which is what made
    /// the fuzz target's memory GNU's twice over.
    ///
    /// A `TextWriter` is `Write + Flush`, so the padding of a huge field can be written in
    /// runs instead of built in memory; `value()` above, which builds the whole thing, is
    /// what the unit tests and the cases that cannot be streamed use.
    pub fn write_text(&self, v: &Num, w: &mut impl io::Write) -> io::Result<()> {
        let mut hex = crate::numfmt::HexCtx::new();
        self.write_text_with(v, w, &mut hex)
    }

    /// The same, with the run's hexadecimal state (`numfmt::HexCtx`): one `%a` sequence
    /// keeps its value's limbs from row to row instead of folding them out of the decimal
    /// digits again. `text::SeqText` owns it, so the row path and the text path of 04 §9.1
    /// share one.
    pub fn write_text_with(
        &self,
        v: &Num,
        w: &mut impl io::Write,
        hex: &mut crate::numfmt::HexCtx,
    ) -> io::Result<()> {
        match self {
            Render::Default(f) => f.write_with(v, w, hex),
            Render::Format(p) => p.write_with(v, w, hex),
        }
    }
}

impl Numbers {
    /// The precision of the default format: from the operands' spellings (upstream
    /// `select_precision`), or `None` when an operand is a hexadecimal float.
    pub fn precision(&self) -> Option<usize> {
        crate::upstream::seq::select_precision(&self.first, &self.increment, &self.last)
    }
}

impl Invocation {
    /// The `-w` field width: the widest operand (upstream's padding block in `uumain`).
    pub fn padding(&self) -> usize {
        if self.equal_width {
            crate::upstream::seq::equal_width_padding(
                &self.numbers.first,
                &self.numbers.increment,
                &self.numbers.last,
                self.numbers.precision(),
            )
        } else {
            0
        }
    }

    /// The format for one value. With `-f`, that format; otherwise `%.Pf` where `P` is the
    /// operands' precision, or the shortest form for hexadecimal operands.
    pub fn render(&self) -> Render {
        match &self.format {
            Some(f) => Render::Format(f.clone()),
            None => Render::Default(FloatFmt::seq_default(
                self.numbers.precision(),
                self.padding(),
            )),
        }
    }

    /// Whether every operand is spelled as an integer. `select_precision` answering `Some(0)`
    /// is exactly that test — the same one the integer fast path makes of the operands,
    /// without its range limits. Spec card §4 asks for it by name: `n` is an I64 when every
    /// operand is an integer.
    ///
    /// Two of its own edges, both upstream's and both harmless here: an infinity has no
    /// digits and counts as an integer (`compute_num_digits`), and a hexadecimal integer too
    /// — `run` asks for the *value* as an integer as well, and falls back to the nearest
    /// `f64` for anything that is not one.
    pub fn integer_operands(&self) -> bool {
        self.numbers.precision() == Some(0)
    }

    /// The type of the `n` field of this run (spec card §4: `n` is "I64 when every operand
    /// is an integer", F64 otherwise): `run::Fmt` builds every row's value with the answer,
    /// and `plan::describe` announces it, so the two cannot drift — one question, one
    /// function.
    ///
    /// Two conditions. The card's sentence is the first one, and the second is what that
    /// sentence leaves out:
    ///
    /// * every operand is spelled as an integer (`integer_operands`) — the sequence is exact
    ///   decimal arithmetic, so every value of such a sequence is an integer;
    /// * both ends of the range fit an `i64`. An emitted value is never past LAST in the
    ///   direction of the increment: `upstream::seq::done_printing` stops the loop
    ///   at the first value beyond it, and the fast path's count is the same bound. So
    ///   FIRST and LAST bound every row, and an `inf` operand (an endless sequence) or an
    ///   integer past `i64::MAX` (spec card §7.1 asks for those exactly) means some row has
    ///   no `i64` to carry — `run` gives it the nearest `f64`, exactly as it does today.
    ///
    /// The *format* is not part of this: `-f '%.1f'` changes `line` and never `n` (that is
    /// why [`Invocation::fast_path`] refuses `-f` and this function does not).
    pub fn n_type(&self) -> LogicalType {
        if !self.integer_operands() {
            return LogicalType::F64;
        }
        // Both ends finite and representable; the values between them are integers, and
        // `Dec::to_i64` is the same test `run::Fmt::row` applies to one value.
        let fits = |n: &PreciseNumber| matches!(&n.number, Num::Dec(d) if d.to_i64().is_some());
        if fits(&self.numbers.first) && fits(&self.numbers.last) {
            LogicalType::I64
        } else {
            LogicalType::F64
        }
    }

    /// Whether the integer fast path applies: only for the derived format with an integral
    /// precision (upstream's `fast_allowed`), and only for the values upstream accepts
    /// there. `run` checks `ctx.cancelled()` per value, which upstream does not need.
    pub fn fast_path(&self) -> Option<(FastInt, u64, FastInt)> {
        if self.format.is_some() || !self.integer_operands() {
            return None;
        }
        crate::upstream::seq::fast_path_range(
            &self.numbers.first.number,
            &self.numbers.increment.number,
            &self.numbers.last.number,
        )
    }

    /// Which text an invocation writes: a pure function of the arguments, so the row route
    /// (`run::Fmt`, which formats a value once into its row) and the text fast path
    /// (`text::TextOut`, which writes the same bytes to the port) agree without saying
    /// anything to each other. `text::SeqText` reads it too, for the modes whose field it
    /// pads as it writes.
    pub(crate) fn text_mode(&self) -> TextMode {
        if self.fast_path().is_some() {
            match self.padding() {
                0 => TextMode::Verbatim,
                w => TextMode::Pad(w),
            }
        } else {
            TextMode::Format
        }
    }
}

/// The three text renderings an invocation can need. See [`Invocation::text_mode`].
#[derive(Clone, Copy, Debug)]
pub(crate) enum TextMode {
    /// The digits are the text: no `-f`, no `-w`, integer operands (the fast path). A row
    /// takes the printed field; the text route is handed the value's own digits.
    Verbatim,
    /// The digits, zero-filled to the width `-w` asked for — in a row as part of the field,
    /// on the text route written in runs (`text::SeqText::write_field`).
    Pad(usize),
    /// A format — `-f`'s or the one the operands' spellings derive — applied to the value.
    Format,
}

pub fn command() -> clap::Command {
    build(false)
}

/// The same command with the value-taking options declared as requiring a value and the
/// operand list not taking hyphen values: that is the table the core's `getopt_long` model
/// reads, and the only way to get glibc's exact wording for a missing value here.
/// `command()` itself has to be the permissive one — the core runs clap before `parse()`,
/// and glibc accepts `-s` with no value at all (it is an *error*, and `parse()` reports it
/// in glibc's words).
pub(crate) fn strict_command() -> clap::Command {
    build(true)
}

fn build(strict: bool) -> clap::Command {
    use options::*;
    let with_value = |a: Arg, required: bool| {
        let a = a
            .value_parser(value_parser!(OsString))
            .allow_hyphen_values(true);
        if required {
            a.num_args(1)
        } else {
            a.num_args(0..=1)
        }
    };
    clap::Command::new("seq")
        .about("print a sequence of numbers")
        .override_usage(
            "seq [OPTION]... LAST\n  or:  seq [OPTION]... FIRST LAST\n  \
             or:  seq [OPTION]... FIRST INCREMENT LAST",
        )
        .disable_help_flag(true)
        .disable_version_flag(true)
        .args_override_self(true)
        .infer_long_args(true)
        .trailing_var_arg(true)
        .arg(with_value(
            Arg::new(FORMAT)
                .short('f')
                .long(FORMAT)
                .help("use printf style floating-point FORMAT"),
            strict,
        ))
        .arg(with_value(
            Arg::new(SEPARATOR)
                .short('s')
                .long(SEPARATOR)
                .help("use STRING to separate numbers (default: \\n)"),
            strict,
        ))
        .arg(
            Arg::new(EQUAL_WIDTH)
                .short('w')
                .long(EQUAL_WIDTH)
                .action(ArgAction::SetTrue)
                .help("equalize width by padding with leading zeroes"),
        )
        .arg(
            Arg::new(HELP)
                .long(HELP)
                .action(ArgAction::SetTrue)
                .help("display this help and exit"),
        )
        .arg(
            Arg::new(VERSION)
                .long(VERSION)
                .action(ArgAction::SetTrue)
                .help("output version information and exit"),
        )
        .arg(
            // upstream's ARG_NUMBERS: `allow_hyphen_values` so `seq -5` and `seq -.5` are
            // operands, as GNU reads them. The count is not limited here: GNU's own
            // `extra operand ‘4’`, naming the first extra one, is produced in `parse()`.
            // The strict twin drops `allow_hyphen_values` — that flag is what makes the
            // core's table lenient (04 §2), and the strict twin is the table whose answers
            // `parse()` uses.
            {
                let a = Arg::new(NUMBERS)
                    .action(ArgAction::Append)
                    .num_args(0..)
                    .value_parser(value_parser!(OsString));
                if strict {
                    a.trailing_var_arg(true)
                } else {
                    a.allow_hyphen_values(true)
                }
            },
        )
        .after_help(
            "Print numbers from FIRST to LAST, in steps of INCREMENT. FIRST, INCREMENT \
             and LAST may be integers, decimals with any number of digits, hexadecimal \
             integers (0x…) or hexadecimal floats (0x….p…), or 'inf'/'infinity'.\n\n\
             Exit status is 0 on success, 1 for a usage or argument error.",
        )
}

/// The text of `seq --help` (stdout, exit 0) and `seq --version`. G11 asks for every
/// in-scope option to be listed; the wording follows GNU's usage line and option rows.
pub fn help_text() -> String {
    command().render_help().to_string()
}

pub fn version_text() -> String {
    // the core's text (08 §2, api-0.137): the reference's version; ours is --gvnix-version
    gvnix_applet_api::version_text(&<crate::Seq as gvnix_applet_api::AppletImpl>::META)
}

// upstream: src/uu/seq/src/seq.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`uumain`),
// adapted: the option reading is the core's getopt model rather than clap (see `scan`),
// and the error text is GNU 9.4's exactly, including which of GNU's reports carry the
// `Try 'seq --help'` line and which do not (NOTES.md). Upstream's `SeqError` wording
// differs from GNU's in several places; GNU wins here (08 §1.1), and every message was
// recorded with `cargo xtask gnu-run seq`.
pub fn parse(m: &ArgMatches, c: &ParseCtx) -> Result<SeqArgs, UsageError> {
    use options::*;
    let prog = crate::Seq::META.name;
    // glibc prints `--help`/`--version` from inside the option loop, before anything else
    // is looked at, and `seq --help x` prints the help.
    if m.get_flag(HELP) {
        return Ok(SeqArgs::Display(Display::Help));
    }
    if m.get_flag(VERSION) {
        return Ok(SeqArgs::Display(Display::Version));
    }
    // The options and operands, read the way glibc reads them, and checked in its wording
    // with the core's own model. The core's pass does nothing here: our operand list
    // takes hyphen values (`seq -5`), which makes its table lenient (04 §2).
    let table = gvnix_applet_api::getopt::OptTable::new(&strict_command());
    let got = scan(&c.args, &table);
    table
        .validate(&c.args[..got.end])
        .map_err(UsageError::new)?;
    let operands = c.args[got.end..].to_vec();
    // GNU's checks, in its order: too many operands, then the format string (whose errors
    // GNU reports without the "Try" line), then `-w` with `-f`, then the operands.
    if operands.len() > 3 {
        return Err(usage(
            prog,
            &format!(
                "extra operand {}",
                quote_name(operands[3].as_os_str(), QuoteStyle::Locale)
            ),
        ));
    }
    if operands.is_empty() {
        return Err(usage(prog, "missing operand"));
    }
    let format = match got.format {
        None => None,
        Some(text) => match crate::numfmt::parse_format(&text) {
            Ok(p) => Some(p),
            Err(e) => {
                return Ok(SeqArgs::BadFormat {
                    format: text,
                    error: e,
                });
            }
        },
    };
    let equal_width = got.equal_width;
    if equal_width && format.is_some() {
        return Err(usage(
            prog,
            "format string may not be specified when printing equal width strings",
        ));
    }
    let separator = got.separator.unwrap_or_else(|| b"\n".to_vec());
    let numbers = parse_numbers(prog, &operands)?;
    Ok(SeqArgs::Seq(Box::new(Invocation {
        numbers,
        separator,
        format,
        equal_width,
    })))
}

/// What the option front end found.
#[derive(Default)]
struct Scan {
    /// Where the options end: `args[end..]` are the operands.
    end: usize,
    format: Option<Vec<u8>>,
    separator: Option<Vec<u8>>,
    equal_width: bool,
}

// upstream: src/uu/seq/src/seq.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`split_short_args_with_value` — the glued short options `-s,` and `-wf%.1f` that glibc
// accepts and clap does not), adapted: rather than rebuilding the argument list, the
// values are taken out here, where glibc's rules about what *is* an option still apply
// (after `--`, or after the first operand, `-f5` is an operand: `seq -- -f5`). The
// lookups go through the core's `getopt_long` model, which is what also reports the
// errors in glibc's wording (`validate`), so the two cannot disagree.
///
/// GNU's optstring is `"+:f:s:t:w"`: the `+` stops option parsing at the first operand
/// (`seq 1 2 3 -w` has four operands). A lone `-` is a non-option (glibc), and a token
/// that spells a negative number is permuted past the option loop (GNU's
/// `is_negative_number`) — which is what makes `seq -x` an invalid option while `seq -5`
/// is a sequence.
fn scan(args: &[OsString], table: &gvnix_applet_api::getopt::OptTable) -> Scan {
    use gvnix_applet_api::getopt::{LongMatch, ValueKind};
    let mut s = Scan::default();
    let mut i = 0;
    while i < args.len() {
        let b = args[i].as_encoded_bytes();
        if b == b"--" {
            s.end = i + 1; // the end of options: what follows is operands
            break;
        }
        if b == b"-" || !b.starts_with(b"-") || is_negative_number(b) {
            break; // an operand
        }
        if let Some(long) = b.strip_prefix(b"--") {
            let (name, inline) = match long.iter().position(|c| *c == b'=') {
                Some(p) => (&long[..p], Some(&long[p + 1..])),
                None => (long, None),
            };
            let key = String::from_utf8_lossy(name); // lint: allow(lossy) names are ASCII
            let (full, kind) = match table.lookup_long(&key) {
                LongMatch::Found(full, kind) => (full, kind),
                // unknown or ambiguous: `validate` reports it, in glibc's wording
                _ => {
                    s.end = i + 1;
                    break;
                }
            };
            match (kind, inline) {
                (ValueKind::None, _) => {
                    if full == options::EQUAL_WIDTH {
                        s.equal_width = true;
                    }
                    // `--help`/`--version` were answered above
                }
                (ValueKind::Required, Some(v)) => s.set(&full, v),
                (ValueKind::Required, None) => {
                    if i + 1 >= args.len() {
                        s.end = i + 1; // "option '…' requires an argument"
                        break;
                    }
                    s.set(&full, args[i + 1].as_encoded_bytes());
                    i += 1;
                }
                // an optional value: not one of seq's options
                (ValueKind::Optional, _) => {}
            }
            i += 1;
            s.end = i;
            continue;
        }
        // a short-option cluster: `-w`, `-s,`, `-wf%.1f`
        let cluster = &b[1..];
        let mut took_next = false;
        let mut j = 0;
        while j < cluster.len() {
            let c = cluster[j] as char;
            match table.short(c) {
                None => break, // `validate` reports `invalid option -- 'x'`
                Some(ValueKind::None) => {
                    s.set_short(c, &[]);
                    j += 1;
                }
                Some(ValueKind::Required) | Some(ValueKind::Optional) => {
                    if j + 1 < cluster.len() {
                        s.set_short(c, &cluster[j + 1..]);
                    } else if i + 1 < args.len() {
                        s.set_short(c, args[i + 1].as_encoded_bytes());
                        took_next = true;
                    }
                    // otherwise: `option requires an argument -- 's'`
                    break;
                }
            }
        }
        i += 1 + took_next as usize;
        s.end = i;
    }
    s
}

impl Scan {
    fn set(&mut self, long: &str, value: &[u8]) {
        match long {
            crate::args::options::FORMAT => self.format = Some(value.to_vec()),
            crate::args::options::SEPARATOR => self.separator = Some(value.to_vec()),
            _ => {}
        }
    }

    fn set_short(&mut self, c: char, value: &[u8]) {
        match c {
            'f' => self.format = Some(value.to_vec()),
            's' => self.separator = Some(value.to_vec()),
            'w' => self.equal_width = true,
            _ => {}
        }
    }
}

/// GNU coreutils' `is_negative_number` (seq.c): `-` followed by a digit, or `-.` followed
/// by one. Only such tokens are permuted past the option loop.
fn is_negative_number(b: &[u8]) -> bool {
    match (b.first(), b.get(1)) {
        (Some(b'-'), Some(c)) => {
            c.is_ascii_digit() || (*c == b'.' && b.get(2).is_some_and(|d| d.is_ascii_digit()))
        }
        _ => false,
    }
}

/// The core prints a `UsageError` as `<prog>: <message>` plus the `Try …` line, so the
/// message here is what comes after the program name.
fn usage(_prog: &str, message: &str) -> UsageError {
    UsageError::new(message.to_string())
}

/// Every operand, in GNU's order. A value error is GNU's, with its quoting of the operand
/// as it was written.
fn parse_numbers(prog: &str, operands: &[OsString]) -> Result<Numbers, UsageError> {
    let (first, increment, last) = match operands.len() {
        1 => (None, None, Some(&operands[0])),
        2 => (Some(&operands[0]), None, Some(&operands[1])),
        _ => (Some(&operands[0]), Some(&operands[1]), Some(&operands[2])),
    };
    let one = || PreciseNumber::one();
    let first = match first {
        Some(o) => parse_number(prog, o)?,
        None => one(),
    };
    let increment = match increment {
        Some(o) => parse_number(prog, o)?,
        None => one(),
    };
    if increment.is_zero() {
        // GNU's wording, capital and all, recorded from coreutils 9.4
        return Err(usage(
            prog,
            &format!(
                "invalid Zero increment value: {}",
                quote_name(operands[1].as_os_str(), QuoteStyle::Locale)
            ),
        ));
    }
    let last = match last {
        Some(o) => parse_number(prog, o)?,
        None => one(),
    };
    Ok(Numbers {
        first,
        increment,
        last,
    })
}

fn parse_number(prog: &str, operand: &OsString) -> Result<PreciseNumber, UsageError> {
    let q = quote_name(operand.as_os_str(), QuoteStyle::Locale);
    // Every character of a valid operand is ASCII, so a non-UTF-8 argument cannot be one.
    let text = match operand.to_str() {
        Some(s) => s,
        None => {
            return Err(usage(
                prog,
                &format!("invalid floating point argument: {q}"),
            ));
        }
    };
    match crate::upstream::numberparse::parse_operand(text) {
        Ok(p) => Ok(p),
        Err(ParseNumberError::Nan) => Err(usage(
            prog,
            &format!("invalid ‘not-a-number’ argument: {q}"),
        )),
        Err(ParseNumberError::Float) => Err(usage(
            prog,
            &format!("invalid floating point argument: {q}"),
        )),
    }
}

/// The matches the core would hand `parse()` for these arguments: its own option check
/// (which does nothing for this applet, see the note on the table), then clap.
#[cfg(test)]
pub(crate) fn matches_for(args: &[&str]) -> ArgMatches {
    command()
        .try_get_matches_from(std::iter::once("seq").chain(args.iter().copied()))
        .unwrap_or_else(|e| panic!("clap must accept {args:?}: {e}"))
}

#[cfg(test)]
pub(crate) fn ctx_for(args: &[&str]) -> ParseCtx {
    ParseCtx {
        prog: "seq".into(),
        args: args.iter().map(OsString::from).collect(),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> SeqArgs {
        parse(&matches_for(args), &ctx_for(args)).expect("parse")
    }

    /// The one invocation these arguments ask for, or panics.
    fn inv(args: &[&str]) -> Invocation {
        match p(args) {
            SeqArgs::Seq(i) => *i,
            other => panic!("{args:?} → {other:?}"),
        }
    }

    fn err(args: &[&str]) -> String {
        match parse(&matches_for(args), &ctx_for(args)) {
            Err(e) => e.message,
            Ok(other) => panic!("{args:?} → parsed: {other:?}"),
        }
    }

    /// A whole in-process invocation: the core's option check, clap, `parse()` and `run()`.
    /// Anything clap itself rejects (`-h`, `--bogus`) never reaches `parse()`, so the
    /// usage errors for those are asserted here, with the text the pinned GNU prints.
    fn r(args: &[&str]) -> gvnix_applet_api::testing::RunOutput {
        gvnix_applet_api::testing::run::<crate::Seq>(args, b"")
    }

    /// Spec card §4: the type of `n`. The operands decide it, and nothing else does — `-f`,
    /// `-w` and `-s` change `line` and never the number, so they are in the first list on
    /// purpose. The two boundaries are the ones the card's sentence ("I64 when every operand
    /// is an integer") leaves out, and both are the same missing condition: the values a run
    /// prints are bounded by FIRST and LAST, so an endless sequence (`seq 1 inf`) has no
    /// bound to fit and an integer past `i64::MAX` (spec card §7.1 asks for those exactly)
    /// has no `i64` to carry it.
    #[test]
    fn n_type_follows_the_operands_and_not_the_format() {
        for args in [
            &["3"][..],
            &["1", "2", "9"],
            &["-w", "8", "10"],
            &["-s", ",", "1", "3"],
            &["-f", "%.1f", "1", "3"],
            &["-f", "%a", "1", "3"],
            &["0"],
            &["-3", "3"],
            &["1e3", "1e3", "3e3"],
            &["0x10", "0x12"],
            &["9223372036854775807"], // i64::MAX itself
            &["1", "inf", "3"],       // the increment is not a bound; LAST is
        ] {
            assert_eq!(inv(args).n_type(), LogicalType::I64, "{args:?}");
        }
        for args in [
            &["1", "0.5", "3"][..],
            &["0.5", "2"],
            &["0x1p3"],    // a hexadecimal float: no precision at all (upstream's `None`)
            &["1", "inf"], // endless: no LAST to bound the values
            &["1", "1", "inf"],
            &["--", "-inf", "-1"],
            &["9223372036854775808"], // i64::MAX + 1
            &["18446744073709551615", "18446744073709551616"],
            &["-9223372036854775809", "-9223372036854775807"],
            &["1e308", "1e308", "1e309"],
        ] {
            assert_eq!(inv(args).n_type(), LogicalType::F64, "{args:?}");
        }
        // the same two operands, and the only difference is the last one's size
        assert_eq!(
            inv(&["1", "9223372036854775807"]).n_type(),
            LogicalType::I64
        );
        assert_eq!(
            inv(&["1", "9223372036854775808"]).n_type(),
            LogicalType::F64
        );
    }

    /// G3 item 1: one operand is LAST; FIRST and INCREMENT default to 1 (spec card §2).
    #[test]
    fn one_operand_is_last() {
        let i = inv(&["3"]);
        assert_eq!(i.numbers.first.number.to_f64(), 1.0);
        assert_eq!(i.numbers.increment.number.to_f64(), 1.0);
        assert_eq!(i.numbers.last.number.to_f64(), 3.0);
        assert_eq!(i.separator, b"\n", "the default separator is a newline");
        assert!(!i.equal_width);
        assert!(i.format.is_none());
    }

    /// Two operands are FIRST and LAST; three are FIRST INCREMENT LAST.
    #[test]
    fn two_and_three_operands() {
        let i = inv(&["3", "7"]);
        assert_eq!(i.numbers.first.number.to_f64(), 3.0);
        assert_eq!(i.numbers.increment.number.to_f64(), 1.0);
        assert_eq!(i.numbers.last.number.to_f64(), 7.0);
        let i = inv(&["1", "2", "9"]);
        assert_eq!(i.numbers.increment.number.to_f64(), 2.0);
        assert_eq!(i.numbers.last.number.to_f64(), 9.0);
    }

    /// A fourth operand is GNU's `extra operand`, naming the first extra one.
    #[test]
    fn extra_operand_is_named() {
        assert_eq!(err(&["1", "2", "3", "4"]), "extra operand ‘4’");
        // `-x` after the first operand is an operand too (GNU's `+` optstring)
        assert_eq!(err(&["1", "2", "3", "-x"]), "extra operand ‘-x’");
    }

    #[test]
    fn missing_operand() {
        assert_eq!(err(&[]), "missing operand");
        assert_eq!(err(&["-w"]), "missing operand");
        assert_eq!(err(&["--"]), "missing operand");
    }

    /// `-s STRING`, `-sSTRING`, `--separator STRING`, `--separator=STRING` and the
    /// abbreviation all set the same thing; the last one wins, as GNU's does.
    #[test]
    fn separator_in_every_spelling() {
        for args in [
            &["-s", ","][..],
            &["-s,"],
            &["--separator", ","],
            &["--separator=,"],
            &["--sep=,"],
        ] {
            let mut full: Vec<&str> = args.to_vec();
            full.extend(["1", "3"]);
            assert_eq!(inv(&full).separator, b",", "{args:?}");
        }
        // a value that looks like an option is still the value (glibc)
        assert_eq!(inv(&["-s", "-t", "1", "3"]).separator, b"-t");
        // the empty separator, and bytes that are not UTF-8
        assert_eq!(inv(&["-s", "", "1", "3"]).separator, b"");
        // last one wins
        assert_eq!(inv(&["-s", "a", "-s", "b", "1", "3"]).separator, b"b");
    }

    /// `-w` alone, in a cluster, and as a long option or an abbreviation of one.
    #[test]
    fn equal_width_in_every_spelling() {
        assert!(inv(&["-w", "1", "3"]).equal_width);
        assert!(inv(&["--equal-width", "1", "3"]).equal_width);
        assert!(inv(&["--e", "1", "3"]).equal_width);
        // a cluster: `-w` and then a glued `-s` value
        assert!(inv(&["-ws,", "1", "3"]).equal_width);
        // `-w` with `-f` is GNU's combination error, not a parse of either
        assert_eq!(
            err(&["-wf%.1f", "1", "3"]),
            "format string may not be specified when printing equal width strings"
        );
        assert!(!inv(&["1", "3"]).equal_width);
    }

    /// `-f FORMAT`, `-fFORMAT`, `--format=FORMAT`, and the abbreviation.
    #[test]
    fn format_in_every_spelling() {
        for args in [
            &["-f", "%.2f"][..],
            &["-f%.2f"],
            &["--format", "%.2f"],
            &["--format=%.2f"],
            &["--form=%.2f"],
        ] {
            let mut full: Vec<&str> = args.to_vec();
            full.extend(["1", "2"]);
            let i = inv(&full);
            let f = i.format.clone().expect("a format");
            assert_eq!(f.prefix, b"");
            assert_eq!(f.fmt.precision, Some(2));
            assert_eq!(f.render(&Num::Dec(crate::dec::Dec::one())), b"1.00");
        }
        assert!(inv(&["1", "2"]).format.is_none());
    }

    /// `-w` with `-f` is a usage error in GNU — and only after the format is checked, so
    /// `-w -f ''` reports the format (`run.rs`), not the combination.
    #[test]
    fn width_and_format_conflict() {
        assert_eq!(
            err(&["-w", "-f", "%g", "1", "3"]),
            "format string may not be specified when printing equal width strings"
        );
        assert!(matches!(
            p(&["-w", "-f", "", "1", "3"]),
            SeqArgs::BadFormat { .. }
        ));
    }

    /// A format GNU rejects: the operands are never looked at (GNU's order), and the
    /// report is not a usage error (no `Try …` line), so it is carried to `run()`.
    #[test]
    fn bad_format_defers_to_run() {
        for (args, msg) in [
            (vec!["-f", "", "1", "2"], "format ‘’ has no % directive"),
            (
                vec!["-f", "%d", "x"],
                "format ‘%d’ has unknown %d directive",
            ),
            (
                vec!["-f", "%g%g", "1", "2"],
                "format ‘%g%g’ has too many % directives",
            ),
            (vec!["-f", "%", "1", "2"], "format ‘%’ ends in %"),
        ] {
            match p(&args) {
                SeqArgs::BadFormat { error, format } => {
                    assert_eq!(error, FmtError::BadFormat(msg.to_string()), "{args:?}");
                    assert_eq!(format, args[1].as_bytes(), "{args:?}");
                }
                other => panic!("{args:?} → {other:?}"),
            }
        }
    }

    /// Combined short options with a glued value, which glibc accepts and clap does not.
    #[test]
    fn glued_short_options() {
        assert_eq!(inv(&["-s,", "1", "3"]).separator, b",");
        let i = inv(&["-f%.1f", "1", "3"]);
        assert_eq!(i.format.expect("format").fmt.precision, Some(1));
        // `-w` glued to a value-taking option is parsed by glibc, and GNU then refuses the
        // combination
        assert_eq!(
            err(&["-wf%.1f", "1", "3"]),
            "format string may not be specified when printing equal width strings"
        );
        // not an option once the operands have started: `seq -- -f5`
        let e = r(&["--", "-f5"]);
        assert_eq!(e.code, 1);
        assert!(
            String::from_utf8_lossy(&e.stderr).contains("invalid floating point argument"),
            "{:?}",
            e.stderr
        );
    }

    /// Abbreviated long options, as GNU's `getopt_long` resolves them.
    #[test]
    fn long_option_abbreviations() {
        assert!(inv(&["--e", "1", "2"]).equal_width);
        assert_eq!(inv(&["--se", ",", "1", "3"]).separator, b",");
        // `--w` matches nothing: glibc's wording, reported by the core's table
        assert_eq!(err(&["--w", "1", "3"]), "unrecognized option '--w'");
    }

    /// `--` ends the options, and everything after it is an operand (spec card §2).
    #[test]
    fn end_of_options() {
        assert_eq!(inv(&["--", "-3"]).numbers.last.number.to_f64(), -3.0);
        assert_eq!(
            inv(&["-w", "--", "1", "3"]).numbers.last.number.to_f64(),
            3.0
        );
        assert_eq!(r(&["-w", "--"]).code, 1, "missing operand");
    }

    /// A negative first operand is an operand when it spells a number (GNU's
    /// `is_negative_number`) and an option when it does not.
    #[test]
    fn negative_operands_and_invalid_options() {
        assert_eq!(inv(&["-5"]).numbers.last.number.to_f64(), -5.0);
        assert_eq!(inv(&["-.5"]).numbers.last.number.to_f64(), -0.5);
        assert_eq!(inv(&["-1", "-3"]).numbers.first.number.to_f64(), -1.0);
        assert_eq!(inv(&["-1", "-3"]).numbers.last.number.to_f64(), -3.0);
        // `-x` and `-h` are options: the core's clap pass answers them, in glibc's words
        for (args, msg) in [
            (vec!["-x"], "seq: invalid option -- 'x'\n"),
            (vec!["-h"], "seq: invalid option -- 'h'\n"),
            (vec!["--bogus", "5"], "seq: unrecognized option '--bogus'\n"),
            (vec!["-s"], "seq: option requires an argument -- 's'\n"),
            (
                vec!["--separator"],
                "seq: option '--separator' requires an argument\n",
            ),
        ] {
            let e = r(&args);
            assert_eq!(e.code, 1, "{args:?}");
            let s = String::from_utf8_lossy(&e.stderr).to_string();
            assert!(s.starts_with(msg), "{args:?} → {s:?}");
            assert!(
                s.contains("Try 'seq --help' for more information."),
                "{args:?} → {s:?}"
            );
        }
    }

    /// The operands are parsed as values, not as text: the exact decimal and the digit
    /// counts of the spelling (which decide the output format, spec card §7.2).
    #[test]
    fn operand_values_and_their_digit_counts() {
        let i = inv(&["1", "0.50", "3"]);
        assert_eq!(i.numbers.increment.number.to_f64(), 0.5);
        assert_eq!(
            i.numbers.precision(),
            Some(2),
            "the spelling sets the precision"
        );
        let i = inv(&["0x10", "0x14"]);
        assert_eq!(i.numbers.first.number.to_f64(), 16.0);
        assert_eq!(
            i.numbers.precision(),
            Some(0),
            "a hex integer is an integer"
        );
        assert_eq!(inv(&["0x1p-1", "1"]).numbers.first.number.to_f64(), 0.5);
        assert_eq!(
            inv(&["0x1p-1", "1"]).numbers.precision(),
            None,
            "a hex float has no decimal precision"
        );
        assert!(matches!(
            inv(&["inf"]).numbers.last.number,
            Num::Infinity { neg: false }
        ));
        assert_eq!(
            inv(&["--", "-infinity"]).numbers.last.number.to_f64(),
            f64::NEG_INFINITY,
            "a hyphen-leading operand needs `--`: GNU reads it as an option"
        );
    }

    /// Bad operand values, in GNU's wording, and GNU's order: the first bad operand is
    /// reported and nothing else is looked at.
    #[test]
    fn bad_operands() {
        assert_eq!(err(&["x"]), "invalid floating point argument: ‘x’");
        assert_eq!(
            err(&["a", "b", "c"]),
            "invalid floating point argument: ‘a’"
        );
        assert_eq!(err(&["1", "x"]), "invalid floating point argument: ‘x’");
        assert_eq!(err(&["5", "-w"]), "invalid floating point argument: ‘-w’");
        assert_eq!(err(&["-"]), "invalid floating point argument: ‘-’");
        assert_eq!(err(&["0x"]), "invalid floating point argument: ‘0x’");
        assert_eq!(err(&["1 "]), "invalid floating point argument: ‘1 ’");
        assert_eq!(
            err(&["1e5000"]),
            "invalid floating point argument: ‘1e5000’"
        );
        assert_eq!(err(&["nan"]), "invalid ‘not-a-number’ argument: ‘nan’");
        assert_eq!(
            err(&["1", "nan", "3"]),
            "invalid ‘not-a-number’ argument: ‘nan’"
        );
        // spec card §7.4: a zero increment, in GNU's wording and quoting the operand
        assert_eq!(err(&["5", "0", "1"]), "invalid Zero increment value: ‘0’");
        assert_eq!(
            err(&["5", "0.0", "1"]),
            "invalid Zero increment value: ‘0.0’"
        );
        assert_eq!(
            err(&["1", "0", "x"]),
            "invalid Zero increment value: ‘0’",
            "the increment is checked before the last operand is parsed"
        );
    }

    /// `--help` and `--version` win over everything else, as glibc's option loop does.
    #[test]
    fn display_options() {
        for args in [
            &["--help"][..],
            &["--help", "--bogus-operand"],
            &["--help", "-x-not-an-option"],
        ] {
            assert!(
                matches!(p(args), SeqArgs::Display(Display::Help)),
                "{args:?} must be help, not an error"
            );
        }
        assert!(matches!(
            p(&["--version"]),
            SeqArgs::Display(Display::Version)
        ));
        let e = r(&["--help"]);
        assert_eq!(e.code, 0);
        let s = String::from_utf8_lossy(&e.stdout).to_string();
        // G11: every in-scope option is listed
        for need in [
            "-f, --format",
            "-s, --separator",
            "-w, --equal-width",
            "--help",
            "--version",
            "seq [OPTION]... LAST",
        ] {
            assert!(s.contains(need), "help must list {need}:\n{s}");
        }
        assert!(!String::from_utf8_lossy(&e.stderr).contains("seq:"));
    }

    /// The derived output format: precision from the operands, width from `-w`, and the
    /// fast path only where upstream allows it.
    #[test]
    fn the_format_comes_from_the_arguments() {
        let i = inv(&["1", "0.5", "3"]);
        assert!(matches!(i.render(), Render::Default(_)));
        assert_eq!(i.padding(), 0);
        assert!(i.fast_path().is_none(), "not integers");

        let i = inv(&["1", "9"]);
        assert!(i.fast_path().is_some(), "plain integers take the fast path");

        let i = inv(&["-w", "8", "11"]);
        assert_eq!(i.padding(), 2);
        assert!(i.fast_path().is_some());

        let i = inv(&["-f", "%g", "1", "9"]);
        assert!(
            i.fast_path().is_none(),
            "-f always prints through the format"
        );
        assert_eq!(i.padding(), 0);
    }
}
