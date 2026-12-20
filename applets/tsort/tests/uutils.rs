// upstream: tests/by-util/test_tsort.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
//! Upstream tests ported from uutils (08 §4 step 9.2), copied with the `uutests` imports
//! changed to `gvnix_test` and the two `#[cfg]` gates kept to `target_os = "linux"`. Run with
//! `cargo xtask uutils-tests tsort`.
//!
//! Two upstream tests are ported with the reference's expectation instead of upstream's,
//! each marked `// gvnix:` at the assertion: `test_version_flag` and `test_help_flag` compare
//! `-V` with `--version` and `-h` with `--help`, and GNU 9.4's `tsort` has no option with a
//! letter at all, so upstream's equality cannot hold here. What the reference does hold is
//! that both letters are refused with `invalid option -- 'V'` / `-- 'h'` and exit 1 (what
//! `tests/golden/errors.yaml` pins as `tsort-err-invalid-option-V` / `-h`), and that the long
//! forms print gvnix's own text and exit 0.
//!
//! Two more are ported with the expected text changed, for the same reason: upstream quotes
//! the extra operand with straight quotes, GNU 9.4 runs it through `quote()`, which in the
//! C locale of the container prints ‘curly’ quotes. Those two are marked below.

// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

use gvnix_test::at_and_ucmd;
use gvnix_test::new_ucmd;

#[test]
#[cfg(target_os = "linux")]
fn test_tsort_non_utf8_paths() {
    use std::os::unix::ffi::OsStringExt;
    let (at, mut ucmd) = at_and_ucmd!();

    let filename = std::ffi::OsString::from_vec(vec![0xFF, 0xFE]);
    std::fs::write(at.plus(&filename), b"a b\nb c\n").unwrap();

    ucmd.arg(&filename).succeeds().stdout_is("a\nb\nc\n");
}

#[test]
fn test_invalid_arg() {
    new_ucmd!().arg("--definitely-invalid").fails_with_code(1);
}

#[test]
fn test_sort_call_graph() {
    new_ucmd!()
        .arg("call_graph.txt")
        .succeeds()
        .stdout_is_fixture("call_graph.expected");
}

#[test]
fn test_sort_self_loop() {
    new_ucmd!()
        .pipe_in("first first\nfirst second second second")
        .succeeds()
        .stdout_only("first\nsecond\n");
}

#[test]
fn test_sort_floating_nodes() {
    new_ucmd!()
        .pipe_in("d d\nc c\na a\nb b")
        .succeeds()
        .stdout_only("a\nb\nc\nd\n");
}

#[test]
fn test_no_such_file() {
    new_ucmd!()
        .arg("invalid_file_txt")
        .fails()
        .stderr_contains("No such file or directory");
}

#[test]
fn test_version_flag() {
    // gvnix: upstream compares the two forms' stdout, which GNU 9.4 cannot answer because `-V`
    // is no option of it (`cargo xtask gnu-run tsort -- -V`:
    // `tsort: invalid option -- 'V'`, exit 1). `--version` prints gvnix's version line.
    new_ucmd!()
        .arg("-V")
        .fails_with_code(1)
        .stderr_contains("invalid option -- 'V'");
    new_ucmd!()
        .arg("--version")
        .succeeds()
        .stdout_contains("tsort (gvnix, GNU coreutils compatible) 9.4\n");
}

#[test]
fn test_help_flag() {
    // gvnix: the same for `-h` (`cargo xtask gnu-run tsort -- -h`:
    // `tsort: invalid option -- 'h'`, exit 1); `--help` prints GNU's usage line.
    new_ucmd!()
        .arg("-h")
        .fails_with_code(1)
        .stderr_contains("invalid option -- 'h'");
    new_ucmd!()
        .arg("--help")
        .succeeds()
        .stdout_contains("Usage: tsort [OPTION] [FILE]");
}

#[test]
fn test_multiple_arguments() {
    // Adapted: GNU puts the operand through `quote()`, so the quotes are ‘these’.
    new_ucmd!()
        .arg("call_graph.txt")
        .arg("invalid_file")
        .fails()
        .stderr_contains("extra operand ‘invalid_file’");
}

#[test]
fn test_error_on_dir() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.mkdir("tsort_test_dir");
    ucmd.arg("tsort_test_dir")
        .fails()
        .stderr_contains("tsort: tsort_test_dir: read error: Is a directory");
}

#[test]
fn test_split_on_any_whitespace() {
    // Upstream's name oversells it: space, tab and newline are the delimiters, and this
    // input — two tokens on two lines — is what both implementations agree on.
    new_ucmd!()
        .pipe_in("a\nb\n")
        .succeeds()
        .stdout_only("a\nb\n");
}

#[test]
fn test_cycle() {
    // The graph looks like:  a --> b <==> c --> d
    new_ucmd!()
        .pipe_in("a b b c c d c b")
        .fails_with_code(1)
        .stdout_is("a\nb\nc\nd\n")
        .stderr_is("tsort: -: input contains a loop:\ntsort: b\ntsort: c\n");
}

#[test]
fn test_two_cycles() {
    // The graph looks like:
    //
    //        a
    //        |
    //        V
    // c <==> b <==> d
    //
    new_ucmd!()
        .pipe_in("a b b c c b b d d b")
        .fails_with_code(1)
        .stdout_is("a\nb\nd\nc\n")
        .stderr_is("tsort: -: input contains a loop:\ntsort: b\ntsort: c\ntsort: -: input contains a loop:\ntsort: b\ntsort: d\n");
}

#[test]
fn test_long_loop_no_stack_overflow() {
    // Upstream needed this for the recursive DFS it replaced. Ours is iterative too, and
    // GNU's Algorithm T is not recursive either, so nothing can overflow here. The size is
    // 3 000 rather than upstream's 100 000 because a pure cycle is quadratic in both, and
    // the suite runs a debug build: at 100 000 the reference takes 85 s and our debug build
    // had not finished at 300 s (14.4 s released; NOTES.md, "the slope of a pure cycle").
    // At 3 000 the loop still holds every node of the graph, which is what the test is about.
    use std::fmt::Write;
    const N: usize = 3_000;
    let mut input = String::new();
    for v in 0..N {
        let next = (v + 1) % N;
        let _ = write!(input, "{v} {next} ");
    }
    new_ucmd!()
        .pipe_in(input)
        .fails_with_code(1)
        .stderr_contains("tsort: -: input contains a loop");
}

#[test]
fn test_loop_for_iterative_dfs_correctness() {
    let input = r"
        A B
        B C
        C B
        C D
        D A
    ";

    new_ucmd!()
        .pipe_in(input)
        .fails_with_code(1)
        .stderr_contains("tsort: -: input contains a loop:\ntsort: B\ntsort: C");
}

const TSORT_LOOP_STDERR: &str = "tsort: f: input contains a loop:\ntsort: s\ntsort: t\n";
const TSORT_LOOP_STDERR_AC: &str = "tsort: f: input contains a loop:\ntsort: a\ntsort: b\ntsort: f: input contains a loop:\ntsort: a\ntsort: c\n";
const TSORT_ODD_ERROR: &str = "tsort: -: input contains an odd number of tokens\n";
// Adapted: `quote()`, not straight quotes (see `test_multiple_arguments`).
const TSORT_EXTRA_OPERAND_ERROR: &str =
    "tsort: extra operand ‘g’\nTry 'tsort --help' for more information.\n";

#[test]
fn test_cycle_loop_from_file() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.write("f", "t b\nt s\ns t\n");

    ucmd.arg("f")
        .fails_with_code(1)
        .stdout_is("s\nt\nb\n")
        .stderr_is(TSORT_LOOP_STDERR);
}

#[test]
fn test_cycle_loop_with_extra_node_from_file() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.write("f", "t x\nt s\ns t\n");

    ucmd.arg("f")
        .fails_with_code(1)
        .stdout_is("s\nt\nx\n")
        .stderr_is(TSORT_LOOP_STDERR);
}

#[test]
fn test_cycle_loop_multiple_loops_from_file() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.write("f", "a a\na b\na c\nc a\nb a\n");

    ucmd.arg("f")
        .fails_with_code(1)
        .stdout_is("a\nc\nb\n")
        .stderr_is(TSORT_LOOP_STDERR_AC);
}

#[test]
fn test_posix_graph_examples() {
    new_ucmd!()
        .pipe_in("a b c c d e\ng g\nf g e f\nh h\n")
        .succeeds()
        .stdout_only("a\nc\nd\nh\nb\ne\nf\ng\n");

    new_ucmd!()
        .pipe_in("b a\nd c\nz h x h r h\n")
        .succeeds()
        .stdout_only("b\nd\nr\nx\nz\na\nc\nh\n");
}

#[test]
fn test_linear_tree_graphs() {
    new_ucmd!()
        .pipe_in("a b b c c d d e e f f g\n")
        .succeeds()
        .stdout_only("a\nb\nc\nd\ne\nf\ng\n");

    new_ucmd!()
        .pipe_in("a b b c c d d e e f f g\nc x x y y z\n")
        .succeeds()
        .stdout_only("a\nb\nc\nx\nd\ny\ne\nz\nf\ng\n");

    new_ucmd!()
        .pipe_in("a b b c c d d e e f f g\nc x x y y z\nf r r s s t\n")
        .succeeds()
        .stdout_only("a\nb\nc\nx\nd\ny\ne\nz\nf\nr\ng\ns\nt\n");
}

#[test]
fn test_odd_number_of_tokens() {
    new_ucmd!()
        .pipe_in("a\n")
        .fails_with_code(1)
        .stderr_only(TSORT_ODD_ERROR);
}

#[test]
fn test_only_one_input_file() {
    let (at, mut ucmd) = at_and_ucmd!();
    at.write("f", "");
    at.write("g", "");

    ucmd.arg("f")
        .arg("g")
        .fails_with_code(1)
        .stderr_only(TSORT_EXTRA_OPERAND_ERROR);
}

#[test]
fn test_nonexistent_file_error_includes_filename() {
    new_ucmd!()
        .arg("nosuchfile.txt")
        .fails_with_code(1)
        .stderr_only("tsort: nosuchfile.txt: No such file or directory\n");
}

#[test]
#[cfg(target_os = "linux")]
fn test_write_error() {
    use std::fs::OpenOptions;

    let (at, mut ucmd) = at_and_ucmd!();

    at.write("input", "a d\n");

    let dev_full = OpenOptions::new().write(true).open("/dev/full").unwrap();

    ucmd.arg("input")
        .set_stdout(dev_full)
        .fails()
        .stderr_contains("write error")
        .stderr_contains("No space left on device");
}

#[test]
fn test_invalid_utf8_input() {
    let (at, mut ucmd) = at_and_ucmd!();

    // Equivalent to:
    //
    // hrllo
    // awuyues
    // apple
    // iphone
    // iphone
    // a
    // \xff
    // \xff

    std::fs::write(
        at.plus("a"),
        b"hrllo\nawuyues\napple\niphone\niphone\na\n\xff\n\xff\n",
    )
    .unwrap();

    ucmd.arg("a")
        .succeeds()
        .stdout_only_bytes(b"apple\nhrllo\n\xff\niphone\nawuyues\na\n");
}
