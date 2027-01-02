# `zstdcat` upstream reuse record (08 §1.1)

Upstream: fresh

uutils has no zstd. The shared program in `crates/gvnix-compress` was written from the behaviour
and the sources of zstd 1.5.5 (Meta Platforms; BSD-3-Clause or GPL-2.0). Its texts (`--help`,
messages) are zstd's. The format is the crate `zstd` (MIT) around the original C library, which
gvnix contains for its databases anyway; its version is 1.5.7 or newer.

The reference image has no zstd. The reference is Ubuntu 24.04's package, 1.5.5.

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| everything | none | fresh | no zstd in uutils |

## Excluded upstream tests

| Test | Reason |
|---|---|
| none | there are none |

## Upstream bugs found

None that matter here.
