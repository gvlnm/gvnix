# `bunzip2` upstream reuse record (08 §1.1)

Upstream: fresh

uutils has no bzip2. The shared program in `crates/gvnix-compress` was written from the behaviour
and the sources of bzip2 1.0.8 (Julian Seward; a BSD-style licence). Its texts (`--help`, messages)
are bzip2's. The format is the `bzip2` crate (MIT or Apache-2.0) with `libbz2-rs-sys`, a
translation of libbzip2 to Rust under libbzip2's own licence.

The reference image has no bzip2. The reference is Ubuntu 24.04's package, 1.0.8.

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| everything | none | fresh | no bzip2 in uutils |

## Excluded upstream tests

| Test | Reason |
|---|---|
| none | there are none |

## Upstream bugs found

- `bzip2 -df` reading a pipe with something that is not packed prints nothing: it looked at the start
  and cannot go back. gvnix copies all of it.
- `bzip2 -dcf` on a packed file with something after its end prints the contents and then the packed
  file itself. gvnix prints the contents.
