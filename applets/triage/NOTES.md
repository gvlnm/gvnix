# `triage` notes

## Known differences from GNU

None: there is no GNU `triage` to differ from (gvnix-native, card §1.1). The GNU `triage`
command (network routing tables) is a different program entirely and is not imitated.

## Deliberate deviations (approved by Claude)

- **`triage-plus-reserved` pins the refusal of an unbound `+=`.** The card's §8 row says
  "`+=` rejected". In the current core a *bound* `+=` is accepted: it is a copy rule (02 §6,
  owner's decision 2026-11-14, built in M4 — `--out_X+=TRUE --port X=x.txt` copies every
  matching row to `x.txt` and lets it on; covered by the core's own
  `crates/gvnix-cli/tests/routing.rs`). What *is* refused is a copy rule with no `--port`
  binding: `triage: --out_X+: no --port X=URI binding (rows are never dropped silently)`,
  exit 2. The golden pins that refusal, which is the "`+=` rejected" path that still
  exists; the acceptance of a bound `+=` is the core's documented behaviour and would make
  the case a duplicate of the core's tests. If the card meant something else by the row,
  this is the question for review.
- **G10 `triage-1` is adapted twice** (commented in `benches/bench.yaml`): the card's
  `seq 1 10000000` head becomes the committed corpus `numbers-1e6` (`seq 1 1000000`, the
  same shape) fed on `stdin:`, because a bench row gives the runner args (+ stdin), not a
  pipeline; and `line < 1000` becomes `CAST(line AS INTEGER) < 1000`, the core's own
  suggested form, because on triage's edge `line` is text (a pass-through stage reads the
  producer's text, 02 §6).

## Open questions for review

- The card §7 pitfall 3 line "`triage` with no routing options is a pass-through: `ls -l | triage`
  prints what `ls -l` prints (text) and `ls -l | triage --emit jsonl` the rows" mentions
  `--emit`, which is the core's generic output-format option and works (the golden
  `triage-jsonl` covers it), but `triage` itself declares no `--emit` of its own — confirm
  that reading is right.
- `triage-plus-reserved`, above.