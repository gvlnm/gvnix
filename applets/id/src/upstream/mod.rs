//! Code copied from the vendored uutils sources and adapted to this applet (08 §1.1).
//! The reuse record — what each item is, what was changed, and why — is `UPSTREAM.md`.

mod id;
mod userspec;

pub use id::{mget_groups, sort_real_gid_first};
pub use userspec::{Db, Pass, SpecError, parse_user_spec};
// `userspec::Resolved` is reached through the return value of `parse_user_spec`; naming it
// here would only add an import nothing needs.
