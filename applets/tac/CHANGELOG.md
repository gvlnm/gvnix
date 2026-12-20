# `tac` changelog

## 0.1.1 — unreleased

- A directory operand prints GNU's `read error: Invalid argument`, not this system's
  `Is a directory`: GNU's seek round (`tac_seekable`) reads a directory with `EINVAL` and
  prints the reference's errno (measured in the reference container and against the host's
  own GNU, for the plain and `-s`/`-b` forms; release sweep 324/331). Goldens for these
  were recorded with `--record-from-gnu`. A directory redirected as standard input
  (`tac < adir`) is unchanged: it takes the reference's `copy_to_temp` road and keeps this
  system's `Is a directory`, as GNU's own recorded case pins.

## 0.1.0 — unreleased

- Initial implementation.
- `benches/bench.yaml`: the stdin rows run the same 100 MiB volume as the operand rows
  (`random-1mib-x100`); standard input is spooled to a temp file and read back in blocks,
  so those rows stay inside the default RSS bound (NOTES.md, "Memory").
