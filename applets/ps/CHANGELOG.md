# `ps` changelog

## 0.1.8 — `w` and `--cols`

- **`-w`, `w`**: lines of at least 132 columns; given twice (`ps -ef ww`, `ps auxww`): no limit. Before,
  they were refused.
- **`--cols N`, `--columns N`, `--width N`** set the width, also in a pipe or file. `w` goes over them.
- With a word without `-` (`ps -f w`), `STAT` stands before `TIME`, and the last column of `-l` is `CMD`,
  as in procps.
- Test: `w_widens_and_cols_sets_the_width`, measured on terminals of 40 to 200 columns and in pipes
  against procps 4.0.4.

## 0.1.7 — Windows (api-0.157)

- **`ps` runs on Windows**, from the system's process list. What Windows does not have (process
  group, terminal, state, nice, flags, …) is `-`, the terminal `?`, never a 0; the fields are
  `platforms = UNIX`, so a query on one says so. A user that may not be read is `-` too.
- "System Idle Process" is not listed: its CPU time is the time nothing ran.
- Nothing changes on Linux.
- A note after the table names the columns Windows or macOS has no values for (api-0.158). `psr` and
  `wchan` are `platforms = LINUX`: macOS never had values for them.

## 0.1.6 — `etime` and `etimes`

- **`-o etime` and `-o etimes`** (owner 2026-12-21; they were refused as unknown columns):
  the time since the process started, `[[DD-]HH:]MM:SS` (`ELAPSED`, 11 wide) and whole
  seconds (`ELAPSED`, 7 wide), procps's `pr_etime`/`pr_etimes` (`src/ps/output.c:496-522`).
  The value is procps's `TIME_ELAPSED` (`library/pids.c:287`): the uptime in clock ticks,
  truncated, less the process's start tick, over the tick rate, truncated; a process that
  started after the uptime was read shows 0. Ubuntu's 4.0.4-4ubuntu3.3 takes the uptime from
  `clock_gettime` instead of `/proc/uptime` (LP 2159938): the same boot clock, the same ticks.
- Tests: unit `etime_and_etimes_count_from_the_uptime` (the fixture: 86499 s and 50 s);
  procdiff case `o-elapsed` (digits masked: `ELAPSED` is volatile there). Measured against
  procps 4.0.4 on ~590 live processes: 50 runs of procps, gvnix, procps, and gvnix's value
  was between the two procps values for every process, with identical text when equal.

## 0.1.5 — the terminal's width, and a narrow terminal let `-f`/`-l`/`u` lines run on

- the width of a terminal is its size, as procps (`ParseCtx::term_size`, api-0.129): `COLUMNS`, else the terminal when both columns and rows are set, else 80. Before, every terminal without `COLUMNS` was 80 wide (owner report: `ps -efl` cut at 80 in a wide terminal; bash and `gvnix sh` do not export `COLUMNS`). Tests: unit `the_width_is_columns_then_the_terminal_then_80`, measured on ptys against procps 4.0.4.
- **The line runs to a multiple of the width, not to the width** (job 240, procps
  `check_header_width`, `src/ps/output.c:2116`): the line width is the first multiple of
  the terminal width that covers the format's fixed columns (`total`: the widths plus one
  separating space each, a last `COMMAND` counted as 3 — `-efl` 82, `aux` 70), and the last
  column takes the rest (`show_one_proc`, `output.c:2175`). A `-f`/`-l`/`u` line on a
  terminal narrower than its fixed columns therefore runs past it: 50x24 `-efl` 100 (was
  79), `aux` 100 (was 69), no terminal size `-efl` 160 (was 80). The header is never cut
  (`output.c:2239` writes each name whole): `aux` at 70 columns prints its 74-character
  header over the width while data stops at 70. `-o pid,args` still ends at the width.
  Tests: `a_narrow_terminal_lets_fixed_formats_run_to_the_next_multiple` and
  `the_totals_are_procps_sums` (the pty measurements of 2026-12-07); the rule and its
  source lines are in NOTES.md item 1.

## 0.1.4 — threads: `-L`, `-T`, BSD `H`, and the `lwp`/`spid`/`tid`/`nlwp` keys

The owner scheduled threads on 2026-12-02 (card §2, §7.8; api-0.114 `RunCtx::threads`).
`-L`, `-T` and BSD `H` print one row per thread of every selected process, in thread-id
order, each thread read as a process is (`/proc/<pid>/task/<tid>/`): its own state, CPU
time and name, its group's ids, and — as the threads share the mm — the process's command
line with `-f` and BSD `H`. `-L` adds the `LWP` column, `-T` the `SPID` column; `-o` takes
`lwp`, `spid`, `tid` and `nlwp` (the last also without `-L`: one row per process, its
thread count).

- **The `PID` column of a thread row is the group's pid**, as procps shows it (card §7.8:
  `ps -L -p 7` prints `7` on every row, `LWP` the thread's id). api-0.114 gives a thread's
  `ProcInfo` the thread's own id in `pid` and the schema carries no thread id, so `run()`
  keeps the group pid in `RunState::tgid` beside each row and the `PID` column reads it
  there (the formatter is handed `&RunState` for the row being formatted); `lwp`/`spid`/`tid`
  read the row's own pid.
- **Fixtures and tests**: `tests/fixtures/proct` (`tests/tools/make_threads_fixture.py`),
  pid 7 `/gvnix sleep __p__ cat` with the threads 7 `gvnix`, 9 `u sleep`, 10 `u cat` — the
  stage threads of procdiff's fixture. Three golden cases (`ps-threads-L`, `ps-threads-T`,
  `ps-threads-nlwp`), four procdiff rows (`threads-L`, `threads-T`, `threads-H`,
  `threads-o`); `cargo xtask procdiff ps`: 60 cases, 0 different.

## 0.1.3 — a bad `-o` keeps procps's error when `--sql` or `--select` is present

- **The bug** (found by the owner, 2026-11-28). Without the option ps is right, exactly as
  procps 4.0.4 — `ps -eo pid,vsz/10^9,comm` prints `error: unknown user-defined format
  specifier "vsz/10^9"`, the usage block, exit 1. Add a query and procps's error vanished
  behind the core's:

  ```console
  $ gvnix ps -eo pid,user,vsz/10^9,comm --sql "where user = 'alice'"
  ps: --sql "where user = 'alice'": column 7: unknown field 'user' (fields: line, lineno)
  $ gvnix ps -o pid,bad --select pid
  ps: --select 'pid': column 8: unknown field 'pid' (fields: line, lineno)
  ```

- **Why.** `args::parse` keeps a syntax error in `PsArgs::error` and returns `Ok`, so that
  `run()` can print it the way procps does — with no `ps:` prefix, and with procps's own
  usage block. `plan::describe` answered `Schema::text()` for such an invocation (fields
  `line`, `lineno`), and the core checks `--sql`/`--select` against the described schema
  *before* it runs the stage: the query was refused first and procps's error never showed.

- **The fix.** With an error pending, `describe` answers `proc.process@1` with its full field
  set (`Described::rows` of every `PROCESS` field, opaque lowering, no pushdown claim): a
  query on any ps field passes the check, and `run()` prints the error and its usage text and
  exits 1 before any row. `run()` also marks the run failed (`RunState::failed`), as the
  run-time list errors already did, so the text formatter prints no header for the listing
  that never happened. The other candidate — returning the error from `parse()` as a
  `UsageError` — was ruled out: the core writes `<prog>: ` before a usage message
  (`crates/gvnix-applet-api/src/registry.rs:88`), and procps's has no prefix, so it could not reproduce procps's bytes.
  `--sql`/`--select` naming a field ps does not have still reports the SQL error, which is
  the core's to give.

- **The test.** `errors.yaml`: `ps-err-o-expr` (`-eo pid,vsz/10^9,comm`, recorded from
  procps 4.0.4) and the same invocation with `--sql "where pid > 1"`, `--select pid`,
  `--emit jsonl`, plus `-o pid,bad --select pid`: all five expect procps's bytes and exit 1.
  `plan::tests::a_pending_error_answers_every_ps_field` pins the mask. The `--emit` case
  passed before the fix (its stage asked no query); it is here so it stays that way.

## 0.1.2 — `bsdstart`'s day boundary is whole seconds (the 0.1.1 review's one item)

- **The bug.** For one second, a day after a process started, `ps -o bsdstart` (the `START`
  column) printed the clock where procps prints the date: ` 23:59` where procps prints
  `Mar  7`. `cols::bsdstart` subtracted the two nanosecond instants and
  truncated the *difference*; procps truncates each *instant* first, so its age is a whole
  number of seconds and the day test is one second wide. Found by the reviewer's live
  differential (`-o pid,start_time,bsdstart,stime`): 70 of 3570 listings, every one of them
  at now = start + 86400 s on a row whose start ticks fell in the previous whole second.
  The other time columns were identical in all 25704 listings of that review, and are here.
- **The rule, procps-ng 4.0.4 `pr_bsdstart` (`src/ps/output.c:915-926`).** `start =
  boot_time() + TICS_BEGAN / Hertz` (`:919`) is integer division: a whole second. Its age is
  `seconds_ago = seconds_since_1970 - start` (`:920`), where `seconds_since_1970` is
  `time(NULL)` (`:2367`) — whole seconds too — and `if (seconds_ago < 0) seconds_ago = 0`
  (`:921`). The form is `ctime(&start)+4` (`%b %e`, the date) when `seconds_ago > 3600*24`
  (`:922`) and `ctime(&start)+10` (`%H:%M`, the clock) up to it, both cut to 6 columns by
  `outbuf[6] = '\0'` (`:924`). `fn start` (`pr_start`, `:1102-1113`: `t + 60*60*24 >
  seconds_since_1970`) and `cols::local_day` (`pr_stime`'s `tm_yday` test, `:1078-1100`) were
  built on the same whole seconds; only `bsdstart` was not.
- **The fix.** `cols::bsdstart_at` compares what procps compares:
  `now_ns.div_euclid(1_000_000_000) - start_ns.div_euclid(1_000_000_000)`, `.max(0)` (its
  `seconds_ago < 0`), `> 86_400` (its `> 3600*24`). The two forms, the zone they are read
  in and the 6-column cut are unchanged.
- **The test.** `cols::tests::bsdstart_compares_whole_seconds_across_the_day_boundary`
  pins that second: a start at 1000.9 s and now at 87401.0 s is 87401 - 1000 = 86401 whole
  seconds, so the date form (`Jan  1`); the boundary itself — a start at 1000.0 s and now at
  87400.9 s, 86400 whole seconds — is not over a day, so the clock form (` 00:16`). The same
  pair in `America/New_York` with the pinned zone files and the start at 2026-03-08 04:59
  UTC (Mar 7 23:59 EST): `Mar  7` a second past a day, ` 23:59` up to it. Without the fix
  the first assertion fails with ` 00:16`: 86400.1 truncated is 86400, the clock.

## 0.1.1 — the run's zone is read, not guessed (api-0.92)

`TZ=America/New_York ps` showed UTC. `args::parse` asked `gnu::Tz::parse` for the `TZ` word,
which is the pilot's fixed-offset subset: `TZ=EST5`, `TZ=+5:30` worked, a zone name fell back
to UTC. The core has read real zones since api-0.92 (`docs/CHANGELOG.md`, 04 §Helpers' `Tz`
row; `date` 0.1.1 is the same fix for `date`). This release reads the zone through that.

- **The zone is `ctx.tz()`** (`crates/gvnix-applet-api/src/ctx.rs:65`, `args.rs`): `TZ`,
  `TZDIR` and `/etc/localtime` as glibc 2.39 does — zone files, POSIX rule strings with DST,
  glibc's fallbacks for a name with no file. `TZ=America/New_York`, `TZ=Asia/Kolkata` and
  `TZ=EST5EDT` are their zones; an unset `TZ` is `/etc/localtime`, which is UTC in the
  reference container (`tests/gnu-ref/Dockerfile:24`).
- **A start time is read at its own instant.** `RunState.tz_offset` — one offset, taken at
  the moment of the run — is gone; `cols::local_day` shifts an instant by
  `Tz::offset_at(secs)` (`crates/gvnix-applet-api/src/gnu/tz.rs:246`), which is what procps's
  `pr_stime` compares when it calls `localtime(3)` on both times (`output.c:1078`: `tm_yday`,
  `tm_year`). In a zone that has changed since the process started, the day boundary now moves
  with the zone: `TZ=America/New_York` puts a start at 2026-03-08 04:59 UTC on **Mar 7**
  (23:59 EST), where one offset for every time read it as 00:59 on Mar 8 and printed it as
  today's clock. Unit tests: `cols::tests::stime_reads_each_instant_in_its_own_zone_across_a_dst_change`,
  `stime_uses_a_half_hour_zone_offset_too`.
- **`lstart` and `start` are the columns of the zone-sensitive test.** `pr_lstart`
  (`%a %b %e %H:%M:%S %Y`, header `STARTED`, 24 wide) and `pr_start` (`HH:MM:SS` while the
  start is under a day old, `  Mon DD` after that, 8 wide): procps has both, 0.1.0 did not,
  and `-o stime,lstart,start` is the comparison that shows a zone reaching the output.
- **Tested**: goldens `ps-tz-new-york` and `ps-tz-kolkata` (the fixture read in two zones,
  against `ps-times` for UTC), `run::tests::a_zone_name_in_tz_is_a_zone` (the whole chain in
  process, both zones, with `TZDIR` at the pinned `vendor/tzdata/2026f`), procdiff case
  `o-lstart` (`-eo pid,stime,lstart,start` on live processes: `STARTED` is not masked, so the
  two sides must agree on every character), and the three zone columns still byte-identical in
  `o-start`.
- **Not in ps**: a per-case environment for a procdiff case, which is what would let the live
  differential run under `TZ=America/New_York` and `TZ=Asia/Kolkata` as the goldens do —
  `CONTRACT_REQUEST.md` §1.

## 0.1.0 — unreleased

- procps-ng 4.0.4's `ps` for the pilot: UNIX (`-e -A -f -F -l -p -u -U -C -o`), BSD
  (`a u x o p U`, a bare pid) and GNU (`--pid --ppid --user --User --format --sort
  --no-headers`) words; procps's columns, layout, selection and errors.
- Rows of `proc.process@1`, so `--sql`, `--select`, `--emit` and routes work on every
  field.
