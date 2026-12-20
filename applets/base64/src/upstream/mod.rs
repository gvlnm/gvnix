// Code copied from vendor/uutils-* goes in this directory (08 §1.1): keep the MIT
// header and add `// upstream: <path>@<commit>` markers to every copied item.

/// The codec: upstream's `base_common` (what `uu/base64/src/base64.rs` calls), with GNU's
/// character and group rules in place of upstream's where the two differ (08 §1.1 #2).
pub mod base_common;
