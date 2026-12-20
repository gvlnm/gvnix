//! Upstream tests ported from uutils (08 §4 step 9.2). `cargo xtask upstream to --tests`
//! lists them; port each one for an in-scope flag here under its upstream name, and list the
//! rest under "Excluded upstream tests" in UPSTREAM.md. Run with `cargo xtask uutils-tests to`.
//!
//! None: `to` is gvnix-native, with no upstream to port from (spec card §9, UPSTREAM.md).
//! Its tests are the goldens (`tests/golden/`) and the unit tests in `src/run.rs`.

#[allow(unused_imports)]
use gvnix_test::util::TestScenario;
#[allow(unused_imports)]
use gvnix_test::{at_and_ucmd, new_ucmd, util_name};
