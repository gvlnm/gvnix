# `wc` changelog

## 0.1.4 — regression tests for the uutils CVEs and audit findings (job 386)

- Three golden cases from `docs/etc/cve1.md`'s Zellic row for `wc`, each recorded from GNU
  wc 9.4 with `--record-from-gnu` (never by hand), in `tests/golden/text.yaml`:
  - `zellic-m-c-locale-counts-bytes` — `-m` with `LC_ALL=C` counts bytes: the four
    characters of `é 漢字\n` are ten bytes, and `-m` and `-c` agree;
  - `zellic-m-invalid-utf8-in-utf8-locale` — `-l -m -c` on a byte that is not valid UTF-8
    (`ff`, and a truncated `c3`) in `LC_ALL=C.UTF-8`: each bad byte is one character, so
    `-m` is 5 where `-c` is 7;
  - `zellic-posixly-correct-spacing` — two operands and a `total` line with
    `POSIXLY_CORRECT=1`: GNU 9.4's column padding is unchanged by the variable, and that is
    what the case records. The rule the variable does change (U+00A0 and friends as word
    characters) stays pinned by `wc-posixly-nbsp`.
- No behaviour changed: gvnix already answered like GNU on all three (the codeset work of
  0.1.3 covers the first two). Only the tests are new.

## 0.1.3 — the core's codeset under `LC_ALL=C` / POSIX (release sweep 325, job 329)

The one difference sweep 325 found for `wc`: under a C/POSIX locale GNU treats every byte
as a character and nothing above 0x7F as printable, while wc always behaved as the pinned
`C.UTF-8`. wc now reads the stage's codeset from the environment (`Codeset::from_env`, the
same the core computes for `CodesetScope`; grep, sort, ls, pr, paste, expr, mv, touch and
pathchk read it the same way) and under `Codeset::SingleByte`:

- every byte is one character: `-m` counts bytes, and the decoder never runs
  (`Counter`'s single-byte path feeds each byte through `on_byte`, whose switch below 0x80
  already *is* the C-locale rule — GNU's `mbrtowc` turns a byte below 0x80 into the
  character with that code even in a UTF-8 locale);
- a byte is printable only in 0x20..=0x7E (`charclass::class_byte`, now the table
  `on_byte`'s printable arm consults): every other byte counts, adds no column, and
  neither starts nor ends a word;
- the separators are the C locale's six (`on_byte`'s existing switch); the tab stop of 8
  and the `\n`/`\r`/`\f` line-column rule are unchanged.

The UTF-8 path is byte-identical (every existing golden and unit test passes untouched).

Measured against the pinned reference (GNU wc 9.4) in the container, never host tools:

- a 7294-case differential — every byte 0x00–0xFF alone and between letters, plus the
  sweep's three inputs (`é\n漢字\n\u{1f600} x\n`, `\xff\xfe\nff line\n`,
  `abc \xc3 x\n`), CRLF, NUL, a 5000-column line, controls, DEL and a tab line — with
  `default`, `-l`, `-w`, `-m`, `-c`, `-L`, `-lwmcL`, each as a file operand and through
  stdin: stdout, stderr and exit status identical on both sides;
- a planted difference proves the comparator: the same binary with `LC_ALL=C.UTF-8`
  differs from the reference's C answers in 1056 lines;
- `LC_ALL=POSIX` and `LANG=C` agree with `LC_ALL=C` byte for byte (both sides). The other
  single-byte locales are not installed in the pinned reference, so there they are treated
  as C — as the reference treats them.

Goldens: eleven cases with `env: { LC_ALL: C }` (or `POSIX`) in `tests/golden/text.yaml`,
recorded with `--record-from-gnu`, never by hand. Unit tests: `the_c_locale_numbers`,
`the_single_byte_class_table` (all 256 bytes, alone and between letters) and
`the_c_locale_path_has_no_state_across_chunks` in `count.rs`.

- Version: `Cargo.toml` 0.1.2 → 0.1.3; `AppletMeta.version` reads `CARGO_PKG_VERSION`.
- NOTES "Known differences from GNU" 1 is closed.

## 0.1.2 — a `WHERE` on the name, before the open (M3, api-0.28)

Predicate pushdown: `wc` is the example 04 §2.2 names for it (`wc`'s `file`, before opening
the file). Output is unchanged except where pushdown is for: a probe script of 25 commands —
every `--sql`/`--select` case in `tests/golden/structured.yaml` and the prompts' probes — was
recorded from a build of `origin/main` (`365c206`) before the change and re-recorded after it.
Three commands differ, and each of the three is an input that is now skipped and so reports no
error and no longer sets status 1. `strace -f -e
trace=openat gvnix wc a.txt b.txt --sql "WHERE file = 'b.txt'"`: one `openat` naming `a.txt`
before, none after, with the printed line identical (` 1  1  2 b.txt`).

- **`describe` declares `FilterSupport::Fields(&["file"])`** for every argument vector. The
  name of an input is known before the work behind it in all of them — operands come from
  argv, a `--files0-from` list yields its names one at a time, each known before that input
  would be opened — and `wc`'s expensive work per row begins at that open, so there is no
  vector for which a name is first known later and no `None` to declare. `is_total` is not
  in the list although a row's total-ness is equally early: a term reading only it would be
  pushed, and the rows it rejects are exactly the ones a total is computed from, so the rule
  below would answer "skip nothing" every time. Being told the terms (`req.filters`) changes
  nothing in the answer — `describe` stays pure, tested both ways.
- **`run()` asks the terms before `open_input`**, about the value `emit` sets for that field
  (`file_value`: the name as given, NULL for the input no operand named), so a row the terms
  reject is a row the query stage after this one rejects. The input is then not opened, not
  read, and not reported on — an operand that is not opened cannot fail to open, which the
  owner decided on 2026-11-13. The evaluation itself is the core's (`EarlyFilter::keeps`);
  what `run.rs` owns is the value and whether it may skip at all, and that is what its tests
  write.
- **04 §2.2's first rule, decided once per run before the first input**: the total row is
  computed from the input rows, so it is tested first with its own `file` value, and where a
  total row is possible and the terms could keep it — `WHERE file = 'a.txt' OR file IS NULL`
  keeps a NULL name — this run skips nothing at all. Where a total row is impossible
  (`--total=never`, or `auto` with one named input) the terms apply. A list that is still
  streaming has no count of names yet, so it answers "possibly": the conservative side, which
  costs work and never an answer.
- **What is deliberately not skipped**: `n_args`, which the reference uses to decide whether a
  total row is written (a skipped name is still a named input); the width pass, which stats
  every operand before anything is read, because a query that keeps this schema is rendered by
  our own formatter and the widths of a run are the widths of all its operands (04 §2.2's
  second rule); and the `-` refusal of a stdin list, which is not an error about an open, so
  the test sits below it.
- Tests: seven `skip_gnu` structured cases — `wc-sql-file-filter-skips-missing`,
  `-keeps-total-so-not-pushed`, `-late-term`, `-late-term-opens-what-it-would-drop`,
  `-files0-from`, `-skips-unreadable`, `-list-refusal-remains`; 94 unit tests, the new ones
  being the declaration for every argument vector, `describe`'s indifference to `req.filters`,
  the total-row decision over `--total`'s four values × one/two/no operands × a preloaded and
  a streaming list, and the value the terms are tested against.
- Gates: G6 runs 15 cases (4 still skipped for `--emit`/routing, M4); G3 line coverage 95.3%;
  G11 reads `CHANGELOG 0.1.2`; G10's five rows are 0.99× / 0.80× / 1.14× / 0.96× / 0.72×
  against the 0.90× / 0.77× / 0.86× / 1.01× / 0.72× of the 0.1.1 run — none of those rows
  takes a `--sql`, so none of them can be affected by this; the row that moved up is the one
  `REVIEW.md` calls startup-dominated, and the row that moved down went 1.01× → 0.96×.
- Version: `Cargo.toml` 0.1.0 → 0.1.2, and `AppletMeta.version` is
  `env!("CARGO_PKG_VERSION")` — the line `applets/ls` got at `365c206` and `applets/cut` at
  prompt 19c, because G11 reads the introspection output, which reports `AppletMeta.version`,
  not `Cargo.toml`. `wc --version` and G11 now say what the changelog says; the version unit
  test derives its expectation from `META.version` instead of a literal.

## 0.1.1 — the plan and the projection (M3, api-0.27)

Answers the two spec-card lines M2 could only describe in a comment. Text output is
byte-identical before and after: G4/G5/G7 unchanged, G10's five rows unchanged, and every
case those gates run was re-checked with `--force-rows` too.

- **§4.2, the lowering.** `plan.rs` returns `PlanFragment::aggregate_count()` (api-0.21) for
  the one argument vector that *is* a `count(*)` of its input — lines is the only count
  selected, there is no operand and no `--files0-from`, `--total` is not `only`/`always`, and
  `ctx.input_rows` says the edge carries rows — and `opaque()` for every other. The old
  `lowering_is_opaque` test is replaced by a table covering each of those four conditions
  both ways. Nothing observable depends on the answer, by design: `reads_fields()` is false
  for an aggregate with no group and no arguments (api-0.25), so the stage keeps reading the
  producer's *text*, which is what GNU counts (`gvnix run 'seq 3 | wc -l'` → `3`, and
  `ls -R d | wc -l` counts the headers and the blank lines). `CONTRACT_REQUEST.md` §1 is
  closed by this.
- **§4.3, the projection.** `describe()` narrows the §4.1 mask by `req.fields`: `file` and
  `is_total` always, and of the counts only those the flags select *and* the caller reads — a
  count the flags did not select is not presented because a query asks for one. The applet
  declares `Supports { projection_pushdown: true }`, and `run()` reads the mask that reaches
  it through `io.out().schema()` (api-0.21): a count the port no longer presents is neither
  computed nor set on the row. In particular the word scan and the character decode are off
  when no `words`, `chars` or `max_line_length` is present — GNU's newline-only path — and
  the `skip_sized` size shortcut applies whenever bytes is the only count left, not only when
  `-c` was the only flag. This replaces the M2 workaround that kept the mask flag-derived for
  every request because `RowBuilder::set` would otherwise assert on a field the schema had
  dropped; `CONTRACT_REQUEST.md` §2 is closed by it, §3 (the column width on the invocation)
  stays open.
- **Pinned, at the function level rather than by timing.**
  `count::tests::a_mask_that_wants_no_count_of_the_bytes_never_runs_the_decoder` counts the
  bytes that reached the multibyte loop (`Counter::decoded`) and requires 0 for a bytes/lines
  mask; `run::tests::a_projected_output_schema_narrows_the_counting_and_the_row` starts from
  a projected schema on the output port and checks the counts and the row; `plan` and
  `schema` cover every shape of `Requirements` and the three masks. New golden cases
  `wc-sql-select-lines`, `wc-sql-select-bytes-words` and `wc-sql-select-unselected` — the
  last one the core's plan-time refusal (`field 'words' is not computed by wc with these
  arguments`), recorded verbatim because it names the field. NOTES.md, "M3: the plan
  fragment, and the projection that reaches `run()`", records the two judgement calls in it
  (always-present `file`/`is_total`; a query cannot ask for a count the flags did not select)
  and the three open questions they raise.

## 0.1.0 — unreleased

- Initial implementation.
