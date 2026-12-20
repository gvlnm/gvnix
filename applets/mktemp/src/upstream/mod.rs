//! Code copied from `vendor/uutils-coreutils` (08 §1.1): the MIT header is kept and every
//! copied item carries an `// upstream: <path>@<commit>` marker. `UPSTREAM.md` records the
//! approach taken for each function.
mod mktemp;

pub use mktemp::{Options, options_from};
