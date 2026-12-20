// Code copied from vendor/uutils-* goes in this directory (08 §1.1): keep the MIT
// header and add `// upstream:` markers to every copied item.
mod chmod;

pub use chmod::{display_permissions_unix, extract_negative_modes};
