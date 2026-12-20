# `cut` notes

What is worth knowing about this implementation, and the places where it is not GNU's
machine code. Scope is the spec card's (§2 in, §3 none); the reuse record is in
`UPSTREAM.md`, the API asks in `CONTRACT_REQUEST.md`.

Everything below was measured against the pinned reference with `cargo xtask gnu-run cut`,
`cargo xtask gnu-diff cut` (1980 argument/input combinations) and
`cargo xtask golden cut` (59 text, 42 errors, 18 pipeline, 146 generated edge cases).

## The option loop: `args.rs` replays argv, it does not read `ArgMatches`

The core runs the command declared in `command()` before `parse()` is called (04 §2), so
clap decides what is an option and what is an operand; `args::scan` then walks the same
argv in glibc's order, keeping what `cut.c`'s option loop keeps. That second pass is not
decoration — each row below is a case in `tests/golden/errors.yaml`:

| Behaviour | Why clap's matches cannot give it |
|---|---|
| `cut -d= -f1` → the delimiter is `=`; `cut -d=, -f1` → `the delimiter must be a single character`; `cut -f=1` → `invalid field value ‘=1'` | glibc hands an option the rest of its own token; clap parses `-d=x` as the value `x` and drops the `=` |
| `cut -b -1` → bytes 1 to the end; `cut -f -1` → the same for fields | the value of a short option that starts with `-` is the next argv element, which clap reads as another option unless the applet takes it as a positional. Upstream rewrites only the `-d=` spelling before parsing; the replay handles every spelling |
| `cut -d ab -f 1 -f 2` → the *delimiter* error; `cut -f 1 -f 2 -d ab` → the *list* error | which argument the reference complains about is the first one its loop reaches. Both are checked only after the whole loop (`only one list may be specified`, `an input delimiter may be specified only when operating on fields`), so the order is the loop's order |
| `cut --help --definitely-invalid` → help, exit 0; `cut -d ab --help` → the delimiter error, exit 1 | `--help`/`--version` print and exit at the point in the loop where they appear |
| `cut --c 1` → `option '--c' is ambiguous; possibilities: '--characters' '--complement'` | the candidates are listed in `longopts` order (`cut.c:109`) declaration order, so `command()` declares the options in GNU's order, not clap's alphabetical one |
| `cut -h`, `cut -V`, `cut -O : -f1`, `cut -F 1`, `cut --no-partial` | `invalid option -- '<char>'` (or `unrecognized option '--no-partial'`) in the reference: `-h`/`-V`/`-O`/`-F`/`-w`/`--no-partial` are not options of this tool, so `command()` does not declare them |

`command()` is still the source of the help text (G11: every in-scope option listed) and
of the structure checks the core's glibc model shares (unknown option, ambiguous
abbreviation, missing value), whose wording the error goldens pin.

## `-c` is a byte list, `-n` does nothing, delimiters are bytes

The three choices the spec card pins (§2), all measured in the reference image:

| | Reference (pinned) | Our copy |
|---|---|---|
| `-c 3` on `p<D0 B6>t` (`-b` and `-c` set the same flag: `case 'b': case 'c': byte_mode = true;`, `cut.c:507-511`) | `<B6>` — one *byte* — in `C`, in `C.UTF-8` and with no locale set | the same code path as `-b` (`Mode::Characters` differs only in the *wording* of a bad list: `byte/character …`) |
| `-c 2` on `lists.txt` | exactly `sequences/byte_singular.expected` | the ported `test_char_sequence` runs the byte fixtures |
| `-n -c 2` on `a<E9>b` | `<C3>` — the first byte of é, split | `-n` is accepted and ignored — `case 'n': break;`, `cut.c:536-537` — and 9.4's `--help` does not list it at all (ours does: the card puts `-n` in scope, and G11 asks the help to list every in-scope option) |
| `-d <AD>` | a delimiter of one byte is valid, and it splits *inside* a multi-byte character (`-f2` on `x<C3 A9>y` is `y`) | `ExactMatcher` over that byte (upstream's byte matcher, which is also what upstream itself uses for an ASCII delimiter) |
| `-d é`, `-d ab` | `the delimiter must be a single character` — *bytes*, in both locales | refused in `args::parse`, before any list is touched, as the reference does |

The pinned uutils tree instead decodes characters for `-c`, keeps characters whole for
`-b -n`, and asks its locale for the delimiter. That is a later GNU or a different locale,
not the reference this applet is judged against; the tests that assert it are listed in
`UPSTREAM.md`, "Excluded upstream tests".

## Two machines, and the record-separator delimiter

`run::cut_bytes` and `run::cut_fields` drive `upstream::stream::ByteStream` and
`FieldStream`: one chunk of the stage input at a time, state carried between chunks. They
make the same decisions the per-line ports made — the same range walk, the same two field
join rules, the same `-s` test — and the per-line writers stay compiled under
`#[cfg(test)]` so the tests in `src/stream.rs` can run the two against each other: 14
inputs × 12 lists × complement × 3 output delimiters × 2 separators × 8 chunk boundaries for
the byte path, and the same with 3 delimiters × 3 output-delimiter settings × `-s` for the
field path — 40,320 comparisons, all equal.

`FieldStream` is upstream's `write_fields_line` plus the pieces of GNU 9.4's `cut_fields`
(`src/cut.c`, read from the release tarball) that a line at a time cannot express:

- `buffer_first_field = (suppress_non_delimited ^ !print_kth (1));` (`cut.c:299`). The first
  field of a record is held until the record says whether it has a delimiter at all:
  with `-s` an undelimited record must vanish, and without it an undelimited record is
  printed whole (spec card §7.2). Upstream reaches the same answer by testing
  `delim_search.peek().is_none()` for the whole line; the streamed form needs the buffer,
  which is what `cut.c` has (`field_1_buffer`, filled by `getndelim2` at 308).
- `prev`, which is `cut.c`'s `prev_c` (set at 374, advanced at 391 and 397), and the
  record's `terminated` flag. At the end of a record the separator is printed when
  `c == line_delim || prev_c != line_delim || delim == line_delim` (`cut.c:418-419`). With
  `-z` the two interact: resolving a buffered first field does `c = 0;` (`cut.c:322`), so
  `prev_c` becomes 0, which *is* the `-z` terminator, and the record gets no trailing NUL.
  Measured: `printf 'x:' | cut -z -d: -f2` prints nothing at all, and `printf 'x:' | cut
  -z -d: -f1 -s` prints `x` with no NUL — while `printf 'x:' | cut -z -d: -f1,2` does print
  `x:` and a NUL, because with `-f1` selected there is no buffered field and `prev_c` ends
  as the `:` that was copied. Pinned by
  `run::tests::a_last_record_ending_at_its_delimiter_loses_its_nul`, the seven
  `cut-*-unterminated-*` text goldens and eleven `-z` matrix rows.
- Which records `-s` drops at all: `found_any_selected_field || !(suppress_non_delimited &&
  field_idx == 1)` (`cut.c:414-415`). A record with a delimiter but nothing selected is
  emitted, empty, with its terminator; only a record of exactly one field is dropped. Both
  field paths now follow that (`FieldStream` always did; the delimiter-equals-separator path
  did not — follow-up 2's bug, and upstream has the same condition at vendored
  `cut.rs:764`). The third path is where it matters most, because there the *whole input* is
  one record: `cut -d '\n' -f3 -s` over `a\nb` answers a bare newline. `run::tests` has a row
  for each case of the review's table.

All three are the same question — what does the last record of an input look like — which is
why every bug found in review has been in this corner.

The two field join rules stay separate, as upstream keeps them. In the implicit form the
record is copied through with its own delimiters, so adjacent selected fields keep exactly
one delimiter; in the explicit form the fields are re-joined by `--output-delimiter`.
Merging them would double or drop a delimiter in `cut -f1,2` and
`cut -f1,2 --output-delimiter=:`; both are pinned by text goldens and by
`args::tests`/`upstream::tests` rows.

A third path is upstream's `cut_fields_newline_char_delim`: when the delimiter *is* the
record separator (`-d '\n'`, or `-d ''` with `-z`), the whole input is one record whose
fields are its lines, so it cannot be walked a record at a time. It streams — one
accumulator, never the whole input — and it is what makes `cut -f2 -d '\n'` print the
second line of the file and nothing else, and `cut -f1,3 -d '\n'` with a single line
print that line (no delimiter present: print it all). Two details of `cut.c` live in it:
the last separator before EOF is **not** a delimiter (`cut.c:400-408`, and the same test
again at 356-365), which is why `printf 'a\n' | cut -d '\n' -f2 -s` prints nothing; and
`-s` drops only a record of one field (`cut.c:414-415`), which is why `printf 'a\nb' | cut
-d '\n' -f3 -s` prints a bare newline. That second one was follow-up 2's bug — upstream's
closing test (`vendored …/cut.rs:764`, `first_field_printed || !only_delimited`) drops the
delimited record too. The `fields` counter now says exactly what `field_idx == 1` means.

Byte ranges are one pass with the merged range list, in input order (spec card §7.1):
`-b3,1` on `abcd` is `ac`. `--complement` is `ranges::complement` over the merged list,
then the same pass. A range whose end is unbounded (`-b 5-`, `-f 3-`) stops at the end of
the record at EOF, which the machine knows from `finish()` rather than from a line buffer.

## Memory: what is buffered, and what is not

Nothing in the applet holds the input. The range list is O(number of ranges), and a range
endpoint is never turned into an allocation (a unit test asks for
`-b 1-18446744073709551614` and `-f 18446744073709551614`). Per record the machines hold
only the first field while its record is undecided — see above — and per chunk only the
chunk itself, which the core sizes at its read buffer.

Measured with the review's own commands — `head -c 314572800 /dev/zero | tr '\0' a` piped
into `cut`, peak RSS of the `cut` process from `/usr/bin/time`, release builds of both
versions — so the "before" and "GNU" columns are the ones in the follow-up note:

| case | before (`c0c40f4`, per line) | after (`src/stream.rs`) | GNU 9.4 |
|---|---|---|---|
| `-c1` | 618,752 KiB | **4,096 KiB** | 1,792 KiB |
| `-d: -f1` | 925,184 KiB | **4,608 KiB** | 1,792 KiB |
| `-d: -f2` | 925,696 KiB | **311,040 KiB** | 308,224 KiB |

One more row, from a file whose single line starts with the delimiter (`:` then 300 MiB of
`a`), which is the difference between holding a field and holding a line:

| case | before | after | GNU 9.4 |
|---|---|---|---|
| `-d: -f2` on `:` + 300 MiB | 925,184 KiB | **4,096 KiB** | 1,792 KiB |

The `-d: -f2` row on a record with no delimiter in it is the buffered first field, and the
reference pays it too: 300 MiB of field 1, held to decide whether an undelimited record is
printed whole. That is the honest answer to the card's `bounded_memory: true` — it cannot
mean that `-f2` over a record which *is* one giant field costs nothing, for either program.
What it does mean is every other row, and the last one is the proof of the distinction: the
same size of line, with the delimiter in the right place, costs 4 MiB.

Five pipeline goldens hold the line: `cut-bounded-mem` and `cut-bounded-mem-fields` (1 GiB
through a pipe, both paths, ≤ 64 MiB of RSS growth), `cut-bounded-mem-bytes` and
`cut-bounded-mem-one-field` (a 300 MiB record with no terminator under `-c1` and `-d: -f1`,
≤ 64 MiB), and `cut-buffers-field-one-only` (the same record under `-d: -f2`, ≤ 384 MiB —
a case that exists to pin the *ceiling*, so it fails if the machine ever holds more than one
field). The harness measures each stage's peak RSS growth and puts the number in the
failure, so a memory regression in a pipeline stage is a failure with a measurement rather
than a hang.
One note for whoever adds cases to that suite: `-f 1e18` is a *range endpoint*, not an
allocation — but in a generated corpus it makes a machine want a 1 EB field. Keep such
values out of generated corpora, and if they are wanted, cap them.

A `-` operand is the stage input, and a repeated `-` reads what is left of it — which is
what the reference does too: `cut_file` uses `stdin` for every `-` and then
`clearerr (stream); /* Also clear EOF. */` (`src/cut.c:440-472`), so the second operand
starts where the first stopped and finds EOF. Both give the same bytes:
`cut -b1 - -` prints the first byte of each line once. The pipeline cases
`cut-dash-twice-file` and `cut-dash-twice-pipe` pin it against `sh` + GNU, including over
a seekable file, where what a stage leaves on the descriptor is the core's business
(04 §5, api-0.14/0.15).

## Known differences from GNU

Nothing observable in the text behaviour: `cargo xtask gnu-diff cut` is 2466 identical out
of 2466, the ported upstream tests and the generated edge cases pass, and the review's own
differentials find nothing: `t.sh` over its 108 probes (only `--version`, approved),
`grid.py` 1200 cases, `fuzz.py` 1200 plain and 1200 with `TERM_ALL=1`, the round-1 and
round-2 probe lists (37 and 14 rows), `fuzz2.py` 4×300 with the input trickled in pieces of
1 to 70000 bytes, and `exh_nl.py` — an exhaustive 8128-case sweep of the path where the
delimiter is the separator, which is the one that found follow-up 2's bug. The field walk
costs about half of its wall time over the previous per-line code (G10 `cut-1` ×1.04–×1.07
across runs, where the per-line code measured ×0.72) and the byte path is about 35% faster
(×0.56–×0.58 against ×0.93); what is bought is the memory table above. What differs is the parts of the
program that are not `cut.c`:

1. **`--help` and `--version` text.** The layout and the option descriptions follow GNU,
   but the words are gvnix's: the version line says `cut (gvnix 0.1.1) … Written to match
   GNU coreutils 9.4, from uutils/coreutils`, not the FSF block. (The number is
   `env!("CARGO_PKG_VERSION")` in `src/lib.rs`, so `Cargo.toml` is where the version lives;
   `AppletMeta.version` — what `gvnix --gvnix-introspect` and G11 read — is the same string.)
   G11 asks that every
   in-scope option be listed, and the two goldens (`cut-err-help-ends-options`,
   `cut-err-version-ends-options`) pin the *behaviour* — exit 0, nothing on stderr, and
   the option loop stopping where GNU's stops — with the `stdout:` key deliberately left
   out.
2. **The program name is the applet's.** Every diagnostic starts with `cut:` because the
   core sets the stage's program name; the goldens compare it as `<prog>`.
3. **The policy layer.** An operand the policy denies is reported by the core as
   `cut: <message>` with status 126 (`cut-auth-denied`), where GNU would read the file.
   The actions table (`cut.read`, one `Path` per operand — `cut-actions-1`,
   `cut-actions-stdin-only`) is gvnix-only too: it is what `gvnix actions cut …` prints
   before anything is opened.
4. **Plan-time errors.** A `-f` name list over a text input is refused where GNU refuses
   an invalid field value — same text, same usage hint, same status 1
   (`cut-err-field-name-structured`) — but it is refused at plan time, so it happens
   before any operand is opened. That is the only way to make `-f name,size` work against
   a structured upstream (spec card §7.5).
5. **Structured rows.** `--emit`, `--select`, `--sql`, routing and the projection itself
   are the core's, not `cut.c`'s; they have no GNU counterpart and their goldens are
   `skip_gnu`. The projection runs since api-0.24/api-0.27 and is pinned in
   `tests/golden/pipeline.yaml` (`cut-names-from-seq`, `cut-names-order`,
   `cut-names-then-sql`, `cut-names-complement`, `cut-names-delimiter-refused`,
   `cut-name-list-after-structured`); the `structured.yaml` cases still wait on `--emit`
   (M4).

## Deliberate deviations (approved by Claude)

- **Byte-oriented everything, regardless of locale.** Not a deviation from the pinned
  reference, but from a newer GNU: no code path in this applet consults a locale. The
  reference image's `cut` is byte-oriented in `C`, `C.UTF-8` and with no locale set, and
  the spec card pins `-c` as a byte list (§2).
- **`-f` decides between positions and names by shape.** A list is a name list only if
  every item is `snake_case`/dotted as 04 §3.1 spells field names (`args::is_field_name`):
  it starts with a letter or `_` and contains no `-`, `,`, space or digit in first
  position. Anything else goes through GNU's range parser unchanged, so every existing GNU
  error keeps its message. A field genuinely called `2-1` could therefore not be selected
  by name — the open question below.
- **Chunk streaming, no seek path.** GNU `cut` has no seek path either, so this is not a
  deviation; it is recorded because a reader may look for one. The contract's input offers
  no position (§ "A line is a line").
- **The projection run path has no unit test of its own.** `run::cut_projection` (rows in,
  rows out) is reached in a real run — `gvnix run 'seq 3 | cut -f n'` — and is pinned by the
  pipeline goldens (`cut-names-from-seq`, `cut-names-order`, `cut-names-then-sql`,
  `cut-name-list-after-structured`), but not in-process: the harness (`gvnix_applet_api::
  testing::run`) still feeds bytes only (asked for again in `CONTRACT_REQUEST.md` §2). The
  decision itself is tested both ways (`d_rows` / `e_rows` in `plan.rs`), and which fields a
  list selects is one function, `args::FieldNames::select`, used by both `describe` and
  `run`, so a unit test of the plan is a test of the run's selection too.

## M3: a field-name list on a row edge — the decisions (for review)

The core now gives an `Either` consumer rows when its lowering reads fields (api-0.24), and
`describe` lowers `-f names` to `PlanFragment::project_fields(&names)` (§4.2's `project`,
asked for in CONTRACT_REQUEST §1). So `gvnix run 'seq 3 | cut -f n'` is a projection for the
first time, and the five options that never appear in the reference's field-name world have
to mean something here. Each decision below is mine, not an approved one; the reference has
nothing to compare them with, so each is stated with what it costs.

| Option with `-f names` | Decision | Why |
|---|---|---|
| `-d`, `--delimiter` | **refused on the row path**: `option ‘-d’ (‘--delimiter’) does not apply to a list of field names`, exit 1 | Rows are not split into fields; the delimiter would describe a request that is not being made. |
| `-s`, `--only-delimited` | **refused**, same form | "do not print lines not containing delimiters" has no reading for a row. |
| `-z`, `--zero-terminated` | **refused**, same form | The record separator is how a *text* edge splits its input; a row edge delivers records. |
| `--output-delimiter` | **refused**, same form | The columns of a projected row are written by the core's default row rendering (spec card §4.1) — cut has no formatter for them, so there is nothing here to write a different separator with. Honouring it would mean a `TextFormatter` duplicating the default rendering with one byte changed: more code, and a second rendering to keep byte-identical. |
| `--complement` | **honoured**: the upstream's present fields that are not named, in the upstream's field order | Not a text option: it is the set operation `-f` itself performs, and a row edge has a fixed field set to complement over — the exact analogue of `cut -f1,2 --complement` on a two-field line. `seq -f %.1f 2 | cut -f n --complement` prints seq's `line` column. Complementing every name leaves no column: one empty line per row, which is what the text path does for the same request. |

None of the four refusals touches a *text* run, and that is deliberate: for a text input a
name-shaped list is what the reference refuses, and its message must stay. Nine rows of
`tests/gnu-diff.yaml` (`-d , -f input`, one per corpus) read the FILE operand's name as just
such a list — with the refusal moved to `parse`, G5 went red on exactly those nine,
`invalid field value ‘input’` replaced by a message about `‘-d’`. So the refusal is made by
`run::cut_projection`, the one place that knows the edge carries rows (`cut-names-delimiter-refused`
pins it), and it is a `RunError` with the usage hint spelled out because the core prints a run
error as `<prog>: <message>` with no hint of its own.

Not in `describe` either, and the reason is the runner's probe (api-0.24): the core decides
whether an `Either` consumer's edge carries rows by calling `describe` with
`input_rows = true` and looking at whether the lowering reads fields
(`crates/gvnix-runner/src/exec.rs:259-269`). A `describe` that answers that probe with an
error is answered "text", the real `describe` then runs with `input_rows = false`, and the
user would read the text-mode `invalid field value ‘n’` for a name that *is* a field of the
upstream — which is exactly right for `cut -f value` and exactly wrong for a refusal about
the row case. Open question 3 below asks whether the probe should be able to tell those
apart.

The first refusal wins, in the order `build()` declares the options: `-d`, `-s`,
`--output-delimiter`, `-z`. `parse` records that list as `FieldNames::text_only` because it
is the only place that can tell `-d` from the default TAB delimiter; there is no GNU order to
copy here, because GNU never reads a field name. What `-d`/`-s`/`-z` mean with a *numeric*
list is unchanged, GNU's check order included (`-b 1 -d ,` still answers GNU's message).

**The columns come out in the order they were asked for.** `cut -f line,n` prints `1.0\t1`,
not `1\t1.0`. `with_present(&names)` cannot say that (it keeps the upstream's field order,
and the default row rendering follows the schema's field order), so `describe` builds the
output schema as the upstream's `FieldDef`s in list order — which is what the core's own
`--select line,n` / `SELECT line, n` do (they build a `Project` node's fields in list order,
`crates/gvnix-plan/src/query.rs:428-473`). Field ids therefore differ between the edge and
this stage's output: `cut_projection` reads by the upstream's id and writes by its own.

**Side rows are dropped; only rows of the projected schema are data.** A row edge can carry
more than one schema in the same stream: `Output::side_row` (api-0.24) is how `ls` sends its
directory-group rows (`coreutils.ls.group@1`) before, between and after its entries. A
projection asked for fields of the *entry* schema, so the group rows are not part of its
output — they are dropped, which is also what the core's own query stage does with side rows
when the result does not keep the stage's schema (docs/CHANGELOG.md, api-0.24). Reading them
anyway is not a silent no-op: they are addressed by their own field ids, so `ls -l | cut -f
name,size` with the group rows let through printed `end\t1794470404096670091` — ls's `end`
event at the group schema's field 0 and its `now` at field 4, lined up with `name` and `size`
by position. Hence `cut_projection` compares each row's schema id with the projection's own
and resolves the name→id pairs from the first row that matches. Pinned by
`cut-names-from-ls` (`ls -l d | cut -f name` → the two entry names, no group rows).

It follows that `Input::schema()` is not the right source for a projection's ids: it answers
with the schema of the first frame, and for `ls` that is the group schema. (That is what the
first version of this code used, and what `cut-names-from-ls` exists to keep from coming
back.) The names were already checked against the announced schema in `describe`, and a row
that arrives with a different one is not this projection's data, so `run` asks the row.

**A repeated name selects that field once.** `-f n,n` is one column. GNU's `-f 1,1` prints
the field twice, but a row has one value per field and a schema has one slot per field, so
repeating it cannot be honoured; it is not an error either, since the request is unambiguous.

**`cut -f value` (a name the upstream does not have) is unchanged**: `describe` refuses the
row edge for it, so the lowering reads nothing, the edge stays text, and the reference's
`invalid field value ‘value’` is the answer — pinned by `cut-name-value-after-seq`, live
against GNU.

## Open questions for review

1. Is the shape rule for `-f` (`is_field_name`) the right boundary? It keeps every GNU
   argument's behaviour, including the error text, and admits only names the schema layer
   can spell; the cost is that a schema field named e.g. `2` or `a-b` cannot be projected
   by name. Alternatives: quote names (`-f '2-1'` — but GNU's `-f` quoting is the range
   parser's), or a separate option (`--fields-name=`), which the spec card does not list.
2. `PlanError` carries GNU's message *including* the `Try 'cut --help' for more
   information.` line, because the core prints `<prog>: <message>` for a plan error and
   the reference's text needs the hint. Should a usage hint belong to the applet or to the
   core's plan-error reporting? (`CONTRACT_REQUEST.md` §1 asks about the related gap.)
   The review's answer: leave it — a two-line message in `PlanError` is fine, and the
   wording will not move.
3. The four refusals are raised by `run::cut_projection` rather than at plan time, because
   a plan-time refusal for a row request cannot be heard: the runner asks `describe` (with
   `input_rows = true`) whether the lowering reads fields, and an error there counts as "no"
   (`crates/gvnix-runner/src/exec.rs:259-269`) — so the refusal is thrown away and the
   text-mode answer is printed instead. That is right for `cut -f value` (the reference's
   message is what that case should give) and wrong for a refusal that is *about* the row
   case. If the probe could answer "this stage refuses the request" as well as "this stage
   wants text" — a third answer, or `describe` asked once with the edge already decided —
   the refusals would move to `describe`, where a text input would keep GNU's message and a
   row input would get the real one. Left as a core question for M4; not worked around
   here.

## Answers from review follow-up 1 (Claude, api-0.18)

- **Request 1 (`PlanFragment::project`) is not taken**, and the review pointed at the
  right reason: the projection does not belong to the leaf applet anyway. A
  `cut -f name,size` followed by `where size > 1` means *both* cut's fields and the filter
  push into the scan, which is M3 planner work (`scan.push_filter`, then a projection
  next to it), not a new `PlanFragment` variant invented at the leaf. So the applet keeps
  `PlanFragment::opaque` and keeps doing the projection itself in its body — that part of
  the behaviour is real and pinned by the plan tests; only the *push* into the scan is
  missing. `CONTRACT_REQUEST.md` records the request as not taken and why.
- **Request 3 (usage hint in `PlanError`) is not taken** — the review's judgement: the
  cost is real but it is not debt, because once M4 adds usage hints properly the applet's
  hand-written line is *deleted*, not carried. The current message is exactly the
  reference's two lines.
- **Request 2 was answered by api-0.18** (`PlanCtx::input_rows`). What the applet now
  does, and what `plan.rs` tests: a `-f` name list is a projection *only* when the input
  edge carries rows *and* its schema is not `gvnix.text`. A row edge with no announced
  schema (an `opaque` upstream, such as `grep`) still gets the projection — that is the
  card's "the upstream has a schema, cut does not know it". A `seq` upstream, which has a
  schema and is `Either`, is given *bytes* in this build, so `seq 3 | cut -f value`
  answers the reference's `invalid field value ‘value'` (pinned live against `sh` + GNU as
  `cut-name-value-after-seq` in the pipeline suite). The review asked for that rule to be
  written in the spec card: it is now §7.5's last paragraph.
- **Open question 1 (the `is_field_name` shape rule) is approved**, with the check the
  review asked for. There is no name *validator* in the core to compare with: `grep -rn
  is_valid_name crates/` finds nothing, the schema layer resolves names by exact match
  (`Schema::with_present`, `crates/gvnix-core/src/schema.rs:247`), and the only place a
  name's *shape* is decided is `define_schema!`, which parses field names with `syn` —
  Rust identifiers (`crates/gvnix-macros/src/lib.rs`), so `[A-Za-z_][A-Za-z0-9_]*` plus
  what `syn` allows beyond ASCII — while nested fields are addressed by dotted paths
  (`FieldDef::path`, documented as `owner.name`, `crates/gvnix-core/src/schema.rs:74`).
  `is_field_name` is that grammar restricted to ASCII and extended with the dots: it
  rejects `2-1`, `2`, `a-b` (so no GNU range argument can ever be read as a name list)
  and accepts `name,size`, `owner.name`. Non-ASCII is the one gap: a schema field named
  `café` would exist and could not be selected by name. Recorded in `args.rs` and in
  `CONTRACT_REQUEST.md` as a question for M3, since a name-list syntax (`-f 'café'`) is a
  spec question, not something an applet may invent.
- **Open question 5 (two identical `-` operands) is approved**: whatever the core hands the
  stage for a repeated `-` is what the applet reads, and the reference's own handling of a
  repeated `-` (`cut_file` uses `stdin` and then `clearerr (stream); /* Also clear EOF. */`,
  `src/cut.c:440-472`) is reproduced in the applet rather than fixed in the core. The two
  pipeline cases (`cut-dash-twice-file`, `cut-dash-twice-pipe`) stay as the live check of
  both halves. (This paragraph said 9.4 "skips" a repeated operand; it does not — that was
  an older coreutils mechanism, read from memory instead of from the source. Follow-up 2, 2.)

## Answers from review follow-up 2 (Claude, cf0c7ff)

- **The `-s` bug on the `-d '\n'` / `-z -d ''` path is fixed** (NOTES.md, "Two machines",
  and `UPSTREAM.md` divergence row 5). What made it findable is the shape the review used:
  an *exhaustive* enumeration of one path (`exh_nl.py`: every input over `{a, T}` up to six
  bytes × 8 lists × `-s`/`--complement`/`--output-delimiter`), which is 8128 cases and costs
  a few minutes. It found 400; they were one bug. A random differential over all paths
  (fuzz.py, grid.py, the matrix) had run millions of combinations and never landed on it,
  because the path needs a list whose lowest field is past the number of lines in the input
  *and* `-s` *and* a delimiter with more than one field. If a future round wants more of
  these: enumerate small inputs over one path rather than widening the random one.
- **Citations were wrong, and the fix is methodical rather than editorial.** I had quoted
  line numbers and identifiers from *uutils*'s Rust port and from memory of older
  coreutils, not from the 9.4 C source: `UNALIGNED_LAST_CHAR`/`char_terminator` (no such
  names in 9.4), `to_single_byte`, `parse_positive_int`, `xatoi`/`compare_int`,
  `long_options` (the real name is `longopts`, `src/cut.c:109`). All of it is now read
  from the release tarball (`src/cut.c`, 601 lines) and, for the list parser, from
  `src/set-fields.c` — 9.4 moved `set_fields` out of `cut.c` into that file, which is also
  where the "invalid field value"/"too large" messages live (`set-fields.c:265-271` quotes
  the *rest of the argument*, `247-261` quotes only the offending number — the two quoting
  rules this applet implements and that row 1 of the divergence table is about).
- **One factual claim corrected**: for `printf 'f:g:h' | cut -d: -f-7,8
  --output-delimiter=X` the reference answers `fXgXh`, not `fXgX` (`fXgX` is what it
  answers for `f:g:`). UPSTREAM.md row 3 and PR.md now say so, and the record of upstream's
  answer (`fXgXhXh`) is unchanged.
- **`cut-buffers-field-one-only`'s ceiling is 384 MiB.** Round 1's 640 was chosen to be
  "honest about a field being held" and was too loose: measured growth is ~300 MiB, and the
  608 MiB it exists to catch would have passed. A ceiling in a memory case is only worth
  having if it is between the correct value and the wrong one.
