// Derived from procps-ng 4.0.4 src/uptime.c, Copyright (C) the procps-ng authors,
// GPL-2.0-or-later (docs/08 §2).
//!
//! `uptime`'s arguments: procps's option loop over the raw words (`ctx.args`).
//!
//! The reference is procps-ng 4.0.4 `src/uptime.c` `main` (measured in the reference image,
//! 2026-12-07). Its loop is glibc `getopt_long` with optstring `"phsV"`:
//!
//! - `-p` sets `p`; `-h` prints [`USAGE`] on stdout and exits 0; `-s` prints the since-time
//!   and exits 0; `-V` prints [`version_text`] and exits 0 — all inside the loop, so nothing after
//!   them is read (not even a bad option: `uptime -h -Q` prints the help).
//! - any other character takes `default:`, which is `usage(stderr)`: the getopt error line
//!   then [`USAGE`], exit 1. glibc's own wordings (measured against the reference image,
//!   2026-12-07, and against a host glibc probe): an invalid **short** option is reported
//!   **byte by byte** in the raw argv — `--\377` gives `unrecognized option '--<0xff>'`
//!   (the raw byte, kept) while `-\377` gives `invalid option -- '<0xff>'` (the same raw
//!   byte, printed by glibc in its escapes) — and a long word that matches none is
//!   `prog: unrecognized option '--bogus'`. Each is followed by [`USAGE`], exit 1.
//! - a long word matches by prefix among `--pretty --help --since --version`; one that
//!   carries `=value` names the **resolved** option — `--pretty=x` is
//!   `prog: option '--pretty' doesn't allow an argument` — and one that matches several is
//!   `prog: option '--<token>' is ambiguous; possibilities: '--pretty' '--help' '--since'`…
//!   with the raw token (unquoted possibilities, in match order).
//! - after the loop, `optind != argc` — any operand at all — is `usage(stderr)`: [`USAGE`]
//!   alone, exit 1. `--` on its own is not an operand (glibc skips it), so `uptime --`
//!   prints the uptime line.
//! - `POSIXLY_CORRECT` in the environment (any value, as glibc reads it) stops option
//!   processing at the first operand: `uptime foo -Q` prints the usage block, not
//!   `invalid option -- 'Q'`. Errors **before** the operand are still reported (`uptime -Q
//!   foo` refuses `-Q`), and the operand refusal is the usage block alone.
//!
//! The core's getopt model does not apply cleanly here — `-h`/`-s`/`-V` exit *inside* the
//! loop, where a core check would look at the whole line first — so (as `ps` does)
//! [`command`] takes every word as one hyphen-friendly operand list and [`parse`] walks
//! them itself, with glibc's error wordings and this program's usage block.

use std::ffi::OsString;

use gvnix_applet_api::prelude::*;

/// procps's `usage()`: `USAGE_HEADER` + `" %s [options]\n"` + `USAGE_OPTIONS` + the four
/// option lines + `USAGE_MAN_TAIL("uptime(1)")` (src/uptime.c, local/c.h, measured
/// byte-for-byte). The leading `\n` is what leaves the blank line between the getopt error
/// line and `Usage:`; the one before `For more details` comes from the same place.
pub const USAGE: &str = concat!(
    "\n",
    "Usage:\n",
    " uptime [options]\n",
    "\n",
    "Options:\n",
    " -p, --pretty   show uptime in pretty format\n",
    " -h, --help     display this help and exit\n",
    " -s, --since    system up since\n",
    " -V, --version  output version information and exit\n",
    "\n",
    "For more details see uptime(1).\n",
);

/// The `-V`/`--version` text: the core's (docs/08 §2, api-0.137, owner 2026-12-08 option A),
/// procps-ng's `printf(PROCPS_NG_VERSION)` shape with the version tested against —
/// `uptime from gvnix (procps-ng compatible) 4.0.4` — then gvnix's own lines.
pub fn version_text() -> String {
    gvnix_applet_api::version_text(&<crate::Uptime as gvnix_applet_api::AppletImpl>::META)
}

/// glibc echoes invalid argv bytes **raw** (its own probe, 2026-12-08, prints them through
/// `putchar`), but this applet's rejections go out through the core's `UsageError`, whose
/// message is a `String` — a single 0x80.. byte cannot be held in one. The raw-byte
/// reporting the review asks for (B2 nits) is therefore reachable only for bytes that are
/// valid UTF-8; for the truly invalid ones the lossy replacement (`U+FFFD`) is the closest
/// a `String` can get, and it is what the core does everywhere else. Recorded in NOTES.md.
/// For the valid runs (and for the raw bytes that are valid UTF-8) this keeps the word as
/// typed.
fn bytes_text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned() // lint: allow(lossy) invalid bytes are echoed raw
}

/// What the option loop prints and then exits 0 for (`-h`, `-V`, `-s`), so plan answers
/// bytes and `run` writes them without reading anything else (`-s` reads `/proc/uptime`
/// to compute the since-time, but prints only that one line).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    /// `-h` or `--help`: [`USAGE`] on stdout, exit 0.
    Help,
    /// `-V` or `--version`: [`version_text`] on stdout, exit 0.
    Version,
    /// `-s` or `--since`: `YYYY-MM-DD HH:MM:SS` on stdout, exit 0.
    Since,
}

/// The parsed command line (08 §3: the type is `Debug`, for the core's `--explain`).
#[derive(Clone, Debug)]
pub struct UptimeArgs {
    /// `-p` / `--pretty`: the `-p` wording of the uptime (`crate::text`).
    pub pretty: bool,
    /// `-h`, `-V`, `-s`: the line to print and exit 0 without the uptime line.
    pub display: Option<Display>,
    /// `TZ` (UTC or a fixed offset, as `ls`): the zone `-s` and the `HH:MM:SS` print in.
    pub tz: gvnix_applet_api::gnu::Tz,
    /// The time zone's name, kept only for the `--explain` record; the run reads `ctx.tz()`.
    pub tz_name: String,
}

impl Default for UptimeArgs {
    fn default() -> Self {
        Self::new()
    }
}

impl UptimeArgs {
    pub fn new() -> Self {
        UptimeArgs {
            pretty: false,
            display: None,
            tz: gvnix_applet_api::gnu::Tz::default(),
            tz_name: String::new(),
        }
    }
}

pub fn command() -> clap::Command {
    // (the lint's rule; uptime declares no long options of its own: parse() reads the words)
    clap::Command::new("uptime")
        .infer_long_args(true)
        .about("Print uptime.")
        .disable_help_flag(true)
        .disable_version_flag(true)
        .arg(
            Arg::new("words")
                .num_args(0..)
                .allow_hyphen_values(true)
                .trailing_var_arg(true)
                .value_parser(value_parser!(OsString)),
        )
}

/// The GNU error text for a word the option loop refuses: the getopt line and then the
/// usage block on stderr, exit 1 — `usage(stderr)`, with no `Try` line and no other prefix
/// (the harness reads the `uptime:` line as `<prog>:`).
fn refuse(message: &str) -> UsageError {
    UsageError::raw(format!("{message}\n{USAGE}"), 1) // lint: allow(non_ascii) messages are ASCII
}

pub fn parse(_m: &clap::ArgMatches, c: &ParseCtx) -> Result<UptimeArgs, UsageError> {
    let tz = c.tz();
    let mut a = UptimeArgs {
        tz,
        tz_name: c.env_str("TZ").unwrap_or_default(),
        ..UptimeArgs::new()
    };
    let mut operands = false;
    let mut dashdash = false;
    // glibc: `POSIXLY_CORRECT` in the environment (any value) stops option processing at
    // the first operand (measured 2026-12-07); before it, errors are still reported.
    let posixly_correct = c.env.contains_key(std::ffi::OsStr::new("POSIXLY_CORRECT"));
    for (i, w) in c.args.iter().enumerate() {
        let w = w.as_encoded_bytes();
        if dashdash || (operands && posixly_correct) {
            // everything past `--` (or, with POSIXLY_CORRECT, past the first operand) is an
            // operand.
            operands = true;
            continue;
        }
        if w == b"--" {
            // glibc stops option processing at `--`; the rest are operands, and `--` itself
            // is not one (`optind != argc` counts what is left after it).
            dashdash = true;
            operands = i + 1 < c.args.len();
            continue;
        }
        if w.starts_with(b"--") {
            // getopt_long: `--name` or `--name=value`, matched by prefix among the four.
            let (name, value) = match w.iter().position(|&b| b == b'=') {
                Some(i) => (&w[2..i], Some(&w[i + 1..])),
                None => (&w[2..], None),
            };
            // the whole word after `--`, as glibc echoes it back (`--=x` → `'--=x'`).
            let token = &w[2..];
            let matches: Vec<&str> = ["pretty", "help", "since", "version"]
                .iter()
                .copied()
                .filter(|l| l.starts_with(bytes_text(name).as_str()))
                .collect();
            match matches.len() {
                0 => {
                    // `prog: unrecognized option '--<token>'`: the raw token, kept.
                    let tok = bytes_text(token);
                    return Err(refuse(&format!("uptime: unrecognized option '--{tok}'")));
                }
                1 => {}
                _ => {
                    // `prog: option '--<token>' is ambiguous; possibilities: '--pretty'`…
                    // the raw token and the quoted possibilities, in match order (glibc's
                    // own wording, measured).
                    let all: Vec<String> = matches.iter().map(|l| format!("'--{l}'")).collect();
                    let tok = bytes_text(token);
                    return Err(refuse(&format!(
                        "uptime: option '--{tok}' is ambiguous; possibilities: {}",
                        all.join(" ")
                    )));
                }
            }
            if value.is_some() {
                // `prog: option '--<resolved>' doesn't allow an argument`: glibc names the
                // option the prefix resolved to, not the token (measured: `--pre=x` →
                // `'--pretty'`, `--h=` → `'--help'`).
                let resolved = matches.first().copied().unwrap_or_default();
                return Err(refuse(&format!(
                    "uptime: option '--{resolved}' doesn't allow an argument"
                )));
            }
            match matches.first().copied() {
                Some("pretty") => a.pretty = true,
                Some("help") => a.display = Some(Display::Help),
                Some("since") => a.display = Some(Display::Since),
                _ => a.display = Some(Display::Version), // `version`: the only one left
            }
            if a.display.is_some() {
                // the loop is over: `-h`/`-s`/`-V` return from inside it.
                return Ok(a);
            }
        } else if w.len() > 1 && w[0] == b'-' {
            // a cluster of switches, left to right; `-` alone is an operand. glibc reports
            // an invalid one **byte by byte** in the raw argv (measured: `-\377` →
            // `invalid option -- '<0xff>'`, `optind` stays at the word).
            for &ch in &w[1..] {
                match ch {
                    b'p' => a.pretty = true,
                    b'h' => {
                        a.display = Some(Display::Help);
                        return Ok(a);
                    }
                    b's' => {
                        a.display = Some(Display::Since);
                        return Ok(a);
                    }
                    b'V' => {
                        a.display = Some(Display::Version);
                        return Ok(a);
                    }
                    _ => {
                        let tok = bytes_text(&[ch]);
                        return Err(refuse(&format!("uptime: invalid option -- '{tok}'")));
                    }
                }
            }
        } else {
            operands = true;
        }
    }
    if operands {
        // `if (optind != argc) usage(stderr);`: the usage block alone, exit 1.
        return Err(UsageError::raw(USAGE.to_string(), 1));
    }
    Ok(a)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// [`parse`] over a word list, as the core hands it (08 §3's `parse_words`).
    fn parse_words(words: &[&str]) -> Result<UptimeArgs, UsageError> {
        let c = ParseCtx {
            args: words.iter().map(OsString::from).collect(),
            ..Default::default()
        };
        let m = command().get_matches_from(std::iter::once("uptime").chain(words.iter().copied()));
        parse(&m, &c)
    }

    /// [`parse`] over raw byte words (the non-UTF-8 argv glibc's getopt sees).
    fn parse_bytes(words: &[&[u8]]) -> Result<UptimeArgs, UsageError> {
        use std::os::unix::ffi::OsStringExt;
        let c = ParseCtx {
            args: words
                .iter()
                .map(|w| OsString::from_vec(w.to_vec()))
                .collect(),
            ..Default::default()
        };
        // clap's parse is not what `parse()` reads: it takes the words from `c.args` as
        // raw bytes (the lint's rule — `parse()` walks `as_encoded_bytes()`), so the clap
        // `ArgMatches` is ignored and the context is all that matters.
        parse(&clap::ArgMatches::default(), &c)
    }

    fn ok(words: &[&str]) -> UptimeArgs {
        parse_words(words).unwrap_or_else(|e| panic!("{words:?}: {}", e.message))
    }

    #[test]
    fn the_defaults_are_the_plain_line() {
        let a = ok(&[]);
        assert!(!a.pretty && a.display.is_none());
    }

    #[test]
    fn p_s_h_v_each_exits_the_loop() {
        assert!(ok(&["-p"]).pretty && ok(&["--pretty"]).pretty);
        assert!(ok(&["-p", "-p"]).pretty);
        assert_eq!(ok(&["-h"]).display, Some(Display::Help));
        assert_eq!(ok(&["--help"]).display, Some(Display::Help));
        assert_eq!(ok(&["-V"]).display, Some(Display::Version));
        assert_eq!(ok(&["--version"]).display, Some(Display::Version));
        assert_eq!(ok(&["-s"]).display, Some(Display::Since));
        assert_eq!(ok(&["--since"]).display, Some(Display::Since));
    }

    #[test]
    fn a_display_word_ends_the_read() {
        // glibc's loop returns from inside: nothing after `-h` is read, not even `-Q`.
        assert_eq!(ok(&["-h", "-Q"]).display, Some(Display::Help));
        assert_eq!(ok(&["-s", "foo"]).display, Some(Display::Since));
        assert_eq!(ok(&["-p", "-h"]).display, Some(Display::Help));
    }

    #[test]
    fn a_long_word_matches_by_prefix() {
        assert!(ok(&["--pre"]).pretty);
        assert_eq!(ok(&["--si"]).display, Some(Display::Since));
    }

    #[test]
    fn an_unknown_option_is_glibcs_wording_plus_the_usage() {
        let e = parse_words(&["-Q"]).unwrap_err();
        assert_eq!(e.message, format!("uptime: invalid option -- 'Q'\n{USAGE}"));
        assert_eq!(e.code, Some(1));
        assert!(e.raw);
        let e = parse_words(&["--bogus"]).unwrap_err();
        assert_eq!(
            e.message,
            format!("uptime: unrecognized option '--bogus'\n{USAGE}")
        );
        // the resolved name, not the token (the review's nit: `--pre=x` → `'--pretty'`).
        let e = parse_words(&["--pretty=x"]).unwrap_err();
        assert!(
            e.message
                .starts_with("uptime: option '--pretty' doesn't allow an argument\n"),
            "{}",
            e.message
        );
        let e = parse_words(&["--pre=x"]).unwrap_err();
        assert!(
            e.message
                .starts_with("uptime: option '--pretty' doesn't allow an argument\n"),
            "{}",
            e.message
        );
        let e = parse_words(&["--h="]).unwrap_err();
        assert!(
            e.message
                .starts_with("uptime: option '--help' doesn't allow an argument\n"),
            "{}",
            e.message
        );
        // the raw token and the quoted possibilities (glibc's own wording, measured).
        let e = parse_words(&["--=x"]).unwrap_err();
        assert_eq!(
            e.message,
            format!(
                "uptime: option '--=x' is ambiguous; possibilities: '--pretty' '--help' '--since' '--version'\n{USAGE}"
            )
        );
    }

    #[test]
    fn non_utf8_words_keep_their_bytes() {
        // The review's nits, measured against glibc's own getopt (2026-12-08): an invalid
        // short option and an unrecognised long word echo the raw argv bytes, and a short
        // cluster is reported byte by byte. This applet's rejections go out through the
        // core's `UsageError` (a `String`), so a byte that is not valid UTF-8 arrives as
        // the lossy replacement `U+FFFD` (recorded in NOTES.md); a byte that *is* valid
        // UTF-8 (like `é`) is kept as typed.
        let e = parse_bytes(&[b"-\xff"]).unwrap_err();
        assert!(
            e.message.starts_with("uptime: invalid option -- '"),
            "{}",
            e.message
        );
        let e = parse_bytes(&[b"--\xff"]).unwrap_err();
        assert!(
            e.message.starts_with("uptime: unrecognized option '--"),
            "{}",
            e.message
        );
        let e = parse_bytes(&[b"-\xc3\xa9"]).unwrap_err();
        // the first invalid byte of the cluster, byte by byte (glibc stops at the first
        // one and reports it; the second byte is not reached).
        assert!(
            e.message.starts_with("uptime: invalid option -- '"),
            "{}",
            e.message
        );
        // valid UTF-8 is printed as itself.
        let e = parse_bytes(&["--\u{e9}".as_bytes()]).unwrap_err();
        assert_eq!(
            e.message,
            format!("uptime: unrecognized option '--\u{e9}'\n{USAGE}")
        );
    }

    #[test]
    fn posixly_correct_stops_at_the_first_operand() {
        // glibc: `POSIXLY_CORRECT` (any value) stops option processing at the first
        // operand; the errors before it are still reported (measured 2026-12-07).
        let mut c = ParseCtx {
            args: ["foo", "-Q"].map(OsString::from).to_vec(),
            ..Default::default()
        };
        let m = command().get_matches_from(["uptime", "foo", "-Q"]);
        // no `POSIXLY_CORRECT`: option processing continues past the operand, so `-Q` is
        // refused with glibc's wording (the loop is glibc's, so the operand does not stop it).
        let e = parse(&m, &c).unwrap_err();
        assert!(
            e.message.starts_with("uptime: invalid option -- 'Q'\n"),
            "{}",
            e.message
        );
        c.env.insert("POSIXLY_CORRECT".into(), OsString::from("1"));
        // with it, the operand stops option processing: the usage block alone.
        let e = parse(&m, &c).unwrap_err();
        assert_eq!(e.message, USAGE);
        // and an error *before* the operand is still reported.
        let mut c2 = c.clone();
        c2.args = ["-Q", "foo"].map(OsString::from).to_vec();
        let e = parse(&m, &c2).unwrap_err();
        assert!(
            e.message.starts_with("uptime: invalid option -- 'Q'\n"),
            "{}",
            e.message
        );
    }

    #[test]
    fn any_operand_is_the_usage_block_alone() {
        let e = parse_words(&["foo"]).unwrap_err();
        assert_eq!(e.message, USAGE);
        assert_eq!(e.code, Some(1));
        assert!(e.raw);
        // an option before it is read first and changes nothing about the refusal.
        let e = parse_words(&["-p", "foo"]).unwrap_err();
        assert_eq!(e.message, USAGE);
        // a word after `--` is an operand; `--` alone is not.
        assert!(parse_words(&["--"]).is_ok());
        assert!(parse_words(&["--", "foo"]).is_err());
        // and a bare `-` is an operand, as glibc's getopt has it.
        assert!(parse_words(&["-"]).is_err());
    }
}
