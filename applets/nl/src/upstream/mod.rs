//! Code copied from `vendor/uutils-coreutils/src/uu/nl` (08 §1.1). The approach taken for
//! every item is recorded in `../UPSTREAM.md`; adaptations carry an `// gvnix:` comment.
mod nl;

pub use nl::{
    NlError, NlSink, NlState, NumberFormat, NumberingStyle, Settings, StyleError, options,
};
