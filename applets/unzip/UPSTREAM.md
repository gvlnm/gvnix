# `unzip` upstream reuse record (08 §1.1)

Upstream: fresh

The program in `crates/gvnix-archive/src/zip` was written from PKWARE's APPNOTE 6.3.10, from Info-ZIP's description of its extra
fields, and from the behaviour of Info-ZIP zip 3.0 and unzip 6.0, run side by side. No code was taken. The words of their messages
were, so that scripts and eyes find what they know.

The `zip` crate (9.10.1, MIT, `unsafe` only for dates) was looked at first and not taken:

- it keeps members by name, so of two members with one name only the last is there, where others unpack the first;
- it does not look for members that lie in each other, nor for a header that says something else than the index;
- it has its own way of writing files, and gvnix needs the one that is shared with `tar`: real folders only, opened one from the other;
- it does not copy members of an archive byte by byte together with what is in front of them.

The codecs are crates that gvnix has already: `flate2`, `bzip2`, `lzma-rust2`, `zstd`.

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| everything | none | fresh | see above |

## Excluded upstream tests

| Test | Reason |
|---|---|
| none | uutils has no unzip |

## Upstream bugs found

- unzip 6.0 shows control characters in lists, but writes them as they are on the terminal while it unpacks.
- unzip 6.0 takes a member that is longer than the index says without a word (`-t`: OK).
