# `cut` changelog

## 0.1.2 — regression tests for the uutils CVEs

- **CVE-2026-35343** (`-s` with a newline delimiter): golden
  `cve-2026-35343-s-with-newline-delimiter` (text): with `-s -d $'\n'` GNU splits the whole
  input on the newline and `-f1` is the first line; the expectation is GNU's, recorded.
- **CVE-2026-35380** (`-d ''` taken as an empty delimiter): golden
  `cve-2026-35380-empty-delimiter-is-nul` (text): `-d ''` means the NUL delimiter, so
  `cut -d '' -f2` over `a\0b` prints `b`.
- **CVE-2026-35381** (`-z -d '' -s`): golden `cve-2026-35381-z-empty-delimiter-s` (text):
  the delimiter is the record separator itself, so `-s` suppresses every record.
  Expectations recorded from GNU; no code change: gvnix 0.1.1 already behaved like GNU
  (docs/etc/cve1.md probes).

## 0.1.1 — the projection on a row edge (M3, api-0.27)

- **`-f names` is now the projection it always described.** The core gives an `Either`
  consumer rows when, told `PlanCtx::input_rows`, its lowering reads fields (api-0.24, C3.2),
  and `api-0.27` made `Input::schema()` wait for the upstream's announcement. So `describe`
  answers that `-f` list with `PlanFragment::project_fields(&names)` — the §4.2 lowering
  CONTRACT_REQUEST §1 asked for, under the name the contract has now — instead of `opaque()`,
  and `gvnix run 'seq 3 | cut -f n'` reads seq's rows: `1\n2\n3`. Everything else is
  unchanged: a numeric list, `-b`/`-c`, a text edge, and a name that is not a field of the
  upstream (`cut -f value` still lowers to no projection, so the edge stays text and GNU's
  `invalid field value ‘value’` is the answer — `cut-name-value-after-seq`, live against the
  reference).
- **Column order is the request's.** `cut -f line,n` prints `1.0\t1`. `with_present` keeps
  the upstream's field order and the core's default row rendering follows the schema, so
  `describe` now builds the output schema from the upstream's `FieldDef`s in list order — as
  the core's own `--select`/`SELECT` do (`crates/gvnix-plan/src/query.rs:428-473`).
  `run::cut_projection` reads the row by the upstream's field id and writes by its own.
- **Which fields a list asks for is one function**, `args::FieldNames::select`: the names in
  order (a repeated name selects that field once — a row has one column per field), or with
  `--complement` the upstream's present fields that are not named, in schema order. `describe`
  makes the schema and the lowering from it, `run` makes the columns from it, and the two
  cannot drift.
- **The text-only options are refused on the row path**: `-d`, `-s`, `-z`,
  `--output-delimiter` with a name list answer `option ‘…’ does not apply to a list of field
  names` with the usage hint, exit 1 (`cut-names-delimiter-refused`). They describe
  delimiters, undelimited records and record terminators, which a row edge has none of.
  `--complement` is the set operation `-f` performs, so it is honoured
  (`cut-names-complement`). The refusal lives in `run::cut_projection` and not in `parse` or
  `describe`, and both reasons are measured: for a *text* input a name-shaped list is what
  the reference refuses — moving the refusal to `parse` turned nine `tests/gnu-diff.yaml`
  rows (`-d , -f input`) red, GNU's `invalid field value ‘input’` replaced by a message about
  `‘-d’` — and a `describe` that answers the runner's `input_rows` probe with an error is read
  as "this stage wants text", so a refusal about the row case would never be seen. NOTES.md
  "M3: a field-name list on a row edge" lists the decisions, the order of the refusals, and
  the open question about the probe.
- **A row edge can carry more than one schema.** `Output::side_row` (api-0.24) puts a
  producer's structure-for-its-formatter rows in the same stream — `ls`'s directory groups —
  and those are not data of a projection, so `cut_projection` skips rows whose schema is not
  the projected one and resolves the field pairs from the first row that is. Reading them by
  position instead printed `ls -l | cut -f name,size` as `end\t1794470404096670091`; and
  `Input::schema()` answers with the *first frame's* schema, which for `ls` is the group
  schema, so it is not the source for a projection's ids. Pinned by `cut-names-from-ls`.
- **`cut_projection`'s "cannot come here" arm is no longer silent**: a row edge with no
  announced schema, or a name the edge's schema does not have, is a `RunError` naming the
  disagreement between plan and edge, not an exit 0 with the rows dropped.
- Tests: six pipeline cases — the three asked for (`cut-names-from-seq`, `cut-names-order`,
  `cut-names-then-sql`) and three for the decisions around them (`cut-names-complement`,
  `cut-names-delimiter-refused`, `cut-names-from-ls`);
  `cut-name-list-after-structured` converted from a live GNU comparison to a hand-written one
  (the reference has no field names to compare), and `cut-name-list-after-seq-n` dropped as a
  duplicate of `cut-names-from-seq`; plan tests for the fragment, the column order, a repeated
  name and the complement; an args test for what a name list records and a run test for the
  refusal table. The `structured.yaml` cases still wait for `--emit` (M4). `run_rows` for the
  in-process harness is still missing, so `cut_projection` is pinned by the pipeline goldens
  and the request is restated in CONTRACT_REQUEST §2.
- Gates: G6 runs 4 cases and skips 7 (`--emit`/routing, M4); G7 is 58 runs including the
  new projection cases. G10 unchanged (`cut-1` ×1.05, `cut-2` ×0.56 at this tip).
- `AppletMeta.version` is `env!("CARGO_PKG_VERSION")`: `Cargo.toml` (0.1.1) is the one place
  the version lives, so `gvnix cut --version` and what `gvnix --gvnix-introspect` reports — which
  is what G11 reads — both say 0.1.1. The literal `0.1.0` in `src/lib.rs` was a second copy
  that had already fallen behind; `applets/ls` got the same line at `365c206`.

## 0.1.0 — unreleased

- First implementation (M2). Removes sections from each line, matching GNU coreutils 9.4:
  byte and character lists (`-b`, `-c` — one and the same thing, as the reference treats a
  character list), field lists (`-f`), every range spelling (`N`, `N-`, `-M`, `N-M`,
  comma- or blank-separated, merged, printed in input order exactly once), `-d`/
  `--delimiter`, `-s`/`--only-delimited`, `--complement`, `--output-delimiter`,
  `-z`/`--zero-terminated`, `-n` (accepted and ignored), and `FILE…` operands with `-` as
  the stage input. Exactly one of `-b`/`-c`/`-f`, as GNU requires: no list, two lists, or
  a list with a bad item each have their own message, their `‘…'` quoting and their exit
  status. A line with no delimiter is printed whole unless `-s`; the line the tool prints
  is always terminated, even when the input's last line was not.
- The cutting is uutils 0.12's code (`src/upstream/`: `Range`, `merge`, `complement`,
  `Matcher`/`ExactMatcher`, `Searcher`, the range-list parser and the four per-line
  writers), with the I/O replaced by stage chunks and `Output`, and with two corrections
  to the reference marked in the files: a bad list item is named as the rest of the list
  from the byte the reference stopped at (`cut -f 1,x,2` answers `‘x,2'`), and a list is
  parsed over bytes so that an argument that is not UTF-8 can be quoted as bytes
  (`‘\377'`). See `UPSTREAM.md`.
- Option values are read by replaying argv in glibc's order, not from clap's matches:
  `-d=`, `-d=,`, `-f=1`, `-b -1`, which of two bad arguments is complained about first,
  and where `--help`/`--version` win over a later error — none of which a `clap` match
  table can produce. The wording is `cut.c`'s: `you must specify a list of bytes,
  characters, or fields`, `only one list may be specified`, `the delimiter must be a
  single character`, `fields are numbered from 1`, `invalid field value ‘…'`, `invalid
  range with no endpoint: -`, `invalid decreasing range`, `field number ‘…' is too large`,
  `option '--c' is ambiguous; possibilities: '--characters' '--complement'`. `-w`, `-F`,
  `-O` and `--no-partial` are not declared: the reference has no such options.
- Memory is bounded by the record, not the input, and by a field where the reference says
  a field must be held. Both cutters run over the stage's read chunks
  (`src/stream.rs`: `ByteStream`, `FieldStream`) and keep only their counters between
  chunks. Measured with the review's own commands (`head -c 314572800 /dev/zero |
  tr '\0' a` piped in, peak RSS of the `cut` process): `-c1` 618,752 KiB → **4,096 KiB**
  (GNU 1,792),
  `-d: -f1` 925,184 KiB → **4,608 KiB**, `-d: -f2` 925,696 KiB → 311,040 KiB (GNU 308,224).
  The last one is the reference's own buffer — `buffer_first_field = (suppress_non_delimited
  ^ !print_kth (1));`, `cut.c:299` — and so
  must ours be: a field cannot be answered until the record says whether it has a
  delimiter. The same size of line with the delimiter at its start costs 4,096 KiB. The
  range list costs what its ranges cost — a range endpoint is never turned into an
  allocation (`-b 1-18446744073709551614` streams). The three field paths (an explicit
  output delimiter, the implicit one, and the delimiter-equals-record-separator one) are all
  streaming, as `cut.c`'s are. The per-line writers stay in the tree under `#[cfg(test)]`
  and are compared against the machines over 40,320 argument/input/chunk-boundary
  combinations.
- Two last-record bugs found in review are fixed, and both are in that corner. An
  unterminated last line with a list whose ranges merely touch (`printf 'f:g:h' | cut -d:
  -f-7,8 --output-delimiter=X`) printed its tail twice — the pinned upstream has the same
  bug, measured by running its own `write_fields_line`; GNU prints it once. And an
  unterminated `-z` record does not always get its trailing NUL: `cut.c:418-419` prints
  the separator only if the record was terminated, or the byte last read was not the
  separator, or the delimiter is the separator — which a per-line port cannot see (`printf 'x:' | cut -z
  -d: -f2` prints nothing at all, not even a NUL, and `printf 'x:' | cut -z -d: -f1 -s`
  prints `x` with no NUL, while `-f1,2` on the same input prints the NUL). Pinned by two
  unit tests, twelve new text goldens and twenty new matrix rows, which run against the
  `no-trailing-nl` and `nul-bytes` corpus items as every other row does.
- `-s` on the path where the delimiter *is* the record separator (`-d '\n'`, `-d ''` with
  `-z`) dropped any record with no selected field. The reference drops a record of exactly
  one field — `found_any_selected_field || !(suppress_non_delimited && field_idx == 1)`,
  `src/cut.c:414-415` — so a record that had a delimiter and holds nothing selected is
  emitted, empty with its terminator: `printf 'a\nb' | cut -d '\n' -f3 -s` answers a bare
  newline, and `printf 'a\n' | cut -d '\n' -f2 -s` still answers nothing, because
  `cut.c:400-408` does not count the last separator as a delimiter. Upstream's condition at
  the end of `cut_fields_newline_char_delim` (vendored `cut.rs:764`) has the same bug.
  Pinned row by row by a unit test, five goldens recorded from the pinned container, and
  eight matrix rows; the review's exhaustive check over that path goes from 400 differing of
  8128 to 0.
- The memory ceiling of `cut-buffers-field-one-only` is 384 MiB, not 640: measured growth in
  that shape is ~300 MiB, and 640 would have passed round 1's 608 MiB — the regression the
  case exists to catch.
- Plan: text in → `gvnix.text@1`, `opaque` (a byte or field list is not a plan operation).
  Structured in and `-f names` → the upstream schema restricted to those fields, in the
  order asked, with `projection_pushdown` declared; an unknown name is a plan-time error,
  and a name list over a text input is refused with the reference's own message. Since
  api-0.18 the decision uses `PlanCtx::input_rows`: a name list is a projection only when
  the input edge carries rows, so `seq 3 | cut -f value` — an `Either` upstream the runner
  hands bytes in this build — answers the reference's `invalid field value ‘value'`.
  The lowering stays `opaque` because the contract has no projection operation
  (`CONTRACT_REQUEST.md` §1).
- Actions: one action, `cut.read` (Read), with a `Path` resource per operand and none for
  `-` or a bare stage input (spec card §5).
- Tests: 77 unit tests, 56 of the 83 upstream tests ported (`tests/uutils.rs`) and 27
  listed as excluded with the measurement that excludes them (`UPSTREAM.md`); golden suites
  of 71 text, 42 error, 24 pipeline and 146 generated edge cases, every expectation
  recorded from the pinned GNU container except the gvnix-only auth/actions/structured ones;
  a 2466-vector differential matrix (`tests/gnu-diff.yaml`) against that container; and two
  fuzz targets whose arguments and inputs are the in-scope flags (the scaffold's
  `fuzz_input` ran `cut` with no arguments, which is a usage error for every input). The
  pipeline suite's five bounded-memory cases state their ceiling in the expectation
  (`max_rss_growth_mib`), so a memory regression fails with a number rather than hanging;
  one of them, `cut-buffers-field-one-only`, exists to pin the ceiling on the one shape
  where holding a field is correct.
