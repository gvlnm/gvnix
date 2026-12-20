# `pkill` notes

Line numbers are procps-ng 4.0.4 `src/pgrep.c` (the card's `gnu_ref`; `pkill` and `pgrep` are
one source file, one `main`, and `pkill` is `prog_mode = PKILL`). Where a comment elsewhere in
this crate cites a region that sits a few lines away in this tarball, the table below is the
check: it was re-read from `pgrep.c` of 4.0.4 for this file.

## Option loop: what procps checks in the loop, and what after it

`parse_opts` (845) runs to completion before `main` calls `select_procs` (1146), which is where
the regex is compiled (686) and the criteria are applied; the signals go out later still, in the
`case PKILL:` of `main` (1158-1173). So every error of the loop and of its tail is a usage error
(exit 2) that happens *before* a process is looked at, let alone signalled — which is what
`OPTIONS_IN_ORDER` (api-0.80, `src/lib.rs:53`) is for: the applet walks the words in order and
its own error wins at the point in the walk where procps' would fire.

Before the walk (`parse_opts`, pkill branch 901-908):

| # | procps | pgrep.c | what it decides |
|---|---|---|---|
| 0a | `prog_mode = PKILL` and pkill's own option string `"eq:"` + `"LF:cfinoxP:O:AHg:s:u:U:G:t:r:?Vh"` | 901-908, 914 (pgrep's is `"lad:vw"` at 910) | `-e` and `-q` are options of pkill only; `-l`, `-a`, `-d`, `-v`, `-w` are options of pgrep only, so `-a` on pkill is glibc's `invalid option -- 'a'` (`pkill-err-pgrep-short` golden, `pgrep_s_output_short_options_are_unknown_options` test) |
| 0b | `signal_option(&argc, argv)` — scan every word for a `-NAME`/`-number` that `signal_name_to_number` accepts, `memmove` it out of argv, set `opt_signal` | function 820-838, call 905-907, table `local/signals.c:227-247` | `pkill -9 x`, `-KILL x`, `-RTMIN+1 x` are read here, *before* getopt, and only the **first** such word is removed: `pkill -TERM -0 x` leaves `-0` to getopt (`a_second_obsolete_signal_word_is_an_unknown_option`). An obsolete word past the numeric bound (`-95`) is not a signal, so it survives to become glibc's unknown option |

In the loop (916-1087, `getopt_long`, in command-line order):

| # | procps | pgrep.c | what it decides |
|---|---|---|---|
| 1 | `case SIGNAL_OPTION` (`--signal`): `signal_name_to_number`, else `isdigit (optarg[0])` → `atoi` (so `94`, `0x10`, `9a` are accepted), else `fprintf (stderr, "Unknown signal \"%s\".")` + `usage ('?')` | 918-928, the message at 924 | the only signal option read *inside* the loop; its last occurrence wins over 0b; its error is the one line procps writes with a bare `fprintf` (no `pkill: `), and the loop ends there, so a pattern after `--signal BOGUS` is never read (`an_unknown_signal_name_stops_the_walk_and_is_not_read_as_a_pattern`, CONTRACT_REQUEST.md §1) |
| 2 | `-e` → `opt_echo = 1` | 929-931 | no value, so `-e timeout` takes `timeout` as the pattern (`the_echo_and_count_flags_and_their_arity`) |
| 3 | `-q <value>` → `sigqueue` instead of `kill` | 1068-1071 | out of scope (card §3); `-q` still has glibc's missing-value fault, which is why `err-no-value-out` is a matrix case |
| 4 | the doubled-flag checks: `-i` twice, `--inverse` (`'v'`) twice, `-n`/`-o` against each other, against `-v` and against each other | 992-996 (994), 1042-1046 (1044), 1008-1013 (1010), 1014-1019 (1016) | `usage (opt)` with `opt != '?'` prints the whole usage on **stdout** and exits **0**, while `usage ('?')` prints it on stderr and exits 2 (`Display::Help` covers both: `src/args.rs:36-42`) |
| 5 | the criteria options `-g -G -P -s -t -u -U -r -O -A --cgroup --ns --nslist`: `split_list` + `conv_*`, `usage ('?')` when the list is NULL, `xerrx (EXIT_USAGE)` for `not a number: %s` / `invalid user name: %s`, and `++criteria_count` | 936-1081, `split_list` 254-291, `conv_*` 379-452, `strict_atol` 297-325 | an empty value is no list at all → `usage ('?')` with no message of its own (`err-value-empty`); `-u`/`-U`/`-G` resolve names here, i.e. before any process is read (`run.rs:87-107`) |
| 6 | `-x`, `-f`, `-c` and (pgrep only) `-l -a -d -v -w` | 983-985, 1051-1053, 977-979 | `-c` takes no criteria count; `-x`/`-f` do not either — only the pattern and the selection options do |
| 7 | `-h`/`--help` and `-?` → `usage (opt)`; `-V`/`--version` → `printf (PROCPS_NG_VERSION)`, `exit (EXIT_SUCCESS)` | 1082-1084, 972-974 | both leave the loop before 0b's leftovers, the pattern checks and the regex: `pkill -c --help` and `pkill --help [` print the usage and exit 0 (`src/args.rs:22-31`) |

After the loop, still in `parse_opts` (1089-1112):

| # | procps | pgrep.c | what it decides |
|---|---|---|---|
| 8 | `-L` without `-F` → `xerrx (EXIT_USAGE)` | 1089-1092 | out of scope (card §3), so it is a refusal for us and never a differential |
| 9 | the pidfile is read (`-F`) | 1094-1100 | out of scope |
| 10 | `argc - optind == 1` → the pattern | 1102-1103 | the pattern is decided **after** every option: `pkill x -Q` is glibc's option error, not a pattern |
| 11 | `argc - optind > 1` → `only one pattern can be provided` + Try line, exit 2 | 1105-1108 | `err-two-patterns` |
| 12 | `criteria_count == 0` → `no matching criteria specified` + Try line, exit 2 | 1109-1112 | `pkill -c` alone is this error (`err-no-criteria`), because `-c` is not a criterion |

Then, in `main`, in this order: `select_procs` (1146) → the regex (686) → per-process criteria
and self-exclusion (692-780) → the long-pattern warning (808-812) → for each selected process,
`execute_kill` (1160), `-e` echo (1161-1162), ESRCH skipped (1166-1168), anything else
`xwarn (killing pid %ld failed)` (1169) → `-c` prints `num` (1171-1172) → `return !kill_count`
(1173). `run.rs` follows the same order, and `-c` printing `num` rather than `kill_count` is
measured (`pkill-count-failed`: two selected, one sent, `2` on stdout, exit 0).

## Known differences from GNU

1. **A process that has exited but is not yet reaped is not echoed.** The reference kills from
   the snapshot's pid, and `kill (2)` on a zombie succeeds, so `pkill -0 -e sleep` prints
   `sleep killed (pid 17)` for the container's unreaped zombie and counts it in `kill_count`
   (8 echoes; we print 7).
   pkill may only signal through a pin (card §1, §5), and `open_process` answers `Ok(None)` for a
   pid whose fresh pidfd already reads as exited (`crates/gvnix-sys/src/process.rs:601-634`), so
   the row is `gone`, nothing is echoed, and the status comes from `!kill_count` as ever. `-c` is
   unaffected (it counts the selection: both sides printed `8` for that table), and so is any
   pattern that excludes the zombie. Both outputs, and the ask that would close the gap, are
   `CONTRACT_REQUEST.md` §2; `tests/procdiff.yaml` says at its `echo` cases why `-0 -e sleep` and
   `-0 -c -e sleep` cannot be matrix cases while the zombie is in the setup. Measured in the
   pinned container with the same table on both sides.

## Deliberate deviations (approved by Claude)

1. **The pilot's out-of-scope flags are refused, not obeyed** (card §3): pgrep's list plus
   `-q/--queue` and `-H/--require-handler`. They are declared — so `--help` lists them, in
   procps' order, which is what `usage` prints (`args::USAGE_TEXT`) — and the walk answers
   `pkill: option '-q' is not supported by gvnix yet` with the usage text and exit 2
   (`UsageError::unsupported`). The reference acts on them (`-q` switches `kill` to `sigqueue`,
   pgrep.c:1068-1071; `-H` filters on the signal handler, 1078-1081), so this is observable by
   design and the matrix carries no case with those flags except glibc's missing-value fault for
   `-q`, which happens before procps looks at the option (`err-no-value-out`). Three goldens pin
   the shape (`pkill-err-unsupported-short`, `-value`, `-long`) and
   `args::tests::out_of_scope_flags_are_refused` (`args.rs:1305`) checks that every one of them
   is declared and refused, so none can silently reach `run`.
2. **The rows are the applet's output; procps has none.** In text mode pkill prints exactly what
   procps prints (nothing unless `-e` or `-c`), and the four fields of card §4 go out as rows only
   when a structured sink is asked for (`--emit jsonl`, `--out`, `--sql`). procps' `result`
   equivalent is a mixture of stdout (`-e`), stderr (`xwarn`) and the exit status; the rows put
   the same facts in one place per target, which is how `pkill-sql-1` and `pkill-route` count the
   signals that did not go.
3. **Self-exclusion covers our own pipeline.** procps skips its own pid because `select_procs`
   never matches `argv[0]` against itself… it simply is not in the table it reads as a target of
   interest — and pkill skips `ctx.own_pid()` (card §5). The native stages of a gvnix pipeline run
   in that same process, so they are skipped with it; an external command in the same pipeline is
   a separate process that `ctx` does not name, and procps does not skip its own pipeline either,
   so neither do we. `pkill-self` (the fixture's `self` is pid 50) and the matrix case `self`
   pin both halves.

## Open questions for review

1. CONTRACT_REQUEST.md §2: whether the core gives `open_process` a three-way answer, or whether
   the card should simply state that `gone` also means "listed but exiting" and accept the
   `-e`/`kill_count` difference from procps permanently.
2. The row of a target whose pin failed for a reason that is not `ESRCH` and not the process's
   fault (EMFILE, and anything else `pidfd_open` can answer): `run.rs:198-202` calls it `gone`
   *and* prints procps' `killing pid N failed: <strerror>` line, because procps has no
   counterpart for a pin it cannot open and stopping the run over one target would not be like
   it. `denied` would also defensible reading of §4; the reviewer should pick.
3. `-c` prints `num`, the size of the selection, not the number of signals that went
   (pgrep.c:1171-1172 reads the same way to us). `pkill-count-failed` pins the consequence:
   `1` on stdout, exit 1 when one process was selected and none could be signalled. A second
   reader should confirm the one line.
4. A golden whose comment and recorded bytes disagree: `text.yaml`'s `pkill-count-failed` says
   "two selected, none signalled: the count is 2", while its recorded stdout is `1` — and the
   fixture does hold exactly one `agent` (pid 120, `reused/120` is the `wget` that took it), so
   `num` is 1 and the *recorded* value is the one procps' `printf ("%d\n", num)` would give. We
   flag it rather than edit a golden: either the comment is stale from an older fixture, or `-c`
   was meant to count the signals that went and the recording is wrong. NOTES question 3 above is
   the same doubt from the other side; its comment's `pgrep.c:1163` is the citation drift below.
5. Signal numbers past the table's bound: `--signal 94` is accepted (the `atoi` fallback,
   pgrep.c:921-922) and the mock in the fixture records `94` (`pkill-echo-number-past-the-table`),
   while a real `kill (2)` would answer EINVAL. The matrix cannot show that, because its cases use
   `-0`. Is the golden's recording of the *asked* number the right pin, or should the golden be
   marked as a parse-only case?

## Citation drift

The pinned tarball's line numbers are the ones in the table above. Four comments in this crate
cite the same constructs from a revision that sits ~30 lines off, and they are the ones to read
through: the obsolete signal scan is `871-877` there and 901-908/820-838 here (`args.rs:12,457,
705,896`); `return !kill_count` is written `1163` and is 1173 here (`run.rs:11,169`,
`lib.rs:91`, `text.rs:34`); the globals `opt_count`/`opt_signal`/`opt_echo` are written
`64/70/71` and are 119/120/123 here (`args.rs:44,47,49`, `signal.rs:28`).
