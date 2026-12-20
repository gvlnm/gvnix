# `seq` notes

## Known differences from GNU

1–4 are one root cause: GNU reads a non-integer operand as an x86-64 `long double`
(64-bit mantissa, exponents to ±16383) and then counts in that binary value, while we count
in exact decimals. `seq`'s *integer* path is exact in GNU too (`ext_bignum`), which is why
`seq 18446744073709551615 18446744073709551617` and every decimal operand printed at its
own precision match — the difference only shows where a `long double` cannot hold the digits.

1. **A value with more significant digits than a `long double` has, printed at full width.**

   ```
   seq -f '%.25f' 0.1 0.1 0.3   GNU: 0.1000000000000000000013553 …
                                   us:  0.1000000000000000000000000 …
   seq -f '%f' 1e300 1e300      GNU: 10000000000000000000089973240…  (the binary value)
                                   us:  10000000000000000000000000000…  (the decimal spelled)
   seq 1e4932 1e4932            same shape: GNU prints the rounded `long double`
   seq 0xFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF 0x100000000000000000000000000000000
                                GNU: 340282366920938463463374607431768211456  (one row)
                                   us: 340282366920938463463374607431768211455 and …456
   seq 0xa.a9p-30 1             GNU: 9.92804e-09 and 1 (the sum rounds to exactly 1)
                                   us: 9.92804e-09 only (the exact sum is past the bound)
   seq 0x1p-16000 1             same shape: GNU's second value is 1 because 3.3e-4817 + 1
                                   rounds to 1; ours is 1.000…001, past `last`
   seq 1e-4931 1, seq 1e-4900 1  and `-f %a 0x1p-16383 1`: the same, at any first value
                                   small enough to vanish against the increment
   seq -f '%.0a' 2.5 2.5 12     GNU: five rows, the last one its 12.5 printed as 12
     (and '-f %.0f' the same)      us: four (12.5 is past 12, exactly and always)
   seq -18446744073709551617 1  GNU: -18446744073709551616 and …615 (two rows)
        -18446744073709551615      us: -18446744073709551617, …616, …615 (three)
   seq -w 18446744073709551615  GNU: …615, …616, …616 — its third value, rounded, printed
        18446744073709551617      twice; us: …615, …616, …617
     GNU counts those two through a `long double`: its exact integer path reaches ±(2^64-1)
     and no further, so one past that in either direction is binary again — and `-w` puts a
     sequence through `printf` whatever its size. Both are what the G5 matrix found when it
     was rewritten; every row of that matrix stays inside what both sides do exactly.

   The `%.0a` case is the same difference at the other end of the sequence, and it is worth
   spelling out that GNU's *row count* comes out of `long double` arithmetic and moves with
   the format: those three operands print five rows at `%.0f` and `%.0a`, four at `%.1f`,
   `%.2f`, `%f`, `%g` and with no `-f` at all, and four again when `last` is spelled `12.4`
   instead of `12`. Ours is the exact-decimal answer for every format: a row whenever the
   exact value is ≤ `last`. Nothing in the two suites asks a sequence to end at a value that
   rounds into range, and the four sweep cases that hit it (`%.0a`/`%.0A` of `2.5 2.5 12` and
   of `0x1.8p-4 0x1p-4 0x1p1`) are the only known differences between the two sides on an
   exactly-representable operand.
   ```

   At the precisions `seq` derives from the operands (≤ 19 digits) and for any plain integer
   literal, both sides agree — checked for every row of `tests/gnu-diff.yaml`, which is
   therefore free of these cases (179 argument vectors, 179 identical on both sides). uutils 0.12.0 behaves as we do (it counts in
   `BigDecimal`), so this is a shared deviation from GNU rather than a new one; the exact
   decimal is also what spec card §7.1 asks for ("integers must be exact", "precision of the
   output equals the maximum precision of the operands"). The last two rows are the ones
   upstream's own tests disagree with GNU about: `test_hex_big_number` is ported with
   upstream's (exact) expectation, and `test_parse_valid_hexadecimal_float_format_issues`
   stays `#[ignore]`d as upstream has it.
2. **A subnormal hexadecimal value printed by `%a`.** glibc prints a value below the
   smallest normal unnormalized — its exponent pinned at the normal range's floor — so
   `-f '%a' 0x1p-16383 0x1p-16383` is `0x4p-16385` there and `0x8p-16386` here (the same
   number, normalized the way every other value is). Such values can only arrive from a
   hexadecimal operand: a decimal one in that band is an error, as it is in GNU (3).
3. **Closed at api-0.10: the `long double` subnormal band as an operand error.** GNU's
   decimal parser reports a value that lands on a *nonzero subnormal* as out of range, so
   `1e-4932`, `1e-4940`, `1e-4950` and `2e-4951` are `invalid floating point argument`,
   while `1e-4951` (which rounds to zero, half of the smallest subnormal and below) is
   zero and the next complaint is `invalid Zero increment value`. That is what
   `build()` does now, with the boundaries as the leading digits of `2^-16382` and
   `2^-16446`; a hexadecimal operand is not affected, because glibc reads those through a
   binary path that reports nothing (`0x1p-16383` prints, and `0x1p-16446` is zero).
   `long_double_range_matches_gnu` in `src/upstream/numberparse.rs` pins the whole band,
   and `seq-subnormal-band-operand` is recorded from GNU.
4. **An integral sequence whose last is below its first.** A plain-integer operand is exact
   whatever its size (the limits of 3 were never applied to those: coreutils' `integral_exact`
   path reads them as integers, which is why `seq 10^4933 10^4933` prints; pinned by
   `seq-integer-operand-past-ldbl-max`). GNU nevertheless *rejects* such an operand when
   the sequence is empty — `seq 10^5000 1` is `invalid floating point argument` there, and
   we print nothing and exit 0, as we do for `seq 5 1`. That is coreutils falling back to
   its float path when its integer count does not fit; matching it would mean reproducing
   which of its own counts fit, which no observable output depends on except that error.
5. **How a stopped reader is reported.** When `seq`'s own stdout has no reader left, the core
   finishes the stage with status 141 and no message (04 §9), whatever the inherited
   `SIGPIPE` disposition is — a Rust process starts with `SIGPIPE` ignored, so nothing dies
   of the signal. GNU dies of SIGPIPE in the ordinary case (which also gives 141) but prints
   `seq: write error: Broken pipe` and exits 1 when the caller ignored the signal, which is
   what upstream's `test_sigpipe_ignored_reports_write_error` asserts; that test is excluded
   and the ordinary case, `141`, is what `test_infinite_sequence` checks. Inside a gvnix
   pipeline a downstream that stops reading is not an error at all (`seq-early-close`,
   `seq-cancel`).

6. **The words for a row whose memory is not there.** On the row route a `-f` field is one
   buffer, and the reservation that asks for it answers in gnulib's words: `seq: memory
   exhausted`, exit 1, no further rows (`xalloc_die`, the message every coreutils tool gives
   for an allocation of its own that failed; `run::memory_exhausted`). Measured, the
   reference for that case says something else:

   ```
   ulimit -v 1000000; seq -f %.2147483646f 1 1
     GNU: seq: write error: Cannot allocate memory   exit 1
     us:  seq: memory exhausted                     exit 1
   ```

   the same at a 200 MB, 500 MB, 2 GB and 4 GB limit — because the allocation that fails
   there is glibc's `printf` buffer, and coreutils reports its failure through `write_error`
   with the errno. Same status, same empty stdout, different words, and the words are wrong
   in a specific way for us: nothing of ours failed to be *written*. Flagged here for review
   rather than resolved. The text route is not involved: it streams a field's padding, so it
   prints what GNU's `printf` cannot hold — which is the behaviour spec card §7 and 08 ask
   for and has always been the case here.

`--help` and `--version` print gvnix's text, not GNU's (as in `echo`, `basename`, `dirname`,
`sleep`): the option list, the usage line and the exit codes match GNU; the sentences and the
copyright block do not. G11 asks for the first, and no golden case in either suite pins the
second.

## `-w` pads to the two ends of the sequence, not to the widest operand

The width is `MAX (first, last)` as written, plus the point and the shared precision's digits;
the increment contributes **only** its precision. That is GNU's `get_default_format`
(coreutils 9.4 `src/seq.c:367` for `prec = MAX (first.precision, step.precision)`,
`src/seq.c:373-383` for the two widths, `MAX (first_width, last_width)` and the three
`.`-adjustment lines), and it is not what uutils 0.12.0 does — its padding block takes
`first.max(increment).max(last)` of `num_integral_digits`, so `seq -w 1 124 11` prints `001`
where the reference prints `01`. The copy in `src/upstream/seq.rs` follows GNU, marked
`// gvnix:` at the line that changed; `UPSTREAM.md` "Upstream bugs found" 5 has the five rows
the review measured and what each side prints.

Our width model is counts of the parsed operand, not the literal's text, which is worth
knowing before comparing it with `seq.c` line by line: `num_integral_digits` counts the sign
and the integer digits of the *value* (`-3` → 2, `-0.000e5` → 7, `1e4932` → 4933) and never
the point, and `equal_width_padding` adds `precision + 1` exactly when the shared precision is
non-zero. Those two rules give the same width as GNU's `first.width + (prec -
first.precision)` plus its `.`-adjustments for every case tried — `1.` costs no column
(`seq -w 1. 1 2` → `1 2`), `.5` gains the `0` GNU prints (`seq -w -- -.5 1 .5` → `-0.5
00.5`), a step of `0.0025` widens the *precision* to 4 and not the field (`1.0000 1.0025
1.0050`, 6 columns) — and both of the `.`-adjustment cases are matrix rows. Pinned by
`upstream::seq::tests::equal_width_widens_to_first_and_last_only` (the function, 16 operand
triples), `run::tests::equal_width_pads_to_the_ends_not_to_the_step` (whole runs, expected
bytes from the reference) and 15 rows of `tests/gnu-diff.yaml`.

## What a row carries

Spec card §4 is what a row of `coreutils.seq@1` holds, and this is that definition — not a
deviation, which is why it moved out of the list below. `run()` emits the rows of
`coreutils.seq@1` (04 §9), which is what api-0.9 asked for; the earlier `output: Bytes`
workaround and `CONTRACT_REQUEST.md` are gone. What a row carries is spec card §4's two
fields, and since api-0.21 something reads them — the core runs `--sql`/`--select` as a stage
after ours, and `seq -w 8 10 --sql "WHERE line = '09'"` is about `line` while
`seq 3 --sql "SELECT n / 2"` is about `n`'s *type*:

- `line` is the text GNU prints for that value — after `-f`, after `-w`, **without** the
  separator and **without** the final newline. Those two are what a row cannot carry, so
  `text::SeqText::row()` writes the separator before every row but the first and `footer()`
  the single newline; that is why `seq 4 --sql "WHERE n % 2 = 0"` prints `2,4` and not `2\n4`.
- `n` has **one type per run**, and that type is decided by one function:
  `Invocation::n_type`, which `run::Fmt` uses for every value and `plan::describe` uses for
  the schema it announces — so what a consumer is told and what it is handed cannot drift
  (0.1.4; before that, `describe()` said `F64` for every argument vector while `run()`
  emitted `I64` for the integer ones). `I64` requires two things: every operand spelled as an
  integer (`integer_operands`, the same test of the operands that the integer fast path
  makes) **and** both ends of the range inside an `i64`. The second is what spec card §4's
  sentence ("I64 when every operand is an integer") leaves out, and it is not a detail: an
  emitted value is never past LAST in the direction of the increment
  (`upstream::seq::done_printing` stops there), so FIRST and LAST bound every row, and three
  runs are `F64` for a reason that is not a decimal operand — an endless sequence
  (`seq 1 inf`, `seq 1 1 inf`), a range crossing `i64::MAX` (`seq 9223372036854775806
  9223372036854775808`), and the exact integers past `i64::MAX` that §7.1 requires
  (`seq 18446744073709551615 18446744073709551617`). The format is never one of the reasons:
  `-f`, `-w` and `-s` change `line` and not the number, which is why `fast_path` refuses
  `-f` and `n_type` does not.
- **What that changed in the rows** (it changed nothing in the text): the three runs above
  used to carry a mix — `I64` for the values that happened to fit, `F64` for the rest, under
  an announced `F64`. They now carry `F64` for every row. `line` is byte-identical and still
  holds the exact digits, which is where the exactness of §7.1 lives; a consumer that wants
  the number of a value past `i64::MAX` could not have had one in any case.

**A value is formatted once**, when it is emitted (`run::Fmt::row`, with the run's `HexCtx`):
the formatter does not format it again, which would build the same field twice and need a
second `%a` state to keep in step (04 §9.1). What that removes is the round trip the first
version depended on — the row's text was the value's own (`Dec::to_compact_text`) and
`text::value_of` re-read it into a number at render time through `numberparse::parse_value`;
all three are gone, and `-f`/`-w` no longer have to be applied twice or in two different
places. `run::Sink` is what makes the row path readable from a unit test: the core builds
every `Output` (04 §2.2), so a test reads the rows through the very loops `run` uses
(`run::tests::rows_of`), and `a_row_carries_the_printed_text_and_the_number` requires a row's
text joined by `-s` and ended by one newline to be the bytes the same invocation prints — on
both paths.

**The cost:** a row of `-f '%.00758580200f'` is 758 MB of `line`. That is the data a rows
consumer asked for — GNU builds the same thing in one `printf` row (08 §"Don't let memory
scale with a numeric argument" costs memory in proportion to the data, not to the number).
The text fast path (04 §9.1, api-0.11) is where nothing is ever built: it streams a field's
padding, and every consumer that only wants bytes goes through it — G9's `edge-huge` cases,
`seq-bounded-mem` at 20 M values, and `seq 10000000` at G10. A row is still an object, so it
is slower per number than the text route: the numbers are in "Timings" below, and
`Output::renders_text()` is the call that says which route a run takes.

**A row that does not fit is reported, not aborted.** The field is one buffer whose size is an
argument, and Rust's allocator does not fail — it aborts the process (`Aborted (core dumped)`,
status 134), which the review found at `-f %.2147483646f 1 1 --sql "SELECT length(line)"`
under `ulimit -v 1000000`. So the builder reserves: `Body`'s fill is a *count* until it is
asked for, `Body::try_into_vec` / `FloatFmt::try_render_with` /
`ParsedFormat::try_render_with` reserve the padding, the sign-and-width buffer and the
prefix/suffix join, and `Render::try_value_with` hands the answer up to `run::Fmt::row`. A
`no` ends the sequence and is reported through the error port — "Known differences from GNU"
6 records the words, and what the reference says instead.

One reservation is not quite the whole cost, and `run::spare` is the honest answer to that:
the value the core carries is a second buffer (`Value::Str`/`Value::Bytes` copy our field;
stable Rust cannot build an `Arc<str>` from a `Vec<u8>` without a copy), so `Fmt::row` asks
for the field *and* for the row's copy, and releases the second before handing over. Without
that, a format whose field fits but whose row does not would still die of an abort — in the
core this time, where the applet cannot say anything about it.

## Deliberate deviations (approved by Claude)

- **`-w` on an exponent literal pads the exact value, not the rounded one.** GNU prints a
  `long double` there, digits and all:

  ```
  seq -w 1e100 1e100     GNU: 0999999999999999999966935353220734261949…  (101 columns)
                          us:  1000000000000000000000000000000000000000…
  seq -w 1e4931 1e4931   GNU: 1000000000000000000006018949387963891323…  (4932 columns)
                          us:  1000000000000000000000000000000000000000…
  ```

  Which is item 1 of the differences above, at the widest setting `-w` reaches: the field is
  as long as the value, so every digit of the `long double` shows. `1e10` and smaller, and
  any literal that a `long double` holds exactly, agree (recorded for `1e10` in
  `tests/gnu-diff.yaml`). Approved with the same reasoning as item 1.
- **The option front end is in the applet** (`src/args.rs::scan`), using the core's
  `getopt::OptTable` for the lookups and for glibc's exact error wording. The core's own
  pass does nothing here because `seq`'s operands take hyphen values (`seq -5`), which makes
  its table lenient (04 §2, last bullet). Two rules are GNU's and could not be expressed in
  a clap definition: a lone `-` is an operand (glibc), and `-` followed by a digit or `-.`
  followed by a digit is permuted past the option loop (coreutils' `is_negative_number`) —
  which is what makes `seq -x` an invalid option while `seq -5` is a sequence. The glued
  short options upstream works around by rewriting argv (`split_short_args_with_value`) are
  read here instead, and only in option position, because after `--` `-f5` is an operand.
- **Two failure reports are not `UsageError`s.** A rejected `-f` and glibc's `EOVERFLOW` on
  a field width above `INT_MAX` are printed by GNU **without** the `Try 'seq --help'` line
  the core appends to every usage error, so they are reported from `run()` through the error
  port with exit 1, and no row is written. GNU's order is kept: operand count → format
  string → `-w` with `-f` → operands. That is why `seq -f '' x` blames the format and
  `seq -f '%.2147483648f' x` blames `x`.
- **No `-t/--terminator`.** uutils has it, GNU coreutils 9.4 does not (its `--help` lists
  only `-f`, `-s`, `-w`), and spec card §2/§3 scope this applet to GNU's options.

## Open questions for review

1. Should the sequence end of "Known differences from GNU" 1 (the first value rounding into
   range against the increment) be closed by modelling `long double` rounding in the
   arithmetic, or stay a documented difference? Closing it means rounding to binary, which is
   the whole thing the exact-decimal model avoids; the cases are 3 orders of magnitude below
   anything `seq` can print in a lifetime. The *operand* half of that band is closed — see
   "Known differences from GNU" 3, which was this question's other half and is answered.
2. `seq 1 inf | head -n 3` (spec card §7.7) is exercised by `seq-early-close`,
   `seq-cancel` and `seq-cancel-fast-path` in the pipeline suite. It used to be the case
   that nothing in-process could produce "the downstream closed": `Flow::Stop` in the middle
   of the fast path was only reachable through a real pipeline. `api-0.8` closed that gap
   from the fuzz side — `GVNIX_TEST_MAX_OUTPUT_BYTES` makes `testing::run`'s stdout sink
   answer `BrokenPipe` past the cap, so `Flow::Stop` arrives mid-sequence — but the cap is
   read once per process, which makes it a harness knob rather than something a unit test
   can toggle between cases. If a per-case version is wanted, the honest shape is an
   argument on `testing::run` (or a `run_capped`) rather than another environment read;
   left for review.
3. **Which words for a row that cannot be allocated** ("Known differences from GNU" 6). The
   prompt asked for gnulib's `xalloc_die` — `seq: memory exhausted`, exit 1 — and that is
   what the applet says. Measured, the reference for the same case says `seq: write error:
   Cannot allocate memory` at every `ulimit -v` tried, because the allocation that fails is
   glibc's `printf` buffer and coreutils reports it as a write error. Same status, same empty
   stdout. Which is wanted: the message a coreutils tool uses for *its own* failed allocation
   (ours is our own), or the message the reference actually prints for this command (which
   calls it a write error, and it is not one)?
4. **`run::spare` asks twice.** The row's `line` is one buffer and the core's `Value` holds a
   second copy of it, so `Fmt::row` reserves the field and then the copy, and releases the
   latter before handing over. That is what makes the reported case answer instead of aborting,
   and it is a workaround for a copy the applet cannot make fallible. The alternatives, in
   order of how much I would like one of them: a `Value` constructor that takes a `Vec<u8>`
   (the core could keep the buffer for the `Bytes` case at least — `Arc<[u8]>: From<Vec<u8>>`
   does not copy), an `Output::try_reserve_row(len)` the core offers before a row is built, or
   nothing, with the abort left in the core.
5. **Spec card §4's row for `n` is incomplete** (0.1.4). It says "I64 when every operand is
   an integer", which is not a type `run()` can honour for `seq 1 inf` (an endless run has no
   bound to check) or for the exact integers past `i64::MAX` §7.1 requires. The applet has
   added the second condition (both ends inside `i64`) and the card should say the same, in
   those words — the field *doc string* still quotes the card's sentence verbatim, and
   `schema::tests::schema_matches_the_spec_card` compares against it.
6. **One type per column, or the most exact type per row?** For a run whose range leaves
   `i64`, the rows used to be a mix (`I64` where it fits, `F64` past it) and are now all
   `F64`; for `seq 1 inf` the values are now `1.0, 2.0, …` where they used to be `1, 2, …`,
   while `line` is unchanged either way. The prompt asked for one function deciding both
   halves, which forces a choice; the type-stable column is what was taken, and
   `run::tests::the_announced_type_and_the_rows_agree` pins it. If the mixed reading is
   wanted instead, then "describe() must say what run() emits" has to be relaxed to "… must
   cover what run() emits", and the two halves can no longer be one function.

## Timings (for the record)

`cargo xtask bench seq` (release build with fat LTO, inside the GNU reference container,
hyperfine 3 warm-ups + 10 runs, `/usr/bin/time -f %M` for peak RSS; 2026-11-13, the run that
produced the `GATES.md` at this branch's tip — the 0.1.1 run of the same four rows is in
parentheses. None of the four takes the row path — hyperfine discards stdout, so
`renders_text()` is true and the text fast path runs, which is why 0.1.2 costs them
nothing):

| bench | GNU wall | us wall | ratio (max ×1.5) | GNU RSS | us RSS (limit 2× + 8 MiB) |
|---|---|---|---|---|---|
| `seq 10000000` | 43.36 ms | 48.59 ms | ×1.12 (×1.07 at 0.1.1) | 1792 KiB | 4352 KiB |
| `seq 0 0.1 100000` | 114.45 ms | 63.75 ms | ×0.56 (×0.54) | 1792 KiB | 4352 KiB |
| `seq -f '%.200000f' 1 1 20` | 22.61 ms | 1.01 ms | ×0.04 (×0.05) | 2304 KiB | 4352 KiB |
| `seq -f '%.200000a' 0x1.8 0x1.8 0x1p8` | 4.43 ms | 1.75 ms | ×0.39 (×0.40) | 2304 KiB | 4352 KiB |

The `seq-1` ratio moved from ×1.07 to ×1.12 with **our** wall time where it was (48.4 ms then,
48.59 ms now) and the reference measured 45.3 ms then, 43.36 ms now — which is the spread the
next paragraph describes, on the GNU side of the fraction this time.

What the rows measure, and the things that were changed because of them. The second is
the general path (one exact-decimal value and one `%.1f` per row) and we are comfortably
faster than GNU there, because GNU formats every value through a `long double` and a full
`printf`. The first is the integer fast path — 10 M rows, no formatting at all — and it was
**×1.86** (83.8 ms) on the first G10 run: not the digit arithmetic, but two
`Output::bytes` calls per row. Writing into a 32 KiB buffer and handing it over once brought
that to ×1.1–×1.4 — the spread between runs, on this machine, is a few tenths in the
ratio and both ends are within the threshold; the two absolute numbers in the table are
from the same run, which is the only comparison that means anything. A fixed 3 MiB against
GNU's 1.5–1.8 MiB is the gvnix process itself (the core's tables and buffers, not per-row
state): `seq 1` costs the same 3 MiB, and `seq-bounded-mem` (20 M values through a text
stage, growth ≤ 64 MiB) is the case that says the *streaming* is bounded.

The last two rows are not from the spec card; they are the shape G9's fuzzer found (§ 4 and
5 below) — a format precision past the end of the value's own digits, where the work is
padding and the row is megabytes. Before the changes they cost 7–40 s and 3–6 GiB per row
and the fuzz run called them a hang and an OOM; now they are the two largest margins in
this table. Measured outside the bench list, one row of `%.00758580200f`: us 0.6 s and
1.5 GiB, GNU 7.1 s and 1.45 GiB. One row of `%01483782086A` (a *width*, so the padding is
spaces and the value's own digits are six bytes): us 0.5 s and 1.45 GiB, GNU 1.0 s and
1.45 GiB.

## Found while fuzzing (G9)

1–3 are the first fuzz run's finds; 4–6 are the second one's (the run that follows the
G10 work, on a corpus kept between runs); 7 is the third run's, and it is reached only
because 6 made runs of that shape cheap enough to survive to an exponent four thousand
places down. 8 is not a fuzz find: the fuzzer has not reached it, and it is the shape
follow-up 4 measured, which is why it is recorded here alongside them rather than below.
9 is neither: it is the blocker a review of 8's fix found, three months of fuzzing away
from anything the fuzzer had reached. All are fixed, and each has a named regression case.
Recorded here because they are the reason those lines look defensive:

1. `seq 0 0` → the fast path counted `(last - first) / increment + 1`, `0 - 0` came back as
   a negative zero, `Dec::to_u64` read the sign as "does not fit", and the count saturated
   at `u64::MAX`; the digit buffer then grew past its headroom and `fast_inc_one`'s
   `debug_assert` panicked. Fixed in `dec.rs` (any zero converts to `Some(0)`); pinned by
   the golden case `seq-zero-to-zero`, the `fast_count` cases in `upstream/seq.rs`, and the
   fast-vs-general loop in `run.rs`.
2. `-f %554140541405414101101` → "attempt to add with overflow" in the format parser:
   `width.saturating_mul(10) + digit`. Saturating both counters is what GNU needs anyway —
   past `INT_MAX` the answer is glibc's `EOVERFLOW` write error, and past any machine
   integer it is whatever follows the digits (`ends in %`, `unknown %d directive`). Pinned by
   `seq-err-format-huge-width-{ends-in-percent,unknown-directive,and-precision}`.
3. Not a bug: three ASCII bytes can ask `seq` for three trillion rows, so the fuzz target
   hit libFuzzer's 5 s budget with 1.2 GiB resident (`seq 3333333333305`). That is
   CONTRACT_REQUEST.md 2, answered by `api-0.8` (`GVNIX_TEST_MAX_OUTPUT_BYTES`, which
   `xtask fuzz` sets to 1 MiB): the harness sink answers `BrokenPipe` past the cap, which is
   the shape a downstream that stopped reading already has, so the loop runs a few thousand
   rows and finishes.
4. `-f '%A' 1 .3162e1666 66667732e1666` → a 5 s timeout. Not the number of rows (the cap
   lets a few hundred through) but the *cost of one row*: the hexadecimal digits of an
   integer were pulled out by dividing its decimal digits by 16 once per nibble, which is a
   full pass over the digits for every nibble — quadratic. `1e1666` needs 5545 nibbles.
   `hex_nibbles` now folds the decimal digits into base-`2^64` limbs (Horner, nineteen
   digits at a time) and reads the nibbles off them: 21 s → 0.42 s for that input, and the
   digits of `2^128`, which needs three limbs, are pinned against GNU by the golden cases
   `seq-f-a-across-limbs` and `seq-f-a-past-128-bits`, and against a bit-level oracle by
   `hex_digits_span_more_than_one_limb`.
5. `-f '%.00758580200A' 4895` → a 5 s timeout, and the same shape one mutation later,
   `-f '%01483782086A' 17`, as an out-of-memory (4.3 GiB against the 4 GiB limit). Both ask
   for one row of hundreds of millions of *padding* characters, and three things made that
   cost more than it needed to: the kept field of a `%a` was one entry per **bit** (four
   times the answer); past the end of the value's own digits the padding was computed one
   digit at a time, for `%a`, `%e` and `%f` alike (`%g` paid for digits it then stripped);
   and a format's prefix and suffix were joined to the number, needing a second copy of it.
   Padding is now filled and a row reaches the port in the three pieces it is made of. That
   row: 39 s and 5.9 GiB → 0.7 s and 1.5 GiB, where the same request through GNU costs
   7.1 s and 1.45 GiB. Two things came out of the same find that are not ours to fix:
   `glibc`'s `%g` does not generate digits it is going to strip, so neither do we now
   (`%.758580200g` is 0.01 s against GNU's 4.1 s, byte for byte the same answer), and the
   `api-0.8` sink *accepted* a write larger than the cap it was honouring — 1.4 GB of it —
   which is why the second input looked like an OOM of ours; it takes only what is left of
   the cap now (docs/CHANGELOG.md, api-0.8). The two new G10 rows
   (`seq-f-huge-{decimal,hex}-precision`) are the measurement that keeps this honest.
6. `-f '%A' 0 .0526e-444 4` → a 5 s timeout, and the same family again. Here the rows are
   short (`0x8.0…p-1003`, thirty characters), so the output cap lets tens of thousands of
   them through; the cost is that none of them can be written until the value's top bit has
   been located fifteen hundred nibbles below the decimal point. Three things made that hunt
   quadratic: the loop looked for the first non-zero nibble from the front of the array on
   every push; each nibble rebuilt the remainder as a fresh zero-padded `Dec`; and one
   nibble per multiply is the same pass over the digits fifteen times over. The position is
   carried along the loop now, only the value's significant digits are kept, and the
   generator works a block of fifteen nibbles at a time like `hex_nibbles` does. 16 s →
   0.9 s for that input. What was left is what 7 finished: a block still costs one full
   pass over the operand's decimal digits, so the cost of a row grew with the operand's
   *scale* rather than with its length — a shape the fuzzer asks for in seven bytes.

7. `-f '%A' 0 .2056e-4424 4` → a 5 s timeout, three orders of magnitude further down the
   same hole as 6. The rows are still thirty characters, so the output cap lets tens of
   thousands of them through, and not one of them can be written before the value's top bit
   has been found: 3674 nibbles below the hexadecimal point for this operand. 6 removed the
   quadratic scan for that position and made the digits come fifteen at a time, but fifteen
   digits still cost one pass over the operand's decimal digits, so a row was quadratic in
   the *scale* of the value — an operand `seq` spells in seven bytes, and nothing about the
   length of the answer explains the cost. It is the question the run before left open,
   and of the three ways out listed there the second is the one taken.

   The fractional digits now come out the way the integer ones do. `limbs_of` (the fold
   `hex_nibbles` already had) is shared: the numerator becomes base-`2^64` limbs, and so
   does `10^scale` — once per scale rather than once per row, kept in a thread-local
   (`den_for`), because every value of one sequence shares the operands' scale, which is
   what the exact-decimal model guarantees; a different scale simply rebuilds it. The number
   of zero nibbles between the point and the value's first non-zero one is *counted* from
   the two bit lengths (`first_nibble`: the lengths give it within one nibble, and two
   comparisons of the numbers themselves make it exact) and paid for as one shift; each
   following nibble is one shift of the remainder plus a compare-and-subtract against
   `den<<0…3`, since the quotient of one step is below 16. The scale still costs what a
   number that long costs to touch, but it no longer multiplies the work of every digit.

   Measured, 2001 rows of `-f '%A'` at scale 4428 (`seq 0 .2056e-4424 4.112e-4422`): 1.19 s
   → 36 ms in a release build, 6.2 s → 0.58 s in a debug one. The raw finding — an endless
   sequence — now reaches the fuzz harness's 1 MiB output cap in 0.70 s of a release build,
   where it took 24.5 s after 6 and a 5 s timeout in the fuzz run itself. Pinned by the
   golden case `seq-hex-fraction-deep-scale` (recorded from GNU, which agrees byte for byte
   at `%.13A`; the default `%A` parts way in the last nibble from the fourth row on, which
   is "Known differences from GNU" 1), by `a_deep_scale_does_not_make_a_row_expensive` for
   the hang, and by `the_first_non_zero_nibble_is_counted_exactly`, which checks that count
   against its definition in `Dec`'s decimal arithmetic instead of against a table.

   It is deliberately *not* a G10 row, unlike find 5's two shapes: those won against GNU
   (×0.05, ×0.3) because the work there was padding. This one is 36 ms against GNU's 1.5 ms
   — ×24 — because 1.5 ms is what a `long double` costs, and paying it in exact decimals is
   the model ("Known differences from GNU" 1). G9's 5 s per input and the two tests above
   are the guards; a G10 row would only invite loosening a threshold.

8. `-f '%A' 0x8p-16382 0x8p-16382 1` → a 5 s timeout under the fuzz harness (1 MiB cap),
   and 3.08 s for the first 2000 rows. Not found by the fuzzer: the input is ten characters,
   and 7 had just made the shape cheap enough that nothing about it looked wrong any more.
   7 removed the quadratic *scan*; it left the quadratic *conversion* behind. Every row called
   `limbs_of` on the value's fraction — eleven and a half thousand decimal digits folded into
   base-`2^64` limbs by a hundred-odd multiply-and-add passes, `O(digits²)` — and
   `first_nibble`/`shl_new` copied those arrays a few more times. The cost grew with the
   length of the value, which the model does make a row pay once; paying it per row is what
   8 removes.

   One `HexCtx` per run, owned by `SeqText` — the same object the text route and the row
   route share through 04 §9.1, which is why both paths step the same state. It holds the
   run's `10^scale`, the value's integer part and fraction as limbs, and the step's limbs:
   values of one sequence are `N_i / 10^s` with `s` fixed (`Dec`'s scale drops when it
   normalizes, so `0x8p-16382, 0x10p-16382, …` has scales 16379, 16378, … and the state
   keeps the maximum and reads the smaller ones against it), so the next value is a limb add,
   `O(limbs)`. `10^scale` and its shifts live there, not in the thread-local `den_for` that
   7 introduced. Comparisons of a shifted value against the denominator (`cmp_shl`,
   `shifted_at`) read both arrays where they are; nothing copies one.

   Whether a value continues the state is decided in two ways, and which one runs depends on
   who vouches for the sequence. `load` decides from the decimals — the `O(len)` compare the
   suggested shape asked for, and the same cost the sequence's own arithmetic already pays —
   and re-seeds on anything else. `advance` is called by the run's loop, which *made* the
   value by adding its increment: the number model is exact decimals end to end (there is no
   machine float in a `seq` run, and `Num` has no float case), so the value does differ by
   that step, and only the direction is checked. The blind path starts after the exact one
   has seeded the state, derived the step and then *confirmed* it, and any value that stops
   going the way the run was going re-seeds. (That split is what 9 removed.)

   Measured on a release `gvnix-dev`, `-f '%A' 0x8p-16382 0x8p-16382 1 | head -c 1048576`
   (≈70 000 rows): **24.6 s → 1.96 s**. The same pipeline through `head -n 2000`:
   **3.08 s → 0.36 s**; through `head -c 100000`: **5.65 s → 0.51 s**; `%a` and `%.30A`
   the same shape: 1.97 s and 0.82 s; `-f '%A' 0x1p-8000 …`: 0.72 s → 0.98 s per 1 MiB. A
   debug build over 2000 rows: 3.4 s (was 15 s), which is the bound
   `a_hex_sequence_of_the_deepest_operand_stays_linear` carries. `-f '%g'` on the same
   operands is unchanged at 1.42 s per 1 MiB and 0.30 s per 2000 rows — that is the floor of
   the exact-decimal model, one `Dec` add of eleven and a half thousand digits per row
   (19 µs), and `%A` now adds 9 µs to it (28 µs/row), all of it linear in the value. The
   library path, measured over 2000 rows: stepping the state 2.9 µs/row where the full fold
   is 312 µs/row.

   Pinned by the golden case `seq-hex-deepest-scale-step` (2000 rows recorded from GNU, byte
   for byte, `max_ms` as a hang guard) and by `a_hex_sequence_of_the_deepest_operand_stays_linear`
   through `SeqText`; `a_stepped_run_agrees_with_a_fresh_conversion` renders seven sequences of
   both signs through one state and through a fresh conversion per value and requires the same
   bytes, which is what found the sign bug described at the end of "The hexadecimal conversion,
   checked against GNU", and `a_caller_that_jumps_re_seeds` covers a caller that is not a
   sequence. Writing the state made the row path (`-w`, where the value is re-read from the
   row's own text) step the same limbs; the two paths are compared by G4 and G7 as before.

9. `-f '%a' 1.3 -0.5 -1` → `-0xc.cccccccccccccdp-4`, which is `-0.8`, for the row whose
   value is `-0.2`; and in a debug build, exit 70 on `sub_one needs v > 0`. Not a fuzz find
   and not a sweep find: the fourth wrong answer of 8's own doing, found in the review of it.

   8 decided whether a value continues the state in two ways. `load` asked the decimals;
   `advance`, called by the run's own loop, only asked which *direction* the absolute value
   was moving in, on the argument that the loop had just made the value by adding its
   increment and is not going to contradict itself. A run that goes through zero keeps
   falling in signed terms while its absolute value falls, reaches zero, and then *rises* in
   absolute terms — but `rising` is learned from the first two rows and the blind path never
   re-derived it, so past the crossing the state was still "falling" and subtracted a step
   larger than the value it was applied to. `-0.2 - 0.5` came out as an absolute `-0.8`; the
   release path printed it, the debug path hit the underflow guard.

   The shortcut is gone rather than repaired: `advance`, `from_run` and `trusted` are
   deleted, `load` is the only entry point, and every value is asked of the decimals whether
   it is the previous one ± the step, with the step's size compared against the previous
   value's so a crossing cannot read as a run that keeps falling. Nothing about correctness
   depends on who the caller is, which is the property 8's two entry points gave up.

   The ask is `eq_sum`: `a == |b| + |c|` read as decimal columns, the same statement
   `a.cmp_abs(&b.add(c)) == Equal` makes without building the sum. The three digit strings
   are put in least-significant-first form in buffers the state keeps (`digits_at`), and the
   state *holds* `prev_digits`/`step_digits` that way, so a row that continues it costs one
   pass over its digits and one `mem::swap`, with no allocation and no copy of the previous
   value. The walk is four columns at a time, which is the part that decides the cost: one
   division per four digits rather than two per digit.

   Follow-up 5 allowed a shortcut back if the checked path cost more than 3 s per 1 MiB. It
   does not, with this shape of check, so none was taken. Measured on a release `gvnix-dev`,
   `-f '%A' 0x8p-16382 0x8p-16382 1 | head -c 1048576` (≈70 000 rows):

   | shape | wall |
   |---|---|
   | before 8 at all (fold every value from its digits) | 24.6 s |
   | 8 as pushed, with the trusted path | 1.96 s |
   | checked with a `Dec` add and a full comparison | 3.56 s |
   | checked, per-digit columns | 2.93 s |
   | checked, four columns at a time, buffers held (this) | **2.77 s** |

   `head -n 2000` of the same sequence: 0.36 s. `%a` 2.77 s, `%.30A` 1.09 s,
   `-f '%A' 0x1p-8000 …` 1.41 s, `-f '%g'` on the same operands 1.42 s (unchanged: the
   floor of the model, one `Dec` add of eleven and a half thousand digits per row), and the
   deep-scale decimal sequence of finding 7 is still 0.02 s for 2001 rows. The extra 12 µs a
   row pays over 8's blind path is the price of not asking who called.

   Pinned by: `stepping_across_zero_never_changes_an_answer` (the three runs in this finding
   and eight other crossings, against a fresh conversion per value), the golden cases
   `seq-a-crossing-inexact-3`, `seq-A-crossing-inexact-3`, `seq-a-crossing-inexact-scales`
   (a stated precision, so the bytes are GNU's: the `long double` difference this applet is
   allowed at full width is narrower than the error a misapplied step makes) and
   `seq-a-crossing-zero`, `seq-A-crossing-zero-int`, `seq-a-crossing-hex-step`,
   `seq-a-crossing-scales` (dyadic operands, byte-identical to GNU by construction), 15
   gnu-diff rows (the matrix is 194 cases now), and
   `a_sequence_continues_the_state`. That last one is not about the answer: it counts how
   many times a state re-folds, because a check that silently failed every row would print
   correct bytes and cost the quadratic path — writing this finding did exactly that, 17.7 s
   per 1 MiB instead of 2.8 s, and no value test noticed.

   Worth recording which of those pins carry weight: run against b5a42a8, the *dyadic*
   crossings pass there too (the state re-seeded correctly at those), and the units test, the
   three stated-precision golden cases and the matrix rows do not. The sweep written for this
   (crossing ranges at mixed scales, past 2^64, at deep scales: 1170 checks) reports 12
   different against b5a42a8 and 0 here. It checks dyadic cases byte for byte against GNU,
   and everything else against a bound — the decoded answer must be within half a unit in the
   last place of a 64-bit significand at that magnitude — because at full width the last
   digit is allowed to differ from GNU's and the *value* is not.

## The hexadecimal conversion, checked against GNU

Checking the digit path against the pinned GNU has turned up five wrong answers that the
fuzzer did not hit. Each is pinned by a named unit table and golden cases, and the sweep
that finds them is worth describing because it is the shape that works: cases written as
*ranges* rather than as single values, run through both sides once and compared per case —
one invocation covers a hundred values. The run after fuzz find 7 (2026-11-07) is 364 cases
whose operands are exactly representable (integer ranges, dyadic decimals, hexadecimal
operands; precisions 0..20; `%a` and `%A`) plus 53 whose operands are not. The second set
differs only in the documented way ("Known differences from GNU" 1). In the first set, 26
cases differed before item 4 below and 4 differ after it; those four are row counts at a
sequence end, which is item 1 of the same list, and they are recorded there.

- **`%A` left the digits lower case.** Only `0X` and the `P` were capitalised, so
  `-f '%A' 0x1.8p-4 1 0x1p-2` printed `0XcP-7` where GNU prints `0XCP-7`. Golden case
  `seq-f-A-capital-digits`.
- **A dropped half did not round up.** The hex path called `rounds_up`, whose guard is a
  decimal *digit* (it tests `guard > 5 || guard == 5 && …`) and was handed `2 * half`, a
  bit — so the answer was always "round down", i.e. truncation: `%.2a` of `0x1.5555` came
  out `0xa.aap-3` instead of GNU's `0xa.abp-3`. There is a separate `rounds_up_bit` now.
  Golden case `seq-f-a-rounds-in-binary`.
- **Any carry inside the kept digits was taken for a carry out of them,** which shortened
  the field and moved the exponent four over: `%.0a` of `0x1.75` printed `0x1p+1` (= 2)
  instead of `0xcp-3` (= 1.5). The field is only reshaped when the carry runs past its
  front. Golden case `seq-f-a-carry-inside-the-field`.
- **The three bits under the guard bit were not sticky.** A `%a` field ends at a *bit*, not
  at a nibble — the glibc shape puts the value's top bit at bit 3 of the first nibble, and
  the field is shifted by whatever it takes to do that. So at `%.0a` of 35 (`0x2.3`) the
  guard *nibble* is `0xc`: a half and three bits more of it. Reading only its top bit made
  that an exact tie, and ties go to even, so 35 printed `0x8p+2` (32) where GNU prints
  `0x9p+2` (36); the same for 43, for 1029 at `%.1a`, and for `0x1.ffffp0`. `sticky` now
  takes `guard & 0x7` as well as the nibbles after it. Unit table
  `the_bits_under_the_guard_bit_are_sticky`; golden cases
  `seq-f-a-rounds-under-the-guard-bit`, `-wide` and `-hex`. It was worth 26 of the 364
  exactly-representable cases in the sweep above, and it hid for so long because it only
  shows when the value's bit length is not a multiple of four: single values picked for a
  test are usually `0x1.8p-4`-shaped, and a *range* of integers is not.

- **A run's step was derived from a signed value against an absolute one.** This one came
  from writing `HexCtx`, not from the sweep: the state is absolute-valued (the sign of the
  rendered value comes from the value being rendered), and the step learned from the first
  two rows was `d - prev` with `d` signed. A sequence stepping into the negatives therefore
  grew instead of shrinking — `%a 0x8p-16382 -0x8p-16382` printed `-0xcp-16381` for the
  value `-0x8p-16382`. The derivation reads absolute values now. Neither the golden suites
  nor the sweep had a *negative* hexadecimal sequence in it;
  `a_stepped_run_agrees_with_a_fresh_conversion` has seven.

A sixth wrong answer came from reviewing that state rather than from the sweep: it printed a
value from the wrong side of a zero crossing, and is finding 9 above. The sweep for *that* is
a different shape again — sequences that cross zero, at mixed scales and past 2^64 — because
the bug is in what happens between rows, not in one row's digits.

The sweep was run again after `HexCtx` was written (364 exactly-representable cases, 53 band
cases): the transcript is byte for byte what it was before, and the 4 and 14 differences
against GNU are the same row-count-at-a-sequence-end cases recorded above, not new ones. That
claim is not carried by the sweep alone — G4 and G7 run every golden case on the row path and
the text path, which is where one state shared between the two could have gone wrong.
