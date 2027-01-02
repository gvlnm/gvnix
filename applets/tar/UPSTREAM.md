# `tar` upstream reuse record (08 §1.1)

Upstream: fresh

uutils' tar is young and covers less than what is needed here. The program in `crates/gvnix-archive` was written from
the behaviour and the sources of GNU tar 1.35 (GPL-3.0-or-later, as gvnix). Its texts (messages, `-v` lines) are
GNU tar's. The layout of a header is from the `tar` crate; packing is `crates/gvnix-compress`.

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| everything | none | fresh | see above |

## Excluded upstream tests

| Test | Reason |
|---|---|
| none | none were taken |

## Upstream bugs found

- The `tar` crate takes the size from the plain header where a pax header has another one (CVE-2026-0810), so gvnix reads
  members itself.
