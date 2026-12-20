# `od` changelog

## 0.1.1

- The traditional operands (`od --traditional [FILE] [[+]OFFSET[.][b] [[+]LABEL[.][b]]]`,
  GNU od.c's `parse_old_offset` and the `--traditional` branch of `main`) are pinned for
  release sweep 7b (job 366, 2026-12-11). Measured against GNU 9.4 in the reference
  container, gvnix was already byte-identical on every case — including the sweep's own
  failing report: GNU 9.4 does **not** accept a text label. `parse_old_offset` parses the
  whole operand as a number ("the offset and label have the same syntax", od.c:1324), so
  `od --traditional f +2 label` is the extra-operand error on both sides (exit 1), and a
  trailing dot (`+2.`, `+10.`) is rejected too — `xstrtoumax` gets the valid suffixes
  `Bb` only. New pins: goldens `od-trad-offset2`, `od-trad-num-label`, `od-trad-num-label-b`,
  `od-trad-stdin-offset` (text) and `od-trad-text-label`, `od-trad-text-label-stdin`,
  `od-trad-dot-offset`, `od-trad-b-skip-past-end`, `od-trad-stdin-skip-past-end`,
  `od-trad-bad-offset`, `od-trad-overflow-offset`, `od-trad-four-operands` (errors), all
  recorded with `--record-from-gnu`; gnu-diff rows `--traditional +1`, `+2 5` and `+1b`.

## 0.1.0 — unreleased

- Initial implementation.
- `-t f4`/`-t f8` format floats with Rust's exactly-rounded formatting instead of the
  exact-rational `FTOASTR` port (byte-identical output, pinned by comparison unit
  tests): 0.9x/0.47x of GNU on 1 MiB of random data, was 4.5x (G12 round 2).
