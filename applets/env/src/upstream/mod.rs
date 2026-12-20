// Code copied from vendor/uutils-* goes in this directory (08 §1.1): keep the MIT
// header and add `// upstream: <path>@<commit>` markers to every copied item.
//
// These four files are `env`'s `-S` splitting: `split_iterator` is the state machine,
// `variable_parser` the `${VAR}` reference inside it, and `string_parser`/`string_expander`
// the byte cursor they share. The record of what was kept and what was corrected, per
// function, is `UPSTREAM.md`.

mod split_iterator;
mod string_expander;
mod string_parser;
mod variable_parser;

pub use split_iterator::{SplitError, split};
