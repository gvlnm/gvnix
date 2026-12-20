# `uniq` notes

## Known differences from GNU

None. G5 compares 1680 argument/flag/corpus combinations against the pinned reference
(`applets/uniq/tests/gnu-diff.yaml`: the matrix `docs/applets/uniq.md` §9 asks for plus the
value-taking and obsolete spellings, and the METHOD families under a comparison option, which
is what puts two divided duplicate groups into the corpus inputs — see question 3)
and all are byte-identical, including usage errors and exit codes; the ported uutils tests
pass (`applets/uniq/tests/uutils.rs`, `UPSTREAM.md`). The two upstream tests whose expectation
is NOT GNU's are excluded there with a proof; both proofs are measured below.

## Deliberate deviations (approved by Claude)

None.

## Questions asked, each with the fact, the proof and the reference's line numbers

`uniq.c` is GNU coreutils 9.4 (`tests/gnu-ref/VERSIONS.md`); every measurement below is
`cargo xtask gnu-run uniq -- …` against the pinned container (locale `C.UTF-8`) next to
`cargo xtask gvnix-run uniq -- …`, and the two agreed byte for byte.

1. **Does a read failure of an input operand say `uniq: error reading <operand>: <reason>`?**
   Yes, and so does opening one that is a directory: `uniq target/scratch/adir` answers
   `uniq: error reading 'target/scratch/adir': Is a directory`, exit 1 — GNU's `freopen` opens a
   directory and the failure only surfaces at the read, in `closefiles` words (`uniq.c:461-462`);
   a missing operand is the other shape, `uniq: <operand>: No such file or directory`
   (`uniq.c:325-326`). A read that fails part-way through a FILE operand stops the run with the
   same `error reading` message naming that operand (GNU's `goto closefiles`).
   `run.rs::error_reading` builds the text itself — the linkage contract has no label for a read
   failure (head's `CONTRACT_REQUEST.md` asks for one) — but attaches the same `errno`/`code`
   through `ErrRecordExt::io`, so `--err_Missing="errno = 'EISDIR'"` still routes it. Pinned by
   the `uniq-err-*` goldens and `run::tests::a_failed_read_names_the_operand`.

2. **Is `head`'s `write error` shape reachable here?** Yes — GNU prints
   `uniq: write error: No space left on device`, exit 1, and so do we:
   `printf 'a\na\n' | uniq -z > /dev/full`. GNU checks `ferror` after the write
   (`uniq.c:447-452`, and the same for stdout at `uniq.c:455-460`); a failed OUTPUT operand is
   `uniq: write error: <reason>` too. Pinned by `run::tests` and the ported
   `test_failed_write_is_reported`.

3. **Does the text renderer's "was the previous line printed" model give GNU's group
   separators for every combination?** No — it gives them for every combination that prints
   the line between two groups, and that is not all of them. Measured:
   `printf 'a\na\nb\na\na\n' | uniq --all-repeated=separate` is `a a <empty> a a` in GNU
   and was `a a a a` here; `=prepend` likewise gains its second `<empty>`. `-D` (`none`),
   `-d`, `-u`, `-c` and all four `--group` METHODS are unchanged on that input.

   GNU's rule is about the lines it READS. A group starts at the line that differs from the
   line before it, printed or not (`new_group`, `uniq.c:342-344`), and its two branches
   carry one flag each on top of that: `first_group_printed` for `--group`
   (`uniq.c:344-349`, set by any printed line, `uniq.c:385`) and `first_delimiter` for
   `--all-repeated` (`uniq.c:431-443`), which is turned off at the end of a group of two or
   more lines *whether or not any of them printed* (`match && match_count == 1` is what
   selects the line the delimiter goes before). So `a a b a a` separates its groups although
   the `b` between them is never printed, and the four equal lines that reach the output are
   byte-for-byte the lines `a a a a` sends, which take no delimiter: the answer is a fact
   about the input and cannot be recovered from the output stream. A renderer that compares
   what it printed gets the first case wrong and misses the second; `--group` hides it
   because that branch prints every line, so "read" and "printed" histories coincide —
   which is why only `--all-repeated` showed the difference. What the old question got right
   is the tail: the trailing delimiter is `first_group_printed` alone
   (`prints_trailing_delimiter`), and only `--group=append|both` can reach it.

   Fixed by `run.rs::Sep`, which keeps those two flags over the input and hands the decision
   to the renderer — as an argument on the byte path, as a `coreutils.uniq.sep@1` side row
   on the row path (04 §4, `Output::side_row`; the mechanism `coreutils.ls.group` uses, so it
   stays out of
   `--emit jsonl` and out of any schema-projecting query). The old question also claimed
   those cases were "pinned by G4's 30 text cases": the text suite was 15 cases of
   `args: []`, `stdin: null` and an empty expectation, so nothing pinned them. They are now
   34 recorded cases, this shape in both METHODS with `-d`, `-u`, `-z`, unterminated last
   lines and `-f`/`-s`/`-w`/`-i` keys that make the groups equal only by key; and the
   gnu-diff matrix has 12 rows that put the shape into `random-1mib` through a comparison
   option (8 of them fail at cee69dbc). No corpus item has the shape in its own lines, and
   adding one is a root `tests/corpus/` file, not an applet file (`xtask/src/corpus.rs`).

4. **Do `-s`/`-w` count characters in a multibyte locale?** No — bytes, in every locale.
   `printf 'à\ná\n' | uniq -w1` prints `à` alone (the two lines share their first BYTE), and
   `printf 'àx\nàz\n' | uniq -s2` prints BOTH (skipping 2 bytes leaves `x` and `z`; skipping 2
   *characters* would leave two empty keys and print one). The container runs `C.UTF-8`, so
   `MB_CUR_MAX > 1` there. That is why `char_prefix_len`/`is_c_locale` are not used: GNU's
   `find_field` adds `MIN (skip_chars, size - i)` bytes to a `char *` (`uniq.c:255-279`) and
   `different` truncates both lengths to `check_chars` bytes (`uniq.c:283-288`). Pinned by
   `upstream::tests` and the ported `test_c_locale_counts_bytes`; upstream's
   `test_stdin_w1_multibyte` asserts the opposite and is excluded (UPSTREAM.md).

5. **Is a field separator `is_ascii_whitespace` (uutils) or `isblank || '\n'` (GNU)?** GNU's.
   `printf 'a b c\na\vb c\n' | uniq -f2` prints BOTH lines: under GNU's rule the second line's
   first two fields are `a\vb` and `b`, so its key is empty while the first line's key is ` c`;
   under uutils' `\v`-is-blank rule the keys would both be ` c` and one line would print.
   `field_sep` is therefore GNU's (`src/system.h:159-163` in the reference), pinned by
   `upstream::tests::a_newline_separates_fields_under_dash_z` (the newline half, visible only
   with `-z`).

6. **Do the obsolete `-N` / `+N` spellings accumulate and reset the way GNU's does?** Yes, and
   uutils' pre-filter does not: `-1 -0` skips **ten** fields (`printf 'A B … J SAME\n1 2 … 0
   SAME\n' | uniq -1 -0` prints one line, while `-f 1` on the same file prints two), and a
   documented `-f` before digits resets them, so `-f5 -2` skips **two** fields (both lines
   print; `-f5` alone prints one). GNU: `case '0' … '9'` with `Skip_field_option_type` and
   `DECIMAL_DIGIT_ACCUMULATE` (`uniq.c:547-566`, the `Skip_field_option_type` enum at
   `uniq.c:471-487`), `+N` at
   `uniq.c:530-537`. uutils' `handle_obsolete` concatenates the digits in the wrong order and
   never resets, so it is not used; `args::scan` replays the reference.

7. **Which checks run inside the option loop, and which after it?** (`tests/golden/errors.yaml`
   points here.) **Inside** the loop, so their message is what the user sees even when the
   core's getopt model would fail at a later argument (`OPTIONS_IN_ORDER = true`, 04 §2, and
   the core's pipeline at `crates/gvnix-registry/src/registry.rs:323-341`):

   | Check | Reference |
   |---|---|
   | `-f <bad>` → `<arg>: invalid number of fields to skip` | `size_opt`, `uniq.c:600-603` (message `uniq.c:233-245`) |
   | `-s <bad>` → `… invalid number of bytes to skip` | `uniq.c:610-612` |
   | `-w <bad>` → `… invalid number of bytes to compare` | `uniq.c:620-622` |
   | `--all-repeated=<bad>` | `XARGMATCH`, `uniq.c:585-587`, table `uniq.c:92-97` |
   | `--group=<bad>` | `XARGMATCH`, `uniq.c:591-597`, table `uniq.c:123-128` |
   | obsolete `+N` value | `uniq.c:530-537` |
   | `--help` / `--version` print and exit; nothing after them is read | `uniq.c:629-633` |

   **After** the loop, so a bad *option* anywhere in the arguments is reported first:

   | Check | Reference | Message |
   |---|---|---|
   | `--group` with any of `-c -d -D -u` | `uniq.c:642-646` | `--group is mutually exclusive with -c/-d/-D/-u` |
   | `--group` with `-c` | `uniq.c:648-653` | `grouping and printing repeat counts is meaningless` — unreachable in GNU too: `-c` sets `output_option_used`, so the check above always answers first |
   | `-c` with `-D` or `--all-repeated` | `uniq.c:655-660` | `printing all duplicated lines and repeat counts is meaningless` |

   The three print the `Try 'uniq --help'` hint (GNU's `usage (EXIT_FAILURE)`); the in-loop
   ones do not (`uniq.c:242`). Order and wording are pinned by the `uniq-order-*` goldens,
   recorded from GNU, and by `args::tests::the_post_loop_conflict_checks` /
   `an_in_loop_value_error_wins_a_later_getopt_error`.

8. **Which actions does an invocation authorize?** `uniq.read` always, `uniq.write` only with a
   second operand (`docs/applets/uniq.md` §5); no flag changes them. `-` gets no path: it names
   the stage input, not a path (04 §5), and the read action stays. `--help` and `--version`
   authorize nothing — glibc answers from inside the option loop and exits (`uniq.c:629-633`),
   so the reference never reaches `check_file` and reads or writes nothing. Pinned by the
   `uniq-actions-*` goldens, `uniq-auth-denied`, and `args::tests::help_and_version_end_the_run`.

9. **Is a METHOD name matched case-insensitively, and does an empty value choose one?** No and
   no. glibc's `XARGMATCH` takes an exact name or an unambiguous prefix, in the table's own
   order — `--all-repeated=` answers `ambiguous argument ‘’ for ‘--all-repeated’` and lists
   `none, prepend, separate`; `--group=p` is `prepend`; `NONE` is refused. The lists come out in
   `uniq.c:92-97` and `uniq.c:123-128` order, which is why `upstream::Delimiters`/`METHODS`
   keep that order. Pinned by `args::tests` and the `uniq-err-usage` goldens.

10. **Does `-D` reset a METHOD set earlier?** Yes: `-D` carries no argument in GNU's optstring
    (`uniq.c:515`, `D` with no `:`), so it sets the METHOD to `none` —
    `uniq --all-repeated=prepend -D` prints no blank lines on either side (`uniq.c:579-581`). Pinned by
    `args::tests` and the `uniq-order-D-no-value-check` golden.

## Open questions for review

None outstanding. Two things are the core's, not this applet's, and are recorded where they
belong:

* A read failure has no label in the linkage contract (`head/CONTRACT_REQUEST.md` asks for
  one); until there is one, `run.rs` builds GNU's two messages itself.
* `uniq` lowers as `Opaque` (card §4.2): a `WHERE count …` cannot be pushed in front of the
  stage because a group's size is known only when the group ends. Nothing in the applet can
  change that; `gvnix explain` reports it.
