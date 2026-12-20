# `tr` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/tr` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69`
(tag 0.12.0; `vendor/uutils-coreutils/src/uu/tr` — `tr.rs` 206 lines, `operation.rs` 901,
`simd.rs` 108, `diagnostics.rs` 96, `unicode_table.rs` 15).
Behaviour reference: GNU coreutils 9.4 (`docs/applets/tr.md` header), run in the pinned
container with the harness environment (`LC_ALL=C.UTF-8`). Every sentence below that says
"the reference …" was measured with `cargo xtask gnu-run tr -- …`; the sentences about
upstream are read from the pinned source and its test file.

Two things about this applet decide the shape of the reuse, and everything else follows
from them:

* **`nom` is not a dependency an applet may use** (04 §1, and spec card §11 says "none
  beyond `gvnix-applet-api` and its re-exports"). Upstream's set parser is a nom grammar, so
  the grammar had to be written out by hand. What is *kept* is the grammar itself: the same
  alternatives, in the same order, accepting and rejecting the same text.
* **Set validation and the translation table are the reference's, not upstream's.** Upstream
  expands both sets into `Vec<u8>` and re-derives the rules from the expansions; the
  reference (tr.c) walks the parsed construct list with `get_next` and never materializes
  anything. The two disagree in eleven places — Claude's review of `fbd3a11` counted five of
  them, and the exhaustive runs found the other two plus two more — so `upstream::sets`
  ports `validate` (tr.c:1438-1498), `get_next` (tr.c:1011-1128), `skip_construct`
  (tr.c:990-993), `validate_case_classes` (tr.c:1162-1220), `get_spec_stats`
  (tr.c:1236-1309), `string2_extend` (tr.c:1364-1408), `homogeneous_spec_list`
  (tr.c:1413-1427), `set_initialize` (tr.c:1663-1676) and the table build
  (tr.c:1811-1877). The port keeps the reference's laziness too: a construct stays a
  construct, so a `[c*n]` with a count of 2⁶⁴−2 costs one number, not that many bytes
  (08 §2) — see "The walk". What is kept from upstream unchanged is the grammar, the class
  names, `BadSequence` and the shape of its messages, and the translator structs.

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `mod options` (COMPLEMENT, DELETE, SQUEEZE, TRUNCATE_SET1, SETS) | `src/uu/tr/src/tr.rs` | verbatim | the ids and long names are what `--help`, glibc's abbreviation handling and our option table hang off; `HELP`/`VERSION` are ours because upstream takes them from clap |
| `uu_app()` → `args::command()` | same file | **adapted** | Kept: every in-scope option with its short and long name, `visible_short_alias('C')` (GNU documents `-C`), `infer_long_args(true)`, `trailing_var_arg(true)`, the `sets` positional with `value_parser!(OsString)`, and the option *order* — which is also GNU's `long_options` order, so the core's ambiguity messages list them as glibc does. Changed, each marked `gvnix:` in the source: no uucore, so `translate!()`/`crate_version!()`/`format_usage!()` become literal English text (G11 asks for the option list, not GNU's bytes); `overrides_with` per flag becomes `args_override_self(true)`, which also covers a flag repeated inside a cluster (`-ss`, `-scsc`); `num_args(1..)` becomes an optional `Append` positional, because the operand count is GNU's message with a "Try …" line and not clap's; `--help`/`--version` are declared as long-only flags with the ids `help`/`version` and clap's automatic ones are disabled, because GNU's tr has no `-h`/`-V` (`tr -h` → `invalid option -- 'h'`, measured) and 04 §2 is explicit about that pattern; `trailing_var_arg(true)` is set on the positional as well as the command, which is what the core's option table reads as GNU's `+cdst` optstring (`basename` does the same). |
| `uumain()` | same file | **not copied**, split across `args::parse`, `upstream::sets::solve_set_characters`, `upstream::operation::Operation::new`, `run::run` | everything in `uumain` after the checks is I/O the stage owns: `stdin()`/`stdout()` → the ports, `show!`/`UResult` → `RunError`, the exit code → `Status`. The *shape* and order are kept, including `translating = !delete_flag && sets.len() > 1` and `-t` applying only when translating. |
| operand checks (`missing operand`, `missing operand after`, `extra operand`, the two-set rules) | same file | **adapted** → `args::parse` | structure verbatim; wording is the reference's, which differs in two of the five messages and in how an operand is quoted — see "Deviation from upstream: error wording". |
| `enum Class`, `enum Sequence` | `src/uu/tr/src/operation.rs` | **kept in meaning**, adapted in form: `Class::is_member` is the reference's `is_char_class_member` table (tr.c:366-410) written as Rust, and `Sequence` gained `EquivClass` (tr.c's `RE_EQUIV_CLASS`) because `validate` refuses an equivalence class in SET2 (tr.c:1455-1458) | the grammar and the class names are upstream's; the *kinds* a set is made of are the reference's, and `validate` has to tell them apart |
| `Sequence::flatten`, `Sequence::solve_set_characters` | same file | **not used**: replaced by a port of the reference's `get_spec_stats` + `validate` (tr.c:1236, tr.c:1438) | the two disagree in eleven rules, five of them found by Claude's review; see "The five validation rules" below. `SequenceError`'s `set`/`span` are dropped as before: they exist to point a caret at the offending text, which gvnix does not draw (the reference doesn't either). |
| `get_next` / `skip_construct` / `validate_case_classes` / `get_spec_stats` / `get_s1_spec_stats` / `get_s2_spec_stats` / `string2_extend` / `homogeneous_spec_list` / `validate` / `set_initialize` / the table build in `main` | — (GNU coreutils 9.4 `src/tr.c`, not upstream) | **ported from the reference**: `Cursor` (get_next + skip_construct), `spec_stats`, `s1_stats`, `s2_stats`, `case_classes_match`, `extend_set2`, `homogeneous`, `validate`, `membership`, `translation_table` | upstream has no counterpart for any of them. Each line of the port cites its tr.c lines; this is the part of `tr` whose behaviour is visible in the exit code and the output bytes, so it is the part that had to be the reference's. |
| `Sequence::parse_set` + `parse_char_range` / `parse_char_star` / `parse_char_repeat` / `parse_class` / `parse_char_equal` / `parse_backslash_or_char` / `single_char` | same file | **fresh code following upstream's grammar** (nom is not an allowed dependency) | each parser function mirrors one nom combinator, including the order alternatives are tried in — which is observable: `[a-*]` is a `[`-character followed by the range `a-*`, hence "range-endpoints of 'a-*' …", in upstream and in the reference alike; `[b* 3]` counts *is* accepted by the reference (see below), `[b*\9]` is not a repeat construct at all. Every rule is pinned by `upstream::sets::tests` and by the ported upstream tests. |
| `parse_octal`, `parse_octal_with_warning`, `parse_octal_up_to_three_digits*`, `parse_octal_two_digits` | same file | **not used**: replaced by the API's `EscapeDecoder::tr` | 04 §4 lists it as the shared escape decoder for `tr` SET operands, and it implements GNU's octal rules — including stopping at `\400` and warning, which is what `expand()` does — so one pass over the operand is enough. Upstream needs two variants because its nom alternatives are tried per construct, and it warns only where one of them runs. |
| `enum BadSequence` + its `Display` | same file | **adapted**: payloads carry bytes, `message()` returns the reference's text | arguments are bytes (04 §8); a class name or repeat count from a non-UTF-8 operand must be quoted the way the reference quotes it. Six of the thirteen messages differ from upstream's — see the wording table. |
| `range_endpoint_to_string` | same file | **corrected to the reference's `make_printable_char`** (tr.c:558-572) | the reference prints a printable endpoint as the character itself, with no escaping: `tr '\\-[a]' x` → `range-endpoints of '\-['`, `tr "a-\'" x` → `'a-''` (measured). Upstream runs it through `escape_default`, which doubles the backslash and escapes the quote; fuzz.py caught that. A non-printable endpoint is an octal escape in both. |
| `diagnostics.rs` (the caret report) | `src/uu/tr/src/diagnostics.rs` | **not used** | a uutils extension: GNU prints the plain message. Upstream's own `test_plain_message_when_stderr_is_a_pipe` is what we always print, and that test is ported. |
| `unicode_table.rs` | same | **verbatim**, minus the five constants nothing uses (`BEL`, `BS`, `LF`, `VT`, `CR` are referenced only through `SPACES`/`BLANK`) | the class membership tables are upstream's, and the ported `check_regression_class_space`/`_blank` tests prove they are the reference's too. |
| `trait SymbolTranslator`, `ChainedSymbolTranslator`, `set_to_bitmap`, `DeleteOperation`, `TranslateOperation`, `SqueezeOperation` | `operation.rs` | **verbatim** for the trait, the chain, and the squeeze/delete state; `DeleteOperation::new` and `SqueezeOperation::new` build their `[bool;256]` with the port of `set_initialize` (tr.c:1663-1676), and `TranslateOperation::new` is the port of the reference's table build (tr.c:1811-1877) | the pairing walk is not a zip — see "The five validation rules", point 4 — so upstream's `TranslateOperation::new` cannot give the reference's table. `SqueezeOperation`'s `previous` byte stays per-stream, which is what makes `-s` correct across chunk boundaries. |
| `impl ChunkProcessor for DeleteOperation / TranslateOperation` (`process_chunk`) | same file | **adapted** | Same idea — the two table-only shapes process a whole chunk at once. Without `bytecount` (not an allowed dependency) there is no `find_single_change` special case: a delete is `extend(filter)`, a translation is `extend_from_slice` + one table pass, and an identity table is a straight copy. G10 measures it (see GATES.md). |
| `simd.rs`: `find_single_change`, `process_single_char_replace`, `process_single_delete`, `process_input`, `write_output` | `src/uu/tr/src/simd.rs` | **not used** | `bytecount` is not an allowed dependency; `process_input`/`write_output` are the read/flush loop the stage already owns (with `Flow::Stop` and the core's write-error reporting instead of `exit(13)` on Windows). Kept as a note in case G10 ever needs the single-character fast path. |
| `translate_input`, `flush_output` | `operation.rs` | **not copied**, re-expressed in `run::run` / `run::pump` | `BufRead` over stdin → `Input::chunks()`; the 32 KiB buffer → the stage's chunk; `map_err_context("read error")` → `RunError::Other("read error: …")`, which is the reference's text (`tr: read error: Is a directory`, exit 1); a closed downstream → `Ok(Status::OK)`, not a write error. |
| `uumain`'s `is_stdin_directory` pre-check | `tr.rs` | **not used** | an optimization over the same report: reading a directory fails with EISDIR and `run` turns that into the reference's message, which the ported `test_invalid_input` asserts. |
| `parse_str` / `main`'s two calls to it | `tr.rs` (`uumain` parses SET1 and SET2 inside `solve_set_characters`) | **the reference's order**, kept in `run::run`: per operand, warnings (`set_warnings` = `unquote`) then constructs (`parse_set` = `build_spec_list`), stopping at the first error; both operands, then `validate` | the reference parses SET1 completely and then SET2, and only then validates (tr.c:1764-1776, tr.c:1346-1349). Upstream's phase order is the same in this one respect, but its trailing-backslash warning is raised before any parsing and for SET1 only, and its escape warnings come from inside its parser, so which warnings an aborted run prints differs; measured rows `tr-order-*` |
| (no `-A`) | — | **fresh, from the reference**: a hidden short flag `A` in `args::command()`, read and discarded | upstream has no `-A`. The reference's short option string is `"+AcCdst"` (tr.c:1695) and its case is "Undocumented option, for compatibility with AIX" (tr.c:1699-1703), which only sets its locale to "C". Accepted here everywhere `-c`/`-d`/`-s`/`-t` are, absent from `--help`, `--A` still unrecognized; the one visible difference (the quote style of later messages) is approved deviation 5 in NOTES.md |
| `uumain`'s trailing-backslash check (the `trailing_backslashes % 2` count over `sets.first()`) | `tr.rs` | **replaced** by a warning pass over *both* operands through `EscapeDecoder::tr` | the reference warns once per operand that ends in an unescaped backslash: `tr 'a\' 'b\'` prints the warning twice (`cargo xtask gnu-run tr`), and upstream checks only the first set. The parity of consecutive backslashes comes out of the decoder for free (`a\\` is one literal backslash and warns never). |
| `tests/by-util/test_tr.rs` (168 tests) | `tests/by-util/` | **162 ported, 6 excluded** | `applets/tr/tests/uutils.rs`, same names. `cargo xtask uutils-tests tr`: 168 upstream tests, 162 ported, 6 excluded, 0 unaccounted. Where upstream asserts what uutils does rather than what the reference does, the port keeps the name and takes the reference's expectation, with the measurement in a comment above it; those are the rows of the two tables below. |

## The walk, and why it costs nothing for a count

The reference never builds a set. `build_spec_list` turns an operand into a list of
constructs, and every rule and the translation itself walks that list with `get_next` one
character at a time (`tr.c:1011-1128`), with `skip_construct` (tr.c:990-993) to drop the
rest of a construct. `upstream::sets::Cursor` is that pair, over the same `Sequence` list
upstream's parser produces; `membership` is `set_initialize`, and `translation_table` is
tr.c:1811-1877. Nothing in the applet holds a set as a byte vector: the lengths the rules
compare are sums of construct lengths (`Sequence::len`), which is what `get_spec_stats`
computes (tr.c:1246-1293).

Two places would walk character by character and are the only ones where a count could cost
time: pairing a run and checking whether a set holds one character. `Cursor::constant_run`
answers "how much further does this construct repeat the same character", and a pair of
constant runs is stepped over at once (`same_pair_run`), which is exactly equivalent because
the table entry written at each of those positions is the same one. `homogeneous` uses the
same jump. So `tr 'ab' '[x*18446744073709551614]'` answers at once, and so does
`tr '[a*18446744073709551614]' x`, for which the reference is still walking its own list
after the 30 s timeout of `xtask gnu-run` (exit 124). 08 §2 allows doing better than a
reference that spends time in proportion to a number, as long as the bytes match — which is
what the `[a*100000000] xy` → `ybc` and `[a*13]b pq` → `qq` rows of `tests/gnu-diff.yaml`
pin at sizes the reference does reach, and what
`upstream::sets::tests::a_huge_repeat_stays_a_number` and
`a_cursor_walks_the_reference_get_next_walk` pin for the walk itself.

## The five validation rules (Claude's review of `fbd3a11`)

The review compared every SET1/SET2 pair of one or two tokens from
`{a, b-d, [:upper:], [:lower:], [:alpha:], [:digit:], [x*], [x*3], [=a=], \n, ''}` under
eight flag sets: 99456 cases, 11954 wrong. All five points are the reference's rules that
this applet did not have, and **all five are upstream's behaviour too** — checked against
the pinned source at `vendor/uutils-coreutils/src/uu/tr` (dc1efd89), which is what the
"Upstream" column below says. The port now takes every rule from tr.c with its line numbers;
the exhaustive run gives 0 differ (see `NOTES.md`).

| # | The reference | Upstream at dc1efd8 | Pinned by |
|---|---|---|---|
| 1. `[=c=]` in SET2 when translating → `[=c=] expressions may not appear in string2 when translating` (tr.c:1455-1458), checked before the restricted-class rule and before `validate_case_classes` | **absent**: `parse_char_equal` maps `[=c=]` to `Self::Char`, the fact that it was an equivalence class is dropped, and no rule looks at it. So upstream translates `tr 'ab' '[=a=]'` to `aaa`. | golden `tr-err-equiv-in-set2`, `-empty-set1`, `-complement`, `-before-restricted-class`, `-complement-lower-star`; matrix rows `ab [=a=]`, `[:alpha:] [:alpha:][=a=]`, `-c a-f [=a=]`; `upstream::sets::tests::an_equivalence_class_in_set2_needs_no_translating` |
| 2. `[c*]` in SET2 when *not* translating → `the [c*] construct may appear in string2 only when translating` (tr.c:1489-1496) | **absent**: there is no not-translating branch; `tr -ds b '[x*]'` pads SET2 to SET1 and answers `ac`. | golden `tr-err-star-in-set2-not-translating`, `-after-text`, `-two-stars-before-branch`; matrix rows `-ds b [x*]`, `-ds b a[x*]`, `-ds b [x*][y*]`, `-ds b [=a=]` (allowed: that branch says nothing else); `…::a_star_in_set2_needs_translating` |
| 3. `validate_case_classes` (tr.c:1162-1220) is a **walk**: it pairs the two sets character by character, fails only when SET2 *starts* a case class where SET1 does not start one, returns at once for `-c` or a SET2 with no class, stops when **either** set runs out, and discounts each case conversion from the two lengths (tr.c:1207-1209) | **a different rule**: for each `Class` in set2 it compares the *expanded byte offsets* of the constructs (`set2_part_len == set1_part_len`), never walks, never discounts, and runs under `-c`/`-d` as well. So upstream refuses `tr '' '[x*3][:lower:]'` and accepts `tr '[:alpha:]' '[:lower:][x*3]'` — the opposite of the reference. | golden `tr-err-misaligned-alpha-upper`, `-alpha-lower`, `-digit-upper`, `tr-err-case-pair-length-end`, `tr-walk-empty-set1`, `tr-walk-set1-ends-first`, `tr-walk-truncate-set2-class`; matrix rows for each; `upstream::sets::tests::case_classes_are_matched_by_walking_both_sets`, `a_case_pair_discounts_both_lengths` |
| 4. The table build (tr.c:1836-1877) calls `skip_construct` on **both** sets after any pair whose SET2 side is a case class (tr.c:1870-1875), so a same-case pair (`[:lower:]` over `[:lower:]`) maps only the class's **first** character and the rest keeps what an earlier construct gave it | **a plain zip**: `set1.into_iter().zip(set2.into_iter().chain(repeat(last)))` maps every character of the class, so upstream gives `abc…xyz` where the reference gives `axxxxx…` | golden `tr-case-pair-alpha-lower`, `-lower-lower`, `-range-then-class`, `-counted-star`, `-then-squeeze`, `-upper-upper`; matrix rows for each (also under `-t` and `-s`); `upstream::sets::tests::a_case_pair_maps_only_the_classs_first_character` |
| 5. A count is `uintmax_t` up to `REPEAT_COUNT_MAXIMUM` = 2⁶⁴−2 (tr.c:46, 64, 802), and a set's total length is checked while it is built: `too many characters in set` (tr.c:1300-1305) | **no bound and no check**: the count goes through `str::parse::<usize>`/`from_str_radix(_, 8)`, so 2⁶⁴−1 parses (the reference refuses it), and the two solved sets are collected into `Vec<u8>`, which tries to allocate the whole expansion — `tr -d '[a*9223372036854775807][b*9223372036854775807][c*9]'` is an OOM, not an error | golden `tr-err-set-too-long`, `-set1`, `-delete`, `tr-repeat-count-uintmax`, `tr-repeat-count-set-length-bound`, edge `tr-huge-repeat-set1-length-bound`; matrix rows for each; `upstream::sets::tests::a_set_may_describe_at_most_2_pow_64_2_characters`, `repeat_counts_are_read_the_way_gnu_reads_them` |

Two more differences the exhaustive and random runs found, both in the same family, are
fixed here for the same reason:

| # | The reference | Upstream at dc1efd8 | Pinned by |
|---|---|---|---|
| 6. A class is walked in **ascending byte order**: `for (i = 0; i < N_CHARS; i++) if (is_char_class_member (…))` (tr.c:1069-1071, tr.c:1262-1265). For `[:graph:]` and `[:print:]` that starts at `!` and at the space. | `flatten()` expands `[:graph:]`/`[:print:]` as digits, upper, lower, then the punctuation runs, so a short SET2 reaches different characters: `tr '[:print:]' 'ABCD'` maps the space to `A` in the reference and `0` to `A` in upstream. | golden `tr-class-order-graph`, `tr-class-order-print`, `tr-class-order-truncate-print`; matrix rows; `upstream::sets::tests::every_class_is_its_ascii_members_in_ascending_order` |
| 7. A **printable** range endpoint is printed as itself, with no escaping (`make_printable_char`, tr.c:558-572): `tr '\\-[a]' x` says `'\-[',` `tr "a-\'" x` says `'a-''.` | `range_endpoint_to_string` runs it through `escape_default`, which doubles the backslash and escapes the quote — the difference fuzz.py caught. | golden `tr-err-backwards-range-backslash-endpoint`, `-octal-endpoint`; matrix rows; `upstream::sets::tests::backwards_ranges_are_named_as_gnu_names_them` |

None of these are upstream *bugs* in the sense of the last section: upstream implements a
different, simpler model of the same interface. They are recorded because `tr`'s
specification is the reference's program, and because a reader of the vendored source will
otherwise expect the code here to match `operation.rs`.

## The four causes rnd_sets.py found (Claude's review of `153fda0`)

The second review drew 0-4 tokens per SET from a 40-token list — every class, reversed
ranges, `[c*0]`, octal counts, and the malformed pieces `[:`, `[=`, `[a*`, `a-`, a trailing
`\`, `[:foo:]`, `[=ab=]` — under 13 flag sets, with all 256 bytes as input: 148 differences
in 3 × 6000 cases, from four causes. Each row says what the reference does, what upstream
does, and what pins the fix here.

| # | The reference | Upstream at dc1efd8 | Pinned by |
|---|---|---|---|
| 1. **Parse before validate.** `parse_str` for SET1, then for SET2, then `validate` (tr.c:1764-1776); so every parse error in either operand is reported before validate's first rule, `the [c*] repeat construct may not appear in string1` (tr.c:1441-1443). `tr '[x*]' '[:foo:]'` names the class. | the same phase order (it parses both sets before `solve_set_characters` checks them), but with its own message set and its own warnings — see the next row | golden `tr-order-star1-*` (5 cases), `tr-order-usage-before-set-parse`; matrix rows for each; `run::tests::every_parse_error_comes_before_the_validation_rules` |
| 2. **An unreached operand is never unquoted.** SET1's warnings come first, and SET2's only if SET1 parsed: `tr '[:foo:]' 'a\'` prints the class error and nothing else; `tr 'a\' '[:foo:]'` prints the warning and then the class error. | raises its trailing-backslash warning for **SET1 only**, before any parsing, and takes its other warnings from inside the parser — so `tr 'x' 'a\'` warns never, and an error in SET1 does not stop SET2's parse | golden `tr-order-warnings-*` (4 cases); matrix rows; `run::tests::an_unreached_set2_produces_no_warnings` |
| 3. **A message quotes `make_printable_str` of the unquoted bytes** (tr.c:582-635): `\` → one backslash, `\a \b \f \n \r \t \v` → the two-character escape, other `isprint` → itself, else `\%03o`. The class name (tr.c:900-903) and the repeat count (tr.c:805-810) then go through `quote`; the equivalence operand (tr.c:918-922) does not. `tr '[:\101[:space:]' x` → ‘A[:space’; `tr '[=\\\\=]' x` → `\\:`. | `BadSequence`'s payloads are the **raw** operand text in a `String`, printed between ASCII apostrophes with no printable rendering at all — `'[\101[:space'`, and non-UTF-8 names cannot be represented | golden `tr-msg-class-name-*` (5) and `tr-msg-equiv-operand-*` (4); matrix rows for each; `upstream::sets::tests::a_class_name_is_an_error_but_not_a_valid_one`, `equivalence_classes_name_one_character`, `repeat_counts_are_read_the_way_gnu_reads_them` |
| 4. **`-A` exists** (tr.c:1695, 1699-1703) and changes only the reference's locale. | no `-A` at all: `tr -A a-c x-z` is `unexpected argument '-A'` | golden `tr-A-*` (4 data rows) and `tr-err-A-*` (2); matrix rows `-A a-c x-z`, `-cA a z`, `-A`, `-A -A -ds a z`; `args::tests::the_undocumented_a_flag_is_accepted_and_changes_nothing`, `run::tests::the_a_flag_changes_nothing_in_the_data` |

Point 5 of that review — the `tr.c:N` citations — is not a behavioural difference and is
listed in NOTES.md ("How the SET language was exhaustively checked") instead.

## Deviation from upstream: error wording

The message *conditions* are upstream's; the *text* is the reference's. Each row was
measured with `cargo xtask gnu-run tr`; the right-hand column is what our `tr` prints, and
each is pinned by a test (the case named in the last column).

| Condition | Upstream (`locales/en-US.ftl` / `Display`) | The reference (and we) | Pinned by |
|---|---|---|---|
| bad character class name | `invalid character class 'foo'` | `invalid character class ‘foo’` (its `quote()`) | `tr_error_invalid_char_class`, `upstream::sets::tests::a_class_name_is_an_error_but_not_a_valid_one`, matrix row `[:alpah:]` |
| bad repeat count | `invalid repeat count '08' in [c*n] construct` | `invalid repeat count ‘08’ in [c*n] construct` | `tr_translate_overlap_repeat`, `test_non_digit_repeat`, matrix rows |
| operand count errors | `extra operand '-d'` (uutils' `Quotable::quote` is shell-escape) | `extra operand ‘-d’`, `missing operand after ‘a-z’` (its `quoteaf`/`quote`) | `test_delete_late`, `test_complement_multi_middle/_late`, `args::tests::the_operand_checks_are_gnu_words`, matrix rows |
| `-ds` with one set | `Two strings must be given when deleting and squeezing.` | `Two strings must be given when both deleting and squeezing repeats.` | `test_delete_and_squeeze_one_set`, matrix row `-ds a-z` |
| `[:upper:]`/`[:lower:]` in SET2 with no match in SET1 | `when translating, every 'upper'/'lower' in set2 must be matched by a 'upper'/'lower' in the same position in set1` | `misaligned [:upper:] and/or [:lower:] construct` | `upstream::sets::tests::upper_and_lower_in_set2_must_line_up_with_set1`, golden `tr-misaligned-classes`, matrix rows |
| a class other than upper/lower in SET2 | `when translating, the only character classes that may appear in set2 are 'upper' and 'lower'` (one line, `set2`) | `when translating, the only character classes that may appear in`⏎`string2 are 'upper' and 'lower'` (its own line break, `string2`) | `upstream::sets::tests::set2_may_only_use_upper_and_lower_when_translating`, golden `tr-class-all-mappings`-adjacent cases, matrix rows |
| `[=ab=]` | `ab: equivalence class operand must be a single character` built with `String::from_utf8_lossy` of the bytes | the same, but non-ASCII bytes are shown as octal escapes: `[=é=]` → `\303\251:` (its `quotearg_colon`) | `equivalence_classes_name_one_character` (unit), matrix row `[=ab=]` |
| the ambiguous octal warning | `the ambiguous octal escape \400 is being interpreted as the 2-byte sequence \040, 0` on one line | the same words across two lines, the second starting with a tab | `test_multibyte_octal_sequence`, `test_octal_warning_still_fires_after_a_bad_sequence`, golden `tr-octal-ambiguous` |
| the three rules upstream does not have at all | — (no message: upstream has no `[=c=]`-in-SET2 rule, no not-translating branch, and no length bound; it translates, pads, or allocates instead) | `[=c=] expressions may not appear in string2 when translating`, `the [c*] construct may appear in string2 only when translating`, `too many characters in set` — the reference's words, copied out of tr.c:1455-1458, tr.c:1489-1496 and tr.c:1300-1304 | the golden and matrix rows named in "The five validation rules" |
| everything else (`missing character class name '[::]'`, `missing equivalence class character '[==]'`, `the [c*] repeat construct may not appear in string1`, `only one [c*] repeat construct may appear in string2`, `when not truncating set1, string2 must be non-empty`, `range-endpoints of 'z-a' are in reverse collating sequence order`, `when translating with string1 longer than string2,`⏎`the latter string must not end with a character class`, `when translating with complemented character classes,`⏎`string2 must map all characters in the domain to one`, `read error: …`, `warning: an unescaped backslash at end of string is not portable`, `Only one string may be given when deleting without squeezing repeats.`) | — | identical to upstream's text | ported tests and matrix rows |

## Deviation from upstream: which rule runs

Each of these was found by comparing our output with the reference, and each is pinned by a
matrix row (so by `cargo xtask gnu-diff tr`) as well as a unit test. The five of Claude's
review are in the table above; these are the rest.

| Rule | Upstream | The reference (and we) | Evidence |
|---|---|---|---|
| the `[:upper:]`/`[:lower:]` correspondence | runs always | runs **only when translating and not complementing** | `tr -ds 'a' '[:upper:]'` → `Z9` with no error (upstream says "misaligned"); `tr -c 'x[:lower:]' '[:upper:]'` → the *length* message; `tr -c '\0-\377' '[:upper:]'` (an empty complement) succeeds. A `-c` set has lost its class structure by then. |
| "string1 longer than string2" vs "complemented character classes" | the complemented-classes check first | the **length** rule first | `tr -c '[:digit:]' '[:lower:]'` → "when translating with string1 longer than string2…"; upstream reaches the complemented-classes message. Both messages are otherwise theirs verbatim. |
| the count of `[c*n]` | `str::parse::<usize>` / `usize::from_str_radix(_, 8)` on the whole text | the reference's `xstrtoumax` (tr.c:799): **leading white space and a `+` are accepted**, the base is picked by the **first byte** of the text (`[b* 010]` is ten, `[b*010]` is eight), a `-` is refused, and the value is bounded by `REPEAT_COUNT_MAXIMUM` = 2⁶⁴−2 (tr.c:802) | `tr a '[b* 3]'` → pads by 3 (upstream: `invalid repeat count ' 3'`); `'[b*+3]'` likewise; `'[b*08]'` is an error in both, `'[b* 08]'` is eight in the reference and an error upstream; `'[b*9223372036854775808]'` and `'[b*18446744073709551614]'` are counts here, `'[b*18446744073709551615]'` is not (upstream accepts that one). |
| a set's total length | unchecked; both sets are collected into `Vec<u8>` | `get_spec_stats` rejects a length above 2⁶⁴−2 with `too many characters in set` (tr.c:1300-1305), as it builds it | matrix `-d '[a*9e18][b*9e18][c*9]'`, `'ab' '[x*18446744073709551614]yz'`, `'[a*18446744073709551614][b*5]' x`; golden `tr-err-set-too-long*` |
| the case-class correspondence | expanded-byte offsets, always | the reference's walk, only when translating and not complementing (tr.c:1174, tr.c:1188) | the two rows of the table above, and the `tr -ds 'a' '[:upper:]'` / `-c 'x[:lower:]' '[:upper:]'` matrix rows |
| materializing a set | `Vec<u8>` per set, in proportion to every `[c*n]` count | never (see "The walk") | the 1e8/9e18 rows above; also why the fuzz budget is not a problem for a generated `[a*100000000]`. |
| `warning: invalid utf8 sequence` | printed when an operand contains an invalid byte | the reference prints no such warning (only the octal one) | `cargo xtask gnu-run tr -- -d '\501\377'`; ported in `test_octal_escape_ambiguous_followed_by_non_utf8`. |

## Is `tr` about bytes or characters?

Spec card §7.2 says bytes, and the pinned reference agrees — in its own `LC_ALL=C.UTF-8`,
which is the environment the harness gives both sides. The probes that decide it, all in
`cargo xtask gnu-run tr`:

* `printf 'ab' \| tr 'ab' 'é'` → `Ã©`, not `éé`: SET2's multibyte character contributes its
  **bytes** to the pairing, so `a`→`\303`, `b`→`\251`.
* `printf 'a\303\251' \| tr '\303\251' 'x'` (SET1 = `é`) → `ax`: both bytes of the
  character map to `x` individually; there is no character-level input scan.
* `printf '\303\251\303\251' \| tr -s '\303\251'` → unchanged: squeeze is per byte, as
  upstream's `SqueezeOperation` is.
* `tr '[á*2]' y` is not a repeat construct at all (the `[*]` form needs one byte before the
  `*`), in upstream and in the reference alike.

So the byte model is kept, and the `utf8-multibyte`/`invalid-utf8` corpus items are in the
G5 matrix (141 rows × 8 inputs = 1128 cases, all identical).

## Excluded upstream tests

| Test | Reason |
|---|---|
| `test_snippet_points_at_the_misspelled_class` | uutils' caret report (`feature = "feat_diagnostics"` in their own suite): it asserts a `╭─[ tr:1:5 ]` snippet, a `Help:` line and the echoed argument list. GNU prints the plain message, and so do we — which is what the ported `test_plain_message_when_stderr_is_a_pipe` checks. |
| `test_snippet_points_at_the_backwards_range` | same: the caret span and the `did you mean 'b-y'?` label are uutils' extensions |
| `test_snippet_points_at_the_repeat_count` | same |
| `test_snippet_underlines_the_whole_set_when_the_set_is_at_fault` | same |
| `test_snippet_points_into_the_second_set` | same |
| `test_snippet_ignores_the_program_name_as_a_set` | same |

`cargo xtask uutils-tests tr`: 168 upstream tests, 162 ported, 6 excluded, 0 unaccounted.

## Upstream bugs found

None of these are in our copy; each is stated with the reference's answer so Claude can
report them upstream.

1. **A `[c*]` star of NUL is dropped.** `operation.rs` replaces the stars with
   `Self::CharStar(0) => None` before padding SET2, which reads "the character NUL" as
   "zero repetitions". Reference: `printf 'abc' \| tr 'abc' '[\0*]'` → three NUL bytes;
   upstream reports `when not truncating set1, string2 must be non-empty`. We keep the star
   (`upstream::sets::tests::a_star_of_nul_pads_with_nul_bytes`, golden case
   `tr-repeat-nul-star`, matrix row `abc [\0*]`).
2. **The unescaped-backslash warning is checked for the first set only.** `uumain` runs its
   trailing-backslash test on `sets.first()`. Reference: `tr 'a\' 'b\'` warns **twice**. We
   run the check over each operand (`run::run`, unit test `escape_warnings_come_from_either_set`).
3. **Two set-language rules run in conditions the reference does not use** — the
   `[:upper:]`/`[:lower:]` correspondence under `-c`/`-d`, and the order of the length rule
   against the complemented-classes rule. Table above.
4. **`[b* 3]` is rejected.** Their count goes through `str::parse`, which rejects leading
   white space and `+`; the reference reads it as `strtoumax` would and pads by 3.
5. **A `[c*n]` count costs that many bytes.** `solve_set_characters` collects both solved
   sets into `Vec<u8>`, so `tr 'ab' '[x*9223372036854775807]'` (which the reference answers
   immediately) would try to allocate 9 EB here; under the fuzz RSS limits it is an abort.
6. **Three of their own tests assert bytes the reference does not print**, and are ported
   with the reference's expectation instead: `test_squeeze_complement` /
   `test_squeeze_complement_multi` (`-sc 'a-z'` on `aaBBcDcc` → `aaBcDcc`, not `aaBcDc`;
   only runs of a character *in* the complemented set are squeezed) and
   `tr_squeeze_complement_alnum_to_newline_bsd` / `_posix` (the final `.` of the input is a
   member of the complemented set, so it becomes the mapped `\n`: the output ends `dog\n`,
   not `dog.\n`). `test_unescaped_backslash_warning_false_positive` is ported as written
   (the reference agrees) and `test_interpret_backslash_at_eol_literally` likewise.
