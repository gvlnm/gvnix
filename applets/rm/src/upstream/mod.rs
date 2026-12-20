// Code copied from vendor/uutils-* goes in this directory (08 §1.1): keep the MIT
// header and add `// upstream: <path>@<commit>` markers to every copied item.
mod rm;

pub use rm::{clean_trailing_slashes, is_root_path, path_is_current_or_parent_directory};
