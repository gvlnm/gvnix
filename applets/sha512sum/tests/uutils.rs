// upstream: tests/by-util/test_sha512sum.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
//! Upstream tests ported from uutils (08 §4 step 9.2), same test names, copied except
//! where a `// gvnix:` comment marks an adaptation. `cargo xtask upstream sha512sum --tests`
//! lists the two plain tests of `test_sha512sum.rs`; the other six are the ones that file
//! generates with `test_digest! {sha512}`, which the lister does not see (08 §4 step 9.2
//! counts every upstream `#[test]`, generated ones included). All eight are ported, none
//! excluded.
//!
//! Unlike `applets/sha256sum`, this file has no `--tag`, no binary-mode and no CRLF-bytes
//! test to port: upstream writes those for `sha256sum` only (`test_tag` at
//! `test_sha256sum.rs:133`, `test_sha256_binary` at `:149`, `test_sha256_stdin_binary` at
//! `:164`, `test_check_sha256_binary` at `:179`, `test_check_binary_files_with_crlf_bytes`
//! at `:193`). The BSD form and the binary/CRLF behaviour are covered
//! here by the golden cases instead (`sha512sum-c-bsd`, `sha512sum-tag`,
//! `sha512sum-crlf-input`), each recorded from GNU 9.4.
//!
//! The adaptations, both recorded in UPSTREAM.md:
//!
//! * **fixtures.** The vendored tree keeps `src/` and `tests/by-util/` but not
//!   `tests/fixtures/` (`vendor/UPSTREAM.md` "Contents kept"), and `sha512sum`'s tests read
//!   `input.txt`, `sha512.expected` and `sha512.checkfile` from it. Each ported test now
//!   writes its own bytes and states the digest it expects, and every digest in this file is
//!   the reference's: `cargo xtask gnu-run sha512sum -- <file>` over the same bytes.
//! * **GNU's wording.** Where upstream asserts a message of its own rather than the
//!   reference's, the port keeps the reference (08 §1: "When in doubt: GNU's output wins"),
//!   marked at the line.

// spell-checker:ignore checkfile, testf, ntestf
use gvnix_test::new_ucmd;

/// The digest of `abc\n`, as the reference computes it (`cargo xtask gnu-run sha512sum --
/// input.txt`), which is what upstream's `sha512.expected` fixture holds.
const INPUT: &str = "4f285d0c0cc77286d8731798b7aae2639e28270d4166f40d769cbbdca5230714d848483d364e2f39fe6cb9083c15229b39a33615ebc6d57605f7c43f6906739d";

#[test]
fn test_invalid_arg() {
    new_ucmd!().arg("--definitely-invalid").fails_with_code(1);
}

#[test]
fn test_conflicting_arg() {
    new_ucmd!().arg("--tag").arg("--check").fails_with_code(1);
    new_ucmd!().arg("--tag").arg("--text").fails_with_code(1);
}

// -------------------------------------------------------------------------------------
// The six tests upstream generates with `test_digest! {sha512}`
// (test_sha512sum.rs:13-112). Same names, in the same module; `EXPECTED_FILE`,
// `CHECK_FILE` and `INPUT_FILE` are upstream's statics, written by each test here
// (gvnix: the fixture directory is not vendored).
// -------------------------------------------------------------------------------------

mod sha512 {
    use super::INPUT;
    use gvnix_test::at_and_ts;

    const EXPECTED_FILE: &str = "sha512.expected";
    const CHECK_FILE: &str = "sha512.checkfile";
    const INPUT_FILE: &str = "input.txt";

    /// upstream: the `get_hash!` macro (test_sha512sum.rs:9-13).
    fn get_hash(s: &str) -> &str {
        s.split(' ').next().unwrap_or_default()
    }

    /// gvnix: fixture `input.txt` and the two derived fixtures (`sha512.expected`,
    /// `sha512.checkfile`), which the vendored tree does not carry. The scenario is
    /// returned with them, because every run of the test must work in its directory.
    fn scenario() -> (
        gvnix_test::util::AtPath,
        gvnix_test::util::TestScenario,
        String,
    ) {
        let (at, ts) = at_and_ts!();
        at.write_bytes(INPUT_FILE, b"abc\n");
        // upstream's `<util>.expected` fixture holds the digest and nothing else, which is
        // what `get_hash!` of a run's output is compared with; `<util>.checkfile` is a
        // whole checksum line.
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
            .args(&["--check", CHECK_FILE])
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
                    .args(&["--zero", INPUT_FILE])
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
            // `<prog>: <name>: <strerror>` (`src/digest.c:998`), measured with
            // `cargo xtask gnu-run sha512sum -- a b c`.
            .stderr_contains("b: No such file or directory");
    }
}
