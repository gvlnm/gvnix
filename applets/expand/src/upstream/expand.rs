// upstream: vendor/uutils-coreutils/src/uu/expand/src/expand.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// "This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code." (MIT)

//! The parts of GNU's `expand` that are not about gvnix ports: the tab-stop grammar of the
//! option loop, and the byte loop that turns tabs into spaces.
//!
//! What is taken from the upstream file named above is marked `[adapted]` per item and
//! listed in `UPSTREAM.md`; the tab-stop model and the byte loop here are transcribed from
//! GNU's `src/expand.c` and `src/expand-common.c` of coreutils 9.4 (cited in NOTES.md),
//! because upstream's are a rewrite that diverges from the reference in several ways
//! recorded in `UPSTREAM.md` ("Upstream bugs found").

use gvnix_applet_api::prelude::*;

/// Option ids, as upstream names them (`src/uu/expand/src/expand.rs`, `pub mod options`).
/// [adapted] `FILES` is `FILE` here, the name `fold` and the other applets use.
pub mod options {
    pub const INITIAL: &str = "initial";
    pub const TABS: &str = "tabs";
    pub const FILE: &str = "file";
}

/// The distance between stops when no `-t` was given: GNU has no name for it, the 8 is the
/// literal at the end of `finalize_tab_stops` (`expand-common.c:263-266`).
pub const DEFAULT_TAB_SIZE: u64 = 8;

/// An option of the argument list that `expand` acts on while scanning it in glibc's
/// order: a tab-stop assignment (`-t`, `--tabs`, or the obsolete `-<N>`), or a
/// `--help`/`--version` request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// The list text, exactly as `expand.c` would pass it to `parse_tab_stops`.
    Tabs(String),
    /// `--help` (`true`) or `--version` (`false`). glibc prints and exits there, so
    /// nothing after it is an event.
    Display(bool),
}

/// The option loop of GNU's `main`, replayed over the raw arguments in glibc's order.
///
/// Why this exists rather than reading `ArgMatches`: three parts of the grammar are not
/// clap's. The obsolete `-N` form — the optstring is
/// `"it:0::1::2::3::4::5::6::7::8::9::"`, where a digit takes *the rest of its own token*
/// as an optional argument and `main` puts the digit back in front of it
/// (`if (optarg) parse_tab_stops (optarg - 1)`) — so `-40` is the list `40`, `-i4` is `-i`
/// plus the list `4`, and `-4,8` is the list `4,8`. Second, a repeated `-t` *appends* to
/// one list rather than overriding it, which only shows in the order the values arrive.
/// Third, a value `parse_tab_stops` dies on is fatal where it is met, so
/// `expand -t x --help` reports `‘x’` and prints no help. All measured with
/// `cargo xtask gnu-run expand`.
///
/// Upstream's `handle_obsolete` is the weaker rule "the first argument that starts with
/// `-` and a digit, rewritten to `--tabs=rest`", which gets the clustered and repeated
/// cases wrong; it is `[adapted]` here to work on `OsString` (arguments are bytes, 04 §8).
pub fn option_events(args: &[OsString]) -> Vec<Event> {
    // The text of a `-t`/`--tabs` whose value is the next argument, or the empty string if
    // there is none (the core reports that as `requires an argument` before `parse` runs).
    let next = |k: usize| {
        args.get(k)
            .map(|a| String::from_utf8_lossy(a.as_encoded_bytes()).into_owned()) // lint: allow(lossy) an option value, quoted in messages only
            .unwrap_or_default()
    };
    // glibc's unique-prefix match over expand's four long options.
    let long = |name: &[u8]| -> Option<&'static str> {
        ["initial", "tabs"]
            .into_iter()
            .find(|o| o.as_bytes().starts_with(name))
    };
    let mut out = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let b = args[i].as_encoded_bytes();
        if b == b"--" {
            break; // end of options: everything after is a file name
        }
        if b.len() < 2 || b[0] != b'-' {
            i += 1;
            continue; // an operand: glibc permutes and keeps looking for options
        }
        if b[1] == b'-' {
            // A long option, matched on any unambiguous prefix. `--h…` can only be `help`,
            // `--v…` only `version`.
            let (name, eq) = match b.iter().position(|&c| c == b'=') {
                Some(k) => (&b[2..k], Some(k)),
                None => (&b[2..], None),
            };
            if name.is_empty() {
                break; // `--` with something attached: glibc's own error
            }
            if name[0] == b'h' {
                out.push(Event::Display(true));
                break;
            }
            if name[0] == b'v' {
                out.push(Event::Display(false));
                break;
            }
            match long(name) {
                // `-i`/`--initial` takes no value and can never fail, so it needs no event.
                Some("initial") => {}
                Some("tabs") => {
                    match eq {
                        Some(k) => out.push(Event::Tabs(
                            String::from_utf8_lossy(&b[k + 1..]).into_owned(), // lint: allow(lossy) see above
                        )),
                        None => {
                            out.push(Event::Tabs(next(i + 1)));
                            i += 1; // the value is an argument, not an option
                        }
                    }
                    i += 1;
                    continue;
                }
                // An unknown or ambiguous long option: the core's error comes first, and
                // `usage (EXIT_FAILURE)` ends the loop, so nothing after it is an event.
                _ => return out,
            }
            i += 1;
            continue;
        }
        // A short-option token, scanned left to right as getopt_long does. `-t` takes the
        // rest of the token, or the next argument when nothing is attached.
        let mut j = 1;
        while j < b.len() {
            let c = b[j];
            if c == b't' {
                if b.len() > j + 1 {
                    out.push(Event::Tabs(
                        String::from_utf8_lossy(&b[j + 1..]).into_owned(), // lint: allow(lossy) see above
                    ));
                } else {
                    out.push(Event::Tabs(next(i + 1)));
                    i += 1;
                }
                break;
            }
            if c.is_ascii_digit() {
                // The digit's optional argument is the rest of the token, with the digit
                // put back in front of it (`if (optarg) optarg--;` in `main`).
                out.push(Event::Tabs(
                    String::from_utf8_lossy(&b[j..]).into_owned(), // lint: allow(lossy) see above
                ));
                break;
            }
            if c != b'i' {
                // An unknown option character ends the loop the same way (`default:` →
                // `usage (EXIT_FAILURE)`), so `expand -Q -t x` reports only the option.
                return out;
            }
            j += 1;
        }
        i += 1;
    }
    out
}

/// The tab stops of one invocation, as GNU's `src/expand-common.c` keeps them: the
/// explicit list, the `/N` (`extend_size`) and the `+N` (`increment_size`), and the repeat
/// distance `finalize_tab_stops` derives from them.
///
/// All three accumulate over the whole option loop — they are file-scope globals in GNU,
/// which is why `expand -t 3,/4 -t 9` keeps the `/4` while the list grows to `3, 9`, and
/// why `expand -t 4 -t 8` is a two-stop list rather than the upstream override.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TabStops {
    /// GNU's `tab_size`: the distance between stops when the list is not walked. `0` means
    /// "walk `stops`"; only [`TabStops::finish`] sets it.
    pub tab_size: u64,
    /// GNU's `tab_list` (`first_free_tab` = `stops.len()`): the explicit columns.
    pub stops: Vec<u64>,
    /// GNU's `extend_size`, from the last item's `/N`. `0` means unset.
    pub extend: u64,
    /// GNU's `increment_size`, from the last item's `+N`. `0` means unset.
    pub increment: u64,
}

impl TabStops {
    /// GNU's `parse_tab_stops` (`src/expand-common.c`) for one option argument: add the
    /// comma- or blank-separated list of tab stops to the list, honouring a trailing `/N`
    /// or `+N`.
    ///
    /// `Err(messages)` is GNU's `exit (EXIT_FAILURE)`: the messages are everything it
    /// printed with `error (0, 0, …)` before that, in the order it printed them. GNU keeps
    /// scanning after a "too large" number (so `99999999999999999999x` gives two messages)
    /// and stops at the first invalid character (so `1,5x,9` gives one, quoting `5x,9`).
    pub fn parse_list(&mut self, text: &str) -> Result<(), Vec<String>> {
        let b = text.as_bytes();
        let mut msgs: Vec<String> = Vec::new();
        // The state of the scan, named as in the C source.
        let mut have_tabval = false;
        let mut tabval: u64 = 0;
        let mut extend_tabval = false;
        let mut increment_tabval = false;
        let mut num_start = 0usize;
        // Whether the run `num_start` points at has already been reported too large. GNU has
        // no such flag, because it never scans past the rewind it performs here (see below).
        let mut reported = false;
        let mut ok = true;
        let mut i = 0usize;
        while i < b.len() {
            let c = b[i];
            if c == b',' || c == b' ' || c == b'\t' {
                // `,` or `isblank` — the C locale's blanks, which is what the reference
                // runs with and what `isblank` means for a byte in any locale.
                if have_tabval {
                    if extend_tabval {
                        if !self.set_extend(tabval, &mut msgs) {
                            ok = false;
                            break;
                        }
                    } else if increment_tabval {
                        if !self.set_increment(tabval, &mut msgs) {
                            ok = false;
                            break;
                        }
                    } else {
                        self.add_tab_stop(tabval);
                    }
                }
                // GNU clears `have_tabval` only: the `/` or `+` flag of the value just
                // committed still applies to the next number in the same argument.
                have_tabval = false;
            } else if c == b'/' {
                if have_tabval {
                    msgs.push(format!(
                        "'/' specifier not at start of number: {}",
                        quoted(&b[i..])
                    ));
                    ok = false;
                }
                extend_tabval = true;
                increment_tabval = false;
            } else if c == b'+' {
                if have_tabval {
                    msgs.push(format!(
                        "'+' specifier not at start of number: {}",
                        quoted(&b[i..])
                    ));
                    ok = false;
                }
                increment_tabval = true;
                extend_tabval = false;
            } else if c.is_ascii_digit() {
                if !have_tabval {
                    tabval = 0;
                    have_tabval = true;
                    num_start = i;
                    reported = false;
                }
                // `DECIMAL_DIGIT_ACCUMULATE`
                match tabval
                    .checked_mul(10)
                    .and_then(|v| v.checked_add(u64::from(c - b'0')))
                {
                    Some(v) => tabval = v,
                    None => {
                        let len = b[num_start..]
                            .iter()
                            .take_while(|d| d.is_ascii_digit())
                            .count();
                        if !reported {
                            msgs.push(format!(
                                "tab stop is too large {}",
                                quoted(&b[num_start..num_start + len])
                            ));
                            reported = true;
                        }
                        ok = false;
                        // C resumes at `num_start + len` (`stops = num_start + len - 1`, then
                        // the loop's own `stops++`). When the run at `num_start` ends before the
                        // byte being read, that resume goes *backwards*: `/` and `+` report and
                        // go on without clearing `have_tabval`, so `5//99…` keeps `num_start` on
                        // the `5` it has already passed, `len` is 1, and the scan restarts at the
                        // first `/`. GNU 9.4 then re-reads the same span for ever —
                        // `-5//9999999999999999999999999-` prints the same three messages until
                        // it is killed (`cargo xtask gnu-run`, 10 s wall, no exit). This port
                        // resumes forward, once per overflowing run, so a run still prints what
                        // GNU's first pass printed — `‘//99…-’`, `‘/99…-’`,
                        // `tab stop is too large ‘5’`, then the invalid character at the end —
                        // and the run terminates. G9 found it (fuzz_args timeout artifact).
                        i = (num_start + len).max(i + 1);
                        continue;
                    }
                }
            } else {
                msgs.push(format!(
                    "tab size contains invalid character(s): {}",
                    quoted(&b[i..])
                ));
                ok = false;
                break;
            }
            i += 1;
        }
        if ok && have_tabval {
            if extend_tabval {
                ok = self.set_extend(tabval, &mut msgs);
            } else if increment_tabval {
                ok = self.set_increment(tabval, &mut msgs);
            } else {
                self.add_tab_stop(tabval);
            }
        }
        if ok { Ok(()) } else { Err(msgs) }
    }

    /// GNU's `add_tab_stop`. Its `tabs are too far apart` check cannot fire on a 64-bit
    /// `uintmax_t` (the difference of two tab columns never exceeds `SIZE_MAX`), so there
    /// is no counterpart of the `error (EXIT_FAILURE, …)` here.
    fn add_tab_stop(&mut self, tabval: u64) {
        self.stops.push(tabval);
    }

    /// GNU's `set_extend_size`: a second `/N` is the error, and the new value is stored
    /// anyway (which is irrelevant in C, because the caller exits).
    fn set_extend(&mut self, tabval: u64, msgs: &mut Vec<String>) -> bool {
        if self.extend != 0 {
            msgs.push("'/' specifier only allowed with the last value".to_string());
            self.extend = tabval;
            return false;
        }
        self.extend = tabval;
        true
    }

    /// GNU's `set_increment_size`.
    fn set_increment(&mut self, tabval: u64, msgs: &mut Vec<String>) -> bool {
        if self.increment != 0 {
            msgs.push("'+' specifier only allowed with the last value".to_string());
            self.increment = tabval;
            return false;
        }
        self.increment = tabval;
        true
    }

    /// GNU's `validate_tab_stops`, which `finalize_tab_stops` calls after the whole option
    /// loop. Each of these is `error (EXIT_FAILURE, 0, …)`: one message, exit 1, and the
    /// first one ends the program. `None` when the stops are usable.
    pub fn validate(&self) -> Option<String> {
        let mut prev = 0u64;
        for &stop in &self.stops {
            if stop == 0 {
                return Some("tab size cannot be 0".to_string());
            }
            if stop <= prev {
                return Some("tab sizes must be ascending".to_string());
            }
            prev = stop;
        }
        if self.increment != 0 && self.extend != 0 {
            return Some("'/' specifier is mutually exclusive with '+'".to_string());
        }
        None
    }

    /// GNU's `finalize_tab_stops` after its `validate_tab_stops` call: 8 with no explicit
    /// stop (or the `extend`/`increment` value if one was given), the stop itself when it
    /// is the only one and unqualified, otherwise `0` for "walk the list".
    pub fn finish(&self) -> TabStops {
        let mut out = self.clone();
        out.tab_size = match self.stops.len() {
            0 => {
                if self.extend != 0 {
                    self.extend
                } else if self.increment != 0 {
                    self.increment
                } else {
                    DEFAULT_TAB_SIZE
                }
            }
            1 if self.extend == 0 && self.increment == 0 => self.stops[0],
            _ => 0,
        };
        out
    }

    /// GNU's `get_next_tab_column`: the column of the next tab stop after `column`.
    /// `tab_index` is the index to resume the list from, and is advanced past stops at or
    /// before `column` as it is in GNU. `None` is GNU's `*last_tab = true`: there is no
    /// stop left, so a tab becomes a single space.
    /// Every sum is `wrapping_add`, as C's `size_t` arithmetic is: a stop computed past the
    /// top of the counter comes back out *below* the column, and [`Expander::feed`] answers
    /// that with `Step::TooLong` exactly where `expand.c:143` prints
    /// `input line is too long`. A checked `+` here would panic in a debug build on the same
    /// input that streams happily in a release one, which is not GNU's behaviour either.
    pub fn next_tab_column(&self, column: u64, tab_index: &mut usize) -> Option<u64> {
        if self.tab_size != 0 {
            return Some(column.wrapping_add(self.tab_size - column % self.tab_size));
        }
        while *tab_index < self.stops.len() {
            let tab = self.stops[*tab_index];
            *tab_index += 1;
            if column < tab {
                return Some(tab);
            }
        }
        if self.extend != 0 {
            return Some(column.wrapping_add(self.extend - column % self.extend));
        }
        if self.increment != 0 {
            // `column + (increment_size - ((column - end_tab) % increment_size))`, with the
            // subtraction wrapping exactly as C's unsigned arithmetic does.
            let end_tab = self.stops[self.stops.len() - 1];
            let delta = column.wrapping_sub(end_tab) % self.increment;
            return Some(column.wrapping_add(self.increment - delta));
        }
        None
    }
}

/// A byte slice from a tab list, quoted the way GNU's `quote()` quotes the substring it
/// complained about (`parse_tab_stops` passes `quote (stops)` — from the offending byte to
/// the end of the argument). The bytes are those of an argument, so they are quoted
/// lossily; see NOTES.md, "Known differences from GNU".
fn quoted(bytes: &[u8]) -> String {
    quote_arg(&String::from_utf8_lossy(bytes)) // lint: allow(lossy) an argument in an error message
}

/// What an output line needs: `line` for a complete one, `part` for the leading bytes of a
/// line too big to hold in memory (a `-t` of a billion), which is only offered when
/// [`Sink::streams_text`] says the bytes go out as they are.
pub trait Sink {
    /// One output line; `terminated` is false only for the last piece of input, which had
    /// no newline of its own.
    fn line(&mut self, bytes: &[u8], terminated: bool) -> bool;
    /// The start of a line that is still being built.
    fn part(&mut self, bytes: &[u8]) -> bool;
    /// Whether `part` may be used: with structured rows a line is one row and must stay
    /// whole.
    fn streams_text(&self) -> bool;
}

/// Why a feed stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// More input may follow.
    Ok,
    /// The reader of our output went away (04 §9): stop, keeping the status so far.
    Stop,
    /// GNU's `error (EXIT_FAILURE, 0, _("input line is too long"))`: a column that passed
    /// `UINTMAX_MAX`. Unreachable on real input; see NOTES.md.
    TooLong,
}

/// A piece of a tab-indented line longer than this is handed to [`Sink::part`] instead of
/// waiting for the newline, in text mode only.
const PART_LIMIT: usize = 1 << 16;

/// The state of `expand`'s `expand()` loop: the tab stops, the `-i` flag, and the
/// per-line `column`/`tab_index`/`convert`.
///
/// One `Expander` covers the whole run, not one per operand: in GNU `fp = next_file (fp)`
/// happens *inside* the line loop, so an operand that ends without a newline leaves the
/// column, the tab-stop index and the `-i` state of its last line to the next operand.
/// `column`, `tab_index` and `convert` are re-initialised at each newline, which is where
/// they are declared in the C source.
pub struct Expander {
    stops: TabStops,
    /// GNU's `convert_entire_line`: `! -i`.
    convert_entire_line: bool,
    column: u64,
    tab_index: usize,
    convert: bool,
    /// The output line being built.
    buf: Vec<u8>,
}

impl Expander {
    pub fn new(stops: TabStops, initial: bool) -> Self {
        Expander {
            stops,
            convert_entire_line: !initial,
            column: 0,
            tab_index: 0,
            convert: true,
            buf: Vec::new(),
        }
    }

    /// The bytes of one read, as `expand()`'s inner `do` loop walks them.
    pub fn feed(&mut self, chunk: &[u8], sink: &mut dyn Sink) -> Step {
        for &c in chunk {
            // `if (convert)`: with `-i`, everything after the first non-blank of the line
            // is copied out unconverted, columns and all.
            // The tab has already written its own bytes; every other byte goes through
            // `putchar (c)` at the bottom of GNU's loop.
            let mut written = false;
            if self.convert {
                if c == b'\t' {
                    let mut idx = self.tab_index;
                    let next = match self.stops.next_tab_column(self.column, &mut idx) {
                        Some(n) => n,
                        // `last_tab`: a tab beyond the last stop is one space. Same wrap
                        // rule as `next_tab_column`: at the top of the counter this answers
                        // 0, which the check below reads as too long.
                        None => self.column.wrapping_add(1),
                    };
                    self.tab_index = idx;
                    if next < self.column {
                        return Step::TooLong;
                    }
                    // `while (++column < next_tab_column) putchar (' ')`, then the tab
                    // itself becomes a space: `next - column` spaces in all.
                    if !self.spaces(next - self.column, sink) {
                        return Step::Stop;
                    }
                    self.column = next;
                    // GNU assigns `c = ' '` here, which is both why the tab is not echoed
                    // and why `-i` does not switch off at a tab: `' '` is blank. Spaces are
                    // blank too, so the test below treats the original `b'\t'` the same.
                    written = true;
                } else if c == 8 {
                    // `\b`: go back one column and force the tab stops to be recalculated
                    // (`column -= !!column; tab_index -= !!tab_index;`).
                    self.column = self.column.saturating_sub(1);
                    self.tab_index = self.tab_index.saturating_sub(1);
                } else {
                    self.column = self.column.wrapping_add(1);
                    if self.column == 0 {
                        return Step::TooLong;
                    }
                }
                // `convert &= convert_entire_line || !! isblank (c);`
                if !(self.convert_entire_line || matches!(c, b' ' | b'\t')) {
                    self.convert = false;
                }
            }
            if c == b'\n' {
                // The newline is the terminator, not part of the line (`fold` hands the
                // port the same shape): write what came before it, then start the next line.
                if !self.end_line(sink, true) {
                    return Step::Stop;
                }
                continue;
            }
            if !written && !self.put(c, sink) {
                return Step::Stop;
            }
        }
        Step::Ok
    }

    /// The end of the input: the last line, if it had no newline, is written as it is
    /// (`never invent data`, 04 §9).
    pub fn finish(&mut self, sink: &mut dyn Sink) -> Step {
        if self.buf.is_empty() {
            return Step::Ok;
        }
        if self.end_line(sink, false) {
            Step::Ok
        } else {
            Step::Stop
        }
    }

    /// Write the buffered line and start the next one. `column`, `tab_index` and `convert`
    /// are the variables GNU re-initialises at the top of its outer loop, so they are
    /// reset here and only here.
    fn end_line(&mut self, sink: &mut dyn Sink, terminated: bool) -> bool {
        let ok = sink.line(&self.buf, terminated);
        self.buf.clear();
        if terminated {
            self.column = 0;
            self.tab_index = 0;
            self.convert = true;
        }
        ok
    }

    fn put(&mut self, c: u8, sink: &mut dyn Sink) -> bool {
        self.buf.push(c);
        self.flush_part(sink)
    }

    /// `PART_LIMIT` bytes of a line that has not ended yet are written as they are when the
    /// port renders text, so a tab stop a billion columns out does not need a gigabyte of
    /// memory (GNU streams the same line byte by byte). With structured rows a line is one
    /// row, so it is kept whole.
    fn flush_part(&mut self, sink: &mut dyn Sink) -> bool {
        if self.buf.len() < PART_LIMIT || !sink.streams_text() {
            return true;
        }
        let ok = sink.part(&self.buf);
        self.buf.clear();
        ok
    }

    fn spaces(&mut self, n: u64, sink: &mut dyn Sink) -> bool {
        let mut left = n;
        while left > 0 {
            let run = std::cmp::min(left, PART_LIMIT as u64) as usize;
            self.buf.resize(self.buf.len() + run, b' ');
            left -= run as u64;
            if !self.flush_part(sink) {
                return false;
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tab-stop state of one list argument, after the checks `finalize_tab_stops` makes.
    fn one(list: &str) -> TabStops {
        let mut t = TabStops::default();
        match t.parse_list(list) {
            Ok(()) => t.finish(),
            Err(msgs) => panic!("{list:?} refused: {msgs:?}"),
        }
    }

    /// What GNU printed with `error (0, 0, …)` before `exit (EXIT_FAILURE)`.
    fn refused(list: &str) -> Vec<String> {
        let mut t = TabStops::default();
        t.parse_list(list).expect_err("refused")
    }

    /// Records what an `Expander` wrote. `text` stands for a text port (partial lines may
    /// be written as they are) or a row port (they may not).
    struct Got {
        lines: Vec<(Vec<u8>, bool)>,
        part: Vec<u8>,
        parts: usize,
        text: bool,
        stop_at: Option<usize>,
    }

    impl Default for Got {
        fn default() -> Self {
            Got {
                lines: Vec::new(),
                part: Vec::new(),
                parts: 0,
                text: true,
                stop_at: None,
            }
        }
    }

    impl Sink for Got {
        fn line(&mut self, bytes: &[u8], terminated: bool) -> bool {
            let n = self.lines.len();
            let mut v = std::mem::take(&mut self.part);
            v.extend_from_slice(bytes);
            self.lines.push((v, terminated));
            self.stop_at.is_none_or(|k| n < k)
        }
        fn part(&mut self, bytes: &[u8]) -> bool {
            self.parts += 1;
            self.part.extend_from_slice(bytes);
            true
        }
        fn streams_text(&self) -> bool {
            self.text
        }
    }

    /// Expand `input` with one tab-list argument (or none), fed in two pieces so that the
    /// state crossing a read boundary is exercised.
    fn run(input: &[u8], list: Option<&str>, initial: bool, text: bool) -> Got {
        let stops = match list {
            Some(l) => one(l),
            None => TabStops::default().finish(),
        };
        let mut e = Expander::new(stops, initial);
        let mut got = Got {
            text,
            ..Default::default()
        };
        let mid = input.len() / 2;
        assert_eq!(e.feed(&input[..mid], &mut got), Step::Ok);
        assert_eq!(e.feed(&input[mid..], &mut got), Step::Ok);
        assert_eq!(e.finish(&mut got), Step::Ok);
        got
    }

    fn out(input: &[u8], list: Option<&str>) -> String {
        text_of(run(input, list, false, true))
    }

    fn text_of(got: Got) -> String {
        String::from_utf8(bytes_of(got)).unwrap()
    }

    fn bytes_of(got: Got) -> Vec<u8> {
        let mut text = Vec::new();
        for (b, t) in got.lines {
            text.extend_from_slice(&b);
            if t {
                text.push(b'\n');
            }
        }
        text
    }

    // Every expectation below is the pinned reference's output, checked with
    // `cargo xtask gnu-run expand -- …`; the golden suite repeats them end to end.
    #[test]
    fn default_stops_are_every_eight_columns() {
        assert_eq!(out(b"a\tb\n", None), "a       b\n");
        assert_eq!(out(b"\t\n", None), "        \n");
        // a tab that starts on a stop goes to the next one
        assert_eq!(out(b"12345678\t\n", None), "12345678        \n");
        assert_eq!(out(b"", None), "");
        assert_eq!(out(b"\n", None), "\n");
        assert_eq!(out(b"no tabs\n", None), "no tabs\n");
    }

    #[test]
    fn a_single_size_and_a_list_of_stops() {
        assert_eq!(out(b"a\tb\n", Some("4")), "a   b\n");
        assert_eq!(out(b"a\t\tb\n", Some("4")), "a       b\n");
        // two stops: to 4, then to 8; every line starts the list again
        assert_eq!(out(b"a\tb\tc\nd\te\n", Some("4,8")), "a   b   c\nd   e\n");
        assert_eq!(out(b"x\ty\tza\t\tbcd\n", Some("2,5")), "x y  za  bcd\n");
    }

    #[test]
    fn beyond_the_last_stop_a_tab_is_one_space() {
        // past the last stop with no specifier, each further tab is a single space
        // (`*last_tab = true` in `get_next_tab_column`)
        assert_eq!(out(b"a\tb\tc\nd\n", Some("2,5")), "a b  c\nd\n");
        assert_eq!(out(b"\t\t\t\tx\n", Some("2,3")), "     x\n");
    }

    #[test]
    fn a_slash_repeats_and_a_plus_restarts_from_the_last_stop() {
        // `/3` after the stop at 5: multiples of 3 counted from column 0
        assert_eq!(out(b"a\tb\tc\td\n", Some("2,5,/3")), "a b  c   d\n");
        // `+5` after the stop at 3: 8, 13, … , aligned relative to that last stop
        assert_eq!(out(b"1\t2\t3\t4\n", Some("3,+5")), "1  2    3    4\n");
    }

    #[test]
    fn backspace_moves_the_column_back_and_forces_a_recount() {
        // after `aaaa\b` the column is 3, so the stop at 5 is still ahead of it
        assert_eq!(out(b"aaaa\x08\tb\n", Some("2,5")), "aaaa\u{8}  b\n");
        // three backspaces from column 1 do not go below column 0
        assert_eq!(
            out(b"a\x08\x08\x08\tb\n", Some("4")),
            "a\u{8}\u{8}\u{8}    b\n"
        );
        // and a line that ends without a newline keeps no terminator of its own
        assert_eq!(out(b"a\tb", Some("4")), "a   b");
    }

    #[test]
    fn carriage_return_and_the_other_control_bytes_are_one_column_each() {
        // `expand.c` special-cases only `\t`, `\b` and `\n`
        assert_eq!(out(b"a\rb\tc\n", Some("4")), "a\rb c\n");
        assert_eq!(out(b"ab\t\x0b\tc\n", Some("4")), "ab  \u{b}   c\n");
        // a NUL is a column too
        assert_eq!(out(b"a\x00b\tX\n", Some("4")), "a\u{0}b X\n");
    }

    #[test]
    fn columns_are_bytes_and_not_characters() {
        // GNU 9.4 counts bytes: `é` is two columns, so a tab after it reaches 4 with two
        // spaces (uutils counts display widths instead; see UPSTREAM.md).
        assert_eq!(out("é\tX\n".as_bytes(), Some("4")), "é  X\n");
        assert_eq!(out("\u{4e00}\tX\n".as_bytes(), Some("4")), "\u{4e00} X\n");
        // a byte above `0x7f` on its own is one column too
        assert_eq!(
            bytes_of(run(b"\xff\tX\n", Some("4"), false, true)),
            b"\xff   X\n"
        );
    }

    #[test]
    fn initial_mode_converts_only_the_tabs_before_the_first_non_blank() {
        let run_i = |input: &[u8], list: Option<&str>| text_of(run(input, list, true, true));
        assert_eq!(run_i(b"\ta\tb\n", None), "        a\tb\n");
        // a blank before the tab keeps the line "initial"
        assert_eq!(run_i(b" \ta\tb\n", None), "        a\tb\n");
        assert_eq!(run_i(b"a \t b\n", Some("4")), "a \t b\n");
        // the list still applies while it converts
        assert_eq!(run_i(b"\t\ta\n", Some("2,5")), "     a\n");
        // a line with no non-blank converts all its tabs
        assert_eq!(run_i(b"\t\t\n", Some("4")), "        \n");
    }

    #[test]
    fn a_huge_line_is_written_in_pieces_and_a_row_stays_whole() {
        // 200 000 columns of one tab: a text port sees several writes, the bytes are the
        // same either way.
        let got = run(b"\tX\n", Some("200000"), false, true);
        assert!(got.parts >= 3, "parts: {}", got.parts);
        assert_eq!(
            text_of(got).chars().take(200_001).collect::<String>(),
            " ".repeat(200_000) + "X"
        );
        // with structured rows a line is one row, so nothing is split
        let got = run(b"\tX\n", Some("200000"), false, false);
        assert_eq!(got.parts, 0);
        assert_eq!(got.lines.len(), 1);
        assert_eq!(got.lines[0].0.len(), 200_001);
    }

    #[test]
    fn a_stopped_writer_ends_the_feed() {
        let stops = one("8");
        let mut e = Expander::new(stops, false);
        let mut got = Got {
            stop_at: Some(1),
            ..Default::default()
        };
        assert_eq!(e.feed(b"a\nb\nc\n", &mut got), Step::Stop);
        assert_eq!(got.lines.len(), 2);
    }

    #[test]
    fn grammar_errors_are_the_messages_of_the_reference() {
        assert_eq!(
            refused("x"),
            ["tab size contains invalid character(s): ‘x’".to_string()]
        );
        assert_eq!(
            refused("1,5x,9"),
            ["tab size contains invalid character(s): ‘x,9’".to_string()]
        );
        assert_eq!(
            refused("5/6/7"),
            [
                "'/' specifier not at start of number: ‘/6/7’".to_string(),
                "'/' specifier not at start of number: ‘/7’".to_string(),
            ]
        );
        assert_eq!(
            refused("5+3"),
            ["'+' specifier not at start of number: ‘+3’".to_string()]
        );
        assert_eq!(
            refused("99999999999999999999x"),
            [
                "tab stop is too large ‘99999999999999999999’".to_string(),
                "tab size contains invalid character(s): ‘x’".to_string(),
            ]
        );
        // a specifier in the middle of a list is caught when the next number is committed
        assert_eq!(
            refused("5,/3,10"),
            ["'/' specifier only allowed with the last value".to_string()]
        );
        assert_eq!(
            refused("5,+3,+2"),
            ["'+' specifier only allowed with the last value".to_string()]
        );
        // G9's first fuzz finding, `-5//9999999999999999999999999-`: the port terminates where
        // the reference loops (see the overflow branch of `parse_list`). The three messages are
        // the ones GNU printed before it started repeating them.
        assert_eq!(
            refused("5//99999999999999999999999999"),
            [
                "'/' specifier not at start of number: ‘//99999999999999999999999999’".to_string(),
                "'/' specifier not at start of number: ‘/99999999999999999999999999’".to_string(),
                "tab stop is too large ‘5’".to_string(),
            ]
        );
        assert_eq!(
            refused("5//99999999999999999999999999-"),
            [
                "'/' specifier not at start of number: ‘//99999999999999999999999999-’".to_string(),
                "'/' specifier not at start of number: ‘/99999999999999999999999999-’".to_string(),
                "tab stop is too large ‘5’".to_string(),
                "tab size contains invalid character(s): ‘-’".to_string(),
            ]
        );
        // one report per overflowing run, and a later overflowing run is reported again
        assert_eq!(
            refused("2,99999999999999999999999999999999,99999999999999999999"),
            [
                "tab stop is too large ‘99999999999999999999999999999999’".to_string(),
                "tab stop is too large ‘99999999999999999999’".to_string(),
            ]
        );
        // the checks after the loop take the first refusal only (each is an exit)
        let mut t = TabStops::default();
        t.parse_list("0").unwrap();
        assert_eq!(t.validate().as_deref(), Some("tab size cannot be 0"));
        let mut t = TabStops::default();
        t.parse_list("3,3").unwrap();
        assert_eq!(t.validate().as_deref(), Some("tab sizes must be ascending"));
        let mut t = TabStops::default();
        t.parse_list("1,/2").unwrap();
        t.parse_list("+3").unwrap();
        assert_eq!(
            t.validate().as_deref(),
            Some("'/' specifier is mutually exclusive with '+'")
        );
    }

    #[test]
    fn finalize_follows_the_three_rules_of_the_c_source() {
        assert_eq!(TabStops::default().finish().tab_size, DEFAULT_TAB_SIZE);
        assert_eq!(one("8").tab_size, 8);
        assert_eq!(one("2,5").tab_size, 0);
        // with no explicit stop, the specifier alone is the repeat distance
        assert_eq!(one("/3").tab_size, 3);
        assert_eq!(one("+4").tab_size, 4);
        // one stop *with* a specifier walks the list
        assert_eq!(one("3,/4").tab_size, 0);
        let s = one("3,/4");
        assert_eq!(
            (s.stops.as_slice(), s.extend, s.increment),
            ([3].as_slice(), 4, 0)
        );
        // blanks separate as well as commas, and an empty field is no stop at all
        assert_eq!(one("2 5").stops, [2, 5]);
        assert_eq!(one(",5,").stops, [5]);
        assert!(one("").stops.is_empty());
        // `-t 0` parses; it is the check after the loop that refuses it
        let mut t = TabStops::default();
        assert!(t.parse_list("0").is_ok());
        assert_eq!(t.stops, [0]);
    }

    /// GNU's `error (EXIT_FAILURE, 0, "input line is too long")` (`expand.c:143`), the branch
    /// taken when the next tab stop lands *behind* the column because the `+N` arithmetic
    /// wrapped — exactly the `if (next_tab_column < column)` above. No argument reaches it in
    /// any run the harness could finish: a tab *number* is refused only when it overflows
    /// `uintmax_t` (`expand-common.c:195-204`); `add_tab_stop`'s `SIZE_MAX < column_width`
    /// refusal for a gap between stops (`expand-common.c:83-88`, `tabs are too far apart`)
    /// cannot fire here where `SIZE_MAX == UINTMAX_MAX`; and to wrap `column + step` the column
    /// must already be ~2⁶⁴ wide, i.e. ~2⁶⁴ bytes of one line. The nearest argument is
    /// `-t 18446744073709551615`,
    /// which instead `putchar`s spaces until the run limit stops it (errors.yaml, the note
    /// above `expand-err-stdout-full`). So the state is built by hand here and in
    /// `a_column_past_the_counter_is_input_line_is_too_long`, and no golden can. NOTES.md,
    /// "Unreproducible branches".
    #[test]
    fn a_stop_behind_the_column_is_input_line_is_too_long() {
        let stops = TabStops {
            tab_size: 0,
            stops: vec![1],
            extend: 0,
            increment: u64::MAX,
        }
        .finish();
        let mut e = Expander::new(stops, false);
        let mut got = Got::default();
        // ten columns deep, then a tab: the wrapped increment answers with column 0
        assert_eq!(e.feed(b"aaaaaaaaaa\t", &mut got), Step::TooLong);
    }

    /// The other guard: a column that has passed `UINTMAX_MAX`, which needs 2⁶⁴ bytes of one
    /// line to reach naturally. The counter is set to the edge by hand instead, and one more
    /// column is what `expand.c:143` calls too long.
    #[test]
    fn a_column_past_the_counter_is_input_line_is_too_long() {
        let mut e = Expander::new(TabStops::default().finish(), false);
        e.column = u64::MAX;
        let mut got = Got::default();
        assert_eq!(e.feed(b"x", &mut got), Step::TooLong);
    }

    #[test]
    fn the_option_loop_replay_follows_glibc() {
        let ev =
            |argv: &[&str]| option_events(&argv.iter().map(OsString::from).collect::<Vec<_>>());
        assert_eq!(ev(&["-t", "4"]), [Event::Tabs("4".into())]);
        assert_eq!(ev(&["-t4"]), [Event::Tabs("4".into())]);
        assert_eq!(ev(&["--tabs=4"]), [Event::Tabs("4".into())]);
        assert_eq!(ev(&["--tab", "4"]), [Event::Tabs("4".into())]);
        assert_eq!(ev(&["-i4"]), [Event::Tabs("4".into())]);
        assert_eq!(ev(&["-4"]), [Event::Tabs("4".into())]);
        assert_eq!(ev(&["-4,8"]), [Event::Tabs("4,8".into())]);
        assert_eq!(
            ev(&["-i", "-t", "4", "f", "-t", "8"]),
            [Event::Tabs("4".into()), Event::Tabs("8".into())]
        );
        // `-t` takes the next token whatever it looks like
        assert_eq!(ev(&["-t", "--help"]), [Event::Tabs("--help".into())]);
        // `--help` ends the loop, and so does the end of options
        assert_eq!(
            ev(&["-t", "4", "--help", "-t", "8"]),
            [Event::Tabs("4".into()), Event::Display(true)]
        );
        assert_eq!(ev(&["--", "-t", "4"]), []);
        assert_eq!(ev(&["-x", "-t", "4"]), []);
        assert_eq!(ev(&["-t"]), [Event::Tabs(String::new())]);
        // an operand before an option does not hide it (glibc permutes)
        assert_eq!(ev(&["f.txt", "-4"]), [Event::Tabs("4".into())]);
    }
}
