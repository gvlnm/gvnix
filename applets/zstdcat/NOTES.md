# `zstdcat` notes

Compared by hand with zstd 1.5.5 of Ubuntu 24.04; the reference image has no zstd.

## Known differences from the original

- **Options that are not there** are refused: see [LIMITATIONS](../../docs/LIMITATIONS.md). `--help` lists
  those that are. Long options can be shortened (`--thr=2`), as everywhere in gvnix.
- **Other formats** (`.gz`, `.xz`, `.lz4`) are recognized and refused, also by `zstdcat`, which copies
  everything else: `gunzip`, `unxz`. Their endings are unknown ones.
- **Sizes of packed files** can differ a little: the library is a newer one. Either program unpacks the
  files of the other. Its words for damaged data can differ too.
- **The progress counter** is not there.
- **`-T`** without a number of processors means those the process may use. One thread packs unless `-T`
  or `ZSTD_NBTHREADS` says otherwise, as in the original.
- **`--no-check`** when unpacking does not pass over checksums that are wrong.
- **`-l`** prints what is wrong with a file on stderr, and no heading when there is nothing to list.
- **Directories** (`-r`) are worked through in the order of the names; the original takes the order of
  the disk. A link in them is reported when it is its turn, not before everything else.
- **Errors in the options** have gvnix's words and no usage text.
- **`-vv`** and more say nothing about the library's settings and the buffers.
- **No sparse files** are made when unpacking.
- **A failed write to standard output** has gvnix's message, `zstdcat: write error: …`.
- **Signals** remove the unfinished output; the status is 128 + the signal. One that is ignored
  (`nohup`) stays ignored.

## Deliberate deviations (approved by Claude)

- **The first header is read before the output is made**, and before a question about overwriting: a file
  that is not packed replaces nothing, also with `-f`. The original makes the output first.
- **A link at the output's name**, also one to nowhere, counts as a file that exists. With `-f` the link
  is replaced; what it points to stays as it is.
- **A file that became a link** while the command ran is not followed.
- **A source that was replaced** by another file meanwhile is not removed by `--rm`.
- **Several files into one `-o`**: when one of them is damaged the output is kept and the status is 1.

## Open questions for review

None.
