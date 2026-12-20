# `nl` changelog

## 0.1.3 — every message GNU prints while it reads the options (api-0.81)

- `AppletImpl::GETOPT_CONTINUES` is set: `nl.c`'s switch ends with `default: ok = false;`
  (`src/nl.c:572-574`), so glibc's loop goes on past its own option error and reports
  *every* bad option, in order, with one `Try` line from `usage (EXIT_FAILURE)` after the
  loop (`src/nl.c:578-579`). `nl -Q -W`, `nl -pQb x` and `nl -Q --help` now answer as the
  reference does.
- `parse()` splits its answers the way the loop does (NOTES.md, "In-loop and post-loop
  checks (api-0.80, api-0.81)" — the whole list, with `nl.c` file:line for each):
  a style or format name the reference does not know (`error (0, 0, …); ok = false;`:
  `-h` nl.c:501-503, `-b` 509-511, `-f` 517-519, `-n` 553-556) is returned as
  `UsageError::deferred(msg)`, collected in order while walking the arguments and
  returned whole with `UsageError::chain` when the walk ends; a check that ends the
  program where it is met — a numeric value (`-v` 523-525, `-i` 528-530, `-l` 535-537,
  `-w` 542-544 → `lib/xdectoint.c:70`) or a `pBRE` that does not compile (`nl.c:268`,
  from 499/507/515) — is pushed as `UsageError::fatal(msg, 1)` and the chain is returned
  at once. The WHOLE chain is returned for every prefix the core asks about (`registry.rs:262-
  306` prints what it has not printed yet); with `ctx.options_cut` there is still nothing
  after the loop to answer for, so no message appears for an option the cut stopped at.
- `NlArgs.error` is gone: a fatal value is no longer carried to `run()` as an `ErrRecord`,
  `parse()` returns it (`UsageError::fatal`: same `<prog>: <message>` line, same exit 1,
  no `Try` line). `run.rs` prints nothing for option values any more.
- Goldens: the 13 `recorded_from_gnu: false` cases (`nl-order-style-*`,
  `nl-order-format-*`, `nl-order-getopt-wins`) are recorded from GNU again — all 13 are
  now the reference's own bytes, the core prints its getopt line between the applet's
  deferred message and the `Try` line. 8 cases added (59 → 67 errors cases): two getopt errors,
  two deferred value errors with no getopt error, a getopt error then a deferred one,
  `-pQb x` (a bad character in a cluster), a fatal check behind a deferred one (numeric
  and `pBRE`), a deferred error then `--help` and a getopt error then `--help` (stderr
  and status from GNU; stdout is this applet's own help, pinned by `stdout_regex`).
- Differential: `tests/tools/order-diff.sh` extended to the print-and-continue shapes,
  the two-getopt-error tails, the cluster and the `--help` rows — 1488 vectors, whole
  stderr and status compared (`order runs=1488 differ=0`); the reviewer's random walk
  (3 seeds, the option set of the task) prints nothing against the pinned 9.4 once its
  `--help`/`--version` rows — whose stdout is this applet's own text, NOTES.md deviation
  1 — are left out.
- Unit tests: `args.rs` chain tests for two deferred errors (and the same chain on a
  cut) and for a deferred one followed by a fatal one; `src/lib.rs::option_values_reach-
  the_user_in_gnus_order` runs 14 shapes through the core, so a dropped `GETOPT_CONTINUES`
  or a `deferred` written as `new` fails there. Mutations (flag off; every `deferred` →
  `new`) and their diffs are in PR.md; neither is committed.
- `NOTES.md`: the section renamed "In-loop and post-loop checks (api-0.80, api-0.81)"
  with the deferred/fatal table; "Deliberate deviations" 3 ("we report the first rejected
  value") and the tail of 4 are removed — fixed, not chosen. CONTRACT_REQUEST.md's one
  open ask is resolved by api-0.81: nothing is asked for.

## 0.1.2 — option values checked in GNU's order (api-0.80)

- `AppletImpl::OPTIONS_IN_ORDER` is set and `parse()` splits its checks where `nl.c`
  does: glibc reports a getopt error when its loop *reaches* the option, while `nl.c`
  refuses a numeric value (`-w` nl.c:541-544, `-v` 522-525, `-i` 527-530, `-l` 534-537
  → lib/xdectoint.c:67-73 `error (EXIT_FAILURE, …)`) or an uncompilable `pBRE` (nl.c:268,
  reached from nl.c:499/507/515) *inside* that same loop, ending the program there — so
  when the core calls `parse()` on the arguments before the failing one with
  `ctx.options_cut` (04 §2, api-0.80), the refused value is returned as
  `UsageError::fatal(msg, 1)`: one line, exit 1, no `Try` line. `nl -w x -s` now says
  `invalid line number field width: ‘x’`, not `option requires an argument -- 's'`.
  A style or format name the reference does not know is printed in the loop but only
  ends the program at `if (!ok) usage (EXIT_FAILURE)` after it (nl.c:501, 509, 517,
  553-556; nl.c:578-579), so it keeps its `UsageError` shape — with the `Try` line,
  because GNU prints one — and now also comes first. Nothing after the failing option
  is answered for (`-Q -w x` keeps the core's getopt error), and nothing changes when
  `options_cut` is false: the refused value is still carried to `run()` as an
  `ErrRecord` — same line, same status.
- Goldens: 34 `nl-order-*` cases in `tests/golden/errors.yaml` (25 → 59). 21 are recorded
  from GNU — for `-w -v -i -l`, and for `-b -h -f` with a bad `pBRE`, a bad value followed
  by a value-taking option with no value, by an unknown short option, by an unknown
  long option — the reference exits inside its loop and the applet answers identically.
  13 are hand-written and marked `recorded_from_gnu: false` (`nl-order-style-*`,
  `nl-order-format-*`, `nl-order-getopt-wins`): there the reference prints *two* error
  lines and the core one (`registry.rs:229-237` picks one error), a gap written up in
  CONTRACT_REQUEST.md §1; these pin the closest answer — GNU's first line, in GNU's order.
- Differential: `tests/tools/order-diff.sh` — 1068 vectors: every option whose value the
  reference refuses fatally in its loop, every spelling glibc accepts, x a bad value x
  the three getopt tails, placed in front of and behind an operand; host GNU 9.4,
  stdout, stderr and exit code compared (`order runs=1068 differ=0`).
- Unit tests: `core_parse` reproduces what the core does (`registry.rs:217-237`);
  `parse()` is tested with the cut on and off for the in-loop checks and `Ok` for an
  empty cut; `src/lib.rs::option_values_reach_the_user_in_gnus_order` runs the applet
  through the core, so a dropped `OPTIONS_IN_ORDER` fails there. The two mutations
  (constant off; `options_cut` ignored) and their diffs are in PR.md; neither is
  committed.
- `NOTES.md` "In-loop and post-loop checks (api-0.80)": the list of checks with `nl.c`
  file:line, and "Deliberate deviations" item 4 now records what is fixed and what stays
  a core gap.

## 0.1.1 — unreleased

- **A terminal shows each line as `nl` makes it.** The §9.1 text batch is handed to the port
  at the end of every line when `Output::is_terminal()` says the output is one (api-0.78, 04
  §9.1): GNU's stdio line-buffers a terminal, so `nl` on an input that stays open — a pipe,
  a terminal typed into — used to print nothing until 64 KiB had been collected or the input
  ended, where the reference prints the first line at once (`paste`'s review found this;
  the paste review's interactive script reported `nl`: gnu yes, gvnix NO). Bytes
  in the middle of a line still wait, so a fill larger than a batch streams as before, and
  off a terminal nothing changes — G10's path and its numbers are unaffected. Read once
  next to `renders_text()` and carried with the batch; `run.rs`'s unit tests assert the
  batch itself in both wirings, which is what the goldens cannot do.
- `AppletMeta.version` is now `env!("CARGO_PKG_VERSION")`, so `nl --version`,
  `--gvnix-introspect`, `Cargo.toml` and this file carry one number (G11's version rule);
  the `--version` unit test reads that number instead of repeating it.

## 0.1.0 — unreleased

- First implementation (M2). Numbers the lines of each FILE operand, or of the stage
  input, matching GNU coreutils 9.4 exactly: the three section levels (`-d`, whose
  single-byte rule appends `:`), the body/header/footer numbering styles (`a`, `t`, `n`,
  `pBRE`, first character only), `-l` blank-line grouping, `-p` (do not renumber at a
  section line), `-n lra` number formats, `-w`/`-v`/`-i`/`-s`, the line counter and
  section style carrying across operands, `line number overflow` after a full flush, and
  per-operand errors that do not stop the run.
- Option values are validated as `nl.c` validates them, in argv order, with its wording —
  `invalid line number field width: ‘0’: Numerical result out of range`, `Value too large
  for defined data type`, `invalid body numbering style: ‘q’` — and without the
  `Try 'nl --help'` line where the reference omits it. Usage errors exit 1, as in this
  reference build. `--help`/`--version` are long-only (`-h` is header numbering, there is
  no `-V`).
- New BRE engine (`src/bre.rs`) for the `p` styles: a parser for the syntax the reference
  compiles (`RE_SYNTAX_POSIX_BASIC` without `RE_CONTEXT_INVALID_DUP` or
  `RE_NO_EMPTY_RANGES`) and two engines over its tree — a `regex::bytes` translation for
  patterns without a back-reference, and a backtracking matcher that binds a group to the
  text it matched for the ones with one. Covers `\+`, `\?`, `` \` ``, `\'`, `\<`, `\>`,
  `\0`, empty ranges (`[z-a]` matches nothing, `[^z-a]` matches all), one-character
  collating elements, `\{` with nothing to repeat, and the glibc error texts (`Unmatched )
  or \)`, `Invalid range end`, `Invalid collation character`, `Regular expression too big`,
  `Invalid back reference`). The back-reference matcher keeps its own stack on the heap, so
  nothing in it costs Rust stack per repetition; its two bounds (a step budget and a frame
  cap for one line) end the run with `nl.c`'s own `error in regular expression search`
  instead of changing an answer. Both numbers are measured against the reference and
  recorded in NOTES.md.
- Reuses upstream uutils coreutils `src/uu/nl` (Stats, the numbering styles, the section
  delimiter match, the number formats, and the whole per-line body of `nl()`) with the I/O
  moved to `StageIo`; `command()` starts from upstream `uu_app()`. Six upstream defects
  were measured against the reference and are not copied — see UPSTREAM.md, "Upstream bugs
  found".
- Bounded memory throughout: the fill for `-w` is written in static 4096-byte pieces and
  output in ~64 KiB batches, input is read in chunks with one scan per chunk, and the row
  and bulk-text write paths produce identical bytes (04 §9.1). G10: 0.71× the reference's
  wall time on one million lines.
- Fixed after the third review round: a repetition no longer drops the rest of its sequence.
  The backtracking machine of the previous round pointed a `Rep` link at the frame's own
  continuation instead of chaining what follows the `*`, `+` or `\{m,n\}` first, so
  `^\(a\)*\1$` numbered `b`. A reference to a group that took no part fails, as in the
  reference (`\(a\)*\1` on `b`, `\(x\)\{0\}\1`). Guarded by a cross-check of the two
  engines — 1024 generated back-reference-free patterns × 63 lines (every string over `{a,b}`
  up to length 5), 64 512 answers that must agree — plus two unit tests, four golden cases
  and three differential-matrix rows.
- Fixed after the fourth review round: two BRE rules a random-pattern comparison against the
  reference exposed, both ours. (1) A back-reference may name a group closed in an earlier
  *branch* of an alternation — `^\(\(a\)\|b\)\2$`, `^\(\(a\)\|b\)*\2$`, `\(a\|\(b\)\)\2`
  compiled to `Invalid back reference`; only a reference *inside* a branch to a group closed
  in a sibling stays invalid (`\(\(a\)\|b\)\|\2`), which is what glibc's `parse_reg_exp`
  does and now what we do. (2) An interval can meet its minimum with **empty** iterations —
  `^\(b*\)\{2\}\1$` and `^\(a\?\)\{2\}\1$` on the empty line; the guard against a nullable
  body looping forever now applies only once the required count is met, so the walk stays
  bounded (500 empty iterations in 0.00 s, where the reference needs 0.7–1.5 s for 1000 and
  gives up past 5000). Re-running that comparison after the fix leaves 22 differing patterns
  out of 2800 attempted (seven seeds; the reference itself timed out on one pattern of seed
  4), and every one of them is the recorded glibc deviation: 21 are lines only we number,
  where an assignment of group texts exists, and one (`^\(b\{0,1\}\)\+a\1\{2\}$`) also has
  two lines only the reference numbers, which have no assignment at all — the witnesses (the
  group texts our matcher bound) are in NOTES.md and printed by an ignored test. Guarded by
  five unit tests, four golden text cases, one errors case and two matrix rows.
- Actions: one action, `nl.read` (class `Read`, the operands as resources). Schema:
  `gvnix.text@1`, `line` and `lineno` present for every row; plan lowering `opaque`, no
  pushdown.
- Tests: 52 unit tests (one per row of the BRE syntax table, one per review probe, the
  two-engine cross-check, one per bound, and an ignored test printing the group assignment for
  every match the reference misses), 42 golden text cases (84 runs over both output paths),
  25 errors cases, the edge suite (the search budget case plus 246 generated), 8 pipeline
  cases, 8 structured cases (G6, SKIP at M2), a 1280-comparison GNU differential matrix, 600
  s of fuzzing, and all 67 upstream uutils tests ported (none excluded; six assertions
  changed to the reference's behaviour, each marked `// gvnix:`).
