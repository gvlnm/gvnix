// upstream: tests/by-util/test_shuf.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
//! Upstream tests ported from uutils (08 §4 step 9.2), same test names, copied as far as
//! possible verbatim with only the `uutests` imports changed to `gvnix_test` and the one
//! fixture's path unchanged (`tests/fixtures/shuf/file_input.txt`, copied from
//! `vendor/uutils-coreutils/tests/fixtures/shuf/`). Run with `cargo xtask uutils-tests shuf`.
//!
//! The places where the pinned upstream differs from GNU 9.4 are marked `// gvnix:` and
//! listed in UPSTREAM.md: upstream reports clap's option-grammar messages where the
//! reference's `shuf.c` reports its own (`invalid input range: ‘0’`, not `invalid value '0'
//! for '--input-range <LO-HI>'`); its `-r` keeps drawing after a `--random-source` is
//! exhausted, where the reference stops at its end; one range it accepts is one the
//! reference refuses; and its `--random-seed` (five upstream tests, not ported) is a flag
//! GNU 9.4 does not have. `test_gnu_compat_limited_from_stdin`, which upstream leaves
//! `#[ignore]`d, is ported and runs: the reference's answer there is not the one upstream
//! expected, and it is pinned.

// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

// spell-checker:ignore unwritable GHSA

use gvnix_test::at_and_ucmd;
use gvnix_test::new_ucmd;

#[test]
fn test_invalid_arg() {
    new_ucmd!().arg("--definitely-invalid").fails_with_code(1);
}

#[test]
fn test_output_is_random_permutation() {
    let input_seq = vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 10];
    let input = input_seq
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<String>>()
        .join("\n");

    let result = new_ucmd!().pipe_in(input.as_bytes()).succeeds();
    result.no_stderr();

    let mut result_seq: Vec<i32> = result
        .stdout_str()
        .split('\n')
        .filter(|x| !x.is_empty())
        .map(|x| x.parse().unwrap())
        .collect();
    result_seq.sort_unstable();
    assert_ne!(result.stdout_str(), input, "Output is not randomized");
    assert_eq!(result_seq, input_seq, "Output is not a permutation");
}

#[test]
fn test_explicit_stdin_file() {
    let input_seq = vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 10];
    let input = input_seq
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<String>>()
        .join("\n");

    let result = new_ucmd!().arg("-").pipe_in(input.as_bytes()).succeeds();
    result.no_stderr();

    let mut result_seq: Vec<i32> = result
        .stdout_str()
        .split('\n')
        .filter(|x| !x.is_empty())
        .map(|x| x.parse().unwrap())
        .collect();
    result_seq.sort_unstable();
    assert_eq!(result_seq, input_seq, "Output is not a permutation");
}

#[test]
fn test_zero_termination() {
    let input_seq = vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 10];
    let result = new_ucmd!().arg("-z").arg("-i1-10").succeeds();
    result.no_stderr();

    let mut result_seq: Vec<i32> = result
        .stdout_str()
        .split('\0')
        .filter(|x| !x.is_empty())
        .map(|x| x.parse().unwrap())
        .collect();
    result_seq.sort_unstable();
    assert_eq!(result_seq, input_seq, "Output is not a permutation");
}

#[test]
fn test_zero_termination_multi() {
    let input_seq = vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 10];
    let result = new_ucmd!().arg("-z").arg("-z").arg("-i1-10").succeeds();
    result.no_stderr();

    let mut result_seq: Vec<i32> = result
        .stdout_str()
        .split('\0')
        .filter(|x| !x.is_empty())
        .map(|x| x.parse().unwrap())
        .collect();
    result_seq.sort_unstable();
    assert_eq!(result_seq, input_seq, "Output is not a permutation");
}

#[test]
fn test_very_large_range() {
    let num_samples = 256;
    let result = new_ucmd!()
        .arg("-n")
        .arg(num_samples.to_string())
        .arg("-i1-100000000000")
        .succeeds();
    result.no_stderr();

    let result_seq: Vec<u64> = result
        .stdout_str()
        .split('\n')
        .filter(|x| !x.is_empty())
        .map(|x| x.parse().unwrap())
        .collect();
    assert_eq!(result_seq.len(), num_samples, "Miscounted output length!");
    assert!(
        result_seq.iter().all(|x| (0..=100_000_000_000).contains(x)),
        "Output includes element not from range: {}",
        result.stdout_str()
    );
}

#[test]
fn test_very_large_range_offset() {
    let num_samples = 10;
    let result = new_ucmd!()
        .arg("-n")
        .arg(num_samples.to_string())
        .arg("-i1234567890-2147483647")
        .succeeds();
    result.no_stderr();

    let result_seq: Vec<isize> = result
        .stdout_str()
        .split('\n')
        .filter(|x| !x.is_empty())
        .map(|x| x.parse().unwrap())
        .collect();
    assert_eq!(result_seq.len(), num_samples, "Miscounted output length!");
    assert!(
        result_seq
            .iter()
            .all(|x| (1_234_567_890..=2_147_483_647).contains(x)),
        "Output includes element not from range: {}",
        result.stdout_str()
    );
}

#[test]
fn test_range_repeat_no_overflow_1_max() {
    let upper_bound = usize::MAX;
    let result = new_ucmd!()
        .arg("-rn1")
        .arg(format!("-i1-{upper_bound}"))
        .succeeds();
    result.no_stderr();

    let result_seq: Vec<usize> = result
        .stdout_str()
        .split('\n')
        .filter(|x| !x.is_empty())
        .map(|x| x.parse().unwrap())
        .collect();
    assert_eq!(result_seq.len(), 1, "Miscounted output length!");
}

#[test]
fn test_range_repeat_no_overflow_0_max_minus_1() {
    let upper_bound = usize::MAX - 1;
    let result = new_ucmd!()
        .arg("-rn1")
        .arg(format!("-i0-{upper_bound}"))
        .succeeds();
    result.no_stderr();

    let result_seq: Vec<usize> = result
        .stdout_str()
        .split('\n')
        .filter(|x| !x.is_empty())
        .map(|x| x.parse().unwrap())
        .collect();
    assert_eq!(result_seq.len(), 1, "Miscounted output length!");
}

#[test]
fn test_range_permute_no_overflow_1_max() {
    let upper_bound = usize::MAX;
    let result = new_ucmd!()
        .arg("-n1")
        .arg(format!("-i1-{upper_bound}"))
        .succeeds();
    result.no_stderr();

    let result_seq: Vec<usize> = result
        .stdout_str()
        .split('\n')
        .filter(|x| !x.is_empty())
        .map(|x| x.parse().unwrap())
        .collect();
    assert_eq!(result_seq.len(), 1, "Miscounted output length!");
}

#[test]
fn test_range_permute_no_overflow_0_max_minus_1() {
    let upper_bound = usize::MAX - 1;
    let result = new_ucmd!()
        .arg("-n1")
        .arg(format!("-i0-{upper_bound}"))
        .succeeds();
    result.no_stderr();

    let result_seq: Vec<usize> = result
        .stdout_str()
        .split('\n')
        .filter(|x| !x.is_empty())
        .map(|x| x.parse().unwrap())
        .collect();
    assert_eq!(result_seq.len(), 1, "Miscounted output length!");
}

#[test]
fn test_range_permute_no_overflow_0_max() {
    // NOTE: This is different from GNU shuf!
    // GNU shuf accepts -i0-MAX-1 and -i1-MAX, but not -i0-MAX.
    // This feels like a bug in GNU shuf.
    //
    // gvnix: it is the reference's answer, so it is the answer here (`shuf.c:437-443`
    // refuses a range whose `hi - lo + 1` wraps to zero, and that is exactly what `-i0-MAX`
    // is; the same rule is why `-i5-4` is an empty input and not an error). Measured with
    // `cargo xtask gnu-run shuf -- -i0-18446744073709551615`.
    new_ucmd!()
        .arg("-n1")
        .arg(format!("-i0-{}", usize::MAX))
        .fails_with_code(1)
        .no_stdout() // no output, so the reference's message is the whole of it
        .stderr_only("shuf: invalid input range: ‘0-18446744073709551615’\n");
}

#[test]
fn test_range_full_huge_no_head_count_memory_exhausted() {
    // Repro for #12500: `shuf -i 1-huge` with no --head-count used to abort
    // (hashbrown "Hash table capacity overflow" panic, or an allocator abort)
    // because the sparse iterator reserved a map sized to the whole range.
    // It must now fail cleanly, like GNU.
    let upper_bound = usize::MAX;
    new_ucmd!()
        .arg(format!("-i1-{upper_bound}"))
        .fails_with_code(1)
        .stderr_only("shuf: memory exhausted\n");
}

#[test]
fn test_range_huge_head_count_memory_exhausted() {
    // Repro for #12500: a large --head-count is just as unsatisfiable as no
    // --head-count; both used to abort. Must now fail cleanly.
    let upper_bound = usize::MAX;
    new_ucmd!()
        .arg(format!("-n{upper_bound}"))
        .arg(format!("-i1-{upper_bound}"))
        .fails_with_code(1)
        .stderr_only("shuf: memory exhausted\n");
}

#[test]
fn test_very_high_range_full() {
    let input_seq = vec![
        2_147_483_641,
        2_147_483_642,
        2_147_483_643,
        2_147_483_644,
        2_147_483_645,
        2_147_483_646,
        2_147_483_647,
    ];
    let result = new_ucmd!().arg("-i2147483641-2147483647").succeeds();
    result.no_stderr();

    let mut result_seq: Vec<isize> = result
        .stdout_str()
        .split('\n')
        .filter(|x| !x.is_empty())
        .map(|x| x.parse().unwrap())
        .collect();
    result_seq.sort_unstable();
    assert_eq!(result_seq, input_seq, "Output is not a permutation");
}

#[test]
fn test_range_repeat() {
    let num_samples = 500;
    let result = new_ucmd!()
        .arg("-r")
        .arg("-n")
        .arg(num_samples.to_string())
        .arg("-i12-34")
        .succeeds();
    result.no_stderr();

    let result_seq: Vec<isize> = result
        .stdout_str()
        .split('\n')
        .filter(|x| !x.is_empty())
        .map(|x| x.parse().unwrap())
        .collect();
    assert_eq!(result_seq.len(), num_samples, "Miscounted output length!");
    assert!(
        result_seq.iter().all(|x| (12..=34).contains(x)),
        "Output includes element not from range: {}",
        result.stdout_str()
    );
}

#[test]
fn test_empty_input() {
    let result = new_ucmd!().pipe_in(vec![]).succeeds();
    result.no_stderr();
    result.no_stdout();
}

#[test]
fn test_echo() {
    let input_seq = vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 10];
    let result = new_ucmd!()
        .arg("-e")
        .args(
            &input_seq
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<String>>(),
        )
        .succeeds();
    result.no_stderr();

    let mut result_seq: Vec<i32> = result
        .stdout_str()
        .split('\n')
        .filter(|x| !x.is_empty())
        .map(|x| x.parse().unwrap())
        .collect();
    result_seq.sort_unstable();
    assert_eq!(result_seq, input_seq, "Output is not a permutation");
}

#[test]
fn test_echo_multi() {
    let result = new_ucmd!()
        .arg("-e")
        .arg("a")
        .arg("b")
        .arg("-e")
        .arg("c")
        .succeeds();
    result.no_stderr();

    let mut result_seq: Vec<String> = result
        .stdout_str()
        .split('\n')
        .filter(|x| !x.is_empty())
        .map(Into::into)
        .collect();
    result_seq.sort_unstable();
    assert_eq!(result_seq, ["a", "b", "c"], "Output is not a permutation");
}

#[test]
fn test_echo_postfix() {
    let result = new_ucmd!().arg("a").arg("b").arg("c").arg("-e").succeeds();
    result.no_stderr();

    let mut result_seq: Vec<String> = result
        .stdout_str()
        .split('\n')
        .filter(|x| !x.is_empty())
        .map(Into::into)
        .collect();
    result_seq.sort_unstable();
    assert_eq!(result_seq, ["a", "b", "c"], "Output is not a permutation");
}

#[test]
fn test_echo_short_collapsed_zero() {
    let result = new_ucmd!().arg("-ez").arg("a").arg("b").arg("c").succeeds();
    result.no_stderr();

    let mut result_seq: Vec<String> = result
        .stdout_str()
        .split('\0')
        .filter(|x| !x.is_empty())
        .map(Into::into)
        .collect();
    result_seq.sort_unstable();
    assert_eq!(result_seq, ["a", "b", "c"], "Output is not a permutation");
}

#[test]
fn test_echo_separators_in_arguments() {
    // We used to split arguments themselves on newlines, but this was wrong.
    // shuf should behave as though it's shuffling two arguments and therefore
    // output all of them.
    // (Note that arguments can't contain null bytes so we don't need to test that.)
    let result = new_ucmd!()
        .arg("-e")
        .arg("-n2")
        .arg("a\nb")
        .arg("c\nd")
        .succeeds();
    result.no_stderr();
    assert_eq!(result.stdout_str().len(), 8, "Incorrect output length");
}

#[cfg(unix)]
#[test]
fn test_echo_invalid_unicode_in_arguments() {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt};

    let result = new_ucmd!()
        .arg("-e")
        .arg(OsStr::from_bytes(b"a\xFFb"))
        .arg("ok")
        .succeeds();
    result.no_stderr();
    assert!(result.stdout().contains(&b'\xFF'));
}

#[cfg(any(unix, target_os = "wasi"))]
#[cfg(not(target_vendor = "apple"))]
#[test]
fn test_invalid_unicode_in_filename() {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt};

    let (at, mut ucmd) = at_and_ucmd!();
    let filename = OsStr::from_bytes(b"a\xFFb");
    at.append(filename, "foo\n");

    let result = ucmd.arg(filename).succeeds();
    result.no_stderr();
    assert_eq!(result.stdout(), b"foo\n");
}

#[test]
fn test_head_count() {
    let repeat_limit = 5;
    let input_seq = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10];
    let input = input_seq
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<String>>()
        .join("\n");

    let result = new_ucmd!()
        .args(&["-n", &repeat_limit.to_string()])
        .pipe_in(input.as_bytes())
        .succeeds();
    result.no_stderr();

    let mut result_seq: Vec<i32> = result
        .stdout_str()
        .split('\n')
        .filter(|x| !x.is_empty())
        .map(|x| x.parse().unwrap())
        .collect();
    result_seq.sort_unstable();
    assert_eq!(result_seq.len(), repeat_limit, "Output is not limited");
    assert!(
        result_seq.iter().all(|x| input_seq.contains(x)),
        "Output includes element not from input: {}",
        result.stdout_str()
    );
}

#[test]
fn test_zero_head_count_pipe() {
    let result = new_ucmd!().arg("-n0").pipe_in(vec![]).succeeds();
    // Output must be completely empty, not even a newline!
    result.no_output();
}

#[test]
fn test_zero_head_count_pipe_explicit() {
    let result = new_ucmd!().arg("-n0").arg("-").pipe_in(vec![]).succeeds();
    result.no_output();
}

#[test]
fn test_zero_head_count_file_unreadable() {
    new_ucmd!()
        .arg("-n0")
        .arg("/invalid/unreadable")
        .pipe_in(vec![])
        .succeeds()
        .no_output();
}

#[test]
fn test_zero_head_count_file_touch_output_negative() {
    // gvnix: the reference's words (`shuf.c:570`, `error (EXIT_FAILURE, errno, "%s",
    // quotef (output_operand))`), not uutils' "failed to open … for writing:". Measured
    // with `cargo xtask gnu-run shuf -- -n0 -o /invalid/unwritable`.
    new_ucmd!()
        .arg("-n0")
        .arg("-o")
        .arg("/invalid/unwritable")
        .pipe_in(vec![])
        .fails_with_code(1)
        .stderr_only("shuf: /invalid/unwritable: No such file or directory\n");
}

#[test]
fn test_zero_head_count_file_touch_output_positive_new() {
    let (at, mut ucmd) = at_and_ucmd!();
    ucmd.args(&["-n0", "-o", "file"]).succeeds().no_output();
    assert_eq!(
        at.read_bytes("file"),
        Vec::new(),
        "Output file must exist and be completely empty"
    );
}

#[test]
fn test_zero_head_count_file_touch_output_positive_existing() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.touch("file");
    ucmd.args(&["-n0", "-o", "file"]).succeeds().no_output();
    assert_eq!(
        at.read_bytes("file"),
        Vec::new(),
        "Output file must exist and be completely empty"
    );
}

#[test]
fn test_output_not_truncated_when_input_missing() {
    // A failure to read the input must leave an existing -o file untouched
    // instead of truncating it first (data-loss regression, GHSA-5g6r-45q4-3p5r).
    let (at, mut ucmd) = at_and_ucmd!();
    at.write("out", "keep me\n");
    ucmd.args(&["-o", "out", "does-not-exist"])
        .fails_with_code(1)
        .stderr_contains("does-not-exist");
    assert_eq!(at.read("out"), "keep me\n");
}

#[test]
fn test_output_not_truncated_when_random_source_missing() {
    // Same guarantee when the random source can't be opened.
    let (at, mut ucmd) = at_and_ucmd!();
    at.write("out", "keep me\n");
    at.write("in", "a\nb\nc\n");
    ucmd.args(&["-o", "out", "--random-source=does-not-exist", "in"])
        .fails_with_code(1);
    assert_eq!(at.read("out"), "keep me\n");
}

#[test]
fn test_zero_head_count_echo() {
    new_ucmd!()
        .arg("-n0")
        .arg("-e")
        .arg("hello")
        .pipe_in(vec![])
        .succeeds()
        .no_output();
}

#[test]
fn test_zero_head_count_range() {
    new_ucmd!().arg("-n0").arg("-i4-8").succeeds().no_output();
}

#[test]
fn test_head_count_multi_big_then_small() {
    let repeat_limit = 5;
    let input_seq = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10];
    let input = input_seq
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<String>>()
        .join("\n");

    let result = new_ucmd!()
        .arg("-n")
        .arg((repeat_limit + 1).to_string())
        .arg("-n")
        .arg(repeat_limit.to_string())
        .pipe_in(input.as_bytes())
        .succeeds();
    result.no_stderr();

    let result_seq: Vec<i32> = result
        .stdout_str()
        .split('\n')
        .filter(|x| !x.is_empty())
        .map(|x| x.parse().unwrap())
        .collect();
    assert_eq!(result_seq.len(), repeat_limit, "Output is not limited");
    assert!(
        result_seq.iter().all(|x| input_seq.contains(x)),
        "Output includes element not from input: {}",
        result.stdout_str()
    );
}

#[test]
fn test_head_count_multi_small_then_big() {
    let repeat_limit = 5;
    let input_seq = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10];
    let input = input_seq
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<String>>()
        .join("\n");

    let result = new_ucmd!()
        .arg("-n")
        .arg(repeat_limit.to_string())
        .arg("-n")
        .arg((repeat_limit + 1).to_string())
        .pipe_in(input.as_bytes())
        .succeeds();
    result.no_stderr();

    let result_seq: Vec<i32> = result
        .stdout_str()
        .split('\n')
        .filter(|x| !x.is_empty())
        .map(|x| x.parse().unwrap())
        .collect();
    assert_eq!(result_seq.len(), repeat_limit, "Output is not limited");
    assert!(
        result_seq.iter().all(|x| input_seq.contains(x)),
        "Output includes element not from input: {}",
        result.stdout_str()
    );
}

#[test]
fn test_repeat() {
    let repeat_limit = 15000;
    let input_seq = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10];
    let input = input_seq
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<String>>()
        .join("\n");

    let result = new_ucmd!()
        .arg("-r")
        .args(&["-n", &repeat_limit.to_string()])
        .pipe_in(input.as_bytes())
        .succeeds();
    result.no_stderr();

    let result_seq: Vec<i32> = result
        .stdout_str()
        .split('\n')
        .filter(|x| !x.is_empty())
        .map(|x| x.parse().unwrap())
        .collect();
    assert_eq!(
        result_seq.len(),
        repeat_limit,
        "Output is not repeating forever"
    );
    assert!(
        result_seq.iter().all(|x| input_seq.contains(x)),
        "Output includes element not from input: {:?}",
        result_seq
            .iter()
            .filter(|x| !input_seq.contains(x))
            .collect::<Vec<&i32>>()
    );
}

#[test]
fn test_repeat_multi() {
    let repeat_limit = 15000;
    let input_seq = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10];
    let input = input_seq
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<String>>()
        .join("\n");

    let result = new_ucmd!()
        .arg("-r")
        .arg("-r") // The only difference to test_repeat()
        .args(&["-n", &repeat_limit.to_string()])
        .pipe_in(input.as_bytes())
        .succeeds();
    result.no_stderr();

    let result_seq: Vec<i32> = result
        .stdout_str()
        .split('\n')
        .filter(|x| !x.is_empty())
        .map(|x| x.parse().unwrap())
        .collect();
    assert_eq!(
        result_seq.len(),
        repeat_limit,
        "Output is not repeating forever"
    );
    assert!(
        result_seq.iter().all(|x| input_seq.contains(x)),
        "Output includes element not from input: {:?}",
        result_seq
            .iter()
            .filter(|x| !input_seq.contains(x))
            .collect::<Vec<&i32>>()
    );
}

#[test]
fn test_file_input() {
    let expected_seq = vec![11, 12, 13, 14, 15, 16, 17, 18, 19, 20];

    let result = new_ucmd!().arg("file_input.txt").succeeds();
    result.no_stderr();

    let mut result_seq: Vec<i32> = result
        .stdout_str()
        .split('\n')
        .filter(|x| !x.is_empty())
        .map(|x| x.parse().unwrap())
        .collect();
    result_seq.sort_unstable();
    assert_eq!(result_seq, expected_seq, "Output is not a permutation");
}

#[test]
fn test_shuf_echo_and_input_range_not_allowed() {
    // gvnix: the reference's words (`shuf.c:487-491`), measured with
    // `cargo xtask gnu-run shuf -- -e 0 -i 0-2`.
    new_ucmd!()
        .args(&["-e", "0", "-i", "0-2"])
        .fails_with_code(1)
        .stderr_only(
            "shuf: cannot combine -e and -i options\nTry 'shuf --help' for more information.\n",
        );
}

#[test]
fn test_shuf_input_range_and_file_not_allowed() {
    // gvnix: the reference's words — `-i` takes no operand, so the operand is the second
    // one and `shuf.c:493-497` reports it as an extra operand. Measured with
    // `cargo xtask gnu-run shuf -- -i 0-9 file`.
    new_ucmd!()
        .args(&["-i", "0-9", "file"])
        .fails_with_code(1)
        .stderr_only("shuf: extra operand ‘file’\nTry 'shuf --help' for more information.\n");
}

#[test]
fn test_shuf_invalid_input_range_one() {
    // gvnix: the reference's words (`shuf.c:440`, `quoteef`), not clap's. Measured with
    // `cargo xtask gnu-run shuf -- -i 0`.
    new_ucmd!()
        .args(&["-i", "0"])
        .fails_with_code(1)
        .stderr_only("shuf: invalid input range: ‘0’\n");
}

#[test]
fn test_shuf_invalid_input_range_two() {
    new_ucmd!()
        .args(&["-i", "a-9"])
        .fails_with_code(1)
        .stderr_only("shuf: invalid input range: ‘a-9’\n");
}

#[test]
fn test_shuf_invalid_input_range_three() {
    new_ucmd!()
        .args(&["-i", "0-b"])
        .fails_with_code(1)
        .stderr_only("shuf: invalid input range: ‘0-b’\n");
}

#[test]
fn test_shuf_multiple_input_ranges() {
    // gvnix: the reference's words (`shuf.c:412`), measured with
    // `cargo xtask gnu-run shuf -- -i 2-9 -i 3-9`. The reference reports this whatever the
    // two ranges are; `args_override_self` only lets an identical repeat through for `-o`
    // and `--random-source`.
    new_ucmd!()
        .args(&["-i", "2-9", "-i", "2-9"])
        .fails_with_code(1)
        .stderr_only("shuf: multiple -i options specified\n");
}

#[test]
fn test_shuf_multiple_outputs() {
    // gvnix: the reference's words (`shuf.c:421-426`), measured with
    // `cargo xtask gnu-run shuf -- -o file_a -o file_b`.
    new_ucmd!()
        .args(&["-o", "file_a", "-o", "file_b"])
        .fails_with_code(1)
        .stderr_only("shuf: multiple output files specified\n");
}

#[test]
fn test_shuf_two_input_files() {
    // gvnix: the reference's words (`shuf.c:493-497`), measured with
    // `cargo xtask gnu-run shuf -- file_a file_b`.
    new_ucmd!()
        .args(&["file_a", "file_b"])
        .fails_with_code(1)
        .stderr_only("shuf: extra operand ‘file_b’\nTry 'shuf --help' for more information.\n");
}

#[test]
fn test_shuf_three_input_files() {
    new_ucmd!()
        .args(&["file_a", "file_b", "file_c"])
        .fails_with_code(1)
        .stderr_only("shuf: extra operand ‘file_b’\nTry 'shuf --help' for more information.\n");
}

#[test]
fn test_shuf_invalid_input_line_count() {
    // gvnix: the reference's words (`shuf.c:471-476`), measured with
    // `cargo xtask gnu-run shuf -- -n a`.
    new_ucmd!()
        .args(&["-n", "a"])
        .fails_with_code(1)
        .stderr_only("shuf: invalid line count: ‘a’\n");
}

#[test]
fn test_shuf_multiple_input_line_count() {
    let result = new_ucmd!()
        .args(&["-i10-200", "-n", "10", "-n", "5"])
        .succeeds();

    result.no_stderr();

    let result_count = result
        .stdout_str()
        .split('\n')
        .filter(|x| !x.is_empty())
        .count();
    assert_eq!(result_count, 5, "Output should have 5 items");
}

#[test]
fn test_shuf_repeat_empty_range() {
    new_ucmd!()
        .arg("-ri4-3")
        .fails()
        .no_stdout()
        .stderr_only("shuf: no lines to repeat\n");
}

#[test]
fn test_shuf_repeat_empty_echo() {
    new_ucmd!()
        .arg("-re")
        .fails()
        .no_stdout()
        .stderr_only("shuf: no lines to repeat\n");
}

#[test]
fn test_shuf_repeat_empty_input() {
    new_ucmd!()
        .arg("-r")
        .pipe_in("")
        .fails()
        .no_stdout()
        .stderr_only("shuf: no lines to repeat\n");
}

#[test]
fn test_range_one_elem() {
    new_ucmd!()
        .arg("-i5-5")
        .succeeds()
        .no_stderr()
        .stdout_only("5\n");
}

#[test]
fn test_range_empty() {
    new_ucmd!().arg("-i5-4").succeeds().no_output();
}

#[test]
fn test_range_empty_minus_one() {
    // gvnix: the reference's words, and the reference's answer: `-i5-3` is not a range at
    // all (`shuf.c:437-443`; only `hi = lo - 1`, whose count wraps to zero, is the empty
    // input the test above pins). Measured with `cargo xtask gnu-run shuf -- -i5-3`.
    new_ucmd!()
        .arg("-i5-3")
        .fails_with_code(1)
        .no_stdout() // no output, so the reference's message is the whole of it
        .stderr_only("shuf: invalid input range: ‘5-3’\n");
}

#[test]
fn test_range_repeat_one_elem() {
    new_ucmd!()
        .arg("-n1")
        .arg("-ri5-5")
        .succeeds()
        .no_stderr()
        .stdout_only("5\n");
}

#[test]
fn test_range_repeat_empty() {
    new_ucmd!()
        .arg("-n1")
        .arg("-ri5-4")
        .fails()
        .no_stdout()
        .stderr_only("shuf: no lines to repeat\n");
}

#[test]
fn test_range_repeat_empty_minus_one() {
    // gvnix: the reference's words, as in `test_range_empty_minus_one`.
    new_ucmd!()
        .arg("-n1")
        .arg("-ri5-3")
        .fails_with_code(1)
        .no_stdout() // no output, so the reference's message is the whole of it
        .stderr_only("shuf: invalid input range: ‘5-3’\n");
}

// This test fails if we forget to flush the `BufWriter`.
#[test]
#[cfg(target_os = "linux")]
fn write_errors_are_reported() {
    // gvnix: the reference's words (`shuf.c:631-637`, `error (EXIT_FAILURE, errno, "%s",
    // _("write error"))`), not uutils' "write failed". Measured with
    // `cargo xtask gnu-run shuf -- -i1-10 -o /dev/full`.
    new_ucmd!()
        .arg("-i1-10")
        .arg("-o/dev/full")
        .fails_with_code(1)
        .no_stdout() // no output, so the reference's message is the whole of it
        .stderr_only("shuf: write error: No space left on device\n");
}

// On 32-bit platforms, if we cast carelessly, this will give no output.
#[test]
fn test_head_count_does_not_overflow_file() {
    let (at, mut ucmd) = at_and_ucmd!();

    at.append("input.txt", "hello\n");

    ucmd.arg(format!("-n{}", u64::from(u32::MAX) + 1))
        .arg("input.txt")
        .succeeds()
        .stdout_is("hello\n")
        .no_stderr();
}

#[test]
fn test_head_count_does_not_overflow_args() {
    // gvnix: upstream expects exit code 2 with no output here; GNU 9.4 accepts the count
    // (`xstrtoumax` of `SIZE_MAX` fits) and prints the argument. Measured with
    // `cargo xtask gnu-run shuf -- -n 4294967296 -e goodbye`.
    new_ucmd!()
        .arg(format!("-n{}", u64::from(u32::MAX) + 1))
        .arg("-e")
        .arg("goodbye")
        .succeeds()
        .stdout_is("goodbye\n")
        .no_stderr();
}

#[test]
fn test_head_count_does_not_overflow_range() {
    // gvnix: exit 0, as in the test above (`cargo xtask gnu-run shuf -- -n 4294967296
    // -i1-1`).
    new_ucmd!()
        .arg(format!("-n{}", u64::from(u32::MAX) + 1))
        .arg("-i1-1")
        .succeeds()
        .stdout_is("1\n")
        .no_stderr();
}

// Test reproducibility and compatibility of --random-source.
// These hard-coded results match those of GNU shuf. They should not be changed.

#[test]
fn test_gnu_compat_range_repeat() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.append_bytes(
        "random_bytes.bin",
        b"\xfb\x83\x8f\x21\x9b\x3c\x2d\xc5\x73\xa5\x58\x6c\x54\x2f\x59\xf8",
    );

    // gvnix: the values are the reference's too — 16 bytes carry 18 draws of the 7 bits a
    // value in `[1, 99]` needs, and then `randread` reports the end of the source with the
    // file's name (`shuf.c:607` with `quotef`), where upstream says "end of random
    // source". Measured with `cargo xtask gnu-run shuf --
    // --random-source=random_bytes.bin -r -i1-99`.
    ucmd.arg("--random-source=random_bytes.bin")
        .arg("-r")
        .arg("-i1-99")
        .fails_with_code(1)
        .stderr_is("shuf: ‘random_bytes.bin’: end of file\n")
        .stdout_is("38\n30\n10\n26\n23\n61\n46\n99\n75\n43\n10\n89\n10\n44\n24\n59\n22\n51\n");
}

#[test]
fn test_gnu_compat_args_no_repeat() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.append_bytes(
        "random_bytes.bin",
        b"\xd1\xfd\xb9\x9a\xf5\x81\x71\x42\xf9\x7a\x59\x79\xd4\x9c\x8c\x7d",
    );

    ucmd.arg("--random-source=random_bytes.bin")
        .arg("-e")
        .args(&["1", "2", "3", "4", "5", "6", "7"][..])
        .succeeds()
        .no_stderr()
        .stdout_is("7\n1\n2\n5\n3\n4\n6\n");
}

#[test]
fn test_gnu_compat_from_stdin() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.append_bytes(
        "random_bytes.bin",
        b"\xd1\xfd\xb9\x9a\xf5\x81\x71\x42\xf9\x7a\x59\x79\xd4\x9c\x8c\x7d",
    );

    at.append("input.txt", "1\n2\n3\n4\n5\n6\n7\n");

    ucmd.arg("--random-source=random_bytes.bin")
        .set_stdin(at.open("input.txt"))
        .succeeds()
        .no_stderr()
        .stdout_is("7\n1\n2\n5\n3\n4\n6\n");
}

#[test]
fn test_gnu_compat_from_file() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.append_bytes(
        "random_bytes.bin",
        b"\xd1\xfd\xb9\x9a\xf5\x81\x71\x42\xf9\x7a\x59\x79\xd4\x9c\x8c\x7d",
    );

    at.append("input.txt", "1\n2\n3\n4\n5\n6\n7\n");

    ucmd.arg("--random-source=random_bytes.bin")
        .arg("input.txt")
        .succeeds()
        .no_stderr()
        .stdout_is("7\n1\n2\n5\n3\n4\n6\n");
}

#[test]
fn test_gnu_compat_limited_from_file() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.append_bytes(
        "random_bytes.bin",
        b"\xd1\xfd\xb9\x9a\xf5\x81\x71\x42\xf9\x7a\x59\x79\xd4\x9c\x8c\x7d",
    );

    at.append("input.txt", "1\n2\n3\n4\n5\n6\n7\n");

    ucmd.arg("--random-source=random_bytes.bin")
        .arg("-n5")
        .arg("input.txt")
        .succeeds()
        .no_stderr()
        .stdout_is("7\n1\n2\n5\n3\n");
}

// This specific case causes GNU to give different results than other modes.
#[test]
fn test_gnu_compat_limited_from_stdin() {
    // gvnix: upstream leaves this `#[ignore]`d because its own `-n` path from the stage
    // input disagrees with the others. It runs here because it does not for the reference:
    // with every line accounted for, `-n 7` is the same whole permutation as the FILE
    // operand above, and that is the answer pinned here. Measured with
    // `cargo xtask gnu-run shuf -- --random-source=random_bytes.bin -n 7` on that input.
    let (at, mut ucmd) = at_and_ucmd!();
    at.append_bytes(
        "random_bytes.bin",
        b"\xd1\xfd\xb9\x9a\xf5\x81\x71\x42\xf9\x7a\x59\x79\xd4\x9c\x8c\x7d",
    );

    at.append("input.txt", "1\n2\n3\n4\n5\n6\n7\n");

    ucmd.arg("--random-source=random_bytes.bin")
        .arg("-n7")
        .set_stdin(at.open("input.txt"))
        .succeeds()
        .no_stderr()
        .stdout_is("7\n1\n2\n5\n3\n4\n6\n");
}

#[test]
fn test_gnu_compat_range_no_repeat() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.append_bytes(
        "random_bytes.bin",
        b"\xd1\xfd\xb9\x9a\xf5\x81\x71\x42\xf9\x7a\x59\x79\xd4\x9c\x8c\x7d",
    );

    ucmd.arg("--random-source=random_bytes.bin")
        .arg("-i1-10")
        .succeeds()
        .no_stderr()
        .stdout_is("10\n2\n8\n7\n3\n9\n6\n5\n1\n4\n");
}

// Test reproducibility of --random-seed.
//
// gvnix: the five `test_seed_*` tests of this section are NOT ported: `--random-seed` is
// uutils' own flag and GNU 9.4 has no such option, so `gvnix shuf --random-seed=…` is the
// reference's `unrecognized option '--random-seed='x'` (measured with
// `cargo xtask gnu-run shuf`). They are listed under "Excluded upstream tests" in
// UPSTREAM.md, which says where the same behaviour is pinned instead (a fixed seed through
// `GVNIX_SEED`, in the goldens and in `src/run.rs`).

#[test]
fn test_empty_range_no_repeat() {
    new_ucmd!().arg("-i4-3").succeeds().no_output();
}
