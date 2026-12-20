# `basenc` changelog

## 0.1.0 — unreleased

- Initial implementation.
- G12 review round 1 (owner, 2026-12-05): `--base58`/`--base36` convert with `num-bigint`
  instead of the hand-written per-digit arithmetic (256 KiB encode: 105 s → 0.48 s), and the
  256 KiB-of-number limit now applies in both directions (decoding counts significant
  symbols before converting; it previously had no limit).
- G12 review round 2 (job 224): `-i` now applies to `--base58`/`--base36` (the non-alphabet
  symbols are skipped, as in every other decoder — spec card §2.1); leading zero symbols
  count toward the 256 KiB decode limit (a text of 300 000 `1`s used to decode into 300 000
  buffered bytes while encoding the same zeros was refused); a cancelled run reports the
  cancelled status (130) instead of OK; and ascii85, base85 and basE91 each round-trip 1000
  seeded random inputs of 0..300 bytes (card §9).
- Deep-stage fix (job 214, round 1): the two `--base58` bench rows named corpus items the
  hub keeps out of applet branches (`xtask/src/corpus.rs`), so deep G10 failed the whole
  gate. The rows stay commented out in `benches/bench.yaml` until the items land on main;
  an over-limit row (`--base58` over 1 MiB: exit 1, ≤ 2 s — a convert-before-refuse
  regression would blow the budget) guards the same bug class meanwhile, and
  `tests/bench_yaml.rs` (G3) fails fast when a bench row names an unknown corpus item.
