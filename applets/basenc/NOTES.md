# `basenc` notes

## Known differences from GNU

None.

## Deliberate deviations (approved by Claude)

- `--base58`/`--base36` are capped at 256 KiB of number, in both directions (spec card
  §7.9; owner's decision in G12 review round 1, 2026-12-05): the whole input is one number
  and the conversion is quadratic (`num-bigint`, measured 0.48 s encode / 0.26 s decode for
  256 KiB on a release build; the first version's hand-written arithmetic took 105 s for
  the same encode, and decoding had no limit at all — a large base58 text never finished).
  Encoding refuses an input over 256 KiB; decoding counts the significant symbols before
  converting and refuses text with more than ⌈256 KiB × 8 / log2(radix)⌉ of them (358 000
  for base58, 405 645 for base36), with `basenc: input too large for --base58 (limit 256
  KiB)` / `… --base36 …`, exit 1, nothing written. The limit is documented in `--help`.
  Leading zero symbols are not significant, so a run of `1`s decodes to the zero bytes it
  stands for — but the run counts toward the same 256 KiB limit (job 224: each one is a
  byte held until the end, so an unbounded run would decode into an unbounded buffer).
  `-i` applies here too (job 224): symbols outside the alphabet are skipped, as in every
  other decoder.

## Open questions for review

None.