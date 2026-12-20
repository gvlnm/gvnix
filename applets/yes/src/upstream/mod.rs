// Code copied from vendor/uutils-* goes in this directory (08 §1.1): keep the MIT
// header and add `// upstream: <path>@<commit>` markers to every copied item.
//
// From `yes` the only code worth taking is the buffer: the line, repeated to fill a block.
// Everything else upstream does around it — the pipe-size `fcntl`, the broker pipe for the
// `tee` trick, the direct `write_all` — is the core's business in gvnix (04 §9), so the loop
// that hands the block to `Output` is ours. The record is in ../UPSTREAM.md.

mod yes;

pub(crate) use yes::{args_into_buffer, repeat_content_to_capacity};
