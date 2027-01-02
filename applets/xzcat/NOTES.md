# `xzcat` notes

Compared by hand with xz 5.4.5 of Ubuntu 24.04; the reference image has no xz.

## Known differences from the original

- **Options that are not there** are refused: see [LIMITATIONS](../../docs/LIMITATIONS.md). `--long-help`
  lists those that are.
- **Sizes of packed files** differ a little from the original's, in both directions: the encoder is
  another one. Either program unpacks the files of the other.
- **`-v`** prints its line for each file when it is done, also on a terminal: there is no progress bar.
  For a damaged file it prints the error only. A third `-v` adds nothing.
- **The memory needed for packing** is that of gvnix's encoder, so a limit can lead to other settings
  than in the original. For unpacking a `.xz` file the real need is printed; the original says 1 MiB.
- **Unpacking uses one thread** whatever `-T` says. At most 256 threads pack.
- **`--block-size`** below the size of the dictionary means the size of the dictionary.
- **Files that use several filters**, or a kind of checksum that does not exist, are
  `Unsupported options`. The original unpacks the first, and the second with a warning.
- **`.lz` files** are not recognized.
- **Before damage** or an early end, up to the last 64 KiB of good data are missing from the output:
  the decoder gives out what it has in pieces. The original writes all of it.
- **Something short after the end**, not another stream, is `Compressed data is corrupt`; the original
  says `Unexpected end of input` when it is shorter than a header.
- **No sparse files** are made when unpacking.
- **A group that cannot be given** to the new file is not reported; its rights are taken away as in xz.
- **A failed write to standard output** has gvnix's message, `xzcat: write error: …`.
- **Signals** remove the unfinished output; the status is 128 + the signal. One that is ignored
  (`nohup`) stays ignored.

## Deliberate deviations (approved by Claude)

- **With `-f` an old output stays until the first block was found good**, as in xz, also when the
  damage is in the first bytes of its data.
- **A `.lzma` file with `--single-stream`** may have something after its end, as a `.xz` file may.

## Open questions for review

None.
