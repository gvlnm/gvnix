// Code copied from vendor/uutils-* goes in this directory (08 §1.1): keep the MIT
// header and add `// upstream: <path>@<commit>` markers to every copied item.

//! The pmap parsers from uutils/procps, copied so the row formulas are upstream's own
//! (spec card §1.1). `pmap_config` is trimmed: the rc-file functions are not copied
//! (docs/applets/pmap.md §3 keeps `-c`, `-C`, `-n`, `-N` out of scope).

// The upstream module's items are a copy of the vendored crate's public API; the ones
// this applet does not call yet (the rc-file neighbours of `read_rc`) stay for the copy's
// sake.
#[allow(dead_code)]
pub mod maps_format_parser;
#[allow(dead_code)]
pub mod pmap_config;
#[allow(dead_code)]
pub mod smaps_format_parser;

pub use maps_format_parser::{MapLine, parse_map_line};
pub use pmap_config::{PmapConfig, pmap_field_name};
pub use smaps_format_parser::{SmapTable, parse_smaps};
