# `factor` changelog

## 0.1.0 — unreleased

- Initial implementation.
- G10 (deep round 2, job 274): `benches/bench.yaml` rows 1–3 now carry the pipelines as
  `gvnix_stages`/`gnu_stages` instead of plain `args` (the `|` reached the reference
  container as a literal argument, and the rows "did not run"). The stage met the wall
  budget with a text fast path (`Output::renders_text()`, the shape `seq` set: no row
  allocation when the consumer takes text) and an applet-owned u64 factorizer
  (`src/upstream/fast64.rs`: multiplication trial division, deterministic Miller–Rabin,
  Pollard's rho to completion; `num-prime`'s bounded rho left row 3 at 3.6×). See
  NOTES.md.
