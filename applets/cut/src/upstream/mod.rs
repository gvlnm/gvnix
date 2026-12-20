//! Code copied from `vendor/uutils-coreutils` (08 §1.1). Each file keeps the upstream MIT
//! header and carries `// upstream: <path>@<commit>` markers; the approach taken for every
//! item is recorded in `UPSTREAM.md`.

mod cut;
mod matcher;
mod ranges;
mod searcher;

pub use cut::{cut_fields_newline_char_delim, list_items, list_to_ranges};
#[cfg(test)]
pub use cut::{write_fields_line, write_fields_line_implicit, write_line_bytes};
// The three per-line writers in `cut` are compiled for tests only: they are the reference
// the streaming machines in `crate::stream` are checked against, chunk by chunk, and
// nothing in what the applet runs goes through them any more (the review's memory
// measurement is why).
pub use matcher::{ExactMatcher, Matcher};
pub use ranges::{Range, RangeErrorKind};
pub use searcher::Searcher;
