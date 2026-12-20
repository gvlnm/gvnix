// upstream: tests/by-util/test_b2sum.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
//! Upstream tests ported from uutils (08 §4 step 9.2), same test names, copied except
//! where a `// gvnix:` comment marks an adaptation. `cargo xtask upstream b2sum --tests`
//! lists the eight plain tests of `test_b2sum.rs`; the other six are the ones that file
//! generates with `test_digest_with_len! {b2sum, 512}` (the `-l 512` block), which the
//! lister does not see (08 §4 step 9.2 counts every upstream `#[test]`, generated ones
//! included). All are ported, none excluded.
//!
//! Unlike `applets/sha512sum`, `b2sum` carries the `-l`/`--length` family, so upstream has
//! eight `--length` tests here to port that the fixed-length applets do not have. Those are
//! the interesting ones (0, 8, 128, and the refusals), and they are the reason this port is
//! not a straight copy of the sha512sum file.
//!
//! The adaptations, all recorded in UPSTREAM.md:
//!
//! * **fixtures.** The vendored tree keeps `src/` and `tests/by-util/` but not
//!   `tests/fixtures/` (`vendor/UPSTREAM.md` "Contents kept"), and `b2sum`'s tests read
//!   `input.txt`, `b2sum.expected` and `b2sum.checkfile` from it. Each ported test writes
//!   its own bytes and states the digest it expects, and every digest in this file is the
//!   reference's: `cargo xtask gnu-run b2sum -- <file>` (and `-- -l N`) over the same bytes.
//! * **GNU's wording.** Where upstream asserts a message of its own rather than the
//!   reference's, the port keeps the reference (08 §1: "When in doubt: GNU's output wins"),
//!   marked at the line.
//! * **`--length` duplicate.** upstream's `test_check_b2sum_length_duplicate` expects the
//!   last `--length` to win; gvnix's shared checksum core does the same, so the port keeps
//!   that. GNU 9.4 differs — it rejects any length that is not a multiple of eight however
//!   it is given — which is a core-level difference, not an applet one, and is recorded in
//!   NOTES.md "Known differences from GNU". It is deliberately not in `gnu-diff.yaml`.

// spell-checker:ignore checkfile, testf, ntestf, ntestt, ntestl, b2sum
use gvnix_test::{at_and_ts, new_ucmd};

/// The digest of `abc\n`, as the reference computes it (`cargo xtask gnu-run b2sum --
/// input.txt`), which is what upstream's `b2sum.expected` fixture holds.
const INPUT: &str = "426526ad3aa99ac6bbb98555c6c30b5a55189d0d7537d9214053b886f365a84bd7e68c91b544a8f485fa842c0ea9fbc4fb92277290264e685eed9e67b7621fc9";

#[test]
fn test_check_b2sum_tag_output() {
    let (at, ts) = at_and_ts!();
    at.write("f", "");
    // `--length=0` is 512, so the tag names only `BLAKE2b`.
    ts.ucmd()
        .arg("--length=0")
        .arg("--tag")
        .arg("f")
        .succeeds()
        .stdout_is("BLAKE2b (f) = 786a02f742015903c6c6fd852552d272912f4740e15847618a86e217f71f5419d25e1031afee585313896444934eb04b903a685b1448b755d56f701afe9be2ce\n");
    // A shorter length names itself: `BLAKE2b-128`.
    ts.ucmd()
        .arg("--length=128")
        .arg("--tag")
        .arg("f")
        .succeeds()
        .stdout_is("BLAKE2b-128 (f) = cae66941d9efbd404e4d88758ea67670\n");
}

#[test]
fn test_check_b2sum_verify() {
    let (at, ts) = at_and_ts!();
    at.write("a", "a\n");
    ts.ucmd()
        .arg("--tag")
        .arg("a")
        .succeeds()
        .stdout_is("BLAKE2b (a) = bedfbb90d858c2d67b7ee8f7523be3d3b54004ef9e4f02f2ad79a1d05bfdfe49b81e3c92ebf99b504102b6bf003fa342587f5b3124c205f55204e8c4b4ce7d7c\n");
    ts.ucmd()
        .arg("--tag")
        .arg("-l")
        .arg("128")
        .arg("a")
        .succeeds()
        .stdout_is("BLAKE2b-128 (a) = b93e0fc7bb21633c08bba07c5e71dc00\n");
}

#[test]
fn test_invalid_arg() {
    // upstream: `.stderr_contains("invalid argument")` — uutils' own wording. GNU (and
    // gvnix) name the option instead: `invalid option -- 'q'`. GNU's wording wins.
    new_ucmd!().arg("-q").arg("--quiet").fails_with_code(1);
    new_ucmd!().arg("--quiet").fails_with_code(1);
    new_ucmd!().arg("-q").fails_with_code(1);
}

#[test]
fn test_check_b2sum_length_option_0() {
    // upstream `b2sum` module: the checkfile and expected digests, written here because the
    // fixture directory is not vendored.
    let (at, ts) = at_and_ts!();
    at.write("testf", "foobar\n");
    at.write(
        "testf.b2sum",
        "9e2bf63e933e610efee4a8d6cd4a9387e80860edee97e27db3b37a828d226ab1eb92a9cdd8ca9ca67a753edaf8bd89a0558496f67a30af6f766943839acf0110  testf\n",
    );
    // `--length=0` means 512 (the default), so a 512-bit checkfile verifies clean.
    ts.ucmd()
        .arg("--length=0")
        .arg("-c")
        .arg("testf.b2sum")
        .succeeds()
        .stdout_is("testf: OK\n");
}

#[test]
fn test_check_b2sum_length_duplicate() {
    let (at, ts) = at_and_ts!();
    at.write("foobar", "foobar\n");
    ts.ucmd()
        .arg("foobar")
        .arg("--length=123")
        .arg("--length=128")
        .succeeds()
        .stdout_contains("d6d45901dec53e65d2b55fb6e2ab67b0");
}

#[test]
fn test_check_b2sum_length_option_8() {
    let (at, ts) = at_and_ts!();
    at.write("foobar", "foobar\n");
    ts.ucmd()
        .arg("foobar")
        .arg("--length=8")
        .succeeds()
        .stdout_contains("6a");
}

#[test]
fn test_invalid_b2sum_length_option_not_multiple_of_8() {
    let (_at, ts) = at_and_ts!();
    // upstream asserts uutils' own lines; GNU's two lines are the reference (recorded in the
    // golden case `b2sum-bad-length`), so the port keeps GNU's wording.
    ts.ucmd()
        .arg("foobar")
        .arg("--length=9")
        .fails_with_code(1)
        .stderr_contains("invalid length: ‘9’")
        .stderr_contains("length is not a multiple of 8");
}

#[test]
fn test_invalid_b2sum_length_option_too_large() {
    // upstream is an rstest over 513, 1024 and a value past `u64`. gvnix has no rstest here;
    // the port asserts each in turn. GNU refuses all three, and for the two that are also
    // multiples of eight past 512 the second line names the maximum; for 513 (not a multiple
    // of eight) it is the multiple-of-eight line, so both cases are asserted per GNU.
    let (_at, ts) = at_and_ts!();
    ts.ucmd()
        .arg("foobar")
        .arg("--length=513")
        .fails_with_code(1)
        .stderr_contains("invalid length: ‘513’")
        .stderr_contains("length is not a multiple of 8");
    ts.ucmd()
        .arg("foobar")
        .arg("--length=1024")
        .fails_with_code(1)
        .stderr_contains("invalid length: ‘1024’")
        .stderr_contains("maximum digest length for ‘BLAKE2b’ is 512 bits");
    // A value past `u64` overflows the parse; GNU reports it as not a valid number.
    ts.ucmd()
        .arg("foobar")
        .arg("--length=18446744073709552000")
        .fails_with_code(1);
}

#[test]
fn test_check_b2sum_strict_check() {
    let (at, ts) = at_and_ts!();
    at.write("f", "");
    // upstream: seven BLAKE2b digests of the empty file `f`, each at a different digest
    // length, one per line. `-c` infers each line's length from its hex run
    // (`src/digest.c:852-866`) and recomputes, so all seven verify against the empty `f`
    // — with and without `--strict`. Measured identical on GNU 9.4 and gvnix.
    let checksums = [
        "2e  f\n",
        "e4a6a0577479b2b4  f\n",
        "cae66941d9efbd404e4d88758ea67670  f\n",
        "246c0442cd564aced8145b8b60f1370aa7  f\n",
        "0e5751c026e543b2e8ab2eb06099daa1d1e5df47778f7787faab45cdf12fe3a8  f\n",
        "4ded8c5fc8b12f3273f877ca585a44ad6503249a2b345d6d9c0e67d85bcb700db4178c0303e93b8f4ad758b8e2c9fd8b3d0c28e585f1928334bb77d36782e8  f\n",
        "786a02f742015903c6c6fd852552d272912f4740e15847618a86e217f71f5419d25e1031afee585313896444934eb04b903a685b1448b755d56f701afe9be2ce  f\n",
    ];
    at.write("ck", &checksums.join(""));
    let expected = "f: OK\n".to_string().repeat(checksums.len());

    ts.ucmd()
        .arg("-c")
        .arg("ck")
        .succeeds()
        .stdout_is(expected.clone());
    ts.ucmd()
        .arg("--strict")
        .arg("-c")
        .arg("ck")
        .succeeds()
        .stdout_is(expected);
}

// -------------------------------------------------------------------------------------
// The six tests upstream generates with `test_digest_with_len! {b2sum, 512}`
// (test_b2sum.rs:366-433), which the upstream lister does not see. Same names, in the same
// module; `EXPECTED_FILE`, `CHECK_FILE` and `INPUT_FILE` are upstream's statics, written by
// each test here (gvnix: the fixture directory is not vendored).
// -------------------------------------------------------------------------------------

mod b2sum {
    use super::INPUT;
    use gvnix_test::at_and_ts;

    const EXPECTED_FILE: &str = "b2sum.expected";
    const CHECK_FILE: &str = "b2sum.checkfile";
    const INPUT_FILE: &str = "input.txt";
    /// upstream: the macro's `$LENGTH_ARG`, `--length=512` for `b2sum`.
    const LENGTH_ARG: &str = "--length=512";

    /// upstream: the `get_hash!` macro (test_checksum.rs).
    fn get_hash(s: &str) -> &str {
        s.split(' ').next().unwrap_or_default()
    }

    /// gvnix: fixture `input.txt` and the two derived fixtures (`b2sum.expected`,
    /// `b2sum.checkfile`), which the vendored tree does not carry. The scenario is returned
    /// with them, because every run of the test must work in its directory.
    fn scenario() -> (
        gvnix_test::util::AtPath,
        gvnix_test::util::TestScenario,
        String,
    ) {
        let (at, ts) = at_and_ts!();
        at.write_bytes(INPUT_FILE, b"abc\n");
        at.write_bytes(EXPECTED_FILE, INPUT.as_bytes());
        at.write(CHECK_FILE, &format!("{INPUT}  {INPUT_FILE}\n"));
        let expected = at.read(EXPECTED_FILE);
        (at, ts, expected)
    }

    #[test]
    fn test_single_file() {
        let (_at, ts, expected) = scenario();
        assert_eq!(
            expected,
            get_hash(
                ts.ucmd()
                    .arg(LENGTH_ARG)
                    .arg(INPUT_FILE)
                    .succeeds()
                    .no_stderr()
                    .stdout_str()
            )
        );
    }

    #[test]
    fn test_stdin() {
        let (at, ts, expected) = scenario();
        let bytes = std::fs::read(at.plus(INPUT_FILE)).expect("fixture");
        assert_eq!(
            expected,
            get_hash(ts.ucmd().pipe_in(bytes).succeeds().no_stderr().stdout_str())
        );
    }

    #[test]
    fn test_stdin_with_dash_directory() {
        let (at, ts, expected) = scenario();
        // upstream makes `-` a directory so that reading the stage input cannot be
        // confused with opening a file named `-`.
        at.mkdir("-");
        let bytes = std::fs::read(at.plus(INPUT_FILE)).expect("fixture");
        assert_eq!(
            expected,
            get_hash(ts.ucmd().pipe_in(bytes).succeeds().no_stderr().stdout_str())
        );
    }

    #[test]
    fn test_check() {
        let (_at, ts, _expected) = scenario();
        ts.ucmd()
            .args(&[LENGTH_ARG, "--check", CHECK_FILE])
            .succeeds()
            .no_stderr()
            .stdout_is("input.txt: OK\n");
    }

    #[test]
    fn test_zero() {
        let (_at, ts, expected) = scenario();
        assert_eq!(
            expected,
            get_hash(
                ts.ucmd()
                    .args(&[LENGTH_ARG, "--zero", INPUT_FILE])
                    .succeeds()
                    .no_stderr()
                    .stdout_str()
            )
        );
    }

    #[test]
    fn test_missing_file() {
        let (at, ts, _expected) = scenario();
        at.write("a", "file1\n");
        at.write("c", "file3\n");

        ts.ucmd()
            .args(&["a", "b", "c"])
            .fails()
            .stdout_contains("a\n")
            .stdout_contains("c\n")
            // gvnix: upstream's own wording, which is the reference's here: GNU prints
            // `<prog>: <name>: <strerror>` (`src/digest.c`), measured with `cargo xtask
            // gnu-run b2sum -- a b c`.
            .stderr_contains("b: No such file or directory");
    }
}
