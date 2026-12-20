# `grep` notes

Reference source read for this applet: GNU grep 3.11 (`src/grep.c`, `src/dfasearch.c`),
downloaded from
<https://ftp.gnu.org/gnu/grep/grep-3.11.tar.xz>; the container's `grep --version` says
`grep (GNU grep) 3.11`. Every `grep.c:`/`dfasearch.c:` line number in `src/` is from that
tree. Everything else was measured with `cargo xtask gnu-run grep -- …`.

## The option loop: what is checked in it, and what after (api-0.80)

`OPTIONS_IN_ORDER = true`. `grep.c`'s loop is `while (prev_optind = optind, (opt =
get_nondigit_option (argc, argv, &default_context)) != -1) switch (opt)` at grep.c:2505,
whose `default:` is `usage (EXIT_TROUBLE)` (grep.c:2821-2823) — so it stops at the first
getopt error and every value check inside it is reported before any later option is
looked at. `args::parse` splits its checks the same way.

Checked **in the loop** (`args::parse`'s option walk; each ends the run with exit 2 and
no `Try` line, because they are `die (EXIT_TROUBLE, 0, …)`):

| Option | GNU | Message |
|---|---|---|
| `-A`, `-B`, `-C` | `context_length_arg` grep.c:826-841, called at grep.c:2514-2522 | `<val>: invalid context length argument` |
| `-m` | `xstrtoimax` at grep.c:2680-2689 | `invalid max count` |
| `--binary-files` | grep.c:2738-2746 | `unknown binary-files type` |
| `-D`, `-d` | grep.c:2530-2536, `--directories` XARGMATCH | out of scope (card §2 does not list them) → `UsageError::unsupported` |
| `--color=WHEN` | grep.c:2749-2768: an unrecognised WHEN sets `show_help = 1` | the full help, exit 0 |
| `-e`, `-f` | grep.c:2602-2611, 2614-2650 | pattern collection; `-f`'s I/O is carried to `run()` |
| a digit option char: `-1`, `-12` | `get_nondigit_option` reads the run as a number and gives it to `context_length_arg` (grep.c:2121-2171, the call at 2169) | `<run>: invalid context length argument` |
| any other option char | grep.c:2821-2823 | the core's getopt check (`invalid option -- 'x'`) |

**`-NUM` is one number, not one option per digit** (REVIEW.md finding 11). `0`-`9` are
option characters (`short_options`, grep.c:485-486), but the loop never sees them:
`get_nondigit_option` (2121-2171) pulls each digit out of getopt, appends it to a buffer, and
hands the whole thing to `context_length_arg` (2169). Its exact rules, all measured:

* the digits of **one argument** are one number, and a new argument starts a new one
  (`prev_digit_optind != this_digit_optind`, 2136-2140) — so `-12` is 12 while `-1 -2` is two
  context lengths, of which the last stands (assignment, 2525 and 2169);
* **leading zeros are dropped instead of counted** (`p -= buf[0] == '0'`, 2141-2146), which is
  why 22 zeros then `1` is the context 1 and not "too many digits"; a run of only zeros is 0;
* at most **21 digits** are kept; past that the buffer gets `...` and
  `context_length_arg` refuses what was named (2163-2167): 25 digits of `9` are refused as
  `999999999999999999999...`, and the digits before the first non-zero are not in that name.

The result goes to `default_context`, which 2905-2907 applies as `out_before`/`out_after`
only where an explicit `-A`/`-B` has not spoken — the same field `-C` writes, so `-1` sits in
the same order as `-C`: `-C 3 -1` is 1, `-1 -C 3` is 3. `context_length_arg` (825-841)
accepts `LONGINT_OVERFLOW`, so `-9223372036854775808` is not a bad value but the largest
context; `args::imax` clamps the same way, and the ring of line starts in `run.rs` counts
with `saturating_add` because `INT64_MAX + 1` is not a number.

The core's walk resolves a cluster one character at a time (the same fact that makes `-y` an
option of its own), so the run cannot come out of `events()`: `digit_runs` reads it back from
the command line — skipping long options, stopping at a letter that takes a value (`-A1` is
`-A 1`, and `-A -1` is a bad `-A`), and stopping at `--` — and `NumRuns` hands each digit
option the number it belongs to. `--help` prints one entry per option, so `-NUM` is named on
the `-C` entry it means rather than as ten. Goldens `grep-num-context`,
`-last-wins`, `-cluster`, `-zeros`, `-cut`; rows in `tests/gnu-diff.yaml`.

Checked **after the loop** (grep.c:2827-2990), i.e. after every option has been read:

* `--version` (grep.c:2827-2836) and `--help` (grep.c:2839-2840) — both exit 0, so an
  in-loop value error still wins; that is why they are plain flags and not clap's
  help/version actions (api-0.4 would end option processing at them).
* the pattern source: `-e`/`-f` collected, else the first operand, else
  `usage (EXIT_TROUBLE)` (grep.c:2842-2869).
* `-f /dev/null` (an empty `keys`): invert the match, drop `-w`/`-x`, leave the empty
  pattern (grep.c:2842-2849).
* `-q` overrides `-l`/`-L`, which override `-c` (grep.c:2895-2902).
* the default context of `-C` — and of a `-NUM` (grep.c:2904-2907).
* "fail without reading the input" (grep.c:2911-2915) — **before** compiling, so with
  `-m 0` (or an all-empty pattern list under `-v`) no pattern is compiled and none is
  blamed: `grep -m 0 -E '('` and `grep -m 0 -f bp` (a `bp` holding `a\`) leave 1 saying
  nothing. A `-f` FILE whose *read* fails is different: that happens in the option loop
  (grep.c:2614-2650), so `grep -m 0 -f nosuch a` still says `no such file` and leaves 2.
  `args::parse` returns without compiling inline patterns in exactly that case, and
  `run()` takes the shortcut after reading the `-f` files and before building the engine
  (goldens `grep-m0-bad-pattern`, `grep-m0-bad-pattern-file`,
  `grep-m0-unreadable-pattern-file`).
* compiling the patterns (grep.c:2977-2979) — reported by `run()`, because `-f` needs I/O.
  `dfasearch.c:236-280` compiles every pattern **bare**, in pattern order, prints the
  message of each one that fails (`error (0, 0, "%s", err)` at 174-186, the loop sets
  `compilation_failed` at 264-266) and only then `exit (EXIT_TROUBLE)`s (279-280); the
  `-w`/`-x` wrapper (301-322) is built after that and reaches only the DFA. So the
  wrapper's groups never hide a pattern's own syntax error, and one bad pattern does not
  hide the next (goldens `grep-w-bad-bracket`, `grep-x-unbalanced`,
  `grep-E-w-trailing-backslash`, `grep-err-two-bad-patterns`, `grep-err-f-two-bad-lines`).

Re-read options are declared `ArgAction::Append`. `command()` sets
`args_override_self(true)`, which for a valued option leaves only the last value in
`ArgMatches`; but `grep.c` checks the value at its own `case` inside the loop (`-A`
1017-1018, `-B` 1045-1046, `-C` 1111-1112, `-m` 1147-1148), so `grep -C x -C y` names
`x`, and `grep -C "" -C 0` and `grep -m x -m 1` refuse although the last value is fine.
`-A`, `-B`, `-C` and `-m` therefore collect each occurrence, and `events()` walks them in
the order typed and refuses at the first bad one. Assigning the same field each time is
what keeps the last value in force, as GNU does. Unit test
`each_context_and_max_count_value_is_checked_where_it_stands`; goldens
`grep-context-value-first-wins`, `grep-max-count-value-first-wins`.

Measured pairs that pin the split (goldens `grep-context-value-error`,
`grep-err-value-before-getopt`, `grep-max-count-value-error`,
`grep-err-binary-files-value`):

```
$ grep -A x -Q ab      →  grep: x: invalid context length argument     (exit 2, no Try line)
$ grep -m x ab         →  grep: invalid max count                     (exit 2)
$ grep --binary-files=zz ab → grep: unknown binary-files type         (exit 2)
```

`GETOPT_CONTINUES` is **not** set: grep.c's `default:` is `usage (EXIT_TROUBLE)`, which
leaves at the first getopt error, so each bad option is reported once.

## `-m NUM`: where the limit is kept, and what a negative one binds

`-m` stores `xstrtoimax`'s value in `max_count` as it stands (grep.c:2680-2689); its
default is `INTMAX_MAX` (2470-2500). Three places read it:

* `grep.c:2911` compares it with zero — `-m 0` "fails without reading the input", before
  the patterns are compiled (see the option-loop section above).
* `grep.c:1525` copies it into `outleft` for each file, and 1599/1602/1639 stop scanning
  when `outleft` reaches zero — **reaches**, not falls below: a negative `outleft` never
  equals zero, so the scan runs to the end of the file.
* `prtext` prints. Its two branches differ (1409-1432). For `-v` the lines of a rejected
  run go through `for (n = 0; p < lim && n < outleft; n++)` — with `outleft` negative,
  `0 < outleft` is false, so **no line is printed** and `n` stays 0. A matched line is
  printed unconditionally and only then does `outleft -= 1` run, so a negative limit
  counts down past zero and every match is still printed. `grepbuf` returns
  `outleft0 - outleft` (1496), which is the count `-c` prints and what decides the exit
  status (`status = !count`, 1928).

So `-v -m -1 Q f` prints nothing and leaves 1, `-c -v -m -1 Q f` answers `0` and leaves 1,
and `-m -1 Q f` prints every match (goldens `grep-v-m-negative`, `grep-c-v-m-negative`,
`grep-m-negative-plain`). `File::outleft` is an `i64` for the same reason grep.c's is an
`intmax_t`; keeping a negative `-m` as "no limit" — as it was before — got the `-v` half
wrong.

## The walk: what is filtered before the entry is touched, and what counts as a loop

`grepdirent` (grep.c:1655-1700) does three things in a fixed order, and `run::walk`
follows it:

1. `skipped_file (ent->fts_name, false, …)` (1662-1668) — the name alone, before the
   entry is opened or its type looked at. It picks its list by the type
   (lib/exclude.c:479-491): the `--exclude-dir` patterns for a directory, the
   `--include`/`--exclude` pair for anything else. An entry whose type cannot be had is
   fts' FTS_NS, not a directory, so it answers to the second pair; its error is printed
   only for an entry that passed (grep.c:1692-1695). A name the globs skip is therefore
   never stat-ed: `grep -R --include='a*' ab T` with two dangling links in `T` says
   nothing about them and leaves 0, and `--exclude=*.txt` names only the link it kept
   (goldens `grep-R-include-skips-dangling`, `grep-R-exclude-skips-dangling`).
2. the type, which fts has taken with `stat` for a directory and for any link under
   `-R` (and never for a link under `-r`, grep.c:1731-1734).
3. the loop check. fts compares the directory's `(st_dev, st_ino)` with the directories
   it is inside — a chain seeded with the operand itself (fts.c:623-637, find.c:204-206)
   — and answers FTS_DC for one already on the way down. grep.c:1684-1687 prints
   `<name>: warning: recursive directory loop` and does not enter it. `error (0, 0, …)`
   does not set `errseen`, so `grep -R ab d` with `d/e/loop -> ..` prints `d/e/f:ab`,
   the warning, and leaves **0**; `-s` hides the warning and changes nothing else
   (goldens `grep-R-dir-loop`, `grep-R-dir-loop-self`, `grep-R-dir-loop-suppressed`).
   Before this the walk followed the link until `openat` failed with `ENAMETOOLONG` and
   reported a path error for every level of the invented path.

No `tests/gnu-diff.yaml` row covers the loop: the `tree` corpus is shared with chmod,
du, find, ln, mv, realpath, rm and stat, and an entry that loops would change their
recorded output too. If the owner adds one, the `-R` rows of this file would show the
warning on both sides.

## Verified: a stdout that is `/dev/null` (`dev_null_output`)

G10's `grep-1` row (`grep ERROR {corpus:log-1gb}` with its output on a pipe to
`/dev/null`) was 5.3× GNU. The search is not the cause: GNU asks once whether its stdout
*is* `/dev/null` — `fstat (STDOUT_FILENO)` must be a character device with `/dev/null`'s
inode (`SAME_INODE`, same-inode.h:24-27) — grep.c:2878-2887:

```c
if (! exit_on_match && fstat (STDOUT_FILENO, &tmp_stat) == 0)
  … else if (S_ISCHR (tmp_stat.st_mode)) {
       struct stat null_stat;
       if (stat ("/dev/null", &null_stat) == 0 && SAME_INODE (tmp_stat, null_stat))
         dev_null_output = true;
```

and that flag then joins `-q` in the settings of grep.c:2895-2902: the list modes go to
none, `-c` is turned off, `done_on_match` is set, and `out_quiet = count_matches |
done_on_match` silences even the `binary file matches` note (grep.c:1648). Nothing such a
run writes can be read back, so GNU neither writes it nor reads the input to produce it.
`done_on_match` is the current **file**, not the whole run: `grep()` keeps the value
(grep.c:1511) and restores it at `finish_grep` (grep.c:1602-1604, 1646), so the next file
is opened, read and reported on as ever.

Measured in the reference container with the redirect *inside* it — `cargo xtask gnu-run`
hands the command a pipe, which is the case the flag turns off, so the `/dev/null` has to
be the container's own stdout (the script below is
`target/scratch/gnu-devnull.sh`, kept out of the tree):

```sh
docker run --rm -i --network none --hostname gvnix-ref --user $(id -u):$(id -g) \
  -e HOME=/tmp -e LC_ALL=C.UTF-8 -e TZ=UTC -v "$PWD:/work" "$tag" \
  sh -c 'cd /work; grep ERROR target/ubox-corpus/log-1gb >/dev/null; echo "rc $?"'
```

| In the container | GNU grep 3.11 |
|---|---|
| `grep ERROR …/log-1gb >/dev/null` | nothing, exit 0, **2 ms** |
| `grep ERROR …/log-1gb \| cat` | its 4738 lines, exit 0, **189 ms** |
| `grep -c ERROR …/log-1gb >/dev/null` | nothing — no count at all — exit 0, 2 ms |
| `grep -l ERROR …/log-1gb >/dev/null` | nothing, exit 0, 2 ms |
| `grep ab f missing >/dev/null` | `grep: missing: No such file or directory`, exit **2** |
| `grep -c ab f missing >/dev/null` | that error, exit **2**, and no count for `f` |
| `grep -L zz f g >/dev/null` | nothing, exit 0 (with the output on a file or a pipe: `f`, exit 0) |
| `grep -A2 -B1 ab f >/dev/null`; `grep -o ab f >/dev/null`; `grep -n -b ab f >/dev/null` | nothing, exit 0 |
| `grep -c zz f >/dev/null`; `grep zz f >/dev/null` | nothing, exit **1** |

So the output settings change and the reading stops, but every operand is still opened in
order, its errors still reported, and the status still comes from whether anything
matched. `-q` never reaches the test (grep.c:2878 `! exit_on_match`) and needs none of
it: the settings above are what `-q` already gives.

The applet reads the same facts from its own ports (`run.rs`, `dev_null_output`):
`Output::target_meta()` (04 §9) is the metadata of the OS file behind the output port, and
`None` when there is none — a port to another stage is a pipe, as `fstat` of a pipe is not
a character device — plus one `metadata("/dev/null", true)` through the stage's file
system. The flag feeds the four places `-q` already acts (`list`, `count`, `out_quiet`,
`done_on_match`), so the row path and the 04 §9.1 fast path both go quiet with nothing new
in the line machine. `devnull_stdout_writes_nothing_at_all`,
`devnull_stdout_stops_reading_a_file_at_the_first_selected_line` and
`only_the_real_devnull_device_counts_as_devnull_output` (in `run.rs`) pin it: no bytes for
a line, a count, a name or a context group; a FIFO operand whose writer holds the pipe
open is left unread after the first selected line while the error for the operand after it
is still printed; and the predicate needs the character device *and* its inode. Against the
built binary: `gvnix grep ERROR target/ubox-corpus/log-1gb >/dev/null` answers in 24 ms
where the same command with `| cat` reads the whole file, and
`gvnix grep ab f missing >/dev/null` prints the error and exits 2.

## Output: what counts as a group, and where its context comes from (grep.c 1300-1450)

A context run is driven by three counters and they are not the same thing. Measured over
bytes that are not valid in the locale's codeset — where `print_line_head` refuses a line
(`grep.c:1159-1168` sets `encoding_error_output` and returns false, and `prline`
returns at 1304-1305) — the reference and `run.rs` agree only while all three are kept apart:

* `used` belongs to `prtext`, not to a printed line: `used = true` sits after the print
  loops (`grep.c:1431`), so a group whose every line the encoding check refused still marks
  one group used, and the next group is separated. `one_line` sets `self.used` on the
  selected line whatever `line_row` made of it. Goldens `grep-enc-sep-b0`, `-a1`, `-c1`
  (REVIEW.md finding 10).
* `lastout` (`prline`, `grep.c:1348`) is the end of the last line that *reached the
  output*; the early return at 1304-1305 is before it. `reached_output` is the only writer,
  and a refused line does not call it — so a group of refused lines leaves `lastout` where
  it was, and the separator test that follows takes the whole run as one group.
* The separator's other operand is not the selected line but where the group begins:
  `prtext` walks `p` back over up to `out_before` lines, never before `bp` — `lastout`, or
  the start of the buffer when nothing has been printed — and prints the separator unless
  that walk lands on `lastout` (`grep.c:1375-1390`). The ring of lines a new group would
  print as leading context is not enough for that walk, because it goes over lines that were
  selected and refused too; `File::starts` keeps the start of every line for `group_start`.
* With `-v` the group is a whole **run of non-matching lines**, not one line: `grepbuf`
  calls `prtext (p, b)` where `b` is the start of the next matching line (`prbeg =
  out_invert ? p : b`, grep.c:1484-1486), so the run is printed inside one `prtext` and its
  separator test is made once, at its start. `one_line` keeps `File::run_prev` to tell a
  line that continues the run from one that starts it, and does not test the former. Without
  that a refused line inside an inverted run leaves `lastout` behind and splits the run in
  two — found through `-v1 a` over `invalid-utf8`, golden `grep-v-context-run-one-group`.
* Trailing context is paid from `lastout`, not from the line after the match:
  `prpending` (1352-1362) begins with `if (!lastout) lastout = bufbeg;` (1354-1355) and
  loops `for (; 0 < pending && lastout < lim; pending--)` (1356), printing the line *at* `lastout`. A line the
  encoding check refuses leaves `lastout` where it is, so the next token prints that same
  line again and a whole context can be spent on it. Measured:
  `printf '\377ab\303\nc1Aacba_\nb_\nc\n' | grep -A 2 ab` prints nothing but the
  `binary file matches` note, while `printf '\377ab\303\nc1Aacba_\nb_\nc\n' | grep -A 1 e`
  prints `c1Aacba_` — the older line — as the context. `File::after` keeps the first
  `out_after` lines after `lastout` for exactly this, and `pending_token` is one turn of
  that loop (1356-1361). `grep-enc-pending-retry`, `grep-enc-sep-a1`.

Because `pending` is owed across lines, a `-v -m -1 -A 2` run still differs (the row in
Known differences): what is missing there is the per-run `pending` that `prtext` sets
(1431-1432), not the payment of it.

## Matching in a UTF-8 locale: `-w` asks the byte

`selection_of` wraps `-w` the way the reference does — the strings of `dfasearch.c:301-324`
verbatim, with `\<`/`\>` translated to `[^[:alnum:]_]` (04 §4.2). But the reference does not
rely on that pattern alone in a multibyte codeset: after a match it re-asks the boundary
byte-wise (`dfasearch.c:529-545` calling `wordchar_next`/`wordchar_prev`,
`searchutils.c:198-218`), and in that test a byte that begins no character ends the run of
word constituents, so it is a boundary (`wordchars_count`, `searchutils.c:163-183`: the loop
stops at a byte whose `sbclen` is not `-2`). `kwsearch.c:169-180` does the same for the
keyword search. Measured: `printf '\377ab\303\n' | grep -a -w ab` selects the line, and
`-o` prints `ab`.

The wrap alone cannot do that for us: in a UTF-8 codeset our bracket answers for whole
characters, and it has no character to answer for an invalid byte. So `Engine` keeps the
patterns as compiled beside the wrapped ones (`bare`, which is what `dfasearch.c:331-339`
compiles into `dc->patterns[]` for the same purpose) and, for a line that is not a valid
encoding in the locale's codeset, answers the word question itself: `word_selects` and
`word_ok` mirror that test, `wordchar_next`/`wordchar_prev` mirror `searchutils.c:198-218`.
A `-w` run in a UTF-8 locale also stops taking the buffer search, because the wrapped
pattern — the source of its candidate — can miss a match beside such a byte; the reference
drives its search from the bare pattern there (`dfasearch.c:329-339`).
`the_buffer_search_never_misses_a_line_the_judge_selects` asserts the pairing.

## Known differences from GNU

Only for options the spec card §3 puts out of scope, and for the few cases the review
rounds surfaced and the owner has not scheduled a fix for. Each row is measured.

| Case | GNU 3.11 | gvnix | Why |
|---|---|---|---|
| `-P`, `-T`, `-U`, `-D`, `-d`, `--exclude-from`, `-u` | accepted (`-u` only warns: `warning: --unix-byte-offsets (-u) is obsolete`) | `UsageError::unsupported`, exit 2 | card §3 lists `-P`, `-T`, `-U`; `-D`/`-d`/`--exclude-from`/`-u` are not in card §2 either. Golden `grep-err-unsupported-pcre`. |
| `--color=always` | colours the output | `UsageError::unsupported("--color=always")` | card §3. `--color=never` and an unknown WHEN follow GNU (`--color=zz` prints the help, exit 0 — measured). |
| a back-reference `\1` | compiles; `grep '\(a\)\1' f` prints nothing, exit 1 | refused: `back-references are not supported by gvnix`, exit 2 | card §3; the core helper refuses them (`PosixRegexError::BackReference`). Golden `grep-backref-reject`. |
| a word anchor under a repeat: `grep 'b\<*a' f`, `b\B*a`, `b\>*a` | nothing, exit 1 — `dfa.c` lets a zero-width token by merging its context constraint into the position after it (`dfa.c:227-231`, constraints merged at 2100-2110), so `\<*a` still demands a word start before the `a` that the `b` already broke | the `ba` lines, exit 0: the core's `new_dfa` drops an anchor repeated zero times (`repeat_anchor`, `gnu/posix_regex.rs`, whose own tests assert `b\<*a` matches `ba`) | a core-vs-grep model difference the applet cannot settle without re-implementing the translation; the applet follows the core. Golden `grep-word-anchor-repeat` (`skip_gnu`). REVIEW.md round 2 "Core follow-ups". |
| a bracket expression that combines a class with a range, e.g. `grep '[[:alpha:]-x]' f` | `grep: Invalid range end` | matches, exit 0 | the core helper accepts a range whose end is a class (`gnu::posix_regex`); the reference's DFA parser refuses it. REVIEW.md's Core follow-ups. The wording for `a\(`, `\` at the end, an unterminated `[` and an ordinary escape (`x\y`) now follows GNU, so those rows are gone from this table. |
| `-w` next to a **valid** multibyte character, e.g. `printf 'caf\303\251\n' \| grep -w caf` | nothing, exit 1: the character after `caf` is a word constituent, so the match does not end at a boundary | `caf`, exit 0 | the wrap's boundary test is the byte class `[^[:alnum:]_]`, and the core's `[:alnum:]` covers only ASCII (`gnu::posix_regex`'s word bytes, api-0.43); the lead byte of `é` looks like a boundary to it. The reference asks the character (`wordchar`, `searchutils.c:30-33`, reached through `wordchar_next`). The fix is the core's class table, not a second test in this applet: a byte-level answer there would be wrong for the lines this section is about. |
| a fatal value error **after** `--help`/`--version`, e.g. `grep --help -A x` | `grep: x: invalid context length argument`, exit 2 (the loop reads past them; grep.c:2827-2840 acts on them after the loop) | the help text, exit 0 | the core's getopt walk stops at a `--help`/`--version` (getopt.rs:337), the glibc caller model; no per-applet switch for it. CONTRACT_REQUEST.md §1; open question 4. |
| a FIFO, device or socket inside a tree read with `-R`, e.g. `grep -R x dir` | reads it: `grep.c:3007-3008` turns the default `--devices=read-command-line` into `read` whenever `-R` has set `FTS_LOGICAL`, so the run opens the FIFO and blocks there (measured: `grep -R x dir` with a FIFO in `dir` never returns, while `-r` never opens it) | never reads a non-regular file found by the walk, with `-r` or `-R` | opening a FIFO would block the stage; card §2 does not scope `-D`. The `-R` rows of `tests/gnu-diff.yaml` therefore carry `--exclude=fifo`. |
| `-v -m -1 -A 2 Q f`: a negative `-m` with `-v` **and** context | prints the trailing
  context of every rejected run — `prtext` sets `pending = MAX (0, out_after)` and
  `after_last_match` (grep.c:1431-1432) even though its `n < outleft` loop printed no
  line — so the two lines after each run of non-matching lines come out, and the exit is
  1 | prints nothing: the finding-6 bound in `one_line` skips the whole `selected` branch,
  `pending` with it | the lines themselves and the count are right (goldens
  `grep-v-m-negative`, `grep-c-v-m-negative`, `grep-m-negative-plain`); what is missing is
  the per-**run** `pending` of `prtext` (1409-1432), which this file drives per **line**.
  Not the arithmetic of finding 6, so left here rather than changed under it. |
| `-f FILE` whose read fails, beside a later value or option error: `grep -f missing -A x a`,
  `grep -f missing -Q` | `missing: No such file or directory`, exit 2 — the option loop
  reads the FILE there (grep.c:2614-2650), before it reaches the bad value (1017-1018) or
  the unknown option | the later error (`x: invalid context length argument`;
  `invalid option -- 'Q'`), exit 2: `parse()` reads no files (04 §3), the files are read by
  `run()` after the walk. Same shape as du's approved `-X` deviation. Goldens
  `grep-err-f-missing-before-getopt`, `grep-err-f-missing-before-badopt` hold *our*
  measured text (REVIEW.md finding 12, no code change: giving GNU's order would mean
  doing I/O inside the core's option walk) |
| the stage input after a run stops early (`-q`, `-l`, a `/dev/null` stdout) | reads the rest of a **pipe** before leaving: `finalize_input` (grep.c:1802-1817, called at 1933 for stdin) seeks a seekable stdin to its end and `drain_input` (grep.c:1769-1793) reads a pipe to EOF, so the writer upstream is not cut off. Measured: `{ printf 'ab\n'; cat log-1gb; } \| grep ab - >/dev/null` → the writer exits 0 for the plain, `-q` and `-l` forms; with `-m 1` — where `outleft` is 0, so `finalize_input` does not drain — it is 141 (`SIGPIPE`) | stops reading the stage input in every one of those cases, as `-m 1` does: the same command with `gvnix grep ab - >/dev/null` ends in 11 ms and the writer gets `SIGPIPE` (141) | a stage that has ended closes its input; the core gives back unused bytes only where the stream can seek (04 §5, `ChunkIter::unread`), and `-q`/`-l` have behaved this way since the applet passed G5. What is *read* is identical; only the upstream writer's fate differs, which no case of G4/G5 can see (their stdin is a seekable file or bytes in memory). |

## Deliberate deviations

* **The window boundary.** grep.c decides "this file is binary" over its whole read
  buffer (`INITIAL_BUFSIZE` 96 KiB of new data, grep.c:886, 1554-1566) *before* scanning it,
  so a match on a line that sits in the same buffer as a later NUL is suppressed and
  counted for the `binary file matches` note. This loop groups the stage's chunks into
  those same windows (`GNU_WINDOW`, `run.rs`): each window is the previous buffer's tail
  plus one 96 KiB read, so the NUL falls on the same file offsets as grep.c on regular
  files (a long line carried across a window grows the total, as grep.c's `save` does). The
  only difference is on a pipe, where a short `read()` can make grep.c's buffer smaller
  than 96 KiB; ours tops the window up to 96 KiB (deterministic, and identical for files).
  `grep-binary*`, the `binary_window_*` unit tests, and the `nul-bytes` corpus rows of
  `gnu-diff` cover the rest.
* **`file` is blank in the rows of `grep -r PAT FILE`** when the single operand is not a
  directory: grep.c:1846-1848 decides the prefix from the first file's *type*, which
  `text_formatter(a, …)` cannot know (it is built from the arguments). The formatter
  prints no prefix for a blank `file`, so both the row path and the 04 §9.1 fast path
  match GNU (`grep -r ab f` prints `abc`, measured). `-l`/`-L` rows keep the name, which
  grep.c:1931-1938 prints whatever the prefix rule is.
* **`skip_nuls` / `file_must_have_nulls`.** grep.c counts runs of NUL bytes it skipped
  over a hole (grep.c:1017-1035, 776-800) instead of reading them; a sparse file's line
  numbers and `-c` can therefore differ from ours by the length of a hole. No in-scope
  golden uses a sparse file.
* **`--label` with a non-UTF-8 name** is carried as bytes in the rows and printed raw in
  messages, as `grep.c` does (`error (0, errnum, "%s", input_filename ())` never quotes).

## Open questions for review

1. **A plain single-pattern `grep` after a rows producer is folded away.** With the
   §4.2 lowering (`PlanFragment::filter_regex("line", …)`), the core folds the stage into
   the producer's edge, so its rows reach the consumer without our `TextFormatter`:
   `gvnix run 'seq 1 100000000 | grep 7 | head -1'` prints `7\t7` (seq's row fields
   tab-separated) where `gvnix run 'seq 1 100000000 | grep -A 0 7 | head -1'` — the same
   selection, an opaque lowering — prints `7`. Is the folded stage expected to keep the
   producer's formatter, or is `7\t7` the intended text for a filter-only edge? The
   pipeline goldens avoid the folded form (`grep-early-close-head`).
2. **`-q` and a file error.** grep.c:1490 leaves with `exit (errseen ? exit_failure :
   EXIT_SUCCESS)` and grep.c:2700-2702 sets `exit_failure = 0` for `-q`, so
   `grep -q ab missing.txt a.txt` is 0 (measured) even though a diagnostic was printed.
   `StageIo::err_record` raises the stage status to 1 and the core takes
   `Status::worst` (crates/gvnix-applet-api/src/registry.rs:531), so `run()` writes that
   one diagnostic through `io.err()` instead — see `Searcher::io_error`. Should the core
   offer an error record that does not set the status?
3. **`-u`.** Not in card §2 or §3. GNU warns and carries on (grep.c:2554-2556). We
   refuse it. Which is wanted?
4. **`--help`/`--version` and what follows them.** GNU grep's option loop does not stop
   at them (grep.c:2827-2840 sets the flags; the loop goes on; `grep --help -A x`
   answers `grep: x: invalid context length argument`, exit 2, measured — also
   `--help -m z`, `--help --bogus`, `--version -A x`), so a fatal value error or a
   getopt error after one of them ends the run. The core's walk stops at the option
   (getopt.rs:337, the glibc caller model) and prints the help or version, exit 0.
   CONTRACT_REQUEST.md §1 asks for a per-applet switch (`HELP_ENDS_LOOP`). The api-0.86
   shapes the other way — a `--help` after `--` or as an option's value, and a fatal
   in-loop error **before** a `--help` — are right here (measured).
