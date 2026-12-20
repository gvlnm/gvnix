// upstream: vendor/uutils-coreutils/src/uu/fmt/src/fmt.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// "This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code." (MIT)
// The option grammar of GNU coreutils 9.4 `fmt`, replayed over the raw arguments in
// glibc's order. What is upstream's is marked `upstream:`; the rest is transcribed from
// `src/fmt.c`'s `main` (fmt.c:317-411) and measured against the reference with
// `cargo xtask gnu-run fmt`. See UPSTREAM.md.

use std::ffi::OsString;

// upstream: src/fmt.c@9.4 (`main`'s `getopt_long` loop and the `-WIDTH` pre-scan,
// fmt.c:336-411), adapted to `OsString` (arguments are bytes, 04 §8) and to reporting
// instead of exiting.
//
// fmt's optstring is `"0123456789cstuw:p:g:"`: the ten digits are *valueless* option
// characters (no `:` after them), and `switch (optchar)` has no `case` for them, so a
// digit hits `default:` and prints
//
//     invalid option -- N; -WIDTH is recognized only when it is the first
//     option; use -w N instead
//
// and exits (fmt.c:355-360). The one exception is the obsolete `-WIDTH` form, scanned
// *before* the loop and only from `argv[1]` (fmt.c:336-345): `argv[1][0] == '-'` and
// `ISDIGIT(argv[1][1])` makes the whole rest of that token the width text, and the token
// is made invisible to getopt (`argv[1] = argv[0]; argv++; argc--;`). So `-40` is the
// width 40, `-40w` is the invalid width `40w`, but `-s2` and `file -40` are the digit
// error. All of that was measured; `case 'w':`/`case 'g':` only *store* `optarg` (the
// value is validated after the loop, fmt.c:378-395), which is why a width error loses to
// a later getopt error and to `--help`.

/// What the option loop of `main` does with one option, in the order it meets them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// The width text, exactly as `fmt.c` would pass it to `xdectoumax` (`-w`/`--width`).
    Width(String),
    /// The goal text (`-g`/`--goal`).
    Goal(String),
    /// A digit option character away from `argv[1]`: fmt's own "only as the first option"
    /// error, which ends the loop. Carries the digit.
    Digit(char),
    /// `--help` (`true`) or `--version` (`false`): glibc prints and exits there, so
    /// nothing after it is an event.
    Display(bool),
}

// The long options of `long_options[]` (fmt.c:301-313). Every one starts with a distinct
// letter (c, p, s, t, u, w, g, h, v), so glibc's "unique prefix" matching reduces to the
// first letter here; `--wid`, `--go`, `--cro`… all resolve the same way.
const LONGS: [&str; 9] = [
    "crown-margin",
    "prefix",
    "split-only",
    "tagged-paragraph",
    "uniform-spacing",
    "width",
    "goal",
    "help",
    "version",
];

/// Which long option a (possibly abbreviated) name resolves to, glibc's way: the unique
/// name that starts with it. `None` for no match or an ambiguous one — both are getopt
/// errors the core's option check reports before `parse` is ever called.
fn resolve_long(name: &str) -> Option<&'static str> {
    let mut found: Option<&'static str> = None;
    for long in LONGS {
        if long.starts_with(name) {
            if found.is_some() {
                return None; // ambiguous
            }
            found = Some(long);
        }
    }
    found
}

/// The option loop of `main`, replayed over the raw arguments (without `argv[0]`) in
/// glibc's order. Returns the events; a [`Event::Digit`] ends the list, as fmt's loop
/// ends there.
pub fn option_events(args: &[OsString]) -> Vec<Event> {
    // The next argument as text, or the empty string if there is none (the core reports a
    // missing value as `requires an argument` before `parse` is ever called).
    let next = |k: usize| {
        args.get(k)
            .map(|a| String::from_utf8_lossy(a.as_encoded_bytes()).into_owned())
            .unwrap_or_default()
    };
    let mut out = Vec::new();
    let mut i = 0;

    // The obsolete `-WIDTH` form, from `argv[1]` only (fmt.c:336-345).
    if let Some(first) = args.first() {
        let b = first.as_encoded_bytes();
        if b.len() >= 2 && b[0] == b'-' && b[1].is_ascii_digit() {
            out.push(Event::Width(String::from_utf8_lossy(&b[1..]).into_owned()));
            i = 1; // the token is consumed; getopt starts at the next one
        }
    }

    while i < args.len() {
        let b = args[i].as_encoded_bytes();
        i += 1;
        if b == b"--" {
            break; // end of options: everything after is a file name
        }
        if b.len() < 2 || b[0] != b'-' {
            continue; // an operand: glibc permutes and keeps looking at options
        }
        if b[1] == b'-' {
            // A long option, matched on its unique prefix.
            let long = &b[2..];
            let (name, inline) = match long.iter().position(|&c| c == b'=') {
                Some(k) => (
                    String::from_utf8_lossy(&long[..k]).into_owned(),
                    Some(&long[k + 1..]),
                ),
                None => (String::from_utf8_lossy(long).into_owned(), None),
            };
            match resolve_long(&name) {
                Some("help") => {
                    out.push(Event::Display(true));
                    break;
                }
                Some("version") => {
                    out.push(Event::Display(false));
                    break;
                }
                Some("width") => match inline {
                    Some(v) => out.push(Event::Width(String::from_utf8_lossy(v).into_owned())),
                    None => {
                        out.push(Event::Width(next(i)));
                        i += 1; // the value is an argument, not an option
                    }
                },
                Some("goal") => match inline {
                    Some(v) => out.push(Event::Goal(String::from_utf8_lossy(v).into_owned())),
                    None => {
                        out.push(Event::Goal(next(i)));
                        i += 1;
                    }
                },
                // `--prefix` takes a value the applet reads from clap's matches; the replay
                // only consumes it so the tokens stay aligned. The four no-argument flags
                // are read from clap's matches too. An unrecognised name is a getopt error
                // the core reports first, so there is nothing to consume.
                Some("prefix") => {
                    if inline.is_none() {
                        i += 1;
                    }
                }
                Some(_) => {} // crown-margin, split-only, tagged-paragraph, uniform-spacing
                None => {}    // unknown: the core's option check reports it first
            }
            continue;
        }
        // A short-option token, scanned left to right as getopt_long does.
        let mut j = 1;
        while j < b.len() {
            let c = b[j];
            match c {
                b'c' | b's' | b't' | b'u' => j += 1, // flags: read from clap's matches
                b'w' | b'g' | b'p' => {
                    let attached = &b[j + 1..];
                    let text = if !attached.is_empty() {
                        String::from_utf8_lossy(attached).into_owned()
                    } else {
                        next(i)
                    };
                    if attached.is_empty() {
                        i += 1; // the value is the next argument
                    }
                    // an attached value (-w40) lives entirely in this token; either way we
                    // are done with this short-option cluster, so the scan breaks below.
                    if c == b'w' {
                        out.push(Event::Width(text));
                    } else if c == b'g' {
                        out.push(Event::Goal(text));
                    }
                    // `p` (prefix): the value is read from clap's matches; nothing to record.
                    break;
                }
                b'0'..=b'9' => {
                    // fmt's own error: a digit away from `argv[1]`. Ends the loop.
                    out.push(Event::Digit(c as char));
                    return out;
                }
                _ => break, // an unknown option character: the core's check reports it first
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(argv: &[&str]) -> Vec<Event> {
        option_events(&argv.iter().map(OsString::from).collect::<Vec<_>>())
    }

    fn s(t: &str) -> String {
        t.to_string()
    }

    #[test]
    fn obsolete_width_is_only_the_first_option() {
        assert_eq!(ev(&["-40"]), vec![Event::Width(s("40"))]);
        assert_eq!(ev(&["-40w"]), vec![Event::Width(s("40w"))]);
        assert_eq!(ev(&["-4-0"]), vec![Event::Width(s("4-0"))]);
        // a digit elsewhere is fmt's error, carrying the digit
        assert_eq!(ev(&["-s2"]), vec![Event::Digit('2')]);
        assert_eq!(
            ev(&["-w", "30", "-40"]),
            vec![Event::Width(s("30")), Event::Digit('4')]
        );
        // the first option is a flag, so `-40` is no longer "first"
        assert_eq!(ev(&["-s", "-40"]), vec![Event::Digit('4')]);
    }

    #[test]
    fn width_and_goal_take_attached_or_next_value() {
        assert_eq!(ev(&["-w40"]), vec![Event::Width(s("40"))]);
        assert_eq!(ev(&["-w", "40"]), vec![Event::Width(s("40"))]);
        assert_eq!(ev(&["-w=40"]), vec![Event::Width(s("=40"))]);
        assert_eq!(ev(&["-g40"]), vec![Event::Goal(s("40"))]);
        assert_eq!(ev(&["-g", "40"]), vec![Event::Goal(s("40"))]);
        // `-gw 10` is `-g` with the attached value `w`
        assert_eq!(ev(&["-gw", "10"]), vec![Event::Goal(s("w"))]);
    }

    #[test]
    fn long_options_match_on_prefix() {
        assert_eq!(ev(&["--width=40"]), vec![Event::Width(s("40"))]);
        assert_eq!(ev(&["--wid", "40"]), vec![Event::Width(s("40"))]);
        assert_eq!(ev(&["--w", "40"]), vec![Event::Width(s("40"))]);
        assert_eq!(ev(&["--goal=7"]), vec![Event::Goal(s("7"))]);
        assert_eq!(ev(&["--go", "7"]), vec![Event::Goal(s("7"))]);
        assert_eq!(ev(&["--help"]), vec![Event::Display(true)]);
        assert_eq!(ev(&["--h"]), vec![Event::Display(true)]);
        assert_eq!(ev(&["--version"]), vec![Event::Display(false)]);
    }

    #[test]
    fn help_version_end_the_loop() {
        // nothing after a `--help`/`--version` is an event
        assert_eq!(ev(&["--help", "-w", "x"]), vec![Event::Display(true)]);
        assert_eq!(
            ev(&["-w", "5", "--version", "-w", "x"]),
            vec![Event::Width(s("5")), Event::Display(false)]
        );
    }

    #[test]
    fn operands_are_permuted_past() {
        // glibc keeps reading options after an operand
        assert_eq!(ev(&["file", "-w", "40"]), vec![Event::Width(s("40"))]);
        assert_eq!(ev(&["-s", "file", "-w", "40"]), vec![Event::Width(s("40"))]);
        // after `--` everything is an operand
        assert_eq!(ev(&["--", "-w", "40"]), vec![]);
        // a lone `-` is an operand, not an option
        assert_eq!(ev(&["-", "-w", "40"]), vec![Event::Width(s("40"))]);
    }

    #[test]
    fn prefix_value_is_consumed_but_not_recorded() {
        // `-p -x` takes `-x` as the prefix; `40` is then an operand
        assert_eq!(ev(&["-p", "-x", "40"]), vec![]);
        assert_eq!(ev(&["-p>x", "-w", "9"]), vec![Event::Width(s("9"))]);
        assert_eq!(ev(&["--prefix=>", "-g", "9"]), vec![Event::Goal(s("9"))]);
    }

    #[test]
    fn digit_ends_the_list() {
        // the digit error stops the replay; later options are not events. (`-2` as the
        // *first* token is the obsolete width form, so a digit away from `argv[1]` is what
        // ends the loop.)
        assert_eq!(ev(&["-s", "-2"]), vec![Event::Digit('2')]);
        assert_eq!(ev(&["file", "-2", "-w", "40"]), vec![Event::Digit('2')]);
        assert_eq!(
            ev(&["-w", "5", "-3x", "-g", "9"]),
            vec![Event::Width(s("5")), Event::Digit('3')]
        );
    }

    #[test]
    fn obsolete_width_from_the_first_token_is_a_width() {
        // `-2` / `-40` as `argv[1]` are the width form, never the digit error
        assert_eq!(
            ev(&["-2", "-w", "40"]),
            vec![Event::Width(s("2")), Event::Width(s("40"))]
        );
        assert_eq!(ev(&["-40"]), vec![Event::Width(s("40"))]);
    }
}
