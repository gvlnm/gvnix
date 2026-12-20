//! Upstream tests ported from uutils (08 §4 step 9.2): none — `retry` is gvnix-native (card
//! §1.1, "Tests: none to port"), there is no uutils `retry`, and UPSTREAM.md records that.
//! G5 is n/a (card §9): the spec tests (src/sched.rs, src/args.rs) and the goldens carry
//! the weight instead.

#[allow(unused_imports)]
use gvnix_test::util::TestScenario;
#[allow(unused_imports)]
use gvnix_test::{at_and_ucmd, new_ucmd, util_name};
