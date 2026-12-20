// upstream: vendor/uutils-coreutils/src/uu/unexpand/src/unexpand.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// "This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code." (MIT)

//! The parts of GNU's `unexpand` that are not about gvnix ports: the option-loop grammar
//! (the optstring `",0123456789at:"`, the obsolete `-N` accumulation and the `,` commit),
//! the tab-stop grammar of `expand-common.c`, and the byte loop that turns blanks into
//! tabs.
//!
//! What is taken from the upstream file named above is marked `[adapted]` per item and
//! listed in `UPSTREAM.md`; the tab-stop model and the byte loop here are transcribed
//! from GNU's `src/unexpand.c` and `src/expand-common.c` of coreutils 9.4 (the line
//! numbers are cited in NOTES.md), because upstream's is a rewrite that diverges from the
//! reference in several ways recorded in `UPSTREAM.md` ("Upstream bugs found").

use gvnix_applet_api::prelude::*;

/// Option ids, as upstream names them (`src/uu/unexpand/src/unexpand.rs`, `pub mod options`).
pub mod options {
    pub const ALL: &str = "all";
    pub const FIRST_ONLY: &str = "first-only";
    pub const TABS: &str = "tabs";
    pub const FILE: &str = "file";
}

/// The distance between stops when no `-t` was given: GNU has no name for it, the 8 is
/// the literal at the end of `finalize_tab_stops` (`expand-common.c:263-266`).
pub const DEFAULT_TAB_SIZE: u64 = 8;

/// An option of the argument list that `unexpand` acts on while scanning it in glibc's
/// order: a tab-stop assignment, or a `--help`/`--version` request.
///
/// GNU's optstring is `",0123456789at:"` — no colon after a digit, so an obsolete `-N`
/// is *one option character per digit*, accumulated by `main` itself (`tabval`), and `,`
/// is an option character of its own that commits the accumulated value. `-40` is two
/// `Digit` events, `-4,8` is `Digit`, `Comma`, `Digit`, and `-3 -t 4` leaves the `3`
/// pending until the end of the loop, where it is appended *after* the list `-t 4` built
/// — so `unexpand -3 -t 4` is the list `4, 3` and is refused as not ascending. All
/// measured with `cargo xtask gnu-run unexpand`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// The list text, exactly as `unexpand.c` would pass it to `parse_tab_stops`
    /// (`case 't':`), which also sets `convert_entire_line`.
    Tabs(String),
    /// One obsolete digit option character, to accumulate into `main`'s `tabval`.
    Digit(u8),
    /// The `,` option character: commit `tabval` as a tab stop, if one is accumulating.
    Comma,
    /// `--help` (`true`) or `--version` (`false`). glibc prints and exits there, so
    /// nothing after it is an event.
    Display(bool),
}

/// The option loop of GNU's `main`, replayed over the raw arguments in glibc's order.
///
/// Why this exists rather than reading `ArgMatches`: the obsolete `-N` form accumulates
/// across tokens (`-4` and `-0` are one value, 40), `,` commits mid-stream, a repeated
/// `-t` *appends* to one list rather than overriding it, a digit run that overflows
/// `uintmax_t` is fatal where it is met (`tab stop value is too large`, no quoting — the
/// other "too large" message of `parse_tab_stops` quotes the number), and a value
/// `parse_tab_stops` dies on is fatal where it is met, so `unexpand -t x --help` reports
/// `‘x’` and prints no help. All measured with `cargo xtask gnu-run unexpand`.
pub fn option_events(args: &[OsString]) -> Vec<Event> {
    // The text of a `-t`/`--tabs` whose value is the next argument, or the empty string if
    // there is none (the core reports that as `requires an argument` before `parse` runs).
    let next = |k: usize| {
        args.get(k)
            .map(|a| String::from_utf8_lossy(a.as_encoded_bytes()).into_owned()) // lint: allow(lossy) an option value, quoted in messages only
            .unwrap_or_default()
    };
    // glibc's unique-prefix match over the three valueless/one-valued long options that
    // are not `--help`/`--version`. `--all`, `--tabs` and `--first-only` share no first
    // letter, so every prefix is unambiguous.
    let long = |name: &[u8]| -> Option<&'static str> {
        ["all", "tabs", "first-only"]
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
                // `--all` and `--first-only` take no value and can never fail, so they
                // need no event (`parse` reads them from `ArgMatches`).
                Some("all") | Some("first-only") => {}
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
                // One option character per digit: `main` accumulates them into `tabval`
                // itself, one `Digit` event each (overflow is `parse`'s to report).
                out.push(Event::Digit(c));
                j += 1;
                continue;
            }
            if c == b',' {
                // `case ','`: commit the accumulated value, if any.
                out.push(Event::Comma);
                j += 1;
                continue;
            }
            if c != b'a' {
                // An unknown option character ends the loop the same way (`case '?':` →
                // `usage (EXIT_FAILURE)`), so `unexpand -Q -t x` reports only the option.
                return out;
            }
            // `case 'a':` sets `convert_entire_line`; `parse` reads it from `ArgMatches`.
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
/// All of them accumulate over the whole option loop — they are file-scope globals in GNU,
/// which is why `unexpand -t 3,/4 -t 9` keeps the `/4` while the list grows to `3, 9`, and
/// why the obsolete digits committed at the end of the loop land *after* whatever `-t`
/// already collected.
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
                        self.add(tabval);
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
                        // byte being read, that resume goes *backwards*, and GNU 9.4 then
                        // re-reads the same span for ever (`-5//99…` prints the same messages
                        // until it is killed). This port resumes forward, once per
                        // overflowing run, so a run still prints what GNU's first pass printed
                        // and the scan terminates — the same choice `expand`'s port made for
                        // the same shared function (see `applets/expand`, NOTES.md).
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
                self.add(tabval);
            }
        }
        if ok { Ok(()) } else { Err(msgs) }
    }

    /// GNU's `add_tab_stop` (`expand-common.c:69-84`): append one explicit stop. Its
    /// `tabs are too far apart` check cannot fire on a 64-bit `uintmax_t` (the difference
    /// of two tab columns never exceeds `SIZE_MAX`), so there is no counterpart of the
    /// `error (EXIT_FAILURE, …)` here. `max_column_width` — the size of GNU's
    /// `pending_blank` allocation, and the reason a `-t` near the top of the address space
    /// dies with `memory exhausted` — has no counterpart either: this port's pending
    /// buffer grows with the data, not with the argument.
    pub fn add(&mut self, tabval: u64) {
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

    /// GNU's `set_increment_size`. Note that a value of `0` is *not* stored as an error
    /// but simply leaves the specifier unset (`if (increment_size)` guards the duplicate
    /// check, and `0` is falsy), which is why `unexpand -t 3,+0` behaves like `-t 3`.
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

    /// GNU's `get_next_tab_column` (`expand-common.c:275-303`): the column of the next tab
    /// stop after `column`. `tab_index` is GNU's index into the list: on return it points
    /// *at* the stop that was found (or one past the list when there is none left), and
    /// that is exactly what `\b`'s `tab_index -= !!tab_index` steps back over.
    /// `last_tab` is GNU's `*last_tab = true`: no stop is left, and the rest of the line
    /// is copied unconverted. Every sum is `wrapping_add`, as C's `uintmax_t` arithmetic
    /// is: a stop computed past the top of the counter comes back out *below* the column,
    /// and [`Unexpander::feed`] answers that with `Step::TooLong` exactly where
    /// `unexpand.c:161` prints `input line is too long`.
    pub fn next_tab_column(&self, column: u64, tab_index: &mut usize, last_tab: &mut bool) -> u64 {
        *last_tab = false;
        // single tab-size - return multiples of it
        if self.tab_size != 0 {
            return column.wrapping_add(self.tab_size - column % self.tab_size);
        }
        // multiple tab-sizes - iterate them until the tab position is beyond the column
        while *tab_index < self.stops.len() {
            let tab = self.stops[*tab_index];
            if column < tab {
                return tab;
            }
            *tab_index += 1;
        }
        // relative last tab - return multiples of it
        if self.extend != 0 {
            return column.wrapping_add(self.extend - column % self.extend);
        }
        // incremental last tab - add increment_size to the previous tab stop
        if self.increment != 0 {
            let end_tab = self.stops[self.stops.len() - 1];
            // `column + (increment_size - ((column - end_tab) % increment_size))`, with the
            // subtraction wrapping exactly as C's unsigned arithmetic does.
            let delta = column.wrapping_sub(end_tab) % self.increment;
            return column.wrapping_add(self.increment - delta);
        }
        *last_tab = true;
        0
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
/// line too big to hold in memory, which is only offered when [`Sink::streams_text`] says
/// the bytes go out as they are.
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
    /// `UINTMAX_MAX`, or a tab stop computed behind it by wrapping arithmetic. Unreachable
    /// on real input; see NOTES.md, "Unreproducible branches".
    TooLong,
}

/// A piece of an output line longer than this is handed to [`Sink::part`] instead of
/// waiting for the newline, in text mode only. Unlike `expand`, the *input* decides how
/// long an unexpand line can get (output is never longer than input), so this only bounds
/// the row path's memory on one huge blank-free line.
const PART_LIMIT: usize = 1 << 16;

/// The state of GNU's `unexpand()` loop: the tab stops, `convert_entire_line`, and the
/// per-line `column`/`tab_index`/`convert`/`prev_blank`/`pending`.
///
/// One `Unexpander` covers the whole run, not one per operand: in GNU
/// `while ((c = getc (fp)) < 0 && (fp = next_file (fp))) continue;` switches files
/// *inside* the line loop, so an operand that ends without a newline leaves the column,
/// the pending blanks and the `convert` state of its last line to the next operand
/// (goldens `unexpand-multi-operand-*`). The per-line variables are re-initialised at
/// each newline, which is where they are declared in the C source.
pub struct Unexpander {
    stops: TabStops,
    /// GNU's `convert_entire_line`: `-a`, or implied by `-t`, and cancelled by
    /// `--first-only`.
    convert_entire_line: bool,
    /// GNU's `column`: the column of the next input character, counted in bytes.
    column: u64,
    /// GNU's `tab_index`: index into the stop list, stepped back by `\b`.
    tab_index: usize,
    /// GNU's `convert`: false once a non-blank of the line has been seen (unless
    /// `convert_entire_line`), or once a blank past the last stop arrived (`last_tab`).
    convert: bool,
    /// GNU's `one_blank_before_tab_stop`: "the first pending blank came just before a tab
    /// stop" — the flag that keeps a lone blank's worth of a run when a tab follows.
    one_blank_before_tab_stop: bool,
    /// GNU's `prev_blank`, initially true: "initial strings of blanks are treated as if
    /// the line was preceded by a blank".
    prev_blank: bool,
    /// GNU's `pending_blank`/`pending`: the blanks not yet committed to the output. GNU
    /// preallocates `max_column_width` bytes (the widest stop gap); this port's buffer
    /// grows with the data, which is the same bound a human can reach and none an
    /// argument can (`memory exhausted` in GNU comes from the preallocation).
    pending: Vec<u8>,
    /// The output line being built.
    buf: Vec<u8>,
}

impl Unexpander {
    pub fn new(stops: TabStops, convert_entire_line: bool) -> Self {
        Unexpander {
            stops,
            convert_entire_line,
            column: 0,
            tab_index: 0,
            convert: true,
            one_blank_before_tab_stop: false,
            prev_blank: true,
            pending: Vec::new(),
            buf: Vec::new(),
        }
    }

    /// The bytes of one read, as `unexpand()`'s inner `do` loop walks them.
    pub fn feed(&mut self, chunk: &[u8], sink: &mut dyn Sink) -> Step {
        for &raw in chunk {
            let mut c = raw;
            // The `continue` of the "a blank that is not yet known to become a tab"
            // branch: it skips the flush, the state update and the `putchar` alike.
            let mut deferred = false;
            if self.convert {
                let blank = raw == b' ' || raw == b'\t';
                if blank {
                    let mut last_tab = false;
                    let mut idx = self.tab_index;
                    let next = self
                        .stops
                        .next_tab_column(self.column, &mut idx, &mut last_tab);
                    self.tab_index = idx;
                    // Past the last stop, the rest of the line is copied unconverted.
                    if last_tab {
                        self.convert = false;
                    }
                    if self.convert {
                        if next < self.column {
                            return Step::TooLong;
                        }
                        if c == b'\t' {
                            // `column = next_tab_column;` and the first pending blank
                            // becomes the tab that covers the run.
                            self.column = next;
                            if !self.pending.is_empty() {
                                self.pending[0] = b'\t';
                            }
                        } else {
                            self.column = self.column.wrapping_add(1);
                            if !(self.prev_blank && self.column == next) {
                                // It is not yet known whether the pending blanks will be
                                // replaced by tabs: hold them.
                                if self.column == next {
                                    self.one_blank_before_tab_stop = true;
                                }
                                self.pending.push(c);
                                self.prev_blank = true;
                                deferred = true;
                            } else {
                                // The blank landed on a stop and a blank preceded it: this
                                // blank *is* the tab (`pending_blank[0] = c = '\t';`).
                                if !self.pending.is_empty() {
                                    self.pending[0] = b'\t';
                                }
                                c = b'\t';
                            }
                        }
                        if !deferred {
                            // Discard the pending blanks, unless it was a single blank just
                            // before the previous tab stop.
                            self.pending.truncate(if self.one_blank_before_tab_stop {
                                1
                            } else {
                                0
                            });
                        }
                    }
                } else if raw == 8 {
                    // `\b`: go back one column and force the tab stops to be recalculated
                    // (`column -= !!column; next_tab_column = column; tab_index -= !!tab_index;`).
                    // Pending blanks stay pending across it, and the character does not
                    // switch `convert` off by itself — but it does clear `prev_blank` below.
                    self.column = self.column.saturating_sub(1);
                    self.tab_index = self.tab_index.saturating_sub(1);
                } else {
                    self.column = self.column.wrapping_add(1);
                    if self.column == 0 {
                        return Step::TooLong;
                    }
                }
                if !deferred {
                    if !self.pending.is_empty() {
                        // A run of more than one blank that began just before a stop is a
                        // tab and whatever is left (`pending > 1 && one_blank_before_tab_stop`).
                        if self.pending.len() > 1 && self.one_blank_before_tab_stop {
                            self.pending[0] = b'\t';
                        }
                        if !self.write_pending(sink) {
                            return Step::Stop;
                        }
                        self.pending.clear();
                        self.one_blank_before_tab_stop = false;
                    }
                    self.prev_blank = blank;
                    self.convert &= self.convert_entire_line || blank;
                }
            }
            if deferred {
                continue;
            }
            if c == b'\n' {
                // The newline is the terminator, not part of the line: write what came
                // before it, then start the next line with the state GNU re-initialises
                // at the top of its outer loop.
                if !self.end_line(sink, true) {
                    return Step::Stop;
                }
                continue;
            }
            if !self.put(c, sink) {
                return Step::Stop;
            }
        }
        Step::Ok
    }

    /// The end of the input. GNU reads one phantom EOF character (`getc` returning `EOF`
    /// while `convert` is still true), which runs the flush but prints nothing: the pending
    /// blanks of an unterminated last line still go out (` abc d e  f  g ` keeps its final
    /// space, measured), and a line whose `convert` had already gone false keeps nothing
    /// pending. Then the buffered line is written as it is (`never invent data`, 04 §9).
    pub fn finish(&mut self, sink: &mut dyn Sink) -> Step {
        if self.convert {
            self.column = self.column.wrapping_add(1);
            if self.column == 0 {
                return Step::TooLong;
            }
            if !self.pending.is_empty() {
                if self.pending.len() > 1 && self.one_blank_before_tab_stop {
                    self.pending[0] = b'\t';
                }
                if !self.write_pending(sink) {
                    return Step::Stop;
                }
                self.pending.clear();
                self.one_blank_before_tab_stop = false;
            }
            self.prev_blank = false;
            self.convert = false;
        }
        if self.buf.is_empty() {
            return Step::Ok;
        }
        if self.end_line(sink, false) {
            Step::Ok
        } else {
            Step::Stop
        }
    }

    /// Write the buffered line and start the next one. `column`, `tab_index` and
    /// `convert` are the variables GNU re-initialises at the top of its outer loop, so
    /// they are reset here and only here.
    fn end_line(&mut self, sink: &mut dyn Sink, terminated: bool) -> bool {
        let ok = sink.line(&self.buf, terminated);
        self.buf.clear();
        if terminated {
            self.column = 0;
            self.tab_index = 0;
            self.convert = true;
            // `one_blank_before_tab_stop`, `prev_blank` and `pending` are per-line too,
            // but a pending blank can never survive a newline: the `\n` itself flushes
            // them (it is a non-blank), and `prev_blank` is set false by that same pass.
            self.one_blank_before_tab_stop = false;
            self.prev_blank = true;
            debug_assert!(self.pending.is_empty());
        }
        ok
    }

    fn write_pending(&mut self, sink: &mut dyn Sink) -> bool {
        let bytes = std::mem::take(&mut self.pending);
        for &b in &bytes {
            if !self.put(b, sink) {
                return false;
            }
        }
        true
    }

    fn put(&mut self, c: u8, sink: &mut dyn Sink) -> bool {
        self.buf.push(c);
        self.flush_part(sink)
    }

    /// `PART_LIMIT` bytes of a line that has not ended yet are written as they are when the
    /// port renders text, so a line of a billion blanks does not need a gigabyte held for
    /// the row path (GNU streams the same line byte by byte). With structured rows a line
    /// is one row, so it is kept whole.
    fn flush_part(&mut self, sink: &mut dyn Sink) -> bool {
        if self.buf.len() < PART_LIMIT || !sink.streams_text() {
            return true;
        }
        let ok = sink.part(&self.buf);
        self.buf.clear();
        ok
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

    /// Records what an `Unexpander` wrote. `text` stands for a text port (partial lines may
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

    /// Unexpand `input` with one tab-list argument (or none), fed in two pieces so that
    /// the state crossing a read boundary is exercised.
    fn run(input: &[u8], list: Option<&str>, all: bool, text: bool) -> Got {
        let stops = match list {
            Some(l) => one(l),
            None => TabStops::default().finish(),
        };
        let mut e = Unexpander::new(stops, all);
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

    /// Unexpand with a tab-list argument and `-a`, returning the output bytes.
    fn out(input: &[u8], list: Option<&str>) -> Vec<u8> {
        bytes_of(run(input, list, true, true))
    }

    /// Unexpand with a tab-list argument and *no* `-a`: only the leading blanks of a line
    /// are converted.
    fn def(input: &[u8], list: Option<&str>) -> Vec<u8> {
        bytes_of(run(input, list, false, true))
    }

    // Every expectation below is the pinned reference's output, checked with
    // `cargo xtask gnu-run unexpand -- …`; the golden suite repeats them end to end.

    #[test]
    fn default_converts_only_the_leading_blanks_of_a_line() {
        // the card's pitfall 1
        assert_eq!(def(b"        a       b\n", None), b"\ta       b\n");
        // a blank before the tab collapses the run into one tab (pitfall 4)
        assert_eq!(def(b"  \ta\n", None), b"\ta\n");
        assert_eq!(def(b"\t \ta\n", None), b"\t\ta\n");
        // a run that never reaches a stop stays as it is
        assert_eq!(def(b" x\n", None), b" x\n");
        // a line of nothing but blanks converts to the end of its last stop
        assert_eq!(def(b"        \n", None), b"\t\n");
        // and an unterminated line keeps whatever it had (the EOF flush)
        assert_eq!(def(b"    ", None), b"    ");
        assert_eq!(def(b"", None), b"");
        assert_eq!(def(b"\n", None), b"\n");
    }

    #[test]
    fn all_converts_every_run_that_reaches_a_stop() {
        // the card's pitfall 2: two spaces never reach a stop at 8
        assert_eq!(out(b"  a  b\n", None), b"  a  b\n");
        assert_eq!(
            out(b"e     E\nf      F\ng       G\nh        H\n", Some("8")),
            b"e     E\nf      F\ng\tG\nh\t H\n"
        );
        // `-a` with the default stops
        let got = run(b"x  \ty\n", None, true, true);
        assert_eq!(bytes_of(got), b"x\ty\n");
        // a single blank between two non-blanks is never converted, but one that lands
        // on a stop is (`x\ty` above: the run `  ` became the tab)
        assert_eq!(out(b"x y\n", Some("1")), b"x y\n");
        // with stops every column, every blank that follows a blank becomes a tab
        assert_eq!(out(b"x\t y\n", Some("1")), b"x\t\ty\n");
    }

    #[test]
    fn the_tab_lands_on_the_stop_and_covers_the_run() {
        // `-t 4` on eight blanks: two tabs (pitfall 3)
        assert_eq!(out(b"        a\n", Some("4")), b"\t\ta\n");
        assert_eq!(out(b"   a   b", Some("3")), b"\ta\t b");
        // a list: `2,4` on four blanks then a tab then `z`
        assert_eq!(out(b"    \tz\n", Some("2,4")), b"\t\t\tz\n");
        // past the last stop the rest of the line is copied unconverted (`last_tab`)
        assert_eq!(out(b"x   \tz\n", Some("2,4")), b"x\t\t\tz\n");
        assert_eq!(out(b"a\tb  c\n", Some("2,4")), b"a\tb  c\n");
        // a blank past the last stop switches conversion off for the rest of the line;
        // the blanks already pending still go out, unconverted
        // the blank already pending goes out flushed, and the past-the-stop one goes out
        // as itself, so both spaces survive
        let g = run(b"  a  b  c\n", Some("2,4"), true, true);
        assert_eq!(bytes_of(g), b"\ta  b  c\n");
    }

    #[test]
    fn backspaces_move_the_column_back_and_stay_in_the_output() {
        assert_eq!(out(b"ab\x08c\x08d\n", Some("4")), b"ab\x08c\x08d\n");
        assert_eq!(out(b"    \x08x\n", Some("4")), b"\t\x08x\n");
        assert_eq!(out(b"  \x08  x\n", Some("2")), b"\t\x08\t x\n");
        assert_eq!(out(b"a \x08\t b\n", Some("2")), b"a \x08\t b\n");
        assert_eq!(out(b"x  \x08   y\n", Some("4")), b"x  \x08\t y\n");
        assert_eq!(out(b"x  \x08    y\n", Some("4")), b"x  \x08\t  y\n");
        assert_eq!(out(b"  \x08\n", Some("2")), b"\t\x08\n");
        // without `-a`, a backspace kills conversion for the rest of the line
        assert_eq!(out(b"  \x08  x\n", None), b"  \x08  x\n");
    }

    #[test]
    fn columns_are_bytes_and_not_characters() {
        // GNU 9.4 counts bytes: `é` is two columns (card pitfall 6)
        assert_eq!(
            out("  \u{e9} x\n".as_bytes(), Some("2")),
            "\t\u{e9} x\n".as_bytes().to_vec()
        );
        // a byte above 0x7f on its own is one column too: the two blanks after it are a
        // tab (the first landed on the stop, the second made the run more than one)
        assert_eq!(out(b"\xff  x\n", Some("2")), b"\xff\t x\n");
    }

    #[test]
    fn carriage_return_and_the_other_control_bytes_are_one_column_each() {
        assert_eq!(out(b"a\tb\rc\n", Some("8")), b"a\tb\rc\n");
        // three carriage returns are three columns, so the tab at column 3 reaches the
        // stop at 4 and stays a tab
        assert_eq!(out(b"\r\r\r\tx\n", Some("4")), b"\r\r\r\tx\n");
        // the tab in `a\0b\tX` sits at column 3, one before the stop at 4, so it stays
        assert_eq!(out(b"a\x00b\tX\n", Some("4")), b"a\x00b\tX\n");
    }

    #[test]
    fn the_state_crosses_an_unterminated_operand() {
        // two feeds, as `run` does per operand: the column carries over (`-t` implies `-a`)
        let stops = one("4");
        let mut e = Unexpander::new(stops, true);
        let mut got = Got::default();
        assert_eq!(e.feed(b"ab", &mut got), Step::Ok);
        assert_eq!(e.feed(b"    c\n", &mut got), Step::Ok);
        assert_eq!(e.finish(&mut got), Step::Ok);
        assert_eq!(bytes_of(got), b"ab\t  c\n");
    }

    #[test]
    fn a_stopped_writer_ends_the_feed() {
        let stops = one("8");
        let mut e = Unexpander::new(stops, true);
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
            refused("99999999999999999999x"),
            [
                "tab stop is too large ‘99999999999999999999’".to_string(),
                "tab size contains invalid character(s): ‘x’".to_string(),
            ]
        );
        assert_eq!(
            refused("5,/3,10"),
            ["'/' specifier only allowed with the last value".to_string()]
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
        // a `+0`/`/0` leaves the specifier unset: `3,+0` is just the stop at 3
        let s = one("3,+0");
        assert_eq!((s.stops.as_slice(), s.increment), ([3].as_slice(), 0));
        // blanks separate as well as commas, and an empty field is no stop at all
        assert_eq!(one("2 5").stops, [2, 5]);
        assert_eq!(one(",5,").stops, [5]);
        assert!(one("").stops.is_empty());
        // `-t 0` parses; it is the check after the loop that refuses it
        let mut t = TabStops::default();
        assert!(t.parse_list("0").is_ok());
        assert_eq!(t.stops, [0]);
    }

    #[test]
    fn the_option_loop_replay_follows_glibc() {
        let ev =
            |argv: &[&str]| option_events(&argv.iter().map(OsString::from).collect::<Vec<_>>());
        assert_eq!(ev(&["-t", "4"]), [Event::Tabs("4".into())]);
        assert_eq!(ev(&["-t4"]), [Event::Tabs("4".into())]);
        assert_eq!(ev(&["--tabs=4"]), [Event::Tabs("4".into())]);
        assert_eq!(ev(&["--tab", "4"]), [Event::Tabs("4".into())]);
        // the obsolete form: one event per digit, and `,` commits
        assert_eq!(ev(&["-4"]), [Event::Digit(b'4')]);
        assert_eq!(ev(&["-40"]), [Event::Digit(b'4'), Event::Digit(b'0')]);
        assert_eq!(
            ev(&["-4,8"]),
            [Event::Digit(b'4'), Event::Comma, Event::Digit(b'8')]
        );
        assert_eq!(ev(&["-a4"]), [Event::Digit(b'4')]);
        assert_eq!(ev(&["-at4"]), [Event::Tabs("4".into())]);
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
        assert_eq!(ev(&["f.txt", "-4"]), [Event::Digit(b'4')]);
    }
}
