# `tr` notes — behaviour decisions and their evidence

Behaviour reference: GNU coreutils 9.4 `tr`, in the pinned container (`gvnix-gnu-ref`,
`tr (GNU coreutils) 9.4`, glibc 2.39, `LC_ALL=C.UTF-8` — the same environment the gates
give both sides). Every "the reference does X" below was measured with
`cargo xtask gnu-run tr -- …`; the whole command surface is pinned by
`tests/gnu-diff.yaml` (141 argument vectors × 8 input corpora = 1128 cases, all identical)
and by the golden suites, whose expectations were recorded from the reference. Claude's
review of the first tip added a second kind of evidence, described in "How the SET language
was exhaustively checked" at the end of this file.

## What this applet is

`tr` is a byte transducer: it reads the stage input, applies one of four things to it, and
writes the result to the stage output. It has **no file operands** — every non-option
argument is a SET, which is why `actions()` has one row with no resources and why the spec
card's "file operand" columns are all empty. The operation is chosen by the flags and the
number of sets:

| flags | sets | operation |
|---|---|---|
| — | 1 | error (`One string may be given…` only exists for `-d`; with one set and no flags: `missing operand`) |
| — | 2 | translate |
| `-d` | 1 | delete |
| `-d` | 2 | error (`Only one string may be given when deleting without squeezing repeats.`) |
| `-s` | 1 | squeeze |
| `-d -s` | 1 | delete, then squeeze |
| `-s` | 2 | translate, then squeeze |
| `-d -s` | 2 | delete, then squeeze with the **second** set |
| `-t` | 2 | truncate SET1 to the length of SET2 first; only meaningful when translating |

The order inside a combined operation is upstream's and the reference's: squeezing happens
**after** translation or deletion, and with `-ds` two sets the squeeze set is SET2 — the
"last specified SET" GNU's manual names: `tr -ds 'a' '[:upper:]'` deletes the `a`s and then
squeezes runs of the uppercase bytes, and `tr -ds 'abcdefghijklmnopqrstuvwxyzAB' '[:upper:]'`
deletes that set and squeezes what the class expands to (matrix rows).

## Bytes, not characters

The spec card §7.2 says the sets and the stream are bytes; the pinned reference agrees in
its own UTF-8 locale, which is the point worth pinning because both uutils and GNU have
byte-level `tr` while a naive Rust port would not. Measured:

| probe | result | meaning |
|---|---|---|
| `printf 'ab' \| tr 'ab' 'é'` | `Ã©` | SET2's multibyte character contributes its **bytes**: `a`→`\303`, `b`→`\251` |
| `printf 'a\303\251' \| tr '\303\251' x` | `ax` | SET1 written as a character is its two bytes; each maps on its own |
| `printf '\303\251\303\251' \| tr -s '\303\251'` | unchanged | squeeze is per byte, so the two bytes of `é` alternate and no run exists |
| `printf 'a\xff\377' \| tr '\377' 'Q'` | `aQQ`... (input as written) | invalid UTF-8 on the stream is data, never an error |
| `tr '[á*2]' y` | not a repeat construct | `[*]` needs exactly one **byte** before the `*`; a two-byte character makes the construct fail and the `[` becomes a literal, in the reference and in uutils alike |

So `Operation` works on `u8` throughout, `Class` membership tables are byte-indexed, and
`invalid-utf8` and `nul-bytes` are ordinary corpora in the G5 matrix and the edge suite.
A NUL byte in the stream is never a terminator: `tr -d '\0'` deletes exactly the NUL bytes,
and `tr '\0-\377' x` is a 256-entry table.

## The set language

`upstream::sets` implements upstream's grammar without nom (nom is not an allowed
dependency); the alternatives are tried in upstream's order, which is observable:

* `[` is only special when what follows starts a construct — `a-z[-]0` and `a-z[]0` contain
  literal `[` and `]`/`-` bytes and are **not** errors, while upstream's parser sees an
  empty set there and reports `range-endpoints of '\013-\0' …`. Matrix rows and the golden
  case `tr-lone-brackets-in-a-set` pin the reference's reading.
* `[.foo.]` (a collating element) is not a construct either: it is the literal bytes
  `[.foo.]`. The reference agrees (`tr '[.foo.]' Q` only maps those bytes).
* `[=c=]` is an equivalence class of one character, and may be negated: `[^=a=]` and
  `[!=a=]` both mean "every byte except `a`" (measured; matrix rows). Its operand must be
  one character, and the error quotes the operand with C escapes for non-ASCII bytes —
  `[=é=]` → `\303\251:` — which is why the payloads are bytes, not `char`s.
* A trailing `-` or `\<newline>` in a set is a literal `-`; a range endpoint may itself be
  an escape, and an endpoint pair that is out of order is reported with the reference's own
  rendering of the endpoints (`tr '\1-\0' x` → `range-endpoints of '\001-\000' …`).
* Character classes are the byte tables (`[:alnum:]`, `[:alpha:]`, `[:blank:]`,
  `[:cntrl:]`, `[:digit:]`, `[:graph:]`, `[:lower:]`, `[:print:]`, `[:punct:]`,
  `[:space:]`, `[:upper:]`, `[:xdigit:]`), and the class name is taken literally:
  `[:alpah:]` is `invalid character class ‘alpah’`, `[::]` is `missing character class
  name '[::]'`.

GNU's manual says class expansion order is "unspecified"; ours is ascending byte order,
because that is what the reference does: `get_next` walks a class with
`for (i = 0; i < N_CHARS; i++) if (is_char_class_member (…))` (tr.c:1069-1071, and the same
loop counts a class in `get_spec_stats`, tr.c:1262-1265). That is what makes
`tr '[:lower:]' '[:upper:]'` pair `a`→`A` and `z`→`Z`. It is also observable wherever SET2
is shorter than a class: `tr '[:print:]' 'ABCD'` maps the **space** to `A`, `!` to `B`, `"`
to `C` and every other member to `D` (the padding `string2_extend` adds), where uutils' own
tables start at `0` and would map `0`→`A`. The class rows of the matrix — including
`[:lower:][:upper:] → [:upper:][:lower:]` in both directions, `[:graph:]`/`[:print:]`
against a short SET2, and every `-c` class combination — pin it.

What the two sets may say, and in which order the rules run, is the reference's `validate`
(tr.c:1438-1498), ported line by line; `UPSTREAM.md`'s "The five validation rules" records
where upstream differs instead. In short:

* a set's *length* is the sum of its constructs' expansion lengths, checked as it is built
  (`get_spec_stats`, tr.c:1300-1305); under `-c` the length of SET1 is the cardinality of
  the **complement** (`card_of_complement`, tr.c:1137-1148), so `tr -c '[:digit:]'
  '[:lower:]'` is judged against 246 characters, not 10;
* the rules run in `validate`'s order: a `[c*]` in SET1; then, for SET2, `only one [c*]`,
  `[=c=] expressions may not appear in string2 when translating`, `the only character
  classes … are 'upper' and 'lower'`, the case-class walk, `string2 must be non-empty`,
  `string1 longer than string2`, `complemented character classes`; and when *not*
  translating, only `the [c*] construct may appear in string2 only when translating`
  (tr.c:1489-1496). That is why `-ds 'ab' '[=a=]'` and `-ds 'a' '[:upper:]'` are legal and
  `-ds 'b' '[x*]'` is not, and why `tr '[:alpha:]' '[:alpha:][=a=]'` gives the equivalence
  message rather than the class one;
* the case-class rule is a **walk**, not a position comparison: it returns at once for `-c`
  or a SET2 with no class (tr.c:1174), it stops when either set runs out, so
  `tr 'b' '\200-\377\000-\037[:lower:]'` and `tr '' '[x*3][:lower:]'` are accepted (the
  class in SET2 is never reached), while `tr '[:alpha:]' '[:upper:]'` is `misaligned`
  (tr.c:1197-1200). The walk also *discounts* a case conversion from both lengths
  (tr.c:1207-1209), which is what lets `tr '[:lower:][:digit:]' '[:upper:]x'` reach
  `string2_extend` with a two-character SET2 instead of a 27-character one.

## Escapes: the shared decoder

The API's `EscapeDecoder::tr` (`04 §4`) is the one pass over an operand that turns `\\`,
the C escapes, and `\NNN` octal into bytes, and it reports the two warnings GNU reports:

* `warning: an unescaped backslash at end of string is not portable` — **once per operand**,
  so `tr 'a\' 'b\'` warns twice (upstream checks only the first set). Even counts are not
  unescaped: `tr 'a\\' x` warns never.
* `the ambiguous octal escape \400 is being interpreted as the 2-byte sequence \040, 0` —
  the reference prints it across two lines, the second starting with a tab; `\400` stops
  after `\40` (three octal digits maximum) and the `0` is data. Pinned by
  `tr-octal-ambiguous`, the ported upstream octal tests, and matrix rows.

Because the decoder already knows where an operand ends in a stray backslash, `run` does not
re-count backslashes the way upstream's `uumain` does.

## `[c*n]`: a number is a number

`[b*]` pads to the length of the other set; `[b*N]` repeats `b` N times. The count is read
the way glibc reads it — `xstrtoumax` (tr.c:799), so leading blanks and a `+` are accepted
(`tr a '[b* 3]'` pads by 3; upstream's `str::parse` rejects that) and the base is picked by
the **first byte of the text**, before the blanks are skipped (`[b*010]` is 8, `[b* 010]` is
10, `[b* 08]` is 8 where `[b*08]` is an error — all measured). The bound is not
`INTMAX_MAX` but `REPEAT_COUNT_MAXIMUM` = `BEGIN_STATE` = 2⁶⁴−2 (tr.c:46, 64, 802):
`[b*9223372036854775808]` and `[b*18446744073709551614]` are counts and
`[b*18446744073709551615]` is `invalid repeat count …`. A **set** is bounded the same way,
but as a sum checked while it is built (tr.c:1300-1305): `tr -d
'[a*9223372036854775807][b*9223372036854775807][c*9]'` is `too many characters in set`,
exit 1. Exactly one repeat construct may appear in SET2 and none in SET1 (`the [c*] repeat
construct may not appear in string1`, `only one [c*] repeat construct may appear in
string2`), and the two rules around them are tr.c:1455-1458 and tr.c:1489-1496 (see "The
set language").

Nothing allocates and nothing loops for a count: a set stays a list of constructs, and the
walk that pairs them steps over a run of identical pairs in one move
(`Cursor::constant_run`, `same_pair_run`), so `tr 'ab' '[x*18446744073709551614]'` answers
at once, and so does `tr '[a*9223372036854775807]' x` — where the reference, contrary to
what an earlier version of this file claimed, does **not** spend RAM in proportion to the
number: it *loops*. `echo ab | tr '[a*9223372036854775807]' x` is still running after 5 s
with a peak RSS of 2048 KiB (`/usr/bin/time -v`, measured), and
`tr '[a*18446744073709551614]' x` is still running after the 30 s timeout of
`xtask gnu-run` (exit 124). It is walking a 9·10¹⁸-long list one character at a time
(`get_next`, then `set_initialize`, tr.c:1667-1669).

That is the 08 §2 rule — cost memory in proportion to the data, never to a number — and it
is safe to do because the bytes agree wherever the reference answers: the
`[a*100000000] xy` → `ybc` and `[a*13]b pq` → `qq` rows of the matrix are sizes the
reference reaches, and `upstream::sets::tests::a_huge_repeat_stays_a_number` plus
`a_cursor_walks_the_reference_get_next_walk` pin the equivalence between the run-skipping
walk and the character-by-character one.

## Complement, truncation, and the two length rules

`-c`/`-C` replaces SET1 with every byte it does not contain (including NUL, including high
bytes). `-t` truncates SET1 to the length of SET2, and only when translating —
`tr -td 'ab' 'x'` still deletes both `a` and `b` (measured, matrix row), because `-t` is
"only significant when translating".

When not truncating and SET1 is longer than SET2, SET2 is extended by repeating the
character its **last construct ends with** — `string2_extend` (tr.c:1364-1408), so a range
contributes its end: `tr 'abcdefghijklmnop' 'd-h'` is `defghhhhhhhhhhhh` (measured). Three
of the reference's error conditions depend on that arithmetic and are reproduced where the
reference puts them, which is **not** where upstream puts them:

1. "when translating with string1 longer than string2,⏎the latter string must not end with a
   character class" runs **before** "when translating with complemented character classes,⏎
   string2 must map all characters in the domain to one" — `tr -c '[:digit:]' '[:lower:]'`
   gives the first (`upstream::sets::tests`, matrix row).
2. The `[:upper:]`/`[:lower:]` correspondence rule ("misaligned [:upper:] and/or [:lower:]
   construct") runs only when translating and not complementing (tr.c:1174), and it walks
   rather than comparing positions (tr.c:1188): `tr -ds 'a' '[:upper:]'` is simply a delete
   plus a squeeze, and `tr 'b' '\200-\377\000-\037[:lower:]'` is an ordinary mapping
   (matrix rows, golden `tr-walk-*`, `tr-delete-squeeze-class-ok`).
3. Because that walk *discounts* a case conversion from both lengths (tr.c:1207-1209),
   `tr '[:upper:][:upper:]' '[:upper:]'` reaches the length rule and says the latter string
   must not end with a character class, where the old position-matching rule answered
   "string1 longer than string2" for `tr '[:alpha:]' '[:lower:]'` — the reference answers
   `misaligned` there (golden `tr-err-case-pair-length-end`,
   `tr-err-misaligned-alpha-lower`).

## The table: a case-class pair maps one character

The last step before any byte is read is the translation table, tr.c:1836-1877 (with its
own shape under `-c`, tr.c:1811-1835). It is a walk, not a zip, and one line of it is
surprising: after any pair whose SET2 side is a character class, the reference calls
`skip_construct` on **both** sets (tr.c:1870-1875). So a class in SET2 contributes exactly
one pair, and a same-case pair maps only that class's **first** character —

| measured | the reference | what the rule is |
|---|---|---|
| `tr '[:alpha:][:lower:]' '[x*][:lower:]'` | `abcdefghijklmnopqrstuvwxyzABC` → `axxxxxxxxxxxxxxxxxxxxxxxxxxxx` | the `[x*]` pair maps all 52 letters to `x`; the `[:lower:]`/`[:lower:]` pair then maps only `a`→`a` and both constructs are skipped |
| `tr '[:lower:][:lower:]' '[:upper:][:lower:]'` | `aAbZz` → `aABZZ` | the first pair is the defined lower→upper (the whole class), the second maps only `a`→`a` |
| `tr 'b-d[:lower:]' '[x*][:lower:]'` | `aAbZz` → `aAxZz` | `b,c,d`→`x` from the padded `[x*]`; `a`→`a` from the class pair; `z` never re-mapped |
| `tr '[x*3][:lower:]' 'b-d[:lower:]'` | `xx` → `dd` | three pairs `x`→`b,c,d` — the last write wins — then the class pair maps only `a` |

The same table is what `-s` then squeezes with (tr.c:1879-1882 feeds SET2 to
`set_initialize` *after* `validate` has padded it), and `-t` changes nothing about it except
where the walk stops. This is not a corner the POSIX text settles — tr.c's own comment says
"POSIX says the behavior of 'tr "[:upper:]" "[:upper:]"' is undefined. Therefore we allow it
(unlike Solaris) and treat it as a no-op" (tr.c:1159-1160) — but the reference's output is
the specification here (spec card §7), so it is reproduced exactly, with the tr.c lines in
`translation_table`'s comment. Upstream, which zips materialized lists, maps the whole class
and gets `abc…xyz` where the reference gets `axxxx…`; that difference is point 4 of the
review and is recorded in `UPSTREAM.md`. The six golden `tr-case-pair-*` cases and their
matrix rows pin every row of the table above.

An unpadded `[c*]` is the other half of the same mechanism: `get_s2_spec_stats` leaves it at
`repeat_count == 0` when there is nothing to pad (tr.c:1323-1325), and `get_next` steps over such
a construct without producing a character (tr.c:1102-1107). So `tr -s '' '[x*]'` squeezes
**nothing** — SET2's table is empty — where a set built by expanding the star first would
squeeze every run of `x` (unit test `an_unpadded_star_is_not_in_a_squeeze_set`, and 47 of
the 11954 differences in the exhaustive run were exactly this).

## Errors, exit codes, and what is a usage error

The line between the two kinds of error is GNU's, and it is visible in the output:

* Operand and option problems are `UsageError`s and print GNU's
  `Try 'tr --help' for more information.` line, exit **1** — `tr`'s code, not the core's 2
  (`tr -x`, `tr --definitely-invalid`, `tr -h`, `tr` with no or with three sets: all exit 1
  in the reference). `args::tests::the_operand_checks_are_gnu_words` and the ten
  operand/option cases in `tests/golden/errors.yaml` (`tr-extra-operand`,
  `tr-err-missing-operand`, `tr-err-one-set*`, `tr-err-two-sets-delete`,
  `tr-err-one-set-delete-squeeze`, `tr-err-usage*`, `tr-err-no-short-help`,
  `tr-err-no-short-version`) are recorded from the reference.
* A bad SET is a **run** error: the message with no `Try` line, exit 1
  (`RunError::Other`, because a `UsageError` would add the line). All 32 set-language
  cases in `tests/golden/errors.yaml` are recorded the same way, and the pipeline's
  `tr-pipefail` case shows them propagating out of
  a middle stage.
* A failed read is `tr: read error: <strerror>` exit 1 — upstream's `map_err_context`
  wording, which is also the reference's (`tr` with a directory as the stage input;
  ported `test_invalid_input`).
* A downstream that stops reading is not an error at all: `Flow::Stop`, no message, and the
  status the reference's SIGPIPE gives — 141 (04 §4; ported `test_broken_pipe_no_error`).
* Cancel → 130, `GVNIX_TEST_POLICY=deny` → 126, a panic in the stage → 70: the pipeline
  suite's `tr-cancel`, `tr-panic-isolation`, and errors' `tr-auth-denied`.

## Which comes first, and what a message quotes

The second review's points 1 and 2 (2026-11-10): the *order* of the errors is part of the
behaviour, and it is not upstream's.

`main` calls `parse_str (argv[optind], s1)`; if that fails it exits, and only then does it
call `parse_str (argv[optind + 1], s2)`; only after both does it call `validate (s1, s2)`
(tr.c:1764-1776). `parse_str` is `unquote (s, &es) && build_spec_list (&es, spec_list)`
(tr.c:1346-1349): one operand's escape warnings, then its construct errors, and it stops at
the first error. Two consequences, both measured and both pinned by golden cases
(`tr-order-*`) and unit tests (`run::tests::every_parse_error_comes_before_the_validation_rules`,
`an_unreached_set2_produces_no_warnings`):

* **Every parse error precedes every validation rule.** `tr '[x*]' '[:foo:]'` says
  `invalid character class ‘foo’` — the reference never got as far as noticing that SET1
  holds a `[c*]` construct. Same for `[=ab=]`, `d-b`, `[a*z]` in the second operand, and
  with `-s` in front.
* **An unreached operand is not even unquoted.** `tr '[:foo:]' 'a\'` prints only the class
  error: the trailing-backslash warning belongs to SET2, which was never looked at. SET1's
  own warnings still come first — `tr 'a\' '[:foo:]'` prints the warning and then the
  class error — and when both operands parse, both warn.

The messages that name a piece of an operand print `make_printable_str` (tr.c:582-635) of
the **unquoted** bytes, not the bytes as typed (the review's point 3). Its table: `\` gives
one backslash; `\a \b \f \n \r \t \v` give the two-character escape; any other `isprint`
byte is itself; anything else is `\%03o`. The class name (tr.c:900-903) and the repeat
count (tr.c:805-810) then go through `quote`, which is what doubles the backslashes in
`tr '[:a\nb\\c:]' x` → `invalid character class ‘a\\nb\\c’`; the equivalence operand
(tr.c:918-922) does **not**, so `tr '[=\\\\=]' x` says `\\:`. The one Rust helper is
`sets::printable_str`, and the range message keeps using the *other* function,
`make_printable_char` (tr.c:558-572), which renders a single character — see
[`range_endpoint`] in `upstream/sets.rs`.

`-A` is the reference's undocumented option: its option string is `"+AcCdst"`
(tr.c:1695) and its case is "Undocumented option, for compatibility with AIX" (tr.c:1699-1703),
which only calls `setlocale (LC_COLLATE, "C")` and `setlocale (LC_CTYPE, "C")`. It is
accepted here anywhere `-c`/`-d`/`-s`/`-t` are, in clusters too, and does nothing; it is not
in `--help`, and `--A` stays an unrecognized long option, as in GNU. See the approved
deviation 5 below for the one visible difference.

## Bounded memory and streaming

The stage keeps no line, no set copy per byte, and no output accumulation: it takes the
core's chunks, processes each into one reused buffer, and writes. The only cross-chunk state
is `SqueezeOperation`'s "was this byte the same as the previous one" flag, which is
per-stream and is exactly why `-s` is correct when a run straddles a chunk boundary —
`tests/fixtures/tr/a-run-200k.txt` (a run far longer than any chunk) pins it together with
`run::tests::squeeze_state_spans_chunks`, and `tr-squeezes-across-the-edge` pins it across
**two** stages.

Measured (G10, `cargo xtask bench tr`; the numbers of the gating run are in GATES.md, and
they move a few percent run to run): `tr a-z A-Z` over 100 MiB is **faster than the
reference** — x0.77 of its wall time, at 4352 KiB peak RSS (limit 11264 KiB); `tr -d '\n'`
over the 1e6 numbers corpus is x1.10; `tr -s 'x'` over a 64 MiB line with no newline is
faster than the reference too, after the squeeze fast path below — the row that would break
a stage that thought in lines. The review measured the same three over a 300 MiB line and
got a flat 4.8 MiB RSS for `-b`, `-s`, `-d`, `-c` and `-cs`.

**The squeeze fast path** (the second review's point 6, 2026-11-10). The reference's
`squeeze_filter` (tr.c:1508-1560) tests one byte at a time against `in_squeeze_set[]`, but
steps by two when looking for the first byte of the set (its comment at tr.c:1534-1544
says why). Ours now does the same in a different shape: `SqueezeOperation::run` finds the
next byte the set contains and copies everything before it with one `extend_from_slice`, so
the per-byte work — the `Option`, the `previous` update, the push — is only paid for the
bytes that can be dropped. Measured on a 400 MiB base64 line (one line, best of 6, pinned
to one core): `tr -s a` **0.29 s → 0.20 s** where the reference takes 0.23-0.25 s (the
review measured 0.36 s before the change, 0.24 s for GNU on its machine); `tr -s
'[:space:]'` 0.13 s against GNU's 0.21 s; `tr -cs a` 0.41 s against 2.41 s. `tr -d a` is
0.30 s against 0.28 s: the delete path is the table filter it always was, and the chained
`-ds`/`-s`-with-two-sets shapes still go through the translator byte by byte, because their
second stage's state depends on the first stage's output byte. The pipeline
`tr-bounded-mem` runs 1 GiB through `tr a-z A-Z` under a 64 MiB RSS growth cap, and
`tr-early-close` shows a stage that stops as soon as the reader does (100 M lines of `seq`
read, one line of output, under 2 s).

## Known differences from GNU

1. **`--help` and `--version` print gvnix's text, not GNU's.** The options themselves are
   GNU's: long-only, accepted by any unambiguous prefix (`tr --ver`), printed to stdout with
   exit 0, and ending option processing where they are met; `-h` and `-V` are refused with
   glibc's wording, because GNU's `tr` has no such options (`tr -h` →
   `invalid option -- 'h'`, recorded as `tr-err-no-short-help`). Our help is clap's
   rendering of `command()`, which lists every in-scope option in GNU's order (including
   `-C` as an alias, where GNU writes `-c, -C, --complement`); our `--version` names gvnix,
   as every applet's does. That is 08 §2, and G11 checks the option list, not the prose.
2. **A `[c*n]` count larger than the machine is not answered the same way.** Where the
   reference *loops* over the count (2 MiB of RAM and still running after 5 s — measured
   above), we keep it as a number (see "`[c*n]`: a number is a number"). For any count the
   reference answers, the bytes are identical — the `[a*100000000]` and `[a*13]b` rows of
   the matrix are the largest such cases — and the 2⁶⁴ rows are `skip_gnu` edge cases whose
   expectation is that same pairing.
3. **No caret diagnostics.** Upstream can print a `╭─[ tr:1:5 ]` snippet pointing into the
   offending set; GNU prints the plain message, and so do we — the six upstream tests for
   that feature are excluded in `UPSTREAM.md`, and the ported
   `test_plain_message_when_stderr_is_a_pipe` is the one that matches GNU.

Nothing else about the in-scope flags differs: 1128 differential cases (141 argument
vectors × 8 input corpora), 56 edge cases and 54 text cases match the reference byte for
byte, and the 44 errors cases are recorded from it.

## Deliberate deviations (approved by Claude)

Approved in Claude's review of the first tip (`fbd3a11`), 2026-11-10; item 5 was approved
in the second follow-up, of the tip `153fda0`, the same day. Items 2, 3 and 5 are approved
project-wide, not just for `tr`.

1. The huge-count behaviour in 2 above (08 §2), with the bytes pinned against the reference
   at the largest size the reference reaches. The review also corrected the claim in the
   first version of this file: the reference does not spend RAM in proportion to the count,
   it *loops* (measured above, under "`[c*n]`: a number is a number").
2. `--help`/`--version` text is gvnix's; recognition and ordering are GNU's.
3. A closed downstream yields the core's 141 rather than dying of SIGPIPE at the same
   instant; the observable status and the absence of a message are the reference's.
4. Run-level set errors are reported through `RunError::Other` so they carry no `Try` line.
   This is GNU's shape; it is recorded here because the API's two error kinds make the
   choice explicit.
5. **`-A` keeps the ‘ ’ quotes.** The reference's `-A` calls `setlocale (LC_CTYPE, "C")`
   (tr.c:1701-1702), and after that its messages quote with ASCII apostrophes: in GNU,
   `tr -A '[x*]' '[:foo:]'` says `invalid character class 'foo'` while we say ‘foo’.
   Everything else about `-A` is the reference's — it is accepted, in clusters, is a no-op
   for the data (the four golden `tr-A-*` cases and the matrix rows pin that), is not in
   `--help`, and `--A` stays unrecognized. The quoting difference is the project-wide rule
   that gvnix ignores locale changes and pins `C.UTF-8` (04 §7), approved for this date; for
   single bytes the two locales agree on class membership, which is why the data is the same
   either way (`printf '\351\n' | tr -A '[:alpha:]' x` leaves `\351` alone in both).

## How the SET language was exhaustively checked

The gates compare argument *vectors* one at a time, which is how the set rules were got
wrong: a set rule only shows up in a *pair*. Claude's reviews therefore ran scripts over
the built `gvnix-dev` and the reference in the same environment (`LC_ALL=C.UTF-8`, stdout,
stderr and status compared), and the numbers below are that review's and the re-run after
the fixes:

| script | what it does | before | after |
|---|---|---|---|
| `exh_sets.py` | every SET1/SET2 of one or two tokens from `{a, b-d, [:upper:], [:lower:], [:alpha:], [:digit:], [x*], [x*3], [=a=], \n, ''}` (SET2 also absent), under 8 flag sets — 99456 cases | 11954 differ | **0 differ** |
| `t.sh` over `cases.txt` | 175 hand-written probes: escapes and the octal/backslash warnings, ranges, classes, `[=c=]`, `[c*n]`, every flag pair, option errors and abbreviations, `-h`/`-V`, `POSIXLY_CORRECT`, NUL and invalid UTF-8, `/dev/full`, a directory on stdin, an early-closed reader | 170 of 175 | **175 of 175** |
| `fuzz.py` | random sets, random bytes, input trickled through the 128 KiB chunk boundary in pieces; 400 cases with `NO_VALID=1` (no classes or `[=c=]`) and 400 without, plus 800 of each at other seeds | 0 differ | **0 differ** |
| `rnd_sets.py` | 0-4 tokens per SET from a 40-token list — every class, reversed ranges, `[c*0]`, octal counts, and the malformed pieces `[:`, `[=`, `[a*`, `a-`, a trailing `\`, `[:foo:]`, `[=ab=]` — under 13 flag sets, with all 256 bytes as input; 3 × 6000 cases | 148 differ | **0 differ** |
| `runall.sh r3.txt` | the 33 minimal rows of those 148 differences | 17 differ | **0 differ** |
| `runall.sh r2.txt` | every row of the first review's prompt plus its neighbours (`-s`/`-t` on the case pairs, swapped pairs, counts at 2⁶⁴−2 / 2⁶⁴−1 / 2⁶⁴, octal counts, sums of counts) | 52 of 54 | **52 of 54**, the other two being sets of exactly 2⁶⁴−2 characters, where the reference loops: approved deviation 1 |

The five points of the first review are numbered the same way in `UPSTREAM.md` ("The five
validation rules"), where each row says what the reference does with its tr.c lines, what
upstream does, and which golden case, matrix row and unit test pin the fix. Two further
differences the same runs found — the order a `[:graph:]`/`[:print:]` class walks in, and
the escaping of a printable range endpoint — are fixed for the same reason and recorded in
the same table. Neither is in the review's list, and neither is reachable by the tokens
`exh_sets.py` uses: they came out of `fuzz.py` and of the class rows added to the matrix.

The second review's four causes are recorded in the section "Which comes first, and what a
message quotes", which names the golden cases (`tr-order-*`, `tr-msg-*`, `tr-A-*`,
`tr-err-A-*`), the `tests/gnu-diff.yaml` rows and the unit tests for each; its point 4, the
undocumented `-A`, is also approved deviation 5 above. Its fifth point was not a behaviour
difference: **every `tr.c:N` citation in the applet was re-checked by opening the 9.4
tarball at that line**, and the wrong ones were corrected — the case-class report (it is
tr.c:1052-1065, not 1043-1055), the class-member loop (1069-1071), `RE_EQUIV_CLASS`
(1089-1099), `RE_NORMAL_CHAR` (1032-1036), `RE_REPEATED_CHAR` (1100-1122), the three
`set_initialize` calls in `main` (1787, 1792/1805, 1806/1881), the `find_bracketed_repeat`
scan (781), `parse_str`'s call to `unquote` (1349), `validate_case_classes`' early return
(1174-1176), its length affirm (1216), `string2_extend`'s range case (1379-1380),
`get_spec_stats`'s class count (1262-1265) and `is_char_class_member`'s `isgraph` row
(388). The behaviour did not change for that point; the numbers are the ones in the tarball
`xtask gnu-diff` pins.

## Structured output (M3)

`--emit`, `--sql`, `--select` and `--route` are not implemented in this build; G6 is
`SKIP (core not ready)`. `tests/golden/structured.yaml` carries the required ids with their
arguments, plus the two cases that say what rows mean for a byte transducer: the rows are
the **output**'s lines, so `-d '\n'` puts the whole input in one row and a translation that
adds newlines makes more. `gvnix describe tr` already answers `gvnix.text@1` with
`lowering: opaque`, and `Described` keeps `OutputKind::Bytes` so the text path never
rejects a byte the translation produced.

## Contract requests

None. Everything needed was in `gvnix-applet-api`: `EscapeDecoder::tr` (the shared operand
decoder and its two warnings), `Input::chunks` / `Output::bytes` / `Flow::Stop`,
`RunError::Other` (a run-level message with GNU's wording and no `Try` line),
`UsageError` + the core's option table for `+cdst` (which is why
`trailing_var_arg(true)` on the positional is required), and `Described`/`Schema::text`.

Two notes for whoever reads the tests: applet test crates may not add dependencies, so
upstream's socketpair test is re-expressed with `std::io::pipe()` (Rust ≥ 1.87) and the
broken-pipe test uses the same closed-read-end construction as `cat`'s port instead of
upstream's racy one.
