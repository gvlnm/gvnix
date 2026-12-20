// Code copied from vendor/uutils-* goes in this directory (08 §1.1): keep the MIT
// header and add `// upstream: <path>@<commit>` markers to every copied item.
//
// What `groups` reuses from the template `id` (and through it from gnulib) is the group-list
// order only; the reuse record is UPSTREAM.md.

mod groups;

pub use groups::{mget_groups, sort_real_gid_first};
