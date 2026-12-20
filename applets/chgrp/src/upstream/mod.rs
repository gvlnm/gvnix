// Code copied from vendor/uutils-* lives in this directory (08 §1.1): keep the MIT
// header and add `// upstream: <path>@<commit>` markers to every copied item.

/// The group resolver: upstream's `parse_gid_from_str`/`get_dest_gid` with GNU's rules
/// (spec card §4). See `parse_group.rs` and `UPSTREAM.md`.
pub mod parse_group;
