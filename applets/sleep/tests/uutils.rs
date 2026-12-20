// upstream: tests/by-util/test_sleep.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
//! Upstream tests ported from uutils (08 §4 step 9.2), copied with only three kinds of
//! change, each marked `// gvnix:` at the point where it happens:
//!
//! 1. the import: `uutests::new_ucmd` → `gvnix_test::new_ucmd`;
//! 2. the quoting inside GNU's `invalid time interval …` messages: GNU prints ‘x’ (a UTF-8
//!    locale), upstream prints `'x'` — see UPSTREAM.md "Upstream bugs found" 3;
//! 3. upstream's `#[rstest]` parameter tables become explicit loops, because gvnix does not
//!    take the `rstest` dev-dependency (04 §1). The function name, the case values and the
//!    assertions are unchanged.
//!
//! Two upstream tests are not ported (they need `nix::sys::signal::Signal`, which an applet
//! may not depend on); they are listed in UPSTREAM.md. Run with
//! `cargo xtask uutils-tests sleep`.

// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

use gvnix_test::new_ucmd;
// gvnix: `uucore::display::Quotable` is what produced upstream's quoting of the operand in
// its messages; the expected strings below carry GNU's quoting instead, so nothing is needed.
// spell-checker:ignore dont SIGBUS SIGSEGV sigsegv sigbus infd
use std::io::ErrorKind;
use std::time::{Duration, Instant};

#[test]
fn test_invalid_time_interval() {
    // gvnix: ‘xyz’ — GNU coreutils 9.4 quotes an operand with U+2018/U+2019 in a UTF-8
    // locale (`cargo xtask gnu-run sleep -- xyz`), where upstream writes 'xyz'.
    new_ucmd!()
        .arg("xyz")
        .fails()
        .usage_error("invalid time interval ‘xyz’");
    new_ucmd!()
        .args(&["--", "-1"])
        .fails()
        .usage_error("invalid time interval ‘-1’");
}

#[test]
fn test_sleep_no_suffix() {
    let millis_100 = Duration::from_millis(100);
    let before_test = Instant::now();

    new_ucmd!().args(&["0.1"]).succeeds().stdout_only("");

    let duration = before_test.elapsed();
    assert!(duration >= millis_100);
}

#[test]
fn test_sleep_s_suffix() {
    let millis_100 = Duration::from_millis(100);
    let before_test = Instant::now();

    new_ucmd!().args(&["0.1s"]).succeeds().stdout_only("");

    let duration = before_test.elapsed();
    assert!(duration >= millis_100);
}

#[test]
fn test_sleep_m_suffix() {
    let millis_600 = Duration::from_millis(600);
    let before_test = Instant::now();

    new_ucmd!().args(&["0.01m"]).succeeds().stdout_only("");

    let duration = before_test.elapsed();
    assert!(duration >= millis_600);
}

#[test]
fn test_sleep_h_suffix() {
    let millis_360 = Duration::from_millis(360);
    let before_test = Instant::now();

    new_ucmd!().args(&["0.0001h"]).succeeds().stdout_only("");

    let duration = before_test.elapsed();
    assert!(duration >= millis_360);
}

#[test]
fn test_sleep_negative_duration() {
    // All five fail for us as a glibc option error (`invalid option -- '1'`) rather than an
    // interval error, exactly as they do for GNU, whose optstring has no `-1`: proven with
    // `cargo xtask gnu-run sleep -- -1`. The assertion is upstream's and holds either way.
    new_ucmd!().args(&["-1"]).fails();
    new_ucmd!().args(&["-1s"]).fails();
    new_ucmd!().args(&["-1m"]).fails();
    new_ucmd!().args(&["-1h"]).fails();
    new_ucmd!().args(&["-1d"]).fails();
}

#[test]
fn test_sleep_zero_duration() {
    new_ucmd!().args(&["0"]).succeeds().stdout_only("");
    new_ucmd!().args(&["0s"]).succeeds().stdout_only("");
    new_ucmd!().args(&["0m"]).succeeds().stdout_only("");
    new_ucmd!().args(&["0h"]).succeeds().stdout_only("");
    new_ucmd!().args(&["0d"]).succeeds().stdout_only("");
}

#[test]
fn test_sleep_no_argument() {
    // gvnix: upstream's message is clap's ("the following required arguments were not
    // provided"), because upstream marks the NUMBER argument `required(true)`. GNU coreutils
    // 9.4 `sleep.c` prints `missing operand` and exits 1, which is what we match (recorded
    // from the pinned GNU as the golden case `sleep-missing-operand`).
    new_ucmd!()
        .fails()
        .stderr_contains("missing operand")
        .code_is(1);
}

#[test]
fn test_sleep_sum_duration_same_suffix() {
    let millis_200 = Duration::from_millis(100 + 100);
    let before_test = Instant::now();

    new_ucmd!()
        .args(&["0.1s", "0.1s"])
        .succeeds()
        .stdout_only("");

    let duration = before_test.elapsed();
    assert!(duration >= millis_200);
}

#[test]
fn test_sleep_sum_duration_different_suffix() {
    let millis_700 = Duration::from_millis(100 + 600);
    let before_test = Instant::now();

    new_ucmd!()
        .args(&["0.1s", "0.01m"])
        .succeeds()
        .stdout_only("");

    let duration = before_test.elapsed();
    assert!(duration >= millis_700);
}

#[test]
fn test_sleep_sum_duration_many() {
    let millis_900 = Duration::from_millis(100 + 100 + 300 + 400);
    let before_test = Instant::now();

    new_ucmd!()
        .args(&["0.1s", "0.1s", "0.3s", "0.4s"])
        .succeeds()
        .stdout_only("");

    let duration = before_test.elapsed();
    assert!(duration >= millis_900);
}

#[test]
fn test_sleep_wrong_time() {
    new_ucmd!().args(&["0.1s", "abc"]).fails();
}

#[test]
#[cfg(unix)]
fn test_sleep_when_single_input_exceeds_max_duration_then_no_error() {
    let mut child = new_ucmd!()
        .arg(format!("{}", u128::from(u64::MAX) + 1))
        .timeout(Duration::from_secs(10))
        .run_no_wait();

    #[cfg(unix)]
    child
        .delay(100)
        .kill()
        .make_assertion()
        .with_current_output()
        .signal_is(9) // make sure it was us who terminated the process
        .no_output();
    #[cfg(windows)]
    child
        .delay(100)
        .kill()
        .make_assertion()
        .with_current_output()
        .failure()
        .no_output();
}

#[test]
#[cfg(unix)]
fn test_sleep_when_multiple_inputs_exceed_max_duration_then_no_error() {
    let mut child = new_ucmd!()
        .arg(format!("{}", u64::MAX))
        .arg("1")
        .timeout(Duration::from_secs(10))
        .run_no_wait();

    #[cfg(unix)]
    child
        .delay(100)
        .kill()
        .make_assertion()
        .with_current_output()
        .signal_is(9) // make sure it was us who terminated the process
        .no_output();
    #[cfg(windows)]
    child
        .delay(100)
        .kill()
        .make_assertion()
        .with_current_output()
        .failure()
        .no_output();
}

// gvnix: upstream's `#[rstest]` case tables are spelled out as loops here (no `rstest`
// dependency, 04 §1). The case names are kept as comments.
#[test]
fn test_sleep_when_input_has_leading_whitespace_then_no_error() {
    // case::whitespace_prefix(" 0.1s"), case::multiple_whitespace_prefix("   0.1s")
    for input in [" 0.1s", "   0.1s"] {
        new_ucmd!()
            .arg(input)
            .timeout(Duration::from_secs(10))
            .succeeds()
            .no_output();
    }
}

#[test]
fn test_sleep_when_input_has_trailing_whitespace_then_error() {
    // case::whitespace_suffix("0.1s "), case::mixed_newlines_spaces_tabs("\n\t0.1s \n ")
    for input in ["0.1s ", "\n\t0.1s \n "] {
        new_ucmd!()
            .arg(input)
            .timeout(Duration::from_secs(10))
            .fails()
            // gvnix: GNU escapes the control bytes inside the quotes and wraps the operand
            // in ‘…’; `format!("invalid time interval {}", input.quote())` upstream.
            .usage_error(format!("invalid time interval {}", gnu_quote(input)));
    }
}

#[test]
fn test_sleep_when_input_has_only_whitespace_then_error() {
    // case::only_space(" "), case::only_tab("\t"), case::only_newline("\n")
    for input in [" ", "\t", "\n"] {
        new_ucmd!()
            .arg(input)
            .timeout(Duration::from_secs(10))
            .fails()
            .usage_error(format!("invalid time interval {}", gnu_quote(input)));
    }
}

#[test]
fn test_sleep_when_multiple_input_some_with_error_then_shows_all_errors() {
    // gvnix: ‘…’ quoting, as GNU prints it (see the note on `test_invalid_time_interval`).
    let expected = "invalid time interval ‘abc’\n\
                    sleep: invalid time interval ‘1years’\n\
                    sleep: invalid time interval ‘ ’";

    // Even if one of the arguments is valid, but the rest isn't, we should still fail and exit early.
    // So, the timeout of 10 seconds ensures we haven't executed `thread::sleep` with the only valid
    // interval of `100000.0` seconds.
    new_ucmd!()
        .args(&["abc", "100000.0", "1years", " "])
        .timeout(Duration::from_secs(10))
        .fails()
        .usage_error(expected);
}

#[test]
fn test_negative_interval() {
    new_ucmd!()
        .args(&["--", "-1"])
        .fails()
        .usage_error("invalid time interval ‘-1’"); // gvnix: GNU quoting
}

#[test]
fn test_valid_hex_duration() {
    // gvnix: upstream's `#[rstest]` cases, spelled out (see the note above).
    // case::int("0x0"), case::negative_zero("-0x0"), case::int_suffix("0x0s"),
    // case::int_suffix("0x0h"), case::frac("0x0.1"), case::frac_suffix("0x0.1s"),
    // case::frac_suffix("0x0.001h"), case::scientific("0x1.0p-3"),
    // case::scientific_suffix("0x1.0p-4s")
    for input in [
        "0x0",
        "-0x0",
        "0x0s",
        "0x0h",
        "0x0.1",
        "0x0.1s",
        "0x0.001h",
        "0x1.0p-3",
        "0x1.0p-4s",
    ] {
        new_ucmd!().args(&["--", input]).succeeds().no_output();
    }
}

#[test]
fn test_invalid_duration() {
    // gvnix: upstream's `#[rstest]` cases, spelled out (see the note above).
    // case::negative("-0x1"), case::negative_suffix("-0x1s"),
    // case::negative_frac_suffix("-0x0.1s"), case::wrong_capitalization("infD"),
    // case::wrong_capitalization("INFD"), case::wrong_capitalization("iNfD"),
    // case::single_quote("'1")
    for input in ["-0x1", "-0x1s", "-0x0.1s", "infD", "INFD", "iNfD", "'1"] {
        new_ucmd!()
            .args(&["--", input])
            .fails()
            .usage_error(format!("invalid time interval {}", gnu_quote(input)));
    }
}

#[cfg(unix)]
#[test]
#[should_panic = "Program must be run first or has not finished"]
fn test_cmd_result_signal_when_still_running_then_panic() {
    let mut child = new_ucmd!().arg("60").run_no_wait();

    child
        .make_assertion()
        .is_alive()
        .with_current_output()
        .signal();
}

#[cfg(unix)]
#[test]
fn test_cmd_result_signal_when_kill_then_signal() {
    let mut child = new_ucmd!().arg("60").run_no_wait();

    child.kill();
    child
        .make_assertion()
        .is_not_alive()
        .with_current_output()
        .signal_is(9)
        .signal_name_is("SIGKILL")
        .signal_name_is("KILL")
        .signal_name_is("9")
        .signal()
        .expect("Signal was none");

    child
        .wait()
        .unwrap()
        .signal_is(9)
        .signal_name_is("SIGKILL")
        .signal_name_is("KILL")
        .signal_name_is("9")
        .signal()
        .expect("Signal was none");
}

#[cfg(unix)]
#[test]
fn test_cmd_result_signal_when_invalid_signal_name_then_panic() {
    // gvnix: upstream's `#[rstest]` cases (case::signal_only_part_of_name("IGKILL"),
    // case::signal_just_sig("SIG"), case::signal_value_too_high("100"),
    // case::signal_value_negative("-1")) with `#[should_panic]` become one catch_unwind per
    // case: a single `#[should_panic]` would stop at the first case.
    for signal_name in ["IGKILL", "SIG", "100", "-1"] {
        let r = std::panic::catch_unwind(|| {
            let mut child = new_ucmd!().arg("60").run_no_wait();

            child.kill();
            child.wait().unwrap().signal_name_is(signal_name);
        });
        assert!(r.is_err(), "{signal_name:?} is not a signal name or value");
    }
}

#[cfg(unix)]
#[test]
fn test_cmd_result_signal_name_is_accepts_lowercase() {
    let mut child = new_ucmd!().arg("60").run_no_wait();
    child.kill();
    let result = child.wait().unwrap();
    result.signal_name_is("sigkill");
    result.signal_name_is("kill");
}

#[test]
fn test_uchild_when_wait_and_timeout_is_reached_then_timeout_error() {
    let child = new_ucmd!()
        .timeout(Duration::from_secs(1))
        .arg("10.0")
        .run_no_wait();

    match child.wait() {
        Err(error) if error.kind() == ErrorKind::Other => {
            std::assert_eq!(error.to_string(), "wait: Timeout of '1s' reached");
        }
        Err(error) => panic!("Assertion failed: Expected error with timeout but was: {error}"),
        Ok(_) => panic!("Assertion failed: Expected timeout of `wait`."),
    }
}

// gvnix: upstream's `#[rstest] #[timeout(Duration::from_secs(5))]` becomes a plain test:
// the child is killed after ~0 ms, so there is nothing for the ceiling to bound.
#[test]
fn test_uchild_when_kill_and_timeout_higher_than_kill_time_then_no_panic() {
    let mut child = new_ucmd!()
        .timeout(Duration::from_secs(60))
        .arg("20.0")
        .run_no_wait();

    child.kill().make_assertion().is_not_alive();
}

#[test]
fn test_uchild_when_try_kill_and_timeout_is_reached_then_error() {
    let mut child = new_ucmd!()
        .timeout(Duration::ZERO)
        .arg("10.0")
        .run_no_wait();

    match child.try_kill() {
        Err(error) if error.kind() == ErrorKind::Other => {
            std::assert_eq!(error.to_string(), "kill: Timeout of '0s' reached");
        }
        Err(error) => panic!("Assertion failed: Expected error with timeout but was: {error}"),
        Ok(()) => panic!("Assertion failed: Expected timeout of `try_kill`."),
    }
}

#[test]
#[should_panic = "kill: Timeout of '0s' reached"]
fn test_uchild_when_kill_with_timeout_and_timeout_is_reached_then_panic() {
    let mut child = new_ucmd!()
        .timeout(Duration::ZERO)
        .arg("10.0")
        .run_no_wait();

    child.kill();
    panic!("Assertion failed: Expected timeout of `kill`.");
}

#[test]
#[should_panic(expected = "wait: Timeout of '1.1s' reached")]
fn test_ucommand_when_run_with_timeout_and_timeout_is_reached_then_panic() {
    new_ucmd!()
        .timeout(Duration::from_millis(1100))
        .arg("10.0")
        .run();

    panic!("Assertion failed: Expected timeout of `run`.")
}

// gvnix: upstream's `#[rstest] #[timeout(Duration::from_secs(10))]` on this one becomes a
// plain test: a `sleep 1.0` under a 10 s ceiling cannot fail for any other reason.
#[test]
fn test_ucommand_when_run_with_timeout_higher_then_execution_time_then_no_panic() {
    new_ucmd!()
        .timeout(Duration::from_secs(60))
        .arg("1.0")
        .run();
}

// Not an upstream test, added here because this crate has no other test file (08 §3) and
// this is the same class of check: a real process with an `OsString` argument. It covers the
// one input no YAML case and no `testing::run` call can express (both are UTF-8), and that
// `cargo xtask gnu-run` cannot pass either (it refuses non-UTF-8 arguments, api-0.6). The
// expected bytes are what the pinned GNU prints for the same operand, taken directly from
// the reference container:
//   docker run --rm -e LC_ALL=C.UTF-8 gvnix-gnu-ref:02f2fcaa4b95 sh -c 'sleep "$(printf "1\377")"'
//   sleep: invalid time interval ‘1\377’
#[cfg(unix)]
#[test]
fn non_utf8_operand_is_rejected_and_quoted_as_gnu_does() {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;
    new_ucmd!()
        .arg(OsString::from_vec(vec![b'1', 0xff]))
        .fails()
        .usage_error("invalid time interval ‘1\\377’");
}

/// GNU's `quote()` of an argument in a UTF-8 locale (‘…', control bytes escaped), which is
/// what the applet prints and therefore what the ported assertions expect.
fn gnu_quote(s: &str) -> String {
    let mut out = String::from("\u{2018}");
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            ' ' => out.push(' '),
            c if char::is_control(c) => out.push_str(&format!("\\{:03o}", u32::from(c))),
            c => out.push(c),
        }
    }
    out.push('\u{2019}');
    out
}
