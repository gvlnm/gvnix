//! Signal names and numbers for pkill's two signal options (`-[sig]`, `--signal`) and for
//! the `signal` Str of the spec card's §4 row.
//!
//! procps keeps this in `local/signals.c`: [`number_of`] is its
//! `signal_name_to_number` (lines 156-203) and [`name_of`] is its `signal_number_to_name`
//! (lines 205-224). The name table itself is the core's — [`gvnix_sys::signal_number`] and
//! [`gvnix_sys::signal_name`] over `gvnix_sys::SIGNALS` (api-0.82, "Signal tables at the crate
//! root"), which are procps' 31 Linux names without the `SIG` prefix — so pkill does not
//! carry a second table. What the core does not have, and what is here, is the rest of what
//! those two procps functions do:
//!
//! - the three aliases (`CLD`, `IO`, `IOT`) and `EXIT`/`NULL` for 0,
//! - `RTMIN` and `RTMIN+n`, whose numbers are not in any table,
//! - the numeric range, which is *not* the range of real signals: procps answers any number
//!   `n` with `n + SIGRTMIN <= 127`, so `pkill -65 x` parses and `kill` then refuses it,
//! - and the `atoi` fallback that only `--signal` has (`signal_arg_number`, `pgrep.c:919-927`),
//!   which throws that range away for any value whose first byte is a digit.
//!
//! The `SIGRTMIN` of that bound is Linux's (`signal.h`: 34 on every Linux ABI in the kernel's
//! `uapi/asm/signal.h`). The platform's own facts — the three names that are aliases of
//! another signal, and `SIGRTMIN` — are in `src/platform/` (04 §6), so this file has no
//! `#[cfg]` in it: on a platform whose table has no real-time block, `RTMIN` and `RTMIN+n`
//! answer `None` because `platform::RTMIN` is `None`.

use crate::platform::{RTMIN, SIGNAL_ALIASES};
use gvnix_applet_api::{signal_name, signal_number};

/// procps' `opt_signal = SIGTERM` (`src/pgrep.c:70`), and upstream's `.unwrap_or(15)`
/// (`pkill.rs:175`): the signal a `pkill` with no signal option sends.
pub const DEFAULT: i32 = 15;

/// The number in procps' `num + SIGRTMIN > 127` (local/signals.c:184). Linux's `SIGRTMIN`,
/// which is what the reference's expression compares against wherever it runs; the names are
/// bounded by the platform's own base (`RTMIN`), this by the reference's arithmetic.
const RTMIN_BOUND: i64 = 34;

/// procps' `strcasecmp(name, "SIG")` prefix strip (`local/signals.c:161-162`), which happens
/// before every other test — so `SIGCLD` is `CLD` and `SIGRTMIN+1` is `RTMIN+1`.
fn strip_sig(s: &str) -> &str {
    // The bytes compared are ASCII, so the cut after them is a char boundary.
    if s.as_bytes()
        .get(..3)
        .is_some_and(|b| b.eq_ignore_ascii_case(b"SIG"))
    {
        &s[3..]
    } else {
        s
    }
}

/// The number procps' `signal_name_to_number` answers for `s`, or `None` where it answers
/// `-1` — which is what pkill turns into `Unknown signal "s".` (`pgrep.c:919-929`) or, in the
/// obsolete scan, into an argument that is not a signal at all.
///
/// The order is procps' exactly: strip `SIG`, the three aliases, the table, `RTMIN`,
/// `EXIT`/`NULL`, `RTMIN+n`, then the number. `signal_number` in the core is the `SIG`-strip
/// plus table step, so it does the lookup rather than a copy of the table.
pub fn number_of(s: &str) -> Option<i32> {
    let bare = strip_sig(s);
    // local/signals.c:164-169, the names the table leaves out. The number is looked up under
    // the name the alias stands for, so a platform without that signal has no alias either.
    for (alias, name) in SIGNAL_ALIASES {
        if bare.eq_ignore_ascii_case(alias) {
            return named(name);
        }
    }
    if bare.eq_ignore_ascii_case("RTMIN") {
        return RTMIN;
    }
    if bare.eq_ignore_ascii_case("EXIT") || bare.eq_ignore_ascii_case("NULL") {
        // local/signals.c:184-188, both 0: "AIX has NULL; Solaris has EXIT"
        return Some(0);
    }
    if let Some(n) = signal_number(bare) {
        return Some(n);
    }
    // local/signals.c:190-194: `RTMIN+` hands the rest to the numeric path with SIGRTMIN as
    // the offset, so `RTMIN+3` is 37 and `RTMIN+93` is 127.
    let (rest, offset) = match (RTMIN, strip_rtmin_plus(bare)) {
        (Some(base), Some(rest)) => (rest, base),
        (None, Some(_)) => return None, // no real-time block on this platform to add to
        (_, None) => (bare, 0),
    };
    // local/signals.c:196-199: `strtol(name, &endp, 10)`, and `*endp || endp == name` is not
    // valid. strtol skips leading whitespace, which is why `pkill --signal " 9" x` and the
    // obsolete `pkill "- 9" x` both take signal 9 (measured: neither says anything).
    let (val, whole) = strtol(rest)?;
    if !whole {
        return None; // glibc's `*endp`: text after the digits is not a number
    }
    // local/signals.c:200-202, `val < 0 || val + SIGRTMIN > 127`, written as the comparison C
    // overflows on for a value near `LONG_MAX`. What glibc answers there is the wrapped
    // `LONG_MIN + 34`; neither it nor the refusal is a signal `kill` takes, and `atoi` reaches
    // the same number from the other side (`signal_arg_number`).
    if !(0..=(127 - RTMIN_BOUND)).contains(&val) {
        return None;
    }
    Some(val as i32 + offset)
}

/// `src/pgrep.c:919-927`, what `--signal` accepts where [`number_of`] answers `-1`: a value
/// whose *first* byte is a digit goes to `atoi` instead, which has no bound at all. Measured
/// against the reference: `pkill --signal 94 nosuchproc`, `100`, `2147483647`, `9a` (9) and
/// `0x10` (0) all take the signal and go on to look for processes, each ending 1 on no match;
/// `--signal=-1` and `--signal foo` are the `Unknown signal` line, because `isdigit` looks at
/// the first byte only. The obsolete `-[signal]` scan (`pgrep.c:820-836`) has no such
/// fallback, which is why `pkill -95 x` is `invalid option -- '9'`.
///
/// A number past the real range is accepted and then refused by `kill` (`EINVAL`); it is only
/// the *name* of such a number that has no way to be wrong, and [`name_of`] masks it with
/// `0x7f` exactly as procps does.
pub fn signal_arg_number(s: &str) -> Option<i32> {
    match number_of(s) {
        Some(n) => Some(n),
        None if s.as_bytes().first().is_some_and(u8::is_ascii_digit) => Some(atoi(s)),
        None => None,
    }
}

/// glibc's `strtol(s, &end, 10)`: leading ASCII whitespace, an optional sign, then decimal
/// digits. `None` is its `end == s`, no digits at all. The `bool` says whether the digits ran
/// to the end of the text, which is what `signal_name_to_number` tests as `*endp` and `atoi`
/// never looks at. A magnitude past `long` saturates, as glibc's does.
fn strtol(s: &str) -> Option<(i64, bool)> {
    let b = s.as_bytes();
    // `strtol` skips the `isspace` bytes, and only in front
    let n = b.iter().position(|&c| !c.is_ascii_whitespace())?;
    let (neg, digits) = match b.get(n) {
        Some(b'-') => (true, &b[n + 1..]),
        Some(b'+') => (false, &b[n + 1..]),
        _ => (false, &b[n..]),
    };
    let end = digits
        .iter()
        .position(|&c| !c.is_ascii_digit())
        .unwrap_or(digits.len());
    if end == 0 {
        return None; // `endp == name`: not a number
    }
    let mag = std::str::from_utf8(&digits[..end])
        .ok()?
        .parse::<u128>()
        .ok()?;
    // A magnitude past `i128` is past `long` too, and glibc saturates there; the exact
    // saturated value only matters through the `as i32` in `atoi`, and every value in this
    // range lands on the same `i64::MAX` / `i64::MIN` one step later.
    let v = i128::try_from(mag).unwrap_or(i128::MAX);
    let v = if neg { -v } else { v };
    let v = i64::try_from(v).unwrap_or(if neg { i64::MIN } else { i64::MAX });
    Some((v, end == digits.len()))
}

/// glibc's `atoi`, which is `(int) strtol(…, 10)`: no bound, text after the digits ignored
/// (`9a` is 9, `0x10` is 0), and the `long` cut to an `int`, so `99999999999999999999` is `-1`
/// the way `int` wraps on every ABI gvnix builds on. None of those is a signal `kill` takes;
/// that is exactly the step pgrep.c:921-922 waves through and `skill` then refuses.
fn atoi(s: &str) -> i32 {
    strtol(s).map_or(0, |(v, _)| v as i32)
}

/// The `RTMIN+` prefix test of `local/signals.c:190`, case-insensitively, giving the text
/// after it.
fn strip_rtmin_plus(s: &str) -> Option<&str> {
    // ASCII bytes compared, so the cut after them is a char boundary; `RTMIN+` with nothing
    // after it stays the empty text, which is what makes the numeric path refuse it.
    if s.as_bytes()
        .get(..6)
        .is_some_and(|b| b.eq_ignore_ascii_case(b"RTMIN+"))
    {
        Some(&s[6..])
    } else {
        None
    }
}

/// An alias, read as the name it stands for (`signal.h`'s two spellings of one number): a
/// platform whose table has no `SIGCHLD` has no `CLD` either.
fn named(name: &str) -> Option<i32> {
    signal_number(name)
}

/// procps' `signal_number_to_name`, which is what the spec card's §4 `signal` Str holds
/// ("signal name, `0` for the check") and what a future `kill` will print: the table's name
/// with no `SIG` prefix (`TERM`, `CHLD`), `RTMIN` for 34, `RTMIN+n` for everything else
/// unnamed, and `0` for the null signal, which has no table entry (`local/signals.c:210-223`).
///
/// Two details of those 20 lines are worth keeping exactly: the argument is masked with
/// `0x7f` first (line 207, "need to process exit values too"), and the `RTMIN+n` is printed
/// with a plain `%d`, so the two numbers below `RTMIN` that no ABI names come out as
/// `RTMIN+-2` and `RTMIN+-1`.
pub fn name_of(n: i32) -> String {
    let n = n & 0x7f; // local/signals.c:207
    if n == 0 {
        return "0".into();
    }
    if let Some(name) = signal_name(n) {
        return name.to_string();
    }
    match rtmin() {
        Some(base) if n == base => "RTMIN".into(),
        Some(base) => format!("RTMIN+{}", n - base),
        // No real-time block to name around, so nothing past the table has a name. procps is a
        // Linux program; the number is what this module can honestly say off Linux.
        None => n.to_string(),
    }
}

/// The platform's `SIGRTMIN` (`src/platform/`), which is `None` where there is none.
fn rtmin() -> Option<i32> {
    RTMIN
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_is_sigterm() {
        assert_eq!(DEFAULT, 15);
        assert_eq!(number_of("TERM"), Some(DEFAULT));
        assert_eq!(name_of(DEFAULT), "TERM");
    }

    /// The names procps spells, and the number each is. The table is the core's, so on a
    /// platform whose table holds only the POSIX-common seven the rest are skipped rather than
    /// asserted away: the file's only platform-conditional tests are the ones that read
    /// `signal_name`/`RTMIN` at run time, because 04 §6 keeps `#[cfg]` in `src/platform/`.
    #[test]
    fn every_name_the_table_has() {
        for (name, num) in [
            ("HUP", 1),
            ("INT", 2),
            ("QUIT", 3),
            ("ILL", 4),
            ("TRAP", 5),
            ("ABRT", 6),
            ("BUS", 7),
            ("FPE", 8),
            ("KILL", 9),
            ("USR1", 10),
            ("SEGV", 11),
            ("USR2", 12),
            ("PIPE", 13),
            ("ALRM", 14),
            ("TERM", 15),
            ("STKFLT", 16),
            ("CHLD", 17),
            ("CONT", 18),
            ("STOP", 19),
            ("TSTP", 20),
            ("TTIN", 21),
            ("TTOU", 22),
            ("URG", 23),
            ("XCPU", 24),
            ("XFSZ", 25),
            ("VTALRM", 26),
            ("PROF", 27),
            ("WINCH", 28),
            ("POLL", 29),
            ("PWR", 30),
            ("SYS", 31),
        ] {
            if signal_name(num).is_none() {
                continue; // this platform's table does not hold the signal at all
            }
            assert_eq!(number_of(name), Some(num), "{name}");
            assert_eq!(number_of(&format!("SIG{name}")), Some(num), "SIG{name}");
            assert_eq!(
                number_of(&name.to_ascii_lowercase()),
                Some(num),
                "{name} lower"
            );
            assert_eq!(name_of(num), name, "{num}");
        }
    }

    /// `local/signals.c:164-169`: the names `sigtable` leaves out (`src/platform/` says which,
    /// on Linux all three) and the `SIG` prefix that is stripped before them.
    #[test]
    fn the_aliases() {
        for (alias, canonical) in SIGNAL_ALIASES {
            for spelling in [
                alias.to_string(),
                alias.to_ascii_lowercase(),
                format!("SIG{alias}"),
                format!("sig{alias}"),
            ] {
                assert_eq!(
                    number_of(&spelling),
                    signal_number(canonical),
                    "{spelling} is {canonical}"
                );
            }
        }
        // An alias is not a name of its own going the other way: the number keeps the name the
        // table has, so 17 prints as CHLD and 29 as POLL, never CLD or IO. On Linux, where
        // those two numbers exist, that is `assert_eq!(name_of(17), "CHLD")`.
        for (_, canonical) in SIGNAL_ALIASES {
            if let Some(n) = signal_number(canonical) {
                assert_eq!(name_of(n), *canonical, "{canonical}");
            }
        }
    }

    /// The numbers, with procps' bound: `val < 0 || val + SIGRTMIN > 127` is refused, so
    /// 0 to 93 answer and 94 does not. Measured against the reference: `pkill -64 x` parses,
    /// `pkill -95 x` is `invalid option -- '9'`.
    #[test]
    fn the_numbers() {
        for n in 0..=93 {
            assert_eq!(number_of(&n.to_string()), Some(n), "{n}");
        }
        assert_eq!(number_of("94"), None, "94 + 34 is past procps' 127");
        assert_eq!(number_of("1000"), None);
        assert_eq!(number_of("-1"), None, "a negative is not a signal");
        assert_eq!(number_of("+9"), Some(9), "strtol takes the sign");
        assert_eq!(
            number_of("99999999999999999999"),
            None,
            "past long, so not valid"
        );
        // strtol skips leading whitespace before the sign and the digits, which is why the
        // obsolete `pkill "- 9" x` takes signal 9 (`pgrep.c:820-836` hands it the text after
        // the `-`) and `pkill --signal " 9" x` does too
        assert_eq!(number_of(" 9"), Some(9));
        assert_eq!(number_of("\t12"), Some(12));
        assert_eq!(number_of(" -3"), None, "negative, so `val < 0`");
        assert_eq!(
            number_of("9 \n"),
            None,
            "glibc's `*endp`: trailing junk is not valid"
        );
    }

    /// `src/pgrep.c:919-927`: the value of `--signal` that the table refuses is `atoi`'d when
    /// its first byte is a digit. Measured with
    /// `cargo xtask gnu-run pkill -- --signal <v> nosuchproc`: 94, 100, 2147483647, `9a` and
    /// `0x10` are all accepted (the run ends 1, on no match); `-1` and `foo` are the
    /// `Unknown signal` line.
    #[test]
    fn signal_arg_has_no_numeric_bound() {
        for (s, n) in [
            ("94", 94),
            ("100", 100),
            ("2147483647", 2147483647),
            ("9a", 9),
            ("0x10", 0),
            ("007", 7),
            ("99999999999999999999", -1),
            ("TERM", 15),
            ("rtmin+3", 37),
            (" 9", 9),
        ] {
            assert_eq!(signal_arg_number(s), Some(n), "{s}");
        }
        for s in ["-1", "foo", "", " ", "+9x", "x9"] {
            assert_eq!(signal_arg_number(s), None, "{s:?}");
        }
        // `-0` is 0 to strtol, and 0 is in range, so it is the null signal and not an error
        assert_eq!(signal_arg_number("-0"), Some(0));
        // the name of an accepted-but-not-real number is procps' masked one, not an error
        assert_eq!(name_of(94), "RTMIN+60");
        assert_eq!(name_of(2147483647), "RTMIN+93", "the 0x7f mask");
    }

    /// `EXIT` and `NULL` are 0 (`local/signals.c:184-188`), and 0 names itself back.
    #[test]
    fn the_null_signal() {
        for s in ["0", "EXIT", "exit", "SIGEXIT", "NULL", "null"] {
            assert_eq!(number_of(s), Some(0), "{s}");
        }
        assert_eq!(name_of(0), "0");
    }

    /// `RTMIN` and `RTMIN+n` (`local/signals.c:181, 190-194`), and what is not one. Every
    /// number is stated from the platform's base, so the assertions say the same thing on a
    /// platform with no real-time block (none) as on Linux (34).
    #[test]
    fn the_real_time_spellings() {
        let Some(base) = RTMIN else {
            for s in [
                "RTMIN",
                "rtmin",
                "SIGRTMIN",
                "RTMIN+0",
                "RTMIN+3",
                "sigrtmin+3",
            ] {
                assert_eq!(number_of(s), None, "{s} — no real-time block here");
            }
            return;
        };
        assert_eq!(number_of("RTMIN"), Some(base));
        assert_eq!(number_of("rtmin"), Some(base));
        assert_eq!(number_of("SIGRTMIN"), Some(base));
        assert_eq!(number_of("RTMIN+0"), Some(base));
        assert_eq!(number_of("RTMIN+3"), Some(base + 3));
        assert_eq!(number_of("sigrtmin+3"), Some(base + 3));
        assert_eq!(
            number_of("RTMIN+93"),
            Some(base + 93),
            "procps' bound on the offset, not kill's on the signal: 127 on Linux"
        );
        assert_eq!(number_of("RTMIN+94"), None);
        // RTMAX is not a name procps knows at all, with or without an offset
        for s in [
            "RTMAX", "RTMAX-2", "SIGRTMAX", "RTMIN+", "RTMIN+x", "RTMIN-1",
        ] {
            assert_eq!(number_of(s), None, "{s}");
        }
    }

    /// The names of the numbers no table entry has (`local/signals.c:216-222`).
    #[test]
    fn the_names_of_the_unnamed_numbers() {
        let Some(base) = RTMIN else {
            assert_eq!(name_of(34), "34", "no real-time block to name around");
            return;
        };
        assert_eq!(name_of(base), "RTMIN");
        assert_eq!(name_of(base + 3), "RTMIN+3");
        assert_eq!(
            name_of(base + 30),
            "RTMIN+30",
            "the top of the real-time range"
        );
        assert_eq!(
            name_of(base + 59),
            "RTMIN+59",
            "a number pkill accepts and kill refuses"
        );
        // the two numbers below the base, printed with procps' plain `%d`
        assert_eq!(name_of(base - 2), "RTMIN+-2");
        assert_eq!(name_of(base - 1), "RTMIN+-1");
        assert_eq!(
            name_of(127),
            format!("RTMIN+{}", 127 - base),
            "the 0x7f mask"
        );
        assert_eq!(
            name_of(-1),
            format!("RTMIN+{}", 127 - base),
            "& 0x7f first, as procps says"
        );
    }

    #[test]
    fn what_names_nothing() {
        for s in [
            "", "bogus", "SIG", "-", "9x", "RTMAX", "TERMx", "TERM+", " 9x", "  ",
        ] {
            assert_eq!(number_of(s), None, "{s:?}");
        }
    }
}
