// Code copied from vendor/uutils-* goes in this directory (08 §1.1): keep the MIT
// header and add `// upstream: <path>@<commit>` markers to every copied item.

// What `seq` takes from uutils 0.12.0 is its argument handling for numbers
// (`numberparse.rs`, `number.rs`), its string-incrementing fast path (`fast_inc.rs`)
// and the parts of `seq.rs` that do no I/O. Each file says what was copied and what
// had to be rewritten; the record per function is in ../../UPSTREAM.md.
pub(crate) mod fast_inc;
pub(crate) mod number;
pub(crate) mod numberparse;
pub(crate) mod seq;
