// Code copied from vendor/uutils-* goes in this directory (08 §1.1): keep the MIT
// header and add `// upstream: <path>@<commit>` markers to every copied item.
//
// fmt's formatter is a `[fresh]` transcription of GNU coreutils 9.4 `src/fmt.c` (not a
// copy of vendored code — see UPSTREAM.md). As in `fold` and `base32`, each file here
// carries the vendored file's header and 40-hex anchor so the licence record stays
// uniform; what is actually upstream's is marked `upstream:` per item, and every
// transcribed item names its `src/fmt.c` line range.

pub mod fmt;
pub mod options;
