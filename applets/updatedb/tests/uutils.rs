//! Upstream tests ported from uutils (08 §4 step 9.2). `cargo xtask upstream updatedb --tests`
//! lists them; port each one for an in-scope flag here under its upstream name, and list the
//! rest under "Excluded upstream tests" in UPSTREAM.md. Run with `cargo xtask uutils-tests updatedb`.

#[allow(unused_imports)]
use gvnix_test::util::TestScenario;
#[allow(unused_imports)]
use gvnix_test::{at_and_ucmd, new_ucmd, util_name};
