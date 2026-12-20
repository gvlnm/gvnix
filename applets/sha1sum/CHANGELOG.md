# `sha1sum` changelog

## 0.1.0 — unreleased

- Initial implementation as a thin wrapper around the shared checksum core
  (`gvnix_applet_api::checksum`, api-0.110): digest mode (`-b`/`-t`/`--tag`/`-z`), check mode
  (`-c` over GNU and BSD format lists, `--quiet`/`--status`/`--strict`/`-w`/
  `--ignore-missing`), `coreutils.sha1sum@1` rows (`file`, `hash`, `algo`, `status`) and
  the spec card's text for every one of them. Nothing about hashing, line formatting,
  escaping, verdicts, warnings or the exit tally is implemented here; it is the core's, the
  same one `sha256sum` uses, with `Algo::Sha1` in place of `Algo::Sha256`.
- Golden suites recorded from the reference, never by hand: 75 text, 61 errors, 33
  structured, 19 pipeline, and the 46 cases of xtask's generated `edge` suite (`G4`, `G8`).
  The spec card's twelve required case ids (`sha1sum-basic` … `sha1sum-z`, §8) are all in
  `text.yaml`; `sha1sum-c-bsd` is among them.
- Three golden cases pin the options GNU itself does not give this program: `--length=256`,
  `-l 256`, `--algorithm=sha256`, each recorded from GNU (`sha1sum-err-length`,
  `sha1sum-err-length-short`, `sha1sum-err-algorithm`).
- `tests/gnu-diff.yaml`: the card's option matrix, 66 argument vectors × 10 corpus items ×
  {stdin, operand}. `cargo xtask gnu-diff sha1sum`: 1320 cases, 1320 identical, 0
  different (`G5`).
- `tests/uutils.rs`: all eight of upstream's `test_sha1sum.rs` tests — the two plain ones
  the lister reports and the six `test_digest!`-generated ones — with the fixtures the
  vendored tree does not keep written inline and every digest measured from GNU. No
  exclusions (`G5`).
- `benches/bench.yaml`: five rows, all inside the card's §10 limits (NOTES.md,
  "Measurements"). The card's `{corpus:random-1mib}x100` is two rows, the 100 MiB single
  file and a hundred operands, because hyperfine has no "this operand, a hundred times".
- Behaviour pins added on top of the family's: the checksum line must carry *this*
  program's tag, byte for byte (`sha1sum-c-sibling-tag`, `sha1sum-c-tag-case` — a real
  `SHA384` line and a lower-case `sha1` line are both "no properly formatted checksum
  lines"), and a list written with CRLF line endings still names its files
  (`sha1sum-c-list-crlf`, `sha1sum-c-list-crlf-then-lf`).
- `src/run.rs`: `a_check_run_writes_each_verdict_with_one_call`, the check path's guard that
  a verdict reaches stdout as one whole line per `write`. `sha256sum` guards the digest
  path's whole-row property only, and `checksum::run::emit_verdict` is where batching a
  verdict list back up would creep in.
