# `grep` changelog

## 0.1.5 — one separator in a path on Windows

- On Windows, with `-r`, a path that is written with `\` goes on with `\` (`C:\a\b`); it was a mix (`C:\a/b`).
- No change on Linux and macOS.

## 0.1.4 — job 317: one path rule (trailing slashes in `-r`/`-R` operands)

Review (Claude, 2026-12-09): fts_open trims only a name longer than two bytes
(`if (2 < len && …)`), so `//` stays `//` and GNU prints `//zz`, while `///` gives `/zz`;
`fts_trim` now follows that loop exactly (measured in the reference container with a file at
the root: `grep -r TODO /`, `//`, `///` print `/zz`, `//zz`, `/zz`). Unit test
`fts_trim_is_gnulibs`.

With `-r`/`-R`, an operand ending in `/` doubled the slash in every name below it: ours
printed `src//x.py` for `grep -r TODO src/`, `src///x.py` for `src//`. GNU's fts trims two
or more trailing slashes to one (fts_open) and appends a `/` only when the parent's path
does not already end in one (NAPPEND, lib/fts.c), so it prints `src/x.py` for both. `child()`
now keeps the parent's own slash, and `walk()` trims the root's trailing slashes to one —
for the walk's names only: messages about the operand itself keep what the user wrote
(`grep: missing//: No such file or directory`, `f.txt/: Not a directory`, as measured in the
reference container). `find` and `du` already matched and were not touched. Four edge
goldens (`grep-rec-slash-operand`, `-double-slash-`, `-dot-slash-`, `-l-slash-`) recorded
from GNU 3.11; unit test `run::tests::trailing_slash_operand`.

## 0.1.3 — review round 2, follow-up 5 (`-v` with a negative `-m` and a context option)

`grep -v -m -1 -A 1 Q f` printed nothing and exited 1 over `x Q y Q z`; GNU prints `x`,
`--`, `Q`, `--`, `y` and exits 1. A negative `-m` hides the lines `-v` selects, not the run
they are in. PR.md "Review round 2, follow-up 5" walks the `grep.c` lines; expectations are
GNU's, recorded with `golden grep --record-from-gnu`. The matrix is 2720 cases, all
identical.

- **The run reaches `prtext` like any run** — `grepbuf` hands it the whole stretch of
  non-matching lines (grep.c:1482-1485), and inside it the previous group's owed context is
  printed (1369-1372), the leading context walked and printed (1375-1404), the group
  separator weighed (1386-1396), and `pending` and `used` set (1430-1431). Only the run's
  own lines stand under the `n < outleft` test of 1411, so a negative `outleft` prints none
  of them, `n` stays 0, and 1432's `outleft -= n` changes nothing: no line is counted, so
  `-c` prints 0 and `-l` prints nothing, and the status stays 1. `grep-neg-m-ctx-a`, `-b`,
  `-c`, `-a2`, `-m2`, `-count`, `-list`, `-all-match`, `-b2`, `-c1`, `-only`, `-adjacent`,
  `-sep-fixed`, `-sep-none`, `-stdin`; rows `-v -m -1` with `-A 1`, `-A 2`, `-B 1`, `-B 2`,
  `-C 1`, `-C 2`, `-m -2 -C 1`, with `-n`, `-b`, `-o`, `-c`, `-l`, `-i`, both
  group-separator forms, and the same two context rows without `-v`.
- **A scan pass pays, then forgets** — the scan is grouped into the reference's 96 KiB
  buffers (886, 1566) and each pass ends as grep's does: it prints what it still owes over
  its own whole lines (1600-1601) and hands the next buffer only the `out_before` lines
  before that point plus the incomplete line after it (1607-1617), keeping `lastout` only if
  it lands on the start of that region (1614). Without it a hidden run's unread context
  reached across the boundary. A file whose last line has no terminator has that line
  scanned in a pass of its own, so `grep -v -m -1 -A 1 -n Q` over `x Q y` prints `1-x`,
  `--`, `3-y` — `2-Q` stands behind the boundary — and a file larger than one buffer prints
  the first line of its next buffer where the line after the match used to be.
  `grep-neg-m-ctx-no-final-nl`, `-no-final-nl-c`; the rows over `no-trailing-nl` and
  `random-1mib`, and the unit test's file of 48-byte lines with matches around byte 98304.
- Not touched: the same case with no context option (round 1 finding 6) and `-q -v -m -1`
  (round 2 finding 3). Their goldens and rows are in the matrix above and stay green.
- **A run whose patterns are all plain strings searches for those strings** — `Engine` keeps
  a `LitSet` of them instead of the one string it kept, bucketed by first byte and scanned
  with `memchr`, `memchr2` or `memchr3`, which is the reference's rule for a pattern whose
  matches are known strings (dfasearch.c:386-391). `-F` operands and a BRE/ERE whose top
  level is `|` over parts with no operator reach it; `-i`, `-w`, `-x` and any pattern with an
  operator do not, because their filters are per line. No change to what is printed: over the
  row's corpus `-E 'a|b'` goes from 4.31 ms to 1.98 ms per MiB, and the row from x1.27-x1.54
  to x1.11 (G10's limit is x1.5). PR.md "Speed (job 99)" gives the rows, the A/B of the two
  binaries, and where the rest of the time in `grep-1`/`grep-2`/`grep-3` sits.

## 0.1.2 — review round 2 (REVIEW.md findings 1-4)

One line per finding, in the order the work went. Expectations are GNU's, recorded with
`golden grep --record-from-gnu`; the matrix is 2431 cases, all identical.

- **4, the patterns compile with grep's dfa rules now** — `PosixRegex::new_dfa` at all four
  sites; the dfa's `warnings()` print as `grep: warning: <text>`, once per distinct pattern
  in pattern order before any file is read (`remove_duplicates`, grep.c:157-190, then
  `parse ()`, dfasearch.c:329), and a refused pattern still ends the run before any of
  them. `PosixRegexError::Invalid` displays `Invalid regular expression`, so the NOTES row
  for `[` is gone. `grep-warn-ere-star`, `-ere-interval`, `-order`, `-dup-once`,
  `-file-order`, `-after-bad-pattern`, `grep-invalid-bracket-only`, `grep-ere-open-interval`,
  `grep-quantified-start-anchor`; rows `-E '*a'`, `-E 'a|{1}b'`, `-E '^*a'`, the warning
  `-e` pairs, `-E 'a{1'`, `[`. `b\<*a` stays a known difference — the core's repeated-
  anchor rule vs `dfa.c` (NOTES, golden `grep-word-anchor-repeat`, `skip_gnu`).
- **1, `binary file matches` marks the group used** — `grep.c:1560` sets `out_quiet` on the
  first NUL and the file's first selected line still reaches `prtext`, whose 1431 sets
  `used`; any `-A/-B/-C` then opens the next file's group with `--`. `grep-bin-group-
  separator`, `-stdin`; row `-A 1 c nul-bytes`.
- **2, `-o -v` prints the matched parts of context lines** — `prline`'s `matching`
  (grep.c:1312) is true for a rejected line, so context lines go through
  `print_line_middle` (1208-1247): each part, at its own `-b`/`-n` place, with the line's
  `-` separator. `grep-o-v-context`, `-bytes`, `-lines`; rows `-o -v -C 1 a`,
  `-o -v -b -A 1 a`, `-o -v -n -B 1 a`.
- **3, `-q -v -m -1` exits 0** — `-q` sets `done_on_match` with `exit_on_match`
  (grep.c:2897-2900); the rejected run reaches `prtext` (1482-1485) whatever `-m` left and
  1487-1490 exits the run with success before any count is weighed. `grep-q-v-m-negative`,
  `-context`, `-all-match`; rows `-q -v -m -1 Q`, with `-C 2`.

## 0.1.1 — review round 1 (REVIEW.md findings 1-12)

One line per finding: what changed, and which goldens and `tests/gnu-diff.yaml` rows show
it. Every expectation is GNU's, recorded with `golden grep --record-from-gnu`; the matrix is
2193 cases, all identical.

- **1, a candidate at a line's end** — `Scan::verdict` took `p < end`, so an empty match at
  the newline (`$`, `x*$`, `\>`) belonged to the next line: now `p <= end`, and the empty
  line keeps its own candidate. `grep-dollar`, `-stdin`, `grep-c-dollar`, `grep-v-dollar`,
  `grep-word-end`, `-ere`, `grep-empty-at-end`; rows `["$"]`, `["-c", "$"]`, `["-v", "$"]`,
  `["x*$"]`, `["-E", "\\>"]`, `["-n", "\\>"]`.
- **2, compile bare first** — every pattern is compiled in pattern order before the `-w`/`-x`
  wrap, so the wrapper's groups no longer swallow its syntax error, and the message is the
  pattern's own. `grep-w-bad-bracket`, `grep-x-unbalanced`; rows `["-w", "[bc"]`,
  `["-x", "a\\)\\|\\(b"]`, `["-E", "-w", "\\"]`.
- **3(a), `-o` keeps the longest** — `best_at` compared the wrong end, so a shorter pattern
  won at the leftmost start; the `-w` path is checked too and `Scan` asks the same questions.
  `grep-o-two-patterns`, `grep-o-empty-and-anchor`; rows `["-o", "-e", "a", "-e", "ab"]`.
- **3(b), report every bad pattern** — all of them, in pattern order, then exit 2.
  `grep-err-two-bad-patterns`, `grep-err-f-two-bad-lines`.
- **4, values are checked where they stand** — each `-A`/`-B`/`-C`/`-m` value goes through
  its check in the option walk, so the first bad one is the one named.
  `grep-context-value-first-wins`, `grep-max-count-value-first-wins`,
  `grep-context-value-error`, `grep-max-count-value-error`; rows for `-C x -C y`, `-m x -m 1`.
- **5, `-m 0` ends the run before compiling** (grep.c:2911-2915) — no pattern is compiled, so
  none is blamed, while a `-f` FILE whose *read* fails is still reported (that read is in the
  loop). `grep-m0-bad-pattern`, `grep-m0-bad-pattern-file`.
- **6, a negative `-m` with `-v` selects nothing** — `outleft` arithmetic of `prtext`/`grepbuf`
  (1409-1419, 1421-1430, 1599) carried over. `grep-v-m-negative`, `grep-c-v-m-negative`.
- **7, name filters run before the entry is touched** — `skipped_file (ent->fts_name, …)`
  decides before any stat or open, so a dangling symlink whose name is excluded is silent.
  `grep-R-include-skips-dangling`, `grep-R-exclude-skips-dangling`; rows in the tree corpus.
- **8, `-R` notices a directory loop** — the (st_dev, st_ino) of the directories being walked;
  one `PATH: warning: recursive directory loop` per entry, the entry is skipped, exit 0
  untouched unless something else failed, and `-s` hides it. `grep-R-dir-loop`,
  `-self`, `-suppressed`.
- **9, `-w` asks the byte beside an invalid byte** — in a UTF-8 locale the reference matches
  with the bare pattern and tests the bytes around it (`searchutils.c` `wordchar`), so a byte
  that begins no character is a word boundary and ends no match: the applet keeps the bare
  patterns and runs that test for lines with no valid encoding, and its buffer search does not
  answer for such a run. `grep-w-invalid-utf8`, `-o`, `-noa`, `grep-w-continuation-byte`;
  rows over `invalid-utf8`. Valid non-ASCII word constituents stay a core difference (NOTES.md).
- **10, output that never reached the file still ends a group** — `prtext` sets `used` after
  its print loops whatever `print_line_head` refused (grep.c:1431, 1304-1305), `lastout` moves
  only when a line reaches the output, the separator compares `lastout` with where the group
  *begins*, and `prpending` pays its context from `lastout`, so one refused line can spend a
  whole context. `File::starts`, `File::after`, `reached_output`, `pending_token`;
  `grep-enc-sep-a1`, `-b0`, `-c1`, `-two`, `grep-enc-pending-retry`; rows `["-B", "0", "e"]`,
  `["-A", "1", "e"]`, `["-C", "1", "e"]`, `["-A", "2", "e"]`, `["-A", "3", "valid"]`.
- **11, `-y` and `-NUM` are options** — `-y` is its own short option that sets `ignore_case`
  (a clap `short_alias` never reaches the option table the core's walk reads); `-NUM` is
  `--context=NUM` as `get_nondigit_option` builds it (grep.c:2121-2171): one number per
  argument, leading zeros dropped rather than counted, 21 digits kept and `...` past that for
  `context_length_arg` to refuse, the last number standing where `-A`/`-B` have not spoken
  (2904-2907). A value past INT64_MAX is the largest context, not a bad one (825-841 takes
  `LONGINT_OVERFLOW`), and a `-v` run is one group, not one per line (1484-1486).
  `grep-y`, `-cluster`, `-no-ignore-case`, `grep-num-context`, `-last-wins`, `-cluster`,
  `-zeros`, `-cut`, `grep-v-context-run-one-group`; rows `["-y", "A"]`, `["-yw", "-n", "a"]`,
  `["-1", "b"]`, `["-1", "-2", "b"]`, `["-12"]`, `["-v1", "a"]`,
  `["-B", "9223372036854775807", "b"]`.
- **12, `-f FILE` is read in the loop (GNU) or after it (gvnix, 04 §3)** — no code change: the
  known difference is recorded in NOTES.md with the two orders that show it,
  `grep-err-f-missing-before-getopt`, `grep-err-f-missing-before-badopt`.

Also in this round: the two `-R` rows of the tree corpus now pass `--exclude=fifo`, because
the reference blocked on the corpus FIFO and its exit 124 made the row say nothing about
name filters.

## 0.1.0 — unreleased

- `args`: the option surface of spec card §2 in `grep.c`'s `long_options` order, with the
  in-loop / post-loop value checks of NOTES.md (`OPTIONS_IN_ORDER`, api-0.80). `-P`,
  `-T`, `-U`, `-D`, `-d`, `--exclude-from`, `-u`, `--color=always` are refused.
- `schema`/`plan`/`text`: `gvnix.grep@1` with §4.1's field activation, the §4.2
  `filter_regex("line", translated())` lowering, and a formatter that reproduces GNU's
  bytes (`:`/`-` separators, the group separator, the binary-file note).
- `matcher`: every pattern through the core's `gnu::posix_regex` (api-0.43) — BRE/ERE,
  `-F` via `fgrep_to_grep_pattern`, the `-w`/`-x` wraps of `dfasearch.c`, leftmost-longest
  `-o` spans.
- `run`: the line machine of `grep.c` — buffer-granular binary detection, `zap_nuls`,
  context merging and group separators, `-c`/`-l`/`-L`/`-q`/`-m`/`-z`/`-Z`/`--label`, the
  `-r`/`-R` walk with `--include`/`--exclude`/`--exclude-dir`, and GNU's exit codes.
- `args`/`run`: `--include` and `--exclude` reach the matcher as one list in option order.
  Separate lists lost which option came first, and a name matching neither list then took
  the wrong default: `grep -r --exclude=zz --include=zz PAT t` keeps `t`'s files (measured
  against GNU 3.11; `grep-exclude-then-include`, `grep-include-then-exclude`).
- `matcher`/`run`: the search runs over the buffer, as `EGexecute` does. The engine keeps a
  candidate (where a match may start), and one search over a read window answers for every
  line in it: a line with no candidate in it cannot match, and a line with a candidate wholly
  inside it does match — only a candidate that reaches past the line's end goes to the
  per-line regex. A window whose lines all fail is stepped over at once (`-A 0` is not "no
  context option": that is the `-1` sentinel, so `walk_free` tested `0 <= out_before`). The
  window is searched where it lies; only the line a read split in two is joined. A single
  literal pattern is looked for by its first byte; the NUL scan is asked once per file, not
  once per window (grep.c `nlines_first_null`).
  G10 measured on this tree: grep-1 x1.43, grep-3 x1.43 (was x3.18, x1.41). grep-2 (the
  dense `-c -E a|b` file) stayed at x1.66: its cost is the candidate search's second pass,
  which CONTRACT_REQUEST.md §2 asked the core to make unnecessary.
- `matcher`: that candidate question now asks `PosixRegex::cand_at` — §2 was answered as
  `api-0.93`, which gives `find_at`'s leftmost start and the first alternative's end with
  no second search for the longest alternative the verdict never reads. Measured here on
  one corpus, two runs back to back (`find_at`, then `cand_at`): grep-2 **247.77 ms →
  123.82 ms, x2.58 → x1.28**. grep-1 and grep-3 search a single literal, a path the
  change does not touch; their rows moved x0.98 → x1.39 and x1.39 → x1.15 with the
  machine's load (both runs under a load average of 20-24), which is the spread those
  rows have.
- Tests: golden text (84), errors (23), structured (18), pipeline (12), the generated edge
  suite (86), and the full in-scope option matrix in `tests/gnu-diff.yaml`.
- Tests: the matrix walks the `tree` corpus — `-r`, `-R`, `--include`/`--exclude` in both
  option orders, `--exclude-dir`, and the no-operand form. Two tools over identical copies
  of one tree, so those rows compare walk order: 1360 cases, all identical.
- Tests: `recursive_walk` and `the_free_walk_crosses_the_read_windows` each get their own
  scratch tree. They had asked for the same one (`dir("walk")`): one temp directory, two
  tests running in it at the same time, and whichever dropped or re-created it took the
  other's operand away mid-run — the empty output of a file that is not there, or exit 2
  for a walk of `.` whose tree just went. Run one at a time each passed 50/50; run
  together they failed 10/10, and the full unit suite now passes 10/10.
- `benches/bench.yaml`: grep-2 names `random-1mib-x100`, the item that *is* the 100x file.
  The card's `{corpus:random-1mib}x100` expands to a path with `x100` glued on, so that
  benchmark ran against a file that does not exist.
- `run`: a stdout that *is* `/dev/null` (`dev_null_output`, grep.c:2878-2887) turns the
  line output, `-c` and the list modes off and stops each file at its first selected line
  (grep.c:2895-2902), while every operand is still opened, its errors still reported, and
  the status still comes from whether anything matched. `grep-1` in the card sends its
  output to a pipe, so `benches/bench.yaml` now says `output_pipe: true` for grep-1 and
  grep-2, `grep-2`'s pattern is the three argv characters `a|b`, and `grep-3` carries
  `exit_code: 1` (the `tree-10k` files are empty, so nothing matches). NOTES.md records the
  GNU measurements, including the one case we keep different: reading the rest of a pipe
  after an early stop.
