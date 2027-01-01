# `gunzip` upstream reuse record (08 §1.1)

Upstream: fresh

uutils has no gzip. The shared program in `crates/gvnix-compress` was written from the behaviour
and the sources of GNU gzip 1.12 (GPL-3.0-or-later, as gvnix). Its texts (`--help`, messages) are
gzip's. Deflate is the `flate2` crate.

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| everything | none | fresh | no gzip in uutils |

## Excluded upstream tests

| Test | Reason |
|---|---|
| none | there are none |

## Upstream bugs found

None.
