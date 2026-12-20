// upstream: tests/by-util/test_hostid.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
//! Upstream tests ported from uutils (08 §4 step 9.2), one `#[test]` per upstream test
//! function, under its upstream name. Run with `cargo xtask uutils-tests hostid`.
//!
//! Upstream: `vendor/uutils-coreutils/tests/by-util/test_hostid.rs` (3 test functions).
//! Every run that prints an identifier pins it with `GVNIX_TEST_HOSTID="7f0101"` (spec card
//! §1, api-0.122), which is what makes a ported assertion exact instead of "some eight hex
//! digits": upstream reads the machine's own identifier and asserts only its shape.
//! `test_help` and `test_invalid_flag` print no identifier, so they pin nothing.

// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

// spell-checker:ignore ucmd
use gvnix_applet_api::prelude::regex::Regex;
#[allow(unused_imports)]
use gvnix_test::util::TestScenario;
#[allow(unused_imports)]
use gvnix_test::{at_and_ucmd, new_ucmd, util_name};

/// A `hostid` invocation with the identifier pinned: 127.0.1.1's, `007f0101`. The hook is
/// what the golden `text` suite pins for the same reason (spec card §7 pitfall 3).
macro_rules! hostid {
    () => {
        new_ucmd!().env("GVNIX_TEST_HOSTID", "7f0101")
    };
}

#[test]
fn test_output_format() {
    // Output must be exactly 8 lowercase hex digits followed by a newline. Upstream asserts
    // only the shape, of the machine's own identifier; pinned, the regex still holds and the
    // exact bytes are known, so the port asserts both.
    let re = Regex::new(r"^[0-9a-f]{8}\n$").unwrap();
    hostid!()
        .succeeds()
        .stdout_matches(&re)
        .stdout_only("007f0101\n");
}

#[test]
fn test_help() {
    new_ucmd!()
        .arg("--help")
        .succeeds()
        .stdout_contains("Print the numeric identifier");
}

#[test]
fn test_invalid_flag() {
    new_ucmd!()
        .arg("--invalid-argument")
        .fails_with_code(1)
        .no_stdout();
}
