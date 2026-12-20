# `arch` changelog

## 0.1.1 — unreleased

Polish from the G12 review of 0.1.0; no behaviour change, no new tests needed.

- NOTES.md: the `--help`/`--version` text point (gvnix's own texts, not GNU's bytes) moved
  from "Deliberate deviations (approved by Claude)" to "Known differences from GNU" — it is
  the usual house difference, not a deviation; the stray "The pin proposed above…" line and
  the now-empty "Deliberate deviations" section are deleted.

## 0.1.0 — unreleased

- Initial implementation (spec card `docs/applets/arch.md`): prints the machine hardware
  name — byte-identical to `uname -m` — and a newline, exit 0. The value comes from
  `RunCtx::uname()`, so the core's `GVNIX_TEST_UNAME` test hook applies (the `uname`
  template's contract, api-0.12).
- Flags: `--help`, `--version` (GNU's texts; unambiguous abbreviations `--he`, `--v`, … via
  `infer_long_args`, as GNU accepts them). Any operand is `arch: extra operand ‘x’`, exit 1
  (spec card §7 pitfall 2); `-h`, `-V` and every other option is a usage error, as glibc
  reports it.
- Output schema: the shared text schema `gvnix.text@1`, `line` present always (§4.1);
  lowering `opaque` (§4.2); no pushdown (§4.3).
- One action, `arch.read` (Read), no resources (§5), for every argument vector.
- All four upstream tests ported (`tests/uutils.rs`), the gnu-diff matrix 12 rows
  (`tests/gnu-diff.yaml`), goldens recorded from GNU (`tests/golden/`), one bench row
  (`benches/bench.yaml`, start-up bound).