# `seq` changelog

## 0.1.4 — `n` is announced as the rows carry it (M5 follow-up, spec card §4)

Found while writing USAGE.md: `gvnix help seq --schema 3` described `n` as `F64` while
`gvnix seq 3 --emit jsonl` wrote `{"n":1,…}`. The rows had always followed spec card §4
("I64 when every operand is an integer"); the announced type had not, so the planner typed
the column wrong — wrong hints in messages (`cannot compare n (real) with 'x' (text)`) and a
schema view that lied about its own rows.

- **One decision, used by both halves.** `args::Invocation::n_type` answers the question once:
  `plan::describe` announces its answer as the field's type, and `run::Fmt` builds every
  value with it (`Fmt::of`, and `Fmt::n_of_digits` on the integer fast path, which until now
  decided per value and alone). `LogicalType::I64` needs two things: every operand spelled as
  an integer, **and** both ends of the range inside an `i64` — the second is what the card's
  sentence leaves out, and it follows from the sequence itself: an emitted value is never past
  LAST (`upstream::seq::done_printing`), so FIRST and LAST bound every row. The format is
  never a reason: `-f`/`-w`/`-s` change `line` and not the number.
- **The boundaries the card's sentence would get wrong** (`seq 1 inf`, `seq 1 1 inf`,
  `seq 9223372036854775806 9223372036854775808`, `seq 18446744073709551615 …`): those runs
  used to carry a mix of `I64` and `F64` under an announced `F64`. They now carry `F64`
  throughout, so one column has one type. `line` is byte-identical, and it is where the exact
  digits of §7.1 live. Text, `-f`, `-w`, `-s`, routing and the integer fast path are
  unchanged; no recorded `expect:` was edited, and the 12 existing structured cases pass as
  they did.
- **Tests.** Four structured cases (`seq-n-type-int`, `-int-typed`, `-real`, `-unbounded`;
  `skip_gnu`, no `--update`), `args::tests::n_type_follows_the_operands_and_not_the_format`
  (integers, a decimal, `-f`, `inf`, an `i64` overflow, hex and exponent spellings,
  `i64::MAX` and `i64::MAX+1`), `plan::tests::n_is_typed_as_the_rows_carry_it` (what
  `describe` publishes), and `run::tests::the_announced_type_and_the_rows_agree` — the
  property the change rests on: an announced `I64` means every row of the run is an `i64`, so
  the two halves cannot drift. `gvnix help seq --schema 3` cannot be run by a golden case, so
  the type it prints is asserted in the unit tests instead.
- USAGE.md §2 shows the type per argument vector, with its `help --schema` and `--sql`
  examples run against this build; NOTES.md "What a row carries" states the rule, and its
  open questions 5 and 6 ask the owner to complete spec card §4's sentence and confirm the
  one-type-per-column reading.
- Version 0.1.3 → 0.1.4 (Cargo.toml + the top CHANGELOG entry; `AppletMeta.version` is
  already `env!("CARGO_PKG_VERSION")`, so there is one place for the number).

## 0.1.3 — one byte at the end of a field asked for the field again (M3 follow-up 3)

A bug in the code 0.1.2 added, found by the review's measurement (`REVIEW.md`, "M3 round 2"
approved the `-w` and memory-exhausted work; this is the follow-up it left).

- **`ParsedFormat::try_render_with`'s suffix branch reserved the field twice.**
  `Vec::try_reserve_exact(n)` takes the **additional** capacity beyond `len()`, so
  `out.try_reserve_exact(out.len() + self.suffix.len())` asked a process already holding the
  field for a second copy of it. Measured on the merged 0.1.2 tip:
  `(ulimit -v 1500000; gvnix seq -f '%.600000000fX' 1 1 --sql "SELECT length(line)")` →
  `seq: memory exhausted`, status 1, although one 600 MB buffer fits; the prefix form
  `-f 'X%.600000000f'` → `600000003`, status 0. Now it asks for `self.suffix.len()` through a
  named helper (`numfmt::try_extend`) whose doc says which argument `try_reserve_exact` takes.
- **Every reservation the 0.1.2 round added, audited against that API** (the same question at
  each; all are correct, only the suffix was not):
  - `numfmt.rs` prefix branch — `s.try_reserve_exact(self.prefix.len() + out.len())` on a fresh
    `Vec::new()`: `len()` is 0, so the amount is the whole joined field. Correct.
  - `FloatFmt::try_render_with` — `out.try_reserve_exact(sign.len() + body.len() + pad)` on a
    fresh `Vec::new()`, the sign + digits + padding it is about to write. Correct.
  - `Body::try_into_vec` — `self.head.try_reserve_exact(self.zeros + self.tail.len())`: the
    buffer already holds the head, and the amount is exactly the zeros and the tail that follow.
    Correct — and this is the one that turns `-f '%.2147483646f'` into a report instead of an
    abort.
  - `run::spare(n)` — a fresh `Vec` holding `n` bytes to ask "can this process take another
    n?" and releasing it. Correct.
  - the suffix branch — asked for `len + suffix`. Wrong, and the only one.
- Test: `numfmt::tests::a_suffix_does_not_ask_for_the_field_twice` renders `%.100000f` and
  `%.100000fX` and requires the row's buffer capacity to stay under twice the field — 200005
  with the old line, 100003 with the fix — plus the joined text of both forms. No 600 MB
  allocation: the mistake is arithmetic, not size. 99 unit tests.
- Version: `Cargo.toml` 0.1.2 → 0.1.3, and `AppletMeta.version` is
  `env!("CARGO_PKG_VERSION")`. 0.1.2 had bumped the literal in `src/lib.rs` as well, which is
  how they stayed in step; one source is the rule now (`gvnix seq --version` and what
  `gvnix --gvnix-introspect` reports — which is what G11 reads — are the same string as the
  changelog's top entry).

## 0.1.2 — `-w`'s width, and a row that does not fit (M3 follow-up 2, api-0.27)

- **`-w` pads to the two ends of the sequence, not to the widest operand** (a bug inherited
  from uutils 0.12.0, found by the review's random differential). The copy in
  `src/upstream/seq.rs` took the largest of `first`, `increment` and `last`;
  GNU's `get_default_format` takes `MAX (first_width, last_width)` and lets the increment
  raise the precision only (coreutils 9.4 `src/seq.c:367` for the precision,
  `src/seq.c:373-383` for the widths). So `seq -w 1 124 11` printed `001` where the
  reference prints `01`, `seq -w 8 -1 0` padded every value to two columns, and
  `seq -w -4 18446744073709551616 5.` printed `-0000000000000000004` for a two-column run.
  The increment's *precision* still widens the field, which is what `seq -w 1 0.25 2` →
  `1.00 … 2.00` and `seq -w 9 0.5 10` → `09.0 09.5 10.0` depend on, and the three
  `.`-adjustment lines of `get_default_format` need no counterpart in our width model —
  `seq -w 1. 1 2` (a trailing point costs no column) and `seq -w -- -.5 1 .5` (a leading one
  gains the `0`) are matrix rows for exactly that. Marked `// gvnix:` at the line that
  changed, recorded as an adapted copy in `UPSTREAM.md` ("Upstream bugs found" 5, with the
  five rows and what each side prints), and pinned three times over: 15 rows of
  `tests/gnu-diff.yaml` read from the reference, `equal_width_widens_to_first_and_last_only`
  at the function, and `equal_width_pads_to_the_ends_not_to_the_step` through the whole
  stage. NOTES.md has a section on the rule ("`-w` pads to the two ends").
- **A row whose field cannot be allocated is reported, not aborted.** On the row route one
  value's `line` is built as a single buffer, and its size follows the format: `-f
  '%.2147483646f' 1 1 --sql "SELECT length(line)"` under `ulimit -v 1000000` died of an
  allocation failure — `Aborted (core dumped)`, status 134. The builder now asks before it
  takes: `Body`'s padding is a count until it is materialised, `Body::try_into_vec` /
  `FloatFmt::try_render_with` / `ParsedFormat::try_render_with` / `Render::try_value_with`
  each reserve what they are about to write, and `run::Fmt::row` also asks for the second
  copy the core's `Value` makes of the field before handing the row over (`run::spare`) —
  otherwise a field that fits but a row that does not still dies, in the core, where the
  applet cannot say anything. A refusal ends the sequence at that value, writes
  `seq: memory exhausted`, and exits 1. The text path is untouched: it streams a field's
  padding and never held the buffer. The reference's words for that command are
  `seq: write error: Cannot allocate memory` (glibc's `printf` failing, reported as a write
  error); ours are gnulib's `xalloc_die` for an allocation of its own, as asked for — same
  status, same empty stdout, and the wording difference is recorded in NOTES.md
  ("Known differences from GNU" 6) with the question attached, not resolved.
- **`Cargo.toml` and `AppletMeta::version` to 0.1.2** (the review's housekeeping point: the
  package said 0.1.0 while CHANGELOG had 0.1.1, so G11 reported the wrong version). `seq
  --version` prints `seq (gvnix 0.1.2)`; no golden or test pins that text.
- **NOTES.md**: "A row carries the printed text; the formatter only puts the rows apart"
  moved out of "Deliberate deviations (approved by Claude)" into its own section, "What a row
  carries" — it is spec card §4's definition and the implementation since 0.1.1, not a
  deviation. Nothing was added to the approved list.

## 0.1.1 — the row path (M3, api-0.27)

- **A row carries the text `seq` prints, and `n` is an integer when the operands are.** Spec
  card §4 says what the two fields of `coreutils.seq@1` are; M2 could not show that they were
  wrong, because nothing read seq's rows until the core grew `--sql` (api-0.21). A row held
  the *unformatted* number in `line` and always an `f64` in `n`, so main's CI was red on one
  case: `seq -f %.1f 1 3 --sql "WHERE line = '2.0'"` printed nothing, and
  `seq 3 --sql "SELECT n / 2"` answered `0.5, 1.0, 1.5` where an integer sequence asks for
  integer division. Now `run` formats the value once, when it emits the row — the field after
  `-f` and after `-w`, without the separator and without the final newline — keeping this
  run's `%a` state on the row path, and `n` is an `I64` when every operand is an integer
  (`Invocation::integer_operands`, the same test of the operands the integer fast path makes)
  and the value fits one; otherwise the nearest `f64`, which is what a fractional operand, an
  `inf` and the exact integers past `i64::MAX` of §7.1 are (`seq 1 0.5 2 --sql "SELECT n * 2"`
  answers `2.0, 3.0, 4.0` because `n` is a REAL there).
- **The formatter no longer formats.** `text::SeqText::row()` writes the separator before
  every row but the first and `footer()` the one newline: those are the two things a row
  cannot carry, and formatting the value again would build the same field twice and need a
  second `%a` state to keep in step. The round trip the first version read a row through —
  `Dec::to_compact_text`/`Num::to_compact_text` for the row's text and `text::value_of` +
  `numberparse::parse_value` to turn it back into a number at render time — has no caller
  left and is gone. `-w`'s zeros are now part of the row on the fast path (the digit buffer
  holds the printed field), and `Sink` in `run.rs` is what lets a unit test read rows: the
  core builds every `Output` (04 §2.2), so `run::tests::rows_of` drives the very loops `run`
  calls. NOTES.md "Deliberate deviations" has the reasoning and the cost.
- **Memory:** a row of `-f '%.00758580200f'` is one 758 MB `line`, which is the data a rows
  consumer asked for (GNU builds the same in one `printf` row). The text fast path (04 §9.1)
  is untouched and still streams a field's padding, so every consumer that only wants bytes —
  G9's `edge-huge` cases, `seq-bounded-mem` at 20 M values, `seq 10000000` at G10 — never
  builds one. All of those still pass; `seq-1` is unchanged.
- Tests: four structured cases with hand-written expectations (`seq-sql-w`, `seq-sql-int-n`,
  `seq-sql-float-n`, `seq-sql-sep`) and `a_row_carries_the_printed_text_and_the_number`,
  which reads the rows of an `-f`, a `-w`, an `-s`, an integer and a fractional invocation —
  `n`'s variant and `line`'s bytes — and requires a run's rows joined by its separator and
  ended by one newline to be the bytes the same invocation prints, on both paths. No recorded
  `expect:` block changed; `seq-sql-2` passes as written.
- Gates: G6 runs and passes (8 cases; the two `--emit jsonl`, the `--select` and the routing
  case stay skipped until M4). G4/G7 keep pinning the row path against the text path on every
  recorded case; G3 coverage 95.0%.
- Not a version bump: `AppletMeta.version` and the crate version stay 0.1.0 (no applet at this
  milestone has bumped one, and `seq --version` prints that string), so `## 0.1.0 — unreleased`
  below remains the merged M2 record and this entry is the changelog for the fix.

## 0.1.0 — unreleased

- First implementation (M2). Prints a numeric sequence matching GNU coreutils 9.4: one, two
  or three operands, integers, fixed decimals, `1e-2`/`1E+2` exponents and C99 hexadecimal
  floats (`0x1.8p3` = 12), `-f FORMAT` (`f`/`e`/`g`/`a` with flags, width and precision,
  round-half-even), `-s STRING` (any bytes, including empty and non-UTF-8), `-w` (leading
  zeros to the widest operand, signs and decimal points included). Values past any machine
  integer are exact (`seq 18446744073709551615 18446744073709551617`), and the output
  precision is the maximum precision the *operands* spell (`seq 1 0.5 2` → `1.0 1.5 2.0`) —
  both are why the numbers are exact decimals rather than floats.
- The value model is ours (`src/dec.rs`, `src/num.rs`, `src/numfmt.rs`): `bigdecimal`,
  `num-bigint` and `num-traits`, which upstream's `ExtendedBigDecimal` and `uucore::format`
  sit on, are not dependencies an applet may take (04 §1, spec card §11). Everything that is
  *algorithm* is upstream's, copied: the operand grammar and its accept/reject set (C99 hex,
  `inf`/`infinity`/`nan`, leading whitespace), the precision and width an operand text
  implies, the stop condition, the sequence loop, and the digit-incrementing integer fast
  path (`fast_inc`). Per item: `UPSTREAM.md`.
- GNU's `long double` limits are reproduced where they are consistent — `1e4933` and
  `1e5000` are `invalid floating point argument`, an exponent past `i64` is not, a decimal
  operand that lands on a nonzero subnormal (`1e-4932` … `1e-4950`) is, and a value at or
  below half the smallest subnormal is zero — and where reproducing them would mean rounding
  to binary they are recorded as known differences (NOTES.md): a `long double` cannot hold
  more than 64 bits of mantissa, and we count exactly. An operand spelled as plain digits is
  exempt from the range reports, as it is in GNU (coreutils' `integral_exact`): a 5000-digit
  integer is exact, however large. uutils 0.12.0 behaves as we do.
- Argument handling is in the applet (`src/args.rs::scan`) on top of the core's
  `getopt::OptTable`, because `seq`'s operands take hyphen values (`seq -5`): glibc's lone
  `-` is an operand, and coreutils' `is_negative_number` permutation (`-.5`, `-5`) is not
  expressible in a clap definition. Glued short options (`-f5`, `-s,`) are read in option
  position only — after `--` they are operands. Errors are GNU's text, GNU's exit code and
  GNU's order of checking (operand count → format → `-w` with `-f` → operands); a rejected
  format and glibc's `EOVERFLOW` for a field above `INT_MAX` are reported without the
  `Try 'seq --help'` line, so they go through the error port rather than as usage errors.
- `-w` ignores an infinite operand's spelling, as GNU does (`seq -w 1 inf` prints `1`, `2`…),
  which upstream does not — see UPSTREAM.md "Upstream bugs found" 1.
- Actions: one action, `seq.generate` (class `Read`, no resources — the applet opens
  nothing). Schema: `coreutils.seq@1` with `n` and `line` present for every argument vector
  (spec card §4), declared exactly as §4 says, `describe()` reports `output: Rows`, and
  `run()` emits one row per number: `n` its value, `line` that value's own text (`1.5`,
  `18446744073709551617`, `5.26e-446`) rather than a printed field, because a printed field
  of `seq` can be a billion characters and a row may not cost one. Everything GNU writes
  around the value — the separator, `-w`'s padding, a `-f` format, the terminator — is
  `text::SeqText`, the formatter this applet supplies for its schema (04 §9, api-0.9). The
  padding a precision or a width asks for is written in runs, never built (`numfmt`'s number
  renderers return the digits, a count of zeros, and the exponent). G6's structured cases
  are written and wait for M3: `--emit jsonl` is still not in the core.
- Tests: 53 golden text cases, 42 errors cases (option, operand, format and action/auth
  cases), 18 pipeline cases (early close, cancellation while the general and the fast path run,
  `bounded-mem` at 20 M values, pipefail both ways, panic isolation), the generated edge
  suite plus three hand-written deep-scale hex cases (89), the structured suite written but
  pending M3, a 179-vector GNU differential matrix, and 91 unit tests (93.2% line coverage). 73
  of the 78 upstream uutils tests are ported with their upstream names — five `#[rstest]`
  tables turned into loops, GNU's `‘…’` quoting, and the `-t` assertions dropped because GNU
  9.4 has no `--terminator`; the five that are not ported (the `-t` case, the
  SIGPIPE-ignored case, upstream's three diagnostic-snippet cases) are listed with reasons.
  600 s of fuzzing on two targets.
- Found while fuzzing, all fixed and pinned: `seq 0 0` became an endless fast-path sequence
  and then a `debug_assert` panic (a negative zero counted as "does not fit in a u64");
  `-f %554140541405414101101` panicked with add-with-overflow while reading the field width;
  and two runs later, formats whose answer is mostly padding — `-f '%A' 1 .3162e1666
  66667732e1666`, `-f '%.00758580200A' 4895`, `-f '%01483782086A' 17` — spent the fuzz
  budget or the memory limit. The hexadecimal digits of an integer now come from
  base-`2^64` limbs rather than a division per nibble, the digits past the end of a value's
  own expansion are filled rather than computed (`%a`, `%e`, `%f`; `%g` does not generate
  what it is going to strip, as glibc does), a `%a` field is built a nibble at a time
  instead of a bit at a time, and a row reaches the port in the pieces a format makes it
  from instead of being joined first. That last one, plus the same 1.4 GB row, also found a
  hole in the `api-0.8` test hook: its capped sink accepted a write larger than what was
  left of the cap, so the harness held the whole row (`crates/gvnix-applet-api/src/testing.rs`,
  docs/CHANGELOG.md under api-0.8). The same run's `-f '%A' 0 .0526e-444 4` is the third
  shape: rows thirty characters long, whose cost is locating the value's top bit fifteen
  hundred nibbles below the decimal point — quadratic, because the search restarted from the
  front of the array on every push and rebuilt the remainder as a `Dec` per nibble. The
  position is carried along now, only the value's significant digits are kept, and the
  generator works fifteen nibbles at a time (16 s → 0.9 s); it stayed quadratic in the
  operand's scale, which the next run reached: `-f '%A' 0 .2056e-4424 4`, four thousand
  places down, timed out. That one is closed at the shape rather than at the budget. The
  fractional digits come from the same base-`2^64` limbs the integer ones do; `10^scale` is
  folded once per scale and kept in a thread-local; the count of zero nibbles between the
  point and the value's first non-zero one is computed from the two bit lengths instead of
  walked, and paid as one shift; a digit is one shift plus four compare-and-subtracts. A
  row's cost follows the length of the operand, not the size of its exponent (2001 rows of
  that sequence: 1.19 s → 36 ms release, 6.2 s → 0.58 s debug; the finding itself reaches the
  harness output cap in 0.70 s where it took 24.5 s). NOTES.md "Found while fuzzing" 7 and
  The open question about the fuzz budget against an unbounded *value* is closed with it.
  A further find is not a bug: three bytes can ask for
  three trillion rows, which is what CONTRACT_REQUEST.md 2 asked the harness to bound
  (answered by `api-0.8`).
- Four wrong answers in the `%a`/`%A` conversion, found by sweeping it against the pinned
  GNU rather than by fuzzing: `%A` left the hexadecimal digits lower case; a dropped half
  rounded down because the hex path shared the decimal guard rule; a carry *inside* the kept
  digits was treated as a carry out of them, which moved the exponent; and the three bits
  under the guard bit were not sticky, so a dropped `0xc` of a nibble read as an exact tie
  and went to even — `%.0a` of 35 printed 32. The last one was worth 26 of the 364
  exactly-representable cases in the current sweep (ranges, not single values, at precisions
  0..20: a range is a hundred values for one invocation), and it hid because it only shows
  when a value's bit length is not a multiple of four. Each has a golden case and a unit
  assertion; what the sweep still reports on that class is four row counts at a sequence end,
  which is the `long double` difference of NOTES.md "Known differences from GNU" 1 and is
  recorded there (NOTES.md "The hexadecimal conversion").
- The same shape through a *hexadecimal* operand was still quadratic, and the fuzzer had not
  reached it: `%A 0x8p-16382 0x8p-16382 1` is ten characters of input whose value is
  5^16379/10^16379, and every row folded those eleven and a half thousand decimal digits into
  binary limbs again (`O(digits²)`), which is a 5 s timeout under the fuzz harness. One
  `HexCtx` per run now — owned by `SeqText`, so the row path and the text path step the same
  state — holding `10^scale`, the value's limbs and the step's limbs, which is what makes the
  next value a limb add. The scale lives in it rather than in the thread-local the previous
  fix introduced. A value continues the state either because the decimals say it is the
  previous one plus the step (`load`, the `O(len)` check, used by anything that is not the
  run's own loop) or because the caller is the run that made it by adding its increment
  (`advance`, which confirms the direction and steps the limbs); the blind path starts only
  after the step has been derived and then confirmed, and a value that turns around re-seeds.
  1 MiB of that sequence: 24.6 s → 1.96 s; 2000 rows: 3.08 s → 0.36 s; `%a`, `%.30A` and
  `-w` the same, and `-f '%g'` on those operands unchanged at 1.42 s, which is the floor of
  counting in exact decimals. Writing it found a fifth wrong answer: the step of a run was
  derived from a *signed* second value against an absolute first one, so a hexadecimal
  sequence stepping into the negatives grew instead of shrinking (`%a 0x8p-16382
  -0x8p-16382` printed `-0xcp-16381` for `-0x8p-16382`); no golden case or sweep case had a
  negative hexadecimal sequence in it. Pinned by the golden case
  `seq-hex-deepest-scale-step` (2000 rows, recorded from GNU), by
  `a_hex_sequence_of_the_deepest_operand_stays_linear`, and by
  `a_stepped_run_agrees_with_a_fresh_conversion`, which requires the stepped state and a fresh
  conversion per value to answer the same bytes (NOTES.md "Found while fuzzing" 8).
- The review of that found a fifth wrong answer, in the new state rather than in the
  conversion: a run whose absolute value falls and then rises, because it goes through zero,
  kept the direction its first two rows taught it and applied a step larger than the value it
  was applied to — `seq -f %a 1.3 -0.5 -1` printed `-0xc.cccccccccccccdp-4` (= `-0.8`) for
  `-0.2`, and a debug build exited 70 on the underflow guard. The trusted path is deleted:
  one entry point, and every value is asked of the decimals whether it is the previous one ±
  the step. The ask is a column check over the digits (`eq_sum`), four positions at a time,
  against least-significant-first digit forms the state holds and hands over with a swap; it
  costs one pass over the digits, which is what the sequence's own add costs. 1 MiB of
  `%A` over the deepest hexadecimal operand: 2.77 s, where the trusted path was 1.96 s and a
  `Dec` add plus a full comparison would have been 3.56 s — under the 3 s line, so no
  shortcut is taken and correctness no longer depends on who the caller is (NOTES.md 9).
  Pinned by `stepping_across_zero_never_changes_an_answer`, four dyadic and three
  stated-precision golden cases, 15 matrix rows, and `a_sequence_continues_the_state`, which
  counts how often a state re-folds: a check that silently failed every row prints correct
  bytes and costs the quadratic path, and that is how this was caught while writing it.
- G5's differential matrix (`tests/gnu-diff.yaml`) is the interface rather than a scaffold:
  179 argument vectors over one, two and three operands, negatives and `--`, decimals and
  mixed operand precision, `e`/`E` exponents, hexadecimal operands, integers past any machine
  word, `-w` (negatives, decimals, exponents, the `-w` with `-f` complaint), `-s` (empty, a
  comma, a multi-byte separator, a separator that looks negative, glued `-s,`), `-f` with
  every conversion (`f e g a A F E G`), the `-`/`+`/space/`#`/`0` flags, widths and
  precisions including the ones past `INT_MAX`, `%%` and text around the conversion, and the
  error forms — `stdin` is not an input of `seq`, so `operand: false` and one empty input,
  as `sleep` has it. Endless sequences are not rows (the harness compares bytes, and two
  30 s runs of an endless sequence differ by how much each happened to write); those stay in
  the golden suite, which runs them under a bounded head. Every row is inside what both sides
  do exactly: the matrix found one more edge of the `long double` boundary — GNU's exact
  integer path reaches ±(2^64-1) and no further, and `-w` puts a sequence through `printf` at
  any size, so `seq -w 18446744073709551615 18446744073709551617` prints GNU's rounded third
  value, twice — recorded as another example of the first known difference (NOTES.md).
- Performance (G10): `seq 10000000` ×1.1 of GNU's wall, `seq 0 0.1 100000` ×0.6, and the
  two cases the fuzzing found, `%.200000f` ×0.05 and `%.200000a` ×0.4 — the last two are in
  the bench list now, so the padding behaviour stays measured rather than asserted. Peak RSS
  3.3–3.5 MiB. `seq 10000000` was ×1.86 until the fast path stopped making one core call per
  number, and ×9.00 on the row model until the core grew the text fast path of 04 §9.1
  (api-0.11); the numbers and what each case measures are in NOTES.md.
