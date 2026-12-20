//! Upstream tests ported from uutils (08 §4 step 9.2): none — `triage` is gvnix-native
//! (card §1.1, "Tests: none"), there is no uutils `triage` to port from, and UPSTREAM.md
//! records that. G5 is n/a (card §9): the structured and pipeline goldens and the spec
//! tests carry the weight instead.

#[allow(unused_imports)]
use gvnix_test::util::TestScenario;
#[allow(unused_imports)]
use gvnix_test::{at_and_ucmd, new_ucmd, util_name};
