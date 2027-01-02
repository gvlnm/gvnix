# `xzcat` upstream reuse record (08 §1.1)

Upstream: fresh

uutils has no xz. The shared program in `crates/gvnix-compress` was written from the behaviour
and the sources of xz 5.4.5 (Lasse Collin; the sources used are in the public domain). Its texts
(`--help`, messages) are xz's. The formats are the crate `lzma-rust2` (Apache-2.0), a port of
the public-domain XZ for Java to Rust. Its versions have nothing to do with those of liblzma.

The reference image has no xz. The reference is Ubuntu 24.04's package, 5.4.5.

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| everything | none | fresh | no xz in uutils |

## Excluded upstream tests

| Test | Reason |
|---|---|
| none | there are none |

## Upstream bugs found

- `xz -d -M LIMIT` on a `.xz` file that needs more says that `1 MiB of memory is required`, whatever the
  file needs: in its threaded decoder the number is not known yet. gvnix prints the real one.
