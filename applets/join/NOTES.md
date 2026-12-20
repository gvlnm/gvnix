# `join` notes

Everything measured below was run in a scratch directory with `LC_ALL=C.UTF-8` and the host's
GNU coreutils 9.4 (`/usr/bin/join --version` → `join (GNU coreutils) 9.4`), which is the same
release the reference container pins (`tests/gnu-ref/VERSIONS.md`), and with `cargo xtask gnu-run
join -- …` where the container was needed. Golden expectations come from the container itself
(`--record-from-gnu`); the reference was read at the unpacked GNU 9.4 tree
(`src/join.c`, `lib/linebuffer.c`, `lib/memcasecmp.c`, `src/system.h`), and every `src/join.c:…`
cite in this applet's sources is a line in that file.

## Known differences from GNU

None in the command's behaviour. Every option of card §2 is implemented, including the two
order-dependent parts of GNU's own walk that a declarative parser cannot express (item 1 below
and `UPSTREAM.md` difference 5), and all of it is measured against the reference: the 54 rows
of `tests/gnu-diff.yaml` over its 9 corpus inputs (486 cases, `cargo xtask gnu-diff join`),
154 text and 65 error goldens recorded from the pinned container (the 35 `join-order-*`
below), 11 structured and 26 pipeline cases, 46 edge cases, 43 unit tests, the 192 argv
vectors of `tests/tools/order-diff.sh`, and the ported upstream suite (44 of 46 test
functions; the two that are not are upstream's own caret-snippet diagnostics, excluded with
a reason in `UPSTREAM.md`).

What differs is only what differs for every applet of this core: `--help`/`--version` print
gvnix's text, not GNU's (the core owns the option list and the banner, 04 §2), and in
`LC_ALL=C` an operand name in a usage message is quoted ‘x’ where the reference writes 'x'
(the core's `QuoteStyle`, a known follow-up for all applets). Both are recorded as goldens
the way `comm`'s and `cut`'s are, with `stdout:` dropped.

A third, again not this applet's, **was**: **the core checks every argument against its
getopt model before `parse()` runs, so when the LAST option lacks its value gvnix reported
that missing value where the reference first reports an error it meets earlier in the order.**
Measured on this host and through `cargo xtask gnu-run` in the pinned container (both
GNU 9.4):

```sh
$ /usr/bin/join p -j x -a    # join: invalid field number: ‘x’            exit 1, no Try line
$ gvnix-dev join p -j x -a   # join: option requires an argument -- 'a'   exit 1, with one
```

The reference answers from inside its option loop (`case 'j':` …`string_to_join_field
(optarg)`, `src/join.c:1061-1075`), before glibc ever reaches the `-a` after it. `head
-c x -n`, `tail -c x -n` and `sort -k x -t` say `option requires an argument` for their
last option today, so it is the same everywhere. The core owns it: that message is made
in `crates/gvnix-applet-api/src/getopt.rs:347`, and the core has had the path for the
order since api-0.80 — `AppletImpl::OPTIONS_IN_ORDER` and `ParseCtx::options_cut` (04
§2 "Value errors before a later getopt error", `crates/gvnix-applet-api/src/ctx.rs:47-57`,
`crates/gvnix-applet-api/src/registry.rs:217-232`) — with applets opting in one by one
as Claude's task C5.6 in docs/03. **This applet now opts in** (0.1.1): `src/lib.rs` declares
`const OPTIONS_IN_ORDER: bool = true;` and `src/args.rs` splits `walk` where `join.c` does,
so the case above prints GNU's message; there is still no `CONTRACT_REQUEST.md`, because
what the applet needed from the core was already in the contract. The division the port
rests on is the table below.

### In-loop and post-loop checks (api-0.80, `OPTIONS_IN_ORDER`)

glibc reports a getopt error when its loop *reaches* the option, and the reference checks
its option values inside that same loop, so which message comes first is decided by where
the check sits in `src/join.c`. The core calls `parse()` on the arguments before the failing
one with `ctx.options_cut` set (`crates/gvnix-applet-api/src/registry.rs:217-234`; the value
an `Ok` returns there is dropped, only an `Err` is printed), and `args::walk` cuts itself
at the same place: its loop over `args` *is* the reference's
`while ((optc = getopt_long (…)) != -1)` (`src/join.c:1016-1018`, optstring
`"-a:e:i1:2:j:o:t:v:z"` at `:1016`, `longopts` at `:158-168`), so with a cut `walk` returns
right after that loop (`args.rs`, `if cut { return Ok(s.a); }`) and answers nothing below it.

| Where | Check | In `src/args.rs` |
|---|---|---|
| **in the loop** | `case 'a':`/`case 'v':` (`:1024-1040`): `xstrtol` of `FILENUM`, refused at `:1031-1034` — `invalid field number: %s` with `quote (optarg)`, exit 1, no `Try` line | `apply_short`'s `a`/`v` arms, `to_file_num` |
| **in the loop** | `case 'e':` (`:1042-1047`): a second, different `empty_filler` → `conflicting empty-field replacement strings` (`:1043-1045`) | `apply_short`'s `b'e'` arm |
| **in the loop** | `case '1':`, `case '2':`, `case 'j':` (`:1053-1059`, `:1061-1075`) through `string_to_join_field` (`:840-852`, refused at `:848-849` — `invalid field number`) and `set_join_field` (`:913-920`, refused at `:917-918` — `incompatible join fields %td, %td`) | `to_join_field`, `set_join_field`, from `apply_short`'s `b'1'`, `b'2'`, `b'j'` arms |
| **in the loop** | `case 'o':` (`:1077-1085`) → `add_field_list` (`:890-907`) → `decode_field_spec` (`:858-886`): `invalid field specifier` (`:868`, `:877`), `invalid file number in field spec` (`:883-884`), and its own `string_to_join_field` (`:879`) | `add_field_list`, `decode_spec`, from `apply_short`'s `b'o'` arm |
| **in the loop** | `case 't':` (`:1087-1104`): a value longer than one byte, not `\0` → `multi-character tab %s` (`:1097-1098`); a different second separator → `incompatible tabs` (`:1100-1101`) | `apply_short`'s `b't'` arm |
| **in the loop**, through `case 1:` (`:1118-1121`) | `add_file_name` (`:943-987`) answers `extra operand %s` with `quoteaf` (`:957-958`) and then `usage (EXIT_FAILURE)` (`:958`), so it DOES print the `Try` line, and it re-reads the argument of the `-j1`/`-j2`/`-o` before it (`:960-972`) — those value errors are in the loop too | unchanged by this round: it is part of the loop, so `join a b c -Q` answers `extra operand 'c'` (golden `join-order-extra-operand-in-loop`) |
| in the loop, getopt's own | an unknown or ambiguous option, a missing value (`default:` `:1131-1132`, `usage (EXIT_FAILURE)`) | the core's option table (`OptTable::check_at`) answers these; the applet never does, and with a cut the applet must not: `walk`'s "no next argument" arm returns `Ok` when `cut` |
| after the loop | `case_GETOPT_HELP_CHAR` (`:1127`), `case_GETOPT_VERSION_CHAR` (`:1129`) print and exit *inside* the loop, so a `--help` before the failing option still wins | unchanged: `walk` returns `Ok` with `display` set, which is the applet's answer for that prefix; the core prints the help and never reaches its own error |
| after the loop | `prev_optc_status = MUST_BE_OPERAND; while (optind < argc) add_file_name (…)` (`:1139-1142`) — the operands after `--`, whose value errors and `extra operand` are therefore *post*-loop | not reachable on a cut: `check_at` stops validating at `--` (`crates/gvnix-applet-api/src/getopt.rs:279-286`) and reports no error past it, so a cut never holds a `--` |
| after the loop | `if (nfiles != 2)` → `missing operand` (`:1147`) / `missing operand after %s` with `quote (argv[argc - 1])` (`:1149`), then `usage (EXIT_FAILURE)` (`:1150`) | skipped by the early return after the loop (golden `join-order-post-operand-count`: `join -j 2 -Q` answers `invalid option -- 'Q'`) |
| after the loop | the `-j1`/`-j2` fixup (`:1153-1160`), whose `set_join_field` can answer `incompatible join fields 1, 0` (`:917-918`) | same early return (golden `join-order-post-j-fixup`: `join -1 2 -j1 -Q` answers `invalid option -- 'Q'`, while `join -1 2 -j1 -- a b` keeps the reference's message because nothing is cut there) |
| after the loop | default join fields (`:1162-1165`); opening FILE1/FILE2 (`:1167-1174`); the disorder summary (`:1183`) | pure assignment, and the last two are `run()`'s, never reached from `parse()` |

Every line number above is `grep -n`/`awk` over
the reference GNU tree's `src/join.c` at the time of writing. Not every cite in
the first round's text was: the ones naming `main`'s body (`src/join.c:499-513`, `:556`,
`:573-583`, `:443`, `:115-124`) were read off a differently-paginated copy and are corrected
in this round; cites outside `main` (`xfields` `:272`, `add_field_list` `:890-907`,
`add_file_name` `:943-987`, `join()` `:658-764`) were right.

Both halves are load-bearing, which the two mutations in `PR.md` show: with
`OPTIONS_IN_ORDER` false, 25 of the `join-order-*` goldens fail; ignoring `options_cut`
makes 15 fail — the two post-loop goldens, the eight `join-order-*-getopt-first` ones, and
five error goldens that existed before this round (`join-err-usage`,
`join-err-unknown-long`, `join-err-ambiguous`, `join-err-long-with-value`,
`join-err-missing-value`), because the operand check would then run on the cut arguments.

## Deliberate deviations (for Claude to approve)

1. **Two named inputs, and the second `-`.** Card §0 asks for
   `input_named("left")`/`("right")` (02 §2.4: never drain one input before reading the
   other). Today the runner wires one port per stage (`exec.rs` names it after
   `AppletMeta.inputs[0]`), so `open_sides` checks `io.input_names()`: with one port both
   operands are opened as files and a `-` operand is the stage input exactly as GNU's `stdin`
   is; with both wired (the core's diamond harness, `testing::run_diamond`) the second `-`
   reads `right`. `tests/diamond.rs` passes over **spill and bounded** edges, which is what
   proves the merge advances the two ports in turn rather than buffering one side. With a
   single port, `join - -` is refused the way the reference refuses it
   (`src/join.c:582-584`), including the stale `ENOENT` its `error (EXIT_FAILURE, errno, …)`
   prints — that is what the pinned container records (`join-err-two-dashes`). *Accepted,
   and the reference's own text varies*: that `errno` is stale (no file was opened by the
   run), so what it prints depends on the locale — measured on this host, `/usr/bin/join
   - -` says `No such file or directory` under `LC_ALL=C.UTF-8` and prints nothing at all
   under `C` and `en_US.UTF-8`. This applet keeps the reference container's text, which is
   what the golden is recorded from; the 263-case differential therefore differs on that
   one row in the last two locales and on nothing else.
2. **The text fast path (04 §9.1) is used.** `Eng::emit` appends the pair's bytes into a
   64 KiB batch and hands it over with one `Output::bytes` call when
   `io.out().renders_text()`; the row path builds the same line in `Eng::buf` and passes it
   to `Output::line_with`, which carries the line numbers a structured consumer reads. Both
   paths call one writer (`run::write_pair`), never a second implementation, and the whole
   text suite passes on both (`cargo xtask golden join --suite text --force-rows`). It is
   the contract's answer for a text consumer and it removes a copy per line; measured on
   the card's benchmark it is worth a few percent on this host (the row path 92 ms against
   the batch's 89 ms for 1e6 lines), which is why it is kept for the reason 04 §9.1 gives
   and not as the G10 fix: what the G10 pass rests on is item 4. On a terminal the batch
   is handed over after **every** emitted line: `Output::is_terminal()` (public since
   api-0.78) is read once, next to `renders_text()` as 04 §9.1 says, and kept in `Eng`.
   glibc's `stdio` line-buffers a terminal, so the reference shows each line as it makes
   it — measured through a pty (`interactive.py`: `join - jb`, `join jb -`, `join -a1
   - jb` and `join -v1 - /dev/null`, GNU shows each line at once); a 64 KiB batch of our
   own would have shown nothing while an endless input waited. Off a terminal nothing
   changes, so the flag is not read in the merge loop (G10). A unit test of `Eng`'s batch
   pins both flags; the row path needs nothing, as the core flushes an eager sink itself
   (`Output::bytes` flushes when `eager`).
3. **The batch is flushed where the reference flushes.** The reference writes nothing of its
   own until `close (stdout)`, before `exit (status)` (`src/join.c:1160-1163`), and its
   disorder diagnostic goes through `error()`, which flushes stdout first. The flush points
   here are the same: before an `is not sorted:` line (`run::order_check`), before a read
   error and at the end of the run (`run::side_ended`, `run::run`), and before the
   `input is not in sorted order` summary (`src/join.c:762-764`). That order — output first,
   then the complaint — is what the `join-unsorted*`, `join-check-order-*` and `join-unsorted-
   nul-line` goldens pin, and it is why `side_ended` reports the output only when the side
   has something to report.
4. **Inputs are read as chunks, with one set of reused buffers per side**, not through
   `Input::lines`: a line iterator allocates a buffer per line, which the reference does not
   pay either (`readlinebuffer_delim`/`freeline`/`spareline`, `src/join.c:644-672`). A
   `Side` keeps its read buffer, the group's entries, the entry that broke the match, and
   the entry freed last; `read_line` copies a line into the entry it took and appends the
   field ranges into that entry's own list (`upstream::join::push_field_ranges`, the analogue
   of `xfields` appending into the line's array — a returned `Vec` is one allocation per
   line). A one-line group, which is both the common case and the card's benchmark, is an
   exchange of two entries rather than a loop over a group of one (`SWAPLINES`,
   `src/join.c:700-712`). The other per-line costs removed for the same reason: the output
   separator was built per pair (one allocation per output line) and is computed once as
   `main` does (`src/join.c:329`); the terminator search scans the first 96 bytes directly
   before falling back to `memchr`, because a text file's lines are shorter than the setup
   a vectorised search pays; and the merge reads the other side's current key in place
   instead of copying it per group.
5. **`check_order` is asked only where the reference's gate reaches it, and only the
   previous line's key is kept.** The reference's `check_order` returns at once unless
   `check_input_order == true || seen_unpairable` (`src/join.c:398-403`) and compares keys
   only; it stores whole lines because its `keycmp` may be handed any field, and it updates
   `prevline` on every read (`src/join.c:654-660`). So this applet keeps `prev_key` rather
   than a copy of the line, and does not call the check for lines that can never be
   checked. When the default mode's gate opens mid-run, the last line each side read is
   recorded first (`Side::remember_prev_last`) so the first check after it compares the
   same pair of keys the reference would — that is the only place where the two states
   are not step-for-step identical, and the argument above is why it is equivalent. Pinned
   by `run::tests::the_three_order_modes` (all three modes, and a disorder that appears
   only after the first unpairable line), by the `join-unsorted`, `join-check-order-*` and
   `join-nocheck-order` cases of the text and error suites, and by the `-i` and
   `--check-order` rows of the matrix.
6. **The byte order of `C` and `C.UTF-8` is taken directly** in `run::cmp_keys`
   (`Collation.is_bytes`), which is what `Collation.compare` does for those locales
   (api-0.44). A locale with a real collator still goes through it: the `en_US.UTF-8`
   cases of the golden suites, the ported `test_locale_collation`, and `join-z-unsorted`
   pin that path. The card's benchmark compares keys 1e6 times in `C.UTF-8`.
7. **The benchmark's corpus items.** Card §10 says `join {corpus:sorted-a-1e6}
   {corpus:sorted-b-1e6}`; `xtask corpus` has no such items (its list is in
   `xtask/src/corpus.rs:8-27`). `benches/bench.yaml` uses `numbers-1e6` (1e6 sorted
   numeric lines) against itself, where every line pairs, and against `jsonl-1e6`, where
   none do — with `-v1` and with `-a1 -a2` that is the widest output of the same pair —
   plus the `-o 0,1.1,2.1`, `-o auto -e -` and `-z` shapes, so every path the option
   list can send a pair of lines through is timed. That bounds the same code from both
   ends and asks more of it than the card's single row; the card's thresholds are
   unchanged (×1.5 wall, ×2.0 RSS + 8 MiB). Without item 4 the first run of that file
   measured **×1.59** (103.1 ms against GNU's 64.8 ms, with three further rows at ×1.39–
   ×1.51); with it the runs on this branch give **×1.20–×1.34** worst case (81–101 ms
   against GNU's 63–84 ms), so the G10 row of `GATES.md` is one of that range: the row
   moves by some 7% from run to run on this host, and the range rather than a single
   number is what is recorded here. Round 1 re-ran the whole gate on the merged tree
   twice: `join-1` measured **×1.31** (86.2 ms against GNU's 65.9 ms) and then **×1.30**
   (85.5 ms against 66.0 ms), inside that range, and the rows already inside it stayed
   there (`join-2` ×1.14, `join-3` ×0.85, `join-6` ×0.80). Round 2 ran the
   gate in full several times on its own trees; the readings of five of those runs are
   recorded here — `join-1` at **×1.20** (100.6 ms against
   GNU's 84.0 ms, the run on which every wall on the host was higher), **×1.30** (81.9
   against 63.0), **×1.22** (100.7 against 82.8), **×1.30** (81.4 against 62.6) and
   **×1.29** (81.3 against 62.8); the highest single row of any of those runs is `join-4`
   at ×1.32 (99.3 against 75.2), the rows beside `join-1` sit at ×0.98–×1.25 and the
   low rows stay low (`join-3` ×0.84–×0.94, `join-6` ×0.76–×0.84); no reading of any
   row comes near the ×1.5 wall. The terminal handover of item 2 costs nothing
   off a terminal, which is what those rows show: the flag is read once in `Eng::new`, and
   the benchmark runs into a pipe (`is_terminal()` false), so its loop is the one measured
   before either round.

1. **Item 5's `remember_prev_last` is the one place where the reference's and this applet's
   order-check state are not identical step by step.** The equivalence argument is in item
   5; the alternative — copy the whole previous line on every read — is what pushed the
   card's benchmark over its threshold. *Answered: the state is accepted.* Re-run on
   the fixed tree, the review's random-input differential (`fuzz.py`: 6000 random inputs
   per run, sorted and unsorted, random options, three locales) gives `differ=0` for both
   seeds it asks for (1 and 7), and its 263-case option corpus differential (`cases.sh`)
   gives 0 differences under `C.UTF-8` and one under `C` and `en_US.UTF-8` — the `join
   - -` row of item 1 above. Nothing in that measurement is an order-check difference.
2. **`-z` over the generated `random-1mib` corpus makes one input one line**, so `join-6`
   times the reader and one group rather than the merge. The `-z` behaviour itself is
   covered by the text suite (`join-z*` cases over 1 MiB inputs); the row is kept because
   a flag of the card's option list should not be un-timed everywhere. *Accepted: fine
   as it stands.*
3. **The card's §1 extension — `-j name` joins on a field *name* with structured inputs —
   and its §4.1 field-union schema are not built.** *Answer: deferred to F5, yes — not a
   gap in this applet.* Both need the plan `Join` node (card §4.2 names it F5) and the two inputs'
   schemas at describe time; today a row input is read as the text its own formatter
   writes, which is what GNU compares (`join-structured-input`). A name is refused with
   GNU's own message (`join: invalid field number: ‘name’`, exit 1) rather than half
   honoured, so nothing outside the card's §2 list is implemented partially. Recorded as
   `USAGE.md` §"Planned".

## Notes for the next M5 multi-input applet

`comm` (done) and `join` share the shape: two named inputs opened per side, one
`Side` per input with its own group buffers and its own order state, one key comparison
per step, and the tail of one input read for the order check alone. What `join` adds
beyond `comm` is the group cross product, so the buffers are per group, not a fixed
history of lines, and the flush points of item 3 matter more: a disorder here can appear
mid-output, where `comm`'s are all at the end.
