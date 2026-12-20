//! Upstream tests ported from uutils (08 §4 step 9.2), from
//! `vendor/uutils-procps/tests/by-util/test_pmap.rs` @
//! `7d9faf8e9d47f3bcedfed857d14cc4d63dc5b61c`. Every test runs `gvnix pmap` and asserts
//! procps's format with the same regexes upstream uses; the pid it selects is the
//! fixture's, read through `GVNIX_TEST_PROC` (`gvnix_sys::process_source_at`) instead of
//! the machine's own `/proc`: the assertions below are procps's format regexes, and a
//! machine's mappings are whatever that machine happens to have — a kernel that renders
//! one more mapping shape fails a different regex on a different machine. The fixture
//! (pid 1 only) has every shape the regexes were written for: a named binary, a library,
//! `[ stack ]`, `[ anon ]` and a vvar/vdso pair rendered `[ anon ]` (procps's own
//! rendering, measured). The six excluded tests (the three rc-file ones — card §3 puts
//! `-c`, `-C`, `-n`, `-N` out of scope — and the three pid-1 permission ones, whose
//! premise is a `/proc` the test user cannot read) are listed under "Excluded upstream
//! tests" in `UPSTREAM.md`.
//!
//! Run with `cargo xtask uutils-tests pmap`.

use gvnix_applet_api::prelude::regex::Regex;
#[cfg(target_os = "linux")]
use gvnix_test::new_ucmd;

const NON_EXISTING_PID: &str = "999999";
/// The fixture's only pid (`tests/fixtures/pmap/proc/1`).
const PID: &str = "1";

/// The fixture `/proc` every command below reads instead of the machine's own.
fn fixture_proc() -> String {
    format!("{}/tests/fixtures/pmap/proc", env!("CARGO_MANIFEST_DIR"))
}

/// A `gvnix pmap` run over the fixture.
fn pmap(args: &[&str]) -> gvnix_test::util::UCommand {
    let mut cmd = new_ucmd!();
    cmd.env("GVNIX_TEST_PROC", fixture_proc());
    cmd.args(args);
    cmd
}

#[test]
fn test_no_args() {
    new_ucmd!().fails().code_is(1);
}

#[test]
#[cfg(target_os = "linux")]
fn test_existing_pid() {
    let result = pmap(&[PID]).succeeds().stdout_move_str();

    assert_format(PID, &result, false, false);
}

#[test]
#[cfg(target_os = "linux")]
fn test_multiple_existing_pids() {
    let result = pmap(&[PID, PID]).succeeds().stdout_move_str();

    let result: Vec<_> = result.lines().collect();

    let re = Regex::new(r"^[1-9]\d*:").unwrap();
    let pos_second_pid = result.iter().rposition(|line| re.is_match(line)).unwrap();
    let (left, right) = result.split_at(pos_second_pid);

    assert_format(PID, &left.join("\n"), false, false);
    assert_format(PID, &right.join("\n"), false, false);
}

#[test]
#[cfg(target_os = "linux")]
fn test_non_existing_and_existing_pid() {
    let result = pmap(&[NON_EXISTING_PID, PID]).fails();
    let result = result.code_is(42).no_stderr().stdout_str();

    assert_format(PID, result, false, false);
}

#[test]
fn test_non_existing_pid() {
    pmap(&[NON_EXISTING_PID]).fails().code_is(42).no_output();
}

#[test]
#[cfg(target_os = "linux")]
fn test_extended() {
    for arg in ["-x", "--extended"] {
        let result = pmap(&[arg, PID]).succeeds().stdout_move_str();

        assert_extended_format(PID, &result, false, false);
    }
}

#[test]
#[cfg(target_os = "linux")]
fn test_more_extended() {
    let result = pmap(&["-X", PID]).succeeds().stdout_move_str();

    assert_more_extended_format(PID, &result, false, false);
}

#[test]
#[cfg(target_os = "linux")]
fn test_most_extended() {
    // Upstream also tries `--XX`; the reference (procps-ng 4.0.4) rejects it
    // (`pmap: unrecognized option '--XX'`, measured `cargo xtask gnu-run pmap -- --XX 1`),
    // and the reference wins (UPSTREAM.md): the port drives `-XX` only.
    let result = pmap(&["-XX", PID]).succeeds().stdout_move_str();

    assert_most_extended_format(PID, &result, false, false);
}

#[test]
#[cfg(target_os = "linux")]
fn test_device() {
    for arg in ["-d", "--device"] {
        let result = pmap(&[arg, PID]).succeeds().stdout_move_str();

        assert_device_format(PID, &result, false, false);
    }
}

#[test]
#[cfg(target_os = "linux")]
fn test_quiet() {
    for args in [&["-q"], &["--quiet"]] {
        _test_multiple_formats(PID, args, true, false);
    }
}

#[test]
#[cfg(target_os = "linux")]
fn test_showpath() {
    for args in [&["-p"], &["--show-path"]] {
        _test_multiple_formats(PID, args, false, true);
    }
}

#[test]
#[cfg(target_os = "linux")]
fn test_quiet_showpath() {
    for args in [&["-qp"], &["-pq"]] {
        _test_multiple_formats(PID, args, true, true);
    }
}

#[test]
#[cfg(target_os = "linux")]
fn test_range() {
    for args in [&["-A", ","], &["--range", ","]] {
        _test_multiple_formats(PID, args, false, false);
    }
}

#[test]
#[cfg(target_os = "linux")]
fn test_range_arg() {
    let pid_s = PID;

    for opt in ["-A", "--range"] {
        // option without an argument
        pmap(&[pid_s, opt]).fails().code_is(1);

        // valid arguments
        for arg in [
            ",",
            "c00fee",
            "c00fee,",
            ",c00fee",
            "c00,fee",
            "0",
            "0,",
            ",0",
            "0,0",
            "ffffffffffffffff",
            "ffffffffffffffff,",
            ",ffffffffffffffff",
            "ffffffffffffffff,ffffffffffffffff",
            // 0x prefix
            "0xc00fee",
            "0Xc00fee",
            "0xc00,0xfee",
            ",0xffffffffffffffff",
            // a leading blank: glibc's strtoul skips it, and so does the reference
            // (measured: `cargo xtask gnu-run pmap -- -A ' bad' 1` prints the pid line
            // and ` total  0K`, exit 0; job 293 item 6). Upstream failed these, but the
            // reference wins.
            " bad",
        ] {
            pmap(&[pid_s, opt, arg]).succeeds();
        }

        // invalid arguments
        for arg in [
            // white spaces (a leading blank on its own side is valid, above; a blank
            // where no digit follows is not)
            ", ",
            " ,",
            " , ",
            "bad ",
            // multiple commas
            ",,",
            ",bad,",
            // underscore separator
            "bad_beef",
            // non-numeric value
            "someinvalidtext",
            "someinvalidtext,",
            ",someinvalidtext",
            "someinvalidtext,someinvalidtext",
            // 0x prefix without digits
            "0x",
            "0x,",
            "0x0xc00fee",
            // too large a value is NOT a failure upstream or in the reference: glibc's
            // strtoul returns ULONG_MAX with endp at the NUL, and procps accepts it
            // (measured: `cargo xtask gnu-run pmap -- -A f0000000000000000 1` prints
            // the pid line and ` total  0K`, exit 0), so gvnix saturates too (job 293
            // item 6) — asserted below instead of in the failure list.
        ] {
            pmap(&[pid_s, opt, arg]).fails().code_is(1);
        }
        // The overflow saturates at ULONG_MAX, so the range holds nothing: exit 0.
        for arg in ["f0000000000000000", "f0000000000000000,f0000000000000000"] {
            pmap(&[pid_s, opt, arg]).succeeds();
        }
    }
}

#[test]
fn test_invalid_arg() {
    new_ucmd!().arg("--definitely-invalid").fails().code_is(1);
}

#[cfg(target_os = "linux")]
fn _test_multiple_formats(pid: &str, args: &[&str], quiet: bool, show_path: bool) {
    // default format
    let result = pmap(&[args, &[pid]].concat()).succeeds().stdout_move_str();

    assert_format(pid, &result, quiet, show_path);

    // extended format
    let result = pmap(&[args, &["--extended", pid]].concat())
        .succeeds()
        .stdout_move_str();

    assert_extended_format(pid, &result, quiet, show_path);

    // more-extended format
    let result = pmap(&[args, &["-X", pid]].concat())
        .succeeds()
        .stdout_move_str();

    assert_more_extended_format(pid, &result, quiet, show_path);

    // most-extended format (`-XX`, not `--XX`: the reference rejects the long form,
    // UPSTREAM.md)
    let result = pmap(&[args, &["-XX", pid]].concat())
        .succeeds()
        .stdout_move_str();

    assert_most_extended_format(pid, &result, quiet, show_path);

    // device format
    let result = pmap(&[args, &["--device", pid]].concat())
        .succeeds()
        .stdout_move_str();

    assert_device_format(pid, &result, quiet, show_path);
}

// Ensure `s` has the following format:
//
// 1234:   /some/path
// 00007ff01c6aa000      8K rw--- ld-linux-x86-64.so.2
// 00007fffa80a6000    132K rw---   [ stack ]
// ffffffffff600000      4K --x--   [ anon ]
// ...
//  total          1040320K
#[cfg(target_os = "linux")]
fn assert_format(pid: &str, s: &str, quiet: bool, show_path: bool) {
    let (first_line, rest) = s.split_once('\n').unwrap();
    let re = Regex::new(&format!("^{pid}:   .+[^ ]$")).unwrap();
    assert!(re.is_match(first_line));

    let base_pattern = r"(?m)^[0-9a-f]{16} +[1-9][0-9]*K (-|r)(-|w)(-|x)(-|s)-";
    let mapping_pattern = if show_path {
        r" (  \[ (anon|stack) \]|/[/a-zA-Z0-9._-]+)$"
    } else {
        r" (  \[ (anon|stack) \]|[a-zA-Z0-9._-]+)$"
    };
    let re = Regex::new(&format!("{base_pattern}{mapping_pattern}")).unwrap();

    let rest = rest.trim_end();
    if quiet {
        assert!(re.is_match(rest));
    } else {
        let (memory_map, last_line) = rest.rsplit_once('\n').unwrap();
        assert!(re.is_match(memory_map));

        let re = Regex::new("^ total +[1-9][0-9]*K$").unwrap();
        assert!(re.is_match(last_line));
    }
}

// Ensure `s` has the following extended format (--extended):
//
// 1234:   /some/path
// Address           Kbytes     RSS   Dirty Mode  Mapping
// 000073eb5f4c7000       8       4       0 rw--- ld-linux-x86-64.so.2
// 00007ffd588fc000     132       3      13 rw---   [ stack ]
// ffffffffff600000       4       0       1 --x--   [ anon ]
// ...
// ---------------- ------- ------- ------- (one intentional trailing space)
// total kB             144       7      14
#[cfg(target_os = "linux")]
fn assert_extended_format(pid: &str, s: &str, quiet: bool, show_path: bool) {
    let lines: Vec<_> = s.lines().collect();
    let line_count = lines.len();

    let re = Regex::new(&format!("^{pid}:   .+[^ ]$")).unwrap();
    assert!(re.is_match(lines[0]), "failing line: '{}'", lines[0]);

    if !quiet {
        let expected_header = "Address           Kbytes     RSS   Dirty Mode  Mapping";
        assert_eq!(expected_header, lines[1], "failing line: '{}'", lines[1]);
    }

    let base_pattern = r"^[0-9a-f]{16} +[1-9][0-9]* +\d+ +\d+ (-|r)(-|w)(-|x)(-|s)-";
    let mapping_pattern = if show_path {
        r" (  \[ (anon|stack) \]|/[/a-zA-Z0-9._-]+)$"
    } else {
        r" (  \[ (anon|stack) \]|[a-zA-Z0-9._-]+)$"
    };
    let re = Regex::new(&format!("{base_pattern}{mapping_pattern}")).unwrap();

    if quiet {
        for line in lines.iter().skip(1) {
            assert!(re.is_match(line), "failing line: '{line}'");
        }
    } else {
        for line in lines.iter().take(line_count - 2).skip(2) {
            assert!(re.is_match(line), "failing line: '{line}'");
        }

        let expected_separator = "---------------- ------- ------- ------- ";
        assert_eq!(
            expected_separator,
            lines[line_count - 2],
            "failing line: '{}'",
            lines[line_count - 2]
        );

        let re = Regex::new(r"^total kB +[1-9][0-9]* +\d+ +\d+$").unwrap();
        assert!(
            re.is_match(lines[line_count - 1]),
            "failing line: '{}'",
            lines[line_count - 1]
        );
    }
}

// Ensure `s` has the following more extended format (-X):
//
// 1234:   /some/path
//          Address Perm   Offset Device   Inode Size  Rss  Pss Pss_Dirty Referenced Anonymous LazyFree ShmemPmdMapped FilePmdMapped Shared_Hugetlb Private_Hugetlb Swap SwapPss Locked THPeligible Mapping
//     73eb5f4c7000 r-xp 00036000  08:08 2274176 1284 1148 1148         0       1148         0        0              0             0              0               0    0       0      0           0 ld-linux-x86-64.so.2
//     7ffd588fc000 r--p 00000000  00:00 2274176   20   20   20        20         20        20        0              0              0               0               0    0       0      0           0 [stack]
// ffffffffff600000 rw-p 00000000  00:00 2274176   36   36   36        36         36        36        0              0              0               0               0    0       0      0           0 (one intentional trailing space)
// ...
//                                               ==== ==== ==== ========= ========== ========= ======== ============== ============= ============== =============== ==== ======= ====== =========== (one intentional trailing space)
//                                               4164 3448 2826       552       3448       552        0              0             0              0               0    0       0      0           0 KB (one intentional trailing space)
#[cfg(target_os = "linux")]
fn assert_more_extended_format(pid: &str, s: &str, quiet: bool, show_path: bool) {
    let lines: Vec<_> = s.lines().collect();
    let line_count = lines.len();

    let re = Regex::new(&format!("^{pid}:   .+[^ ]$")).unwrap();
    assert!(re.is_match(lines[0]));

    if !quiet {
        let re = Regex::new(r"^         Address Perm   Offset +Device +Inode +Size +Rss +Pss +Pss_Dirty +Referenced +Anonymous( +KSM)? +LazyFree +ShmemPmdMapped +FilePmdMapped +Shared_Hugetlb +Private_Hugetlb +Swap +SwapPss +Locked +THPeligible( +ProtectionKey)? +Mapping$").unwrap();
        assert!(re.is_match(lines[1]), "failing line: '{}'", lines[1]);
    }

    let base_pattern = r"^[ 0-9a-f]{16} (-|r)(-|w)(-|x)(p|s) [0-9a-f]{8} +[0-9a-f]+:[0-9a-f]+ +\d+ +[1-9][0-9]* +\d+ +\d+ +\d+ +\d+ +\d+( +\d+)? +\d+ +\d+ +\d+ +\d+ +\d+ +\d+ +\d+ +\d+ +\d+( +\d+)?";
    let mapping_pattern = if show_path {
        r" (|\[[a-zA-Z_ ]+\]|/[/a-zA-Z0-9._-]+)$"
    } else {
        r" (|\[[a-zA-Z_ ]+\]|[a-zA-Z0-9._-]+)$"
    };
    let re = Regex::new(&format!("{base_pattern}{mapping_pattern}")).unwrap();

    if quiet {
        for line in lines.iter().skip(1) {
            assert!(re.is_match(line), "failing line: '{line}'");
        }
    } else {
        for line in lines.iter().take(line_count - 2).skip(2) {
            assert!(re.is_match(line), "failing line: '{line}'");
        }

        let re = Regex::new(r"^                                         +=+ =+ =+ =+ =+ =+( =+)? =+ =+ =+ =+ =+ =+ =+ =+ =+( =+)? $").unwrap();
        assert!(
            re.is_match(lines[line_count - 2]),
            "failing line: '{}'",
            lines[line_count - 2]
        );

        let re = Regex::new(r"^                                         +[1-9][0-9]* +\d+ +\d+ +\d+ +\d+ +\d+( +\d+)? +\d+ +\d+ +\d+ +\d+ +\d+ +\d+ +\d+ +\d+ +\d+( +\d+)? KB $").unwrap();
        assert!(
            re.is_match(lines[line_count - 1]),
            "failing line: '{}'",
            lines[line_count - 1]
        );
    }
}

// Ensure `s` has the following most extended format (--XX):
//
// 1234:   /some/path
//          Address Perm   Offset Device   Inode Size KernelPageSize MMUPageSize  Rss  Pss Pss_Dirty Shared_Clean Shared_Dirty Private_Clean Private_Dirty Referenced Anonymous LazyFree AnonHugePages ShmemPmdMapped FilePmdMapped Shared_Hugetlb Private_Hugetlb Swap SwapPss Locked THPeligible              VmFlags Mapping
//     73eb5f4c7000 r-xp 00036000  08:08 2274176 1284              4           4 1148 1148         0            0            0          1148             0       1148         0        0             0              0             0              0               0    0       0      0           0       rd ex mr mw me ld-linux-x86-64.so.2
//     7ffd588fc000 r--p 00000000  00:00 2274176   20              4           4   20   20        20            0            0             0            20         20        20        0             0              0             0              0               0    0       0      0           0       rd mr mw me ac [stack]
// ffffffffff600000 rw-p 00000000  00:00 2274176   36              4           4   36   36        36            0            0             0            36         36        36        0             0              0             0              0               0    0       0      0           0    rd wr mr mw me ac (one intentional trailing space)
// ...
//                                               ==== ============== =========== ==== ==== ========= ============ ============ ============= ============= ========== ========= ======== ============= ============== ============= ============== =============== ==== ======= ====== =========== (one intentional trailing space)
//                                               4164             92          92 3448 2880       552         1132            0          1764           552       3448       552        0             0              0             0              0               0    0       0      0           0 KB (one intentional trailing space)
#[cfg(target_os = "linux")]
fn assert_most_extended_format(pid: &str, s: &str, quiet: bool, show_path: bool) {
    let lines: Vec<_> = s.lines().collect();
    let line_count = lines.len();

    let re = Regex::new(&format!("^{pid}:   .+[^ ]$")).unwrap();
    assert!(re.is_match(lines[0]));

    if !quiet {
        let re = Regex::new(r"^         Address Perm   Offset +Device +Inode +Size +KernelPageSize +MMUPageSize +Rss +Pss +Pss_Dirty +Shared_Clean +Shared_Dirty +Private_Clean +Private_Dirty +Referenced +Anonymous( +KSM)? +LazyFree +AnonHugePages +ShmemPmdMapped +FilePmdMapped +Shared_Hugetlb +Private_Hugetlb +Swap +SwapPss +Locked +THPeligible( +ProtectionKey)? +VmFlags +Mapping$").unwrap();
        assert!(re.is_match(lines[1]), "failing line: '{}'", lines[1]);
    }

    let base_pattern = r"^[ 0-9a-f]{16} (-|r)(-|w)(-|x)(p|s) [0-9a-f]{8} +[0-9a-f]+:[0-9a-f]+ +\d+ +[1-9][0-9]* +\d+ +\d+ +\d+ +\d+ +\d+ +\d+ +\d+ +\d+ +\d+ +\d+( +\d+)? +\d+ +\d+ +\d+ +\d+ +\d+ +\d+ +\d+ +\d+ +\d+ +\d+( +\d+)? +([a-z][a-z] )*";
    let mapping_pattern = if show_path {
        r"(|\[[a-zA-Z_ ]+\]|/[/a-zA-Z0-9._-]+)$"
    } else {
        r"(|\[[a-zA-Z_ ]+\]|[a-zA-Z0-9._-]+)$"
    };
    let re = Regex::new(&format!("{base_pattern}{mapping_pattern}")).unwrap();

    if quiet {
        for line in lines.iter().skip(1) {
            assert!(re.is_match(line), "failing line: '{line}'");
        }
    } else {
        for line in lines.iter().take(line_count - 2).skip(2) {
            assert!(re.is_match(line), "failing line: '{line}'");
        }

        let re = Regex::new(r"^                                         +=+ =+ =+ =+ =+ =+ =+ =+ =+ =+ =+ =+( =+)? =+ =+ =+ =+ =+ =+ =+ =+ =+ =+( =+)? $").unwrap();
        assert!(
            re.is_match(lines[line_count - 2]),
            "failing line: '{}'",
            lines[line_count - 2]
        );

        let re = Regex::new(r"^                                         +[1-9][0-9]* +\d+ +\d+ +\d+ +\d+ +\d+ +\d+ +\d+ +\d+ +\d+ +\d+ +\d+( +\d+)? +\d+ +\d+ +\d+ +\d+ +\d+ +\d+ +\d+ +\d+ +\d+ +\d+( +\d+)? KB $").unwrap();
        assert!(
            re.is_match(lines[line_count - 1]),
            "failing line: '{}'",
            lines[line_count - 1]
        );
    }
}

// Ensure `s` has the following device format (--device):
//
// 1234:   /some/path
// Address           Kbytes Mode  Offset           Device    Mapping
// 000073eb5f4c7000       8 rw--- 0000000000036000 008:00008 ld-linux-x86-64.so.2
// 00007ffd588fc000     132 rw--- 0000000000000000 000:00000   [ stack ]
// ffffffffff600000       4 --x-- 0000000000000000 000:00000   [ anon ]
// ...
// mapped: 3060K    writeable/private: 348K    shared: 0K
#[cfg(target_os = "linux")]
fn assert_device_format(pid: &str, s: &str, quiet: bool, show_path: bool) {
    let lines: Vec<_> = s.lines().collect();
    let line_count = lines.len();

    let re = Regex::new(&format!("^{pid}:   .+[^ ]$")).unwrap();
    assert!(re.is_match(lines[0]));

    if !quiet {
        let expected_header = "Address           Kbytes Mode  Offset           Device    Mapping";
        assert_eq!(expected_header, lines[1]);
    }

    let base_pattern =
        r"^[0-9a-f]{16} +[1-9][0-9]* (-|r)(-|w)(-|x)(-|s)- [0-9a-f]{16} [0-9a-f]{3}:[0-9a-f]{5}";
    let mapping_pattern = if show_path {
        r" (  \[ (anon|stack) \]|/[/a-zA-Z0-9._-]+)$"
    } else {
        r" (  \[ (anon|stack) \]|[a-zA-Z0-9._-]+)$"
    };
    let re = Regex::new(&format!("{base_pattern}{mapping_pattern}")).unwrap();

    if quiet {
        for line in lines.iter().skip(1) {
            assert!(re.is_match(line), "failing line: {line}");
        }
    } else {
        for line in lines.iter().take(line_count - 1).skip(2) {
            assert!(re.is_match(line), "failing line: {line}");
        }

        let re =
            Regex::new(r"^mapped: \d+K\s{4}writeable/private: \d+K\s{4}shared: \d+K$").unwrap();
        assert!(
            re.is_match(lines[line_count - 1]),
            "failing line: {}",
            lines[line_count - 1]
        );
    }
}
