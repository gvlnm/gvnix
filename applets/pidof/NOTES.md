# `pidof` notes

The reference is `main_pidof` in `src/killall5.c` of sysvinit 3.08 — the file Ubuntu's
`/usr/bin/pidof` is (hard-linked to `/sbin/killall5`, `sysvinit-utils 3.08-6ubuntu3`, which is
what `tests/gnu-ref/Dockerfile` pins). Line numbers below are that file as upstream ships it;
Ubuntu's patch set can move one by a line or two, so each citation quotes the code as well.

## Known differences from GNU

1. **`--help` is a display; every other long word is still refused silently.** killall5 has no
   long option at all: `--help`, `--version` and any other `--word` land in `default:`, which is
   `nsyslog(LOG_ERR, "invalid options on command line!\n"); exit(1);` (killall5.c:999-1002) —
   nothing on stderr unless stdin is a terminal. gvnix answers `--help` with killall5's own
   `pidof_usage` text (killall5.c:889-905, copied byte for byte into `args::USAGE`) on **stdout**
   and status **0**; `-h` and `--help` print the same bytes (measured:
   `./target/debug/gvnix-dev pidof -h` and `… --help` diff empty). G11 asks `--help` to list the
   options, and every other long word keeps the reference's silent exit 1: `--version sleep` and
   `--single sleep` are matrix cases (`err-long`, `err-long-abbrev`), and so is an abbreviation of
   a word killall5 never had. `--help` itself is not in the matrix, because a case for it can only
   ever report this difference.

2. **A bad option after `-h`.** killall5 prints the usage and `exit(0)` *inside* its option loop
   (`case 'h': pidof_usage(); exit(0);`, killall5.c:962-964), so `pidof -h -Q` never reads `-Q`:
   usage on stdout, status 0. `gvnix pidof -h -Q` says `pidof: invalid option -- 'Q'` with the Try
   line and status 1, because the core's option check (04 §2, `ParseCtx::options_cut`) reads the
   whole command line before the applet answers. The neighbouring shapes agree — `-Q -h`
   (`err-bad-then-help`), `-h -c` and `-c -h` (`help-then-unsupported`,
   `unsupported-then-help`), `-o x -h` (`illegal-omit-then-help`) — and `-h -Q` alone is left out
   of `tests/procdiff.yaml` as a known deviation. Why the applet cannot take it today is
   CONTRACT_REQUEST.md §1: the one thing that makes the core's check stop at an option is the
   `ends` flag, and `ends` is only reachable through clap's help actions or the argument's *name*
   (`crates/gvnix-applet-api/src/getopt.rs:105-110`), both of which put clap in charge of printing
   a help text that is not killall5's.

3. **`pidof` lists itself.** docs/applets/pidof.md §7.3 says it does not. It does: `main_pidof`
   compares nothing against its own pid (the only `getpid()` in the file is `-c`'s
   `/proc/<pid>/root` stat, killall5.c:1017), and
   `cargo xtask gnu-run pidof -- pidof` in the pinned container answers the reference's own pid
   with status 0. We match that — a process whose first word is `pidof` is found under that name,
   whatever it is — which is what `tests/uutils.rs::the_search_is_not_exempt_from_its_own_rules`
   pins and the matrix case `lists-itself` compares (`xtask/src/procdiff.rs`'s `normalize` drops
   each side's own line, which is the only way two listers of the same name can agree). The card
   sentence is wrong; see open question 1.

4. **`-n` does nothing, on both sides.** `-n` sets `PIDOF_NETFS`, whose only effect is
   `init_nfs()` (killall5.c:1025-1026). The network-FS match pass that would consult it
   (`if (!foundone && nfs)`, killall5.c:777-789) reads the local `int nfs` declared at
   killall5.c:732 and the `PROC.nfs` field at killall5.c:82, and nothing in the file ever assigns
   either. The pass is dead code in 3.08, so `-n` is a no-op for the answer; `args::netfs` is
   read and unused for the same reason, and `netfs` and `netfs-cluster` are matrix cases that pass
   because both sides do nothing.

5. **`nsyslog`'s log half has nowhere to go.** killall5 reports an illegal `-o` value and a bad
   option through `nsyslog`, which writes to syslog when `ttyname(0)` is NULL and to stderr with a
   `pidof: ` prefix when stdin is a terminal (killall5.c:909-922:
   `if (ttyname(0) == NULL) vsyslog(pri, fmt, args); else fprintf(stderr, "%s: ", progname); …`).
   gvnix has no syslog. `args::note` keeps the *terminal* half of that rule — the same text, the
   same prefix, to stderr when stdin is a terminal, and dropped otherwise — plus killall5's second
   newline (the format string ends in `\n` and `nsyslog` writes another). Nothing in this repo can
   observe the difference: the container and the golden harness both run with a pipe on stdin, so
   the reference's copy goes to the log and ours is gone (`pidof-omit-zero`,
   `pidof-omit-lowercase-ppid` and `pidof-omit-negative` show the silence, and
   `args::tests::illegal_omits_are_terminal_messages_only` the text a terminal run writes). The
   terminal half is read from the C, not measured: no harness here runs a case with a tty.

6. **Off Linux there is no killall5 to differ from.** `ctx.processes()` is `Unsupported` outside
   Linux and Android, and card §6 asks for `pidof: <the message>` on stderr with status 1; the
   five `src/platform/` files are the 04 §6 template, since the applet itself makes no system call
   — the process table, the cwd and the file checks all come through `RunCtx`.

## Deliberate deviations (approved by Claude)

1. **The two out-of-scope flags are refused, not obeyed** (card §3). `-c` and `-m` are declared in
   [`args::command`] so `--help` lists them in killall5's order, and `args::walk` records the first
   one met; `parse` then answers `pidof: option '-c' is not supported by gvnix yet` with the Try
   line and status 1 (`args::out_of_scope`, `errors::UsageError`). The reference acts on `-c`
   (`if (geteuid() == 0) chroot_check = 1;` at killall5.c:959-961, then the root-directory
   comparison at killall5.c:1015-1023 and 1055-1064) and does not know `-m` at all — `-m` is
   `killall`'s option, from the other half of the same binary — so both are observable differences
   by design, and the matrix carries no case with either. `pidof-refused-c` and
   `pidof-refused-m` pin the message, and `args::tests::help_is_a_display_and_short_circuits_the_rest`
   pins the refusal itself: which of `-m -c` gets named, and that a bad option *before* `-c`
   is killall5's silent exit rather than our refusal. `-c` is the only flag in the table whose
   *behaviour* we do not have; everything else in killall5's optstring is implemented.

2. **`-q` is a property of the text, not of the rows.** killall5's `if (~flags & PIDOF_QUIET)`
   wraps only its `printf` (killall5.c:1066-1069, and the closing newline at 1075-1079), and that
   is where `text::PdText` puts it. So `pidof -q sleep --emit jsonl` emits the records: the rows
   are gvnix's data, and a flag that means "do not display" cannot unmake what a `--port` or a
   `--sql` stage consumes. Pinned by `pidof-jsonl-quiet`; `-q` with the text output is
   `pidof-quiet`/`pidof-quiet-none`, which show killall5's own contract — no bytes, and the status
   still says whether anything matched.

3. **The option loop is the applet's, not clap's.** [`args::parse`] walks the words in order
   instead of reading [`clap::ArgMatches`], because killall5's answer depends on the order and
   repetition of `-o` values (one argument split on `,;:`, `%PPID` and glibc `atoi`,
   killall5.c:968-990), on `-d`'s value being the first **byte** (`sep = optarg[0]`, so `-d ''`
   separates with NUL, killall5.c:965-966), and on where a bare `--` stood. [`args::command`]
   still declares every option, because the core validates the command line against the table the
   way `getopt_long` would and that check is what sets [`ParseCtx::options_cut`]; the two
   disagreeing pieces are known difference 2.

4. **`-h` and `--help` are two arguments, `h` and `help_long`, neither named `help`.** An argument
   named `help` (or `version`) with a `SetTrue` action is the core's marker for a glibc help
   option (`crates/gvnix-applet-api/src/getopt.rs:105-110`), which makes `ends` true and hands the
   printing to clap. pidof prints killall5's usage text itself, from `run()`, so both halves of
   that marker are wrong for it: measured with one `Arg::new("help")`, `-h` answers status 1 with
   no output (`run::tests::help_is_the_sysvinit_text` and
   `args::tests::help_is_a_display_and_short_circuits_the_rest` both fail) instead of killall5's
   usage and status 0.

## Open questions for review

1. **The card's §7.3 sentence should be replaced** by what the reference does: a `pidof` run is an
   ordinary process, and asking for `pidof` finds it (known difference 3). The card is the owner's
   file, so this branch leaves it alone and pins the behaviour in
   `tests/uutils.rs::the_search_is_not_exempt_from_its_own_rules` and the matrix case
   `lists-itself` instead.

2. **CONTRACT_REQUEST.md §1** asks for a way to mark an option as ending the core's option check
   without adopting clap's help action. If it lands, deviation 4 and known difference 2 both go
   away, `-h -Q` joins the matrix, and `-h`/`--help` become the single `help` argument the core
   already expects.

4. **G10 `pidof-1` is red on the core's cost, not the applet's** (deep run
   `ed517b08`, `/home/ci/results/applet/pidof/ed517b08*.deep.md`: wall 0.97 ms vs GNU 0.42 ms,
   x2.28 against a 1.5 limit; RSS 6656 KiB against a 11264 KiB limit). The threshold, the row and
   the reference are unchanged on this branch — `benches/bench.yaml` still says
   `pidof sh`, `max_ratio_wall: 1.5`, exactly card §10 — because the row cannot be met from
   `applets/pidof/`: `ctx.processes()` is a whole-table search, and the core spends ~19 syscalls
   per process where killall5 spends 10 (`strace -c`: 114 syscalls for a one-process table vs
   57 for `gvnix echo hi`). CONTRACT_REQUEST.md §3 has the container measurements and the
   arithmetic: with the red run's own numbers, the 1.5 limit leaves pidof 0.63 ms in total and
   `gvnix echo hi` already took 0.56 ms of it, so 70 µs remain for reading `/proc`'s system files
   and the table — less than the ~40 syscalls of the fixed part alone. A run that did no scanning
   at all would still sit at x1.19. The row is the first in the catalog whose GNU reference is a
   sysvinit program: pgrep takes the same snapshot and answers x0.76 because procps' `pgrep` is
   three times the program killall5's `pidof` is. Two owner-level routes are in the reply to
   job 116: CONTRACT_REQUEST.md §3's light read (which the numbers say is necessary but maybe not
   sufficient), or a word from Claude on card §10. The applet-side levers were taken: one
   `ctx.processes()` for the whole run, `want.exe` only for a path operand, and from this branch's
   tip the `process_ids()` round only for a path operand too.

5. **`%PPID` under a fixture.** `pidof-omit-ppid` omits `%PPID`, which is the *runner's* parent —
   a pid outside `tests/fixtures/proc`, so the case is only deterministic because no fixture pid is
   that number (the fixture's own pids are 2, 50, 80, 81, 90, 120, 140-143 and `gvnix-dev`'s parent
   is in the thousands). There is no test hook for `getppid()` the way there is for
   `GVNIX_TEST_IDS`; if the harness ever runs the goldens with a low-numbered parent, that case
   needs the hook rather than a comment.
