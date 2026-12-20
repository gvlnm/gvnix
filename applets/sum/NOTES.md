# `sum` notes

Everything measured below was measured, both sides: `cargo xtask gnu-run sum -- …` in the
pinned coreutils 9.4 image and `cargo xtask gvnix-run sum -- …` with our binary, plus
`cargo xtask golden sum --record-from-gnu <id>` for the golden bytes. The source readings are
GNU coreutils 9.4 `src/sum.c` (`bsd_sum`, `sysv_sum`, `output_bsd`, `output_sysv`) and the
pinned uutils 0.12.0 `src/uu/sum/src/sum.rs`.

## Known differences from GNU

The whole surface matches. 12 `text`, 8 `errors`, 16 `structured`, 56 `edge` and 8 `pipeline`
golden cases hold GNU's own bytes (the `structured` and `pipeline` gvnix-only shapes are marked
`skip_gnu`), `tests/gnu-diff.yaml` runs 14 argument vectors over 8 corpus inputs (224
comparisons) with identical stdout, normalised stderr and exit code, and 11 of the 12 upstream
tests are ported under their upstream names. The single case that is not GNU's output is
`--version`, named under "Deliberate deviations".

## Deliberate deviations

1. **`--version` names gvnix.** GNU prints `sum (GNU coreutils) 9.4`, its copyright and its
   authors; we print `sum (gvnix 0.1.0)` with the GPL licence line and "Written to match
   GNU coreutils 9.4, from uutils/coreutils." (`src/args.rs::version_text`). `cksum`, `date`,
   `uname` and `sha256sum` deviate the same way and for the same reason: we are not that
   package and must not claim to be. `tests/gnu-diff.yaml` leaves `--version` out on purpose;
   the golden case `sum-version` (`edge`, `skip_gnu: true`) pins our text.

2. **The `sum.read` action names `Path` resources, not "Path or Stdin".** Spec card §5 allows
   `Path(each FILE) or Stdin`; the core's `Resource` enum has no `Stdin` variant and
   `Action::paths` skips a `-` operand, so the action lists the `Path` operands and declares
   nothing for a stdin run. This is the shape `cksum` uses (`applets/cksum/src/actions.rs`).

## What is hard here

- **The last of `-r`/`-s` wins.** `-sr` is BSD, `-rs` is System V (spec card §7 pitfall 3).
  The choice is made by walking the raw argv in order (`src/args.rs::sysv_of`), not from the
  parsed flags, so a repeated or bundled flag resolves the same way GNU's getopt does.
- **The nameless line.** With no operand the line is `36979     1\n` — no name and no trailing
  space. `-` as an operand names the stage input `-`. (`src/text.rs::line`.)
- **The block count is not the byte count.** BSD counts 1024-byte blocks, System V 512-byte
  blocks, and a partial final block still counts as one (`div_ceil`).

## Measured facts that are easy to get wrong

- `printf 'hello\n' | sum` is `36979     1`, and `| sum -s` is `542 1`; `sum h.txt` appends
  ` h.txt`. An empty input is `00000     0` (BSD) and `0 0` (System V).
- The vendored fixtures: `lorem_ipsum.txt` (772 B) is `08109     1` under BSD and `6985 2`
  under System V; `alice_in_wonderland.txt` (302 B) is `01814     1` and `27441 1`.
- A directory operand is `sum: d: Is a directory`, a missing one `sum: n: No such file or
  directory`, a trailing slash `sum: d/: Not a directory` — each exit 1, and the remaining
  operands are still summed.

## Timings and memory

`bounded_memory: true`: each operand is read chunk by chunk into one fixed read buffer, so
peak RSS does not grow with the file. `cargo xtask bench sum` (G10) compares the card's two
100 MB rows (BSD and System V) against GNU with gvnix's start-up deducted; the measured ratios
are recorded in `GATES.md`.

## Open questions for review

None.