// Code copied from vendor/uutils-* goes in this directory (08 §1.1): keep the MIT
// header and add `// upstream: <path>@<commit>` markers to every copied item.

// What this applet takes from upstream is one function: uucores time-interval reader,
// `parser::parse_time::from_str`, adapted to a dependency-free implementation (the file
// explains what was kept and what was rewritten). The reuse record is in UPSTREAM.md.
mod parse_time;

pub(crate) use parse_time::from_str;
