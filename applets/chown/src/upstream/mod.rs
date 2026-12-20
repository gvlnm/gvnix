// Code copied from vendor/uutils-* lives in this directory (08 §1.1): keep the MIT
// header and add `// upstream: <path>@<commit>` markers to every copied item.

/// The owner-spec parser: upstream's `parse_spec`/`parse_uid`/`parse_gid` with GNU's
/// rules (`lib/userspec.c`). See `userspec.rs` and `UPSTREAM.md`.
pub mod userspec;
