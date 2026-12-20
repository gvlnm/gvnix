// Code copied from vendor/uutils-* goes in this directory (08 §1.1): keep the MIT
// header and add `// upstream: <path>@<commit>` markers to every copied item.
//
// `base_common` is all this applet takes from upstream: the option ids and long names,
// `WRAP_DEFAULT`, the alphabet table builder and the stream shape the `base64` applet
// carries (itself upstream's `base_common`). The thirteen codecs themselves are fresh code
// — no streaming upstream code exists for them (08 §1.1 approach 4) — and live beside the
// rest of the applet's logic: `rfc`, `pos85`, `bignum`, `base91`. The reuse record, per
// function, is UPSTREAM.md.

pub mod base_common;
