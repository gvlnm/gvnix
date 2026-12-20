# `rev` changelog

## 0.1.0 — unreleased

- First implementation (M2). Reverses each line of the operands, or of the stage input,
  **character-wise** as util-linux 2.39.3 does (`日本語です ok` → `ko すで語本日`), not
  byte-wise as upstream uutils does. `-0`/`--zero` switches the line separator to NUL and
  keeps every other byte ordinary: with `-0`, `ab\ncd` is one line (`dc\nba`); without it,
  `ab\0cd\0` is one line. A line that ends without its separator is written without one, and
  nothing is added at the end. Operands are processed in the order given; an operand that
  cannot be opened is reported as util-linux reports it (`cannot open <name>: <strerror>`)
  and the run continues with the next, the exit status becoming 1.
- Argument handling is upstream's `uu_app()`: same ids, same help text,
  `.infer_long_args(true)` kept because `getopt_long` matches a unique prefix (`rev --zer`
  works in the reference too), and five marked adaptations — no uucore macros, `OsString`
  operands, `args_override_self` so a repeated `-0`/`-00` is accepted as getopt accepts it,
  and the positional as `ArgAction::Append` instead of `Set` (with `Set`, an option between
  operands drops the ones before it: `rev a -0 b` → only `b`; see `UPSTREAM.md` bug 2).
  The reversal and the stage I/O loop are fresh; `UPSTREAM.md` records every item and why.
- Reversal is exact on valid UTF-8 (cross-checked against `chars().rev()`) and defined on
  invalid input: only a complete valid sequence — `C2..DF`+1, `E0..EF`+2, `F0..F4`+3
  continuation bytes nearest the lead — is treated as one unit; every other byte is a unit
  of its own. Two in-place passes, no allocation beyond the line.
- util-linux **never finishes** invalid multibyte input or an operand it opened but cannot
  read (a directory): `fgetwc` returns `WEOF`, `feof` stays false, `while (!feof(fp))`
  spins; measured exit 124 under a 3 s and a 30 s timeout. We finish instead (approved in
  review, NOTES.md "Deliberate deviations" 5) and report a directory operand at read time.
- `-` is an ordinary operand, as `fopen` makes it: `StageIo::open_files` and
  `Action::files`, both added in **api-0.13** from this applet's `CONTRACT_REQUEST.md`
  (now deleted). Every operand therefore goes through one chunk loop with cancellation and
  `Flow::Stop` handled once; the applet-side `-` loop it replaces had two bugs (continuing
  to the next operand after the reader went away, and no cancellation check).
- `-0` reaches a text consumer through `text_formatter(args, schema)`: its rows end with NUL
  (`src/text.rs`), and the byte-exactness of both paths (direct and
  `GVNIX_TEST_FORCE_ROWS=1`, with and without a final NUL, through a pipe) is pinned by
  golden cases rather than assumed.
- Tests: 40 unit tests (96.1% line coverage), 22 text and 9 error golden cases recorded
  from GNU (the gate executes each text case twice, once through the row model), 2
  hand-written `skip_gnu` edge cases for the two inputs GNU cannot finish, 10 pipeline
  cases, 48 edge cases, the G5 matrix at **270/270 identical** against util-linux 2.39.3,
  and **8/8** upstream tests ported (`cargo xtask uutils-tests rev`: 0 excluded,
  0 unaccounted).
- G10: 100 MiB through `rev` in 118.9 ms against GNU's 753.8 ms (**×0.16**), peak RSS
  3.5 MiB; 1 GiB as a middle pipeline stage stays under the 64 MiB growth bound.
