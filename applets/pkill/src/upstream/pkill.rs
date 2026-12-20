// upstream: vendor/uutils-procps/src/uu/pkill/src/pkill.rs@7d9faf8e9d47f3bcedfed857d14cc4d63dc5b61c

// This file is part of the uutils procps package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

//! Three pieces of upstream's `pkill`, ported (docs/08 §1.1).
//!
//! Three pieces of upstream's `pkill` are here because `pkill`'s behaviour *is* those three
//! pieces; everything else is either `pgrep`'s matcher or the signal tables:
//!
//! | upstream | here |
//! |---|---|
//! | `handle_obsolete` (`pkill.rs:72-86`) | [`find_obsolete`], [`remove_at`] |
//! | `signal_by_name_or_value` in that scan | [`crate::signal::number_of`], which is core `signal_number` plus procps' `RTMIN`/`RTMIN+n`/`RTMAX-n` |
//! | `kill`'s two output lines (`pkill.rs:88-107`) | [`echo_line`], [`kill_failed`] |
//!
//! One deliberate difference from upstream, and it is a bug fix: upstream rewrites the
//! obsolete argument in place, `-9 x` to `--signal=9 x`, and leaves the rest to clap. Our
//! `--signal` takes a value and the command line allows values that look like options
//! (`args.rs::command`, needed for `pkill -f -w`), so clap would read a rewritten
//! `--signal`'s value out of the next word — `pkill --signal=-9 x` sends `TERM`, upstream's
//! `9`. procps *removes* the obsolete argument from `argv` (`pgrep.c:944-946`), so we find
//! it and remove it, which is what its `memmove` says.

use std::ffi::OsString;

/// What the obsolete `-SIGNAL` scan found: which word, spelled how, meaning which signal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Obsolete {
    /// Its index in the `argv` the scan was given.
    pub index: usize,
    /// The word as the user typed it, without the leading `-`.
    pub spec: OsString,
    /// The signal it names.
    pub number: i32,
}

/// Upstream's `handle_obsolete`: the first argument after the program name that is a `-`
/// followed by a signal name or number. Upstream walks `&mut args[1..]`; `argv` here is the
/// same tail the applet's `parse` is handed (`ParseCtx::args`, already without the program
/// name), so the walk is the whole slice.
///
/// Like upstream, the *value* of another option is a candidate: upstream checks every word
/// (`pkill -Q -9` takes `-9` as the signal), and so do we — see the test.
pub fn find_obsolete(argv: &[OsString]) -> Option<Obsolete> {
    for (index, a) in argv.iter().enumerate() {
        // The names are ASCII, so a word that is not text names no signal. Upstream's
        // `to_string_lossy` would fold the bytes it cannot show into `U+FFFD`, which is a
        // string that also names no signal; `to_str` refuses it at the door instead of
        // inventing a character (04 §7: no lossy conversion outside error text).
        let Some(text) = a.to_str() else { continue };
        let Some(rest) = text.strip_prefix('-') else {
            continue;
        };
        let rest = rest.to_string();
        // Upstream's `strip_prefix('-')` on a `String`; a bare `-` names nothing.
        if rest.is_empty() {
            continue;
        }
        if let Some(number) = crate::signal::number_of(&rest) {
            return Some(Obsolete {
                index,
                spec: OsString::from(rest),
                number,
            });
        }
    }
    None
}

/// Takes the found word out of `argv` and returns it (procps' `memmove`,
/// `pgrep.c:939-948`). The scan runs on the raw `argv`, the removal on the words the walk
/// reads (`args.rs`), which are the same length, so `T` is `OsString` or `String`.
pub fn remove_at<T>(argv: &mut Vec<T>, index: usize) -> T {
    argv.remove(index)
}

/// `pkill.rs:99-103`, `-e`: what one signalled process prints.
pub fn echo_line(name: &str, pid: u32) -> String {
    format!("{name} killed (pid {pid})")
}

/// `pkill.rs:95-97`, the `show!` for a signal that did not go through. procps says the same
/// (`pgrep.c:1168`, `xwarn(_("killing pid %ld failed"))`), and both prefixes are the
/// program name, which the core adds.
pub fn kill_failed(pid: u32, why: &str) -> String {
    format!("killing pid {pid} failed: {why}")
}

/// procps' 15-byte-name warning (`pgrep.c:808-812`, the `_()` text of both lines), named for
/// the program printing it: the option it suggests is its own, which is why the text is not
/// shared with `pgrep` but built the same way there (`applets/pgrep/src/matcher.rs`,
/// `Query::LONG_NAME_WARNING`) — procps builds it from `program_invocation_short_name`.
pub fn long_name_warning(prog: &str) -> String {
    format!(
        "pattern that searches for process name longer than 15 characters will result in zero \
         matches\nTry `{prog} -f' option to match against the complete command line."
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(w: &[&str]) -> Vec<OsString> {
        w.iter().map(OsString::from).collect()
    }

    /// Upstream's scan, on the forms `pkill -9 x` and `pkill -KILL x` (spec card §7.4).
    #[test]
    fn the_obsolete_signal_is_found_by_number_and_by_name() {
        for (w, spec, number) in [
            ("-9", "9", 9),
            ("-KILL", "KILL", 9),
            ("-TERM", "TERM", 15),
            ("-term", "term", 15),
            ("-SIGTERM", "SIGTERM", 15),
            ("-0", "0", 0),
            ("-HUP", "HUP", 1),
        ] {
            let found = find_obsolete(&argv(&[w, "sh"])).unwrap_or_else(|| panic!("{w}"));
            assert_eq!(found.index, 0, "{w}");
            assert_eq!(found.spec, OsString::from(spec), "{w}");
            assert_eq!(found.number, number, "{w}");
        }
        // The real-time and alias spellings are the platform's (`src/platform/`): `-RTMIN+1`
        // names a signal only where there is a real-time block, `-CLD` only where the table
        // knows the alias. The assertion is the same wherever it runs.
        let obsolete = |w: &str, spec: &str, number: i32| {
            let found = find_obsolete(&argv(&[w, "sh"])).unwrap_or_else(|| panic!("{w}"));
            assert_eq!(
                (found.index, &found.spec, found.number),
                (0, &OsString::from(spec), number),
                "{w}"
            );
        };
        if let Some(base) = crate::platform::RTMIN {
            obsolete("-RTMIN+1", "RTMIN+1", base + 1);
        }
        // The alias spellings, from the platform's table: `-CLD`, `-IO`, `-IOT` on Linux, each
        // with the number of the name it stands for.
        for &(alias, canonical) in crate::platform::SIGNAL_ALIASES {
            if let Some(n) = crate::signal::number_of(canonical) {
                obsolete(&format!("-{alias}"), alias, n);
            }
        }
    }

    /// What is not a signal stays an option or an operand. The bound is procps' numeric one
    /// (`local/signals.c:200`), so `-1` and `-64` are signals and `-95` is not — measured:
    /// `pkill -95 x` is `pkill: invalid option -- '9'`.
    // Upstream gates this on `#[cfg(all(test, unix))]`; the numbers it pins are procps'
    // numeric bound (`signal::number_of`), which is the same on every platform pkill builds
    // for, and 04 §6 keeps `target_os` out of everything but `src/platform/`.
    #[test]
    fn anything_else_is_not_an_obsolete_signal() {
        for w in [
            "-f",
            "-",
            "-95",
            "-TERMx",
            "-x",
            "--signal",
            "--signal=9",
            "sh",
            "-RTMAX",
            "-SIGFOO",
        ] {
            assert!(find_obsolete(&argv(&[w, "sh"])).is_none(), "{w}");
        }
        assert_eq!(find_obsolete(&argv(&["-1", "sh"])).unwrap().number, 1);
        assert_eq!(find_obsolete(&argv(&["-64", "sh"])).unwrap().number, 64);
    }

    /// Upstream scans every word, not only the first: the first match wins, wherever it is.
    #[test]
    fn the_first_signal_looking_word_anywhere_in_the_line() {
        let found = find_obsolete(&argv(&["-f", "-Q", "-9", "sh"])).expect("upstream's -Q -9");
        assert_eq!((found.index, found.number), (2, 9));
        assert_eq!(find_obsolete(&argv(&["-9", "-1", "-2"])).unwrap().index, 0);
    }

    /// procps removes it from `argv`, which is why `pkill --signal=-9 x` sends `-9`; see the
    /// module header for why this port does too.
    #[test]
    fn removing_it_leaves_the_rest_in_order() {
        let mut v = argv(&["-f", "-9", "sh"]);
        assert_eq!(remove_at(&mut v, 1), OsString::from("-9"));
        assert_eq!(v, argv(&["-f", "sh"]));
    }

    /// The two lines of output, exactly as upstream formats them.
    #[test]
    fn the_two_messages() {
        assert_eq!(echo_line("bash", 3383), "bash killed (pid 3383)");
        assert_eq!(
            kill_failed(7, "Operation not permitted"),
            "killing pid 7 failed: Operation not permitted"
        );
    }
}
