# `ps` notes

procps-ng 4.0.4 is the reference (`src/ps/parser.c`, `select.c`, `sortformat.c`,
`output.c`). The live comparison is `cargo xtask procdiff ps` (60 cases, 0 different, in
the pinned container: tests/procdiff.yaml); the command-line errors are also in
`gnu-diff.yaml` (23 cases, identical). The time columns are recorded over the fixture tree
in `tests/golden/text.yaml`, in three zones (`ps-times` UTC, `ps-tz-new-york`,
`ps-tz-kolkata`); the thread formats over the threads fixture (`tests/fixtures/proct`,
`ps-threads-L`, `ps-threads-T`, `ps-threads-nlwp`).

## Known differences from GNU

1. **Terminal width.** As procps (api-0.129 for the size, 0.1.5 for the rule):
   - the width is `COLUMNS`, else the terminal's size (`TIOCGWINSZ`) when both columns and
     rows are set, else 80; off a terminal unlimited
     (`global.c:244` `set_screen_size`: stdout, stderr, stdin, `/dev/tty`, then 80x24;
     `global.c:268` `if(!isatty(STDOUT_FILENO)) screen_cols = OUTBUF_SIZE`; `COLUMNS`
     overrides at `global.c:275` when it parses to a value in `(0, OUTBUF_SIZE)`).
     `check_header_width` is called once per format (`output.c:2369`).
   - **The line runs to a multiple of that width, not to the width** (`output.c:2116`
     `check_header_width`, called once per format): `total` is the sum of the columns' widths
     plus one separating space each (no space before the first), and a **last** `CF_UNLIMITED`
     column counts as 3, not its declared 27 (`-efl` totals 82, `aux` 70, `-eo pid,args` 11);
     then `active_cols` is the first multiple `screen_cols × i` that is at least `total`, cut
     off at `OUTBUF_SIZE/2`. In `show_one_proc` (`output.c:2175`) every column but the last is
     printed at its declared width (`max_rightward = fmt->width`, `output.c:2216`) and only
     the last takes `active_cols − actual` — so a `-f`/`-l`/`u` line runs past a narrow
     terminal to that multiple: measured 50x24 `-efl` → 100, 80 → 160; 120 with `COLUMNS=70`
     `-efl` → 140 (`text.rs` `active_cols`, tests from the pty measurements of 2026-12-07).
   - **The header is never cut** (`show_one_proc(NULL, fmt)` formats each name with
     `snprintf(outbuf, OUTBUF_SIZE, "%s", fmt->name)`, `output.c:2239` — never
     `max_rightward`): `ps aux` at 70 columns prints its 74-character header over the width
     while data lines stop at 70. A last column whose room is under 1 still loses almost all
     of itself (`outbuf[1] = '\0'`, `output.c:2277` and `:2284`) — that applies to the header too.
   - Not ported: `check_header_width`'s `CF_SIGNAL` case (a signal column gets its full
     16-character width in `total`) — gvnix has no signal column — and the AIX `case 0`.
     `screen_rows` (a header every 20 lines) is not `show_one_proc`'s business here.
2. **The BSD retry with options outside the pilot.** procps reads a failing command line
   again as BSD words (`arg_parse`). gvnix does too, but a retry that needs an option the
   pilot refuses (BSD `f` forest, `e`, `l`, `j`, `s`, `v`, …) reports the first error,
   where procps succeeds with that option: `ps -f -o pid` (procps: BSD `f` + `o pid`).
3. **The zone of the run is the core's.** `args::parse` asks `ctx.tz()` and every time
   column reads the instant through it, so `TZ`, `TZDIR` and `/etc/localtime` behave as
   glibc 2.39 does — the same behaviour `date` 0.1.1 has, and the same one a
   `localtime(3)`-calling procps asks of its libc. Nothing in ps parses a zone itself.

## Deliberate deviations (approved by Claude)

- The `--help`/`--version` text is gvnix's.
- Options outside the pilot (card §3) are refused: `option 'X' is not supported by gvnix
  yet`, in procps's error format (`error: …` and its usage block, exit 1).
- The environment is never shown (BSD `e`): it holds secrets.

## How it is built

- `args.rs`: procps's word classes (`arg_type`: BSD, pid list, UNIX, GNU, garbage), its
  messages, its BSD retry, and the formats of `generate_sysv_list` / `OL_u` / `DefBSD`.
- `cols.rs`: the `format_array` columns used, with their widths, `PIDMAX` (the digits of
  `kernel.pid_max`), justification and `pr_*` formatting.
- `text.rs`: `show_one_proc`; the header is written even when nothing is selected
  (`TextFormatter::header_without_rows`), but not after a run-time error, and not after a
  syntax error kept from `parse()` either (`run()` sets `RunState::failed` for both).
- `plan.rs`: the mask — the fields the columns and `--sort` read, widened by every field a
  query names. With a syntax error pending it is the whole table: the core checks
  `--sql`/`--select` against the described schema *before* the stage runs, so answering
  `Schema::text()` there made `ps -o pid,bad --select pid` fail with "unknown field 'pid'
  (fields: line, lineno)" instead of procps's error (0.1.3). Of the two ways to fix it, the
  `describe` one was chosen: a `UsageError` cannot print procps's bytes, because the core
  writes `<prog>: ` before a usage message
  (`crates/gvnix-applet-api/src/registry.rs:88`) and procps's error has no prefix; and the
  mask of an invocation that prints no row costs nothing.
- `run.rs`: one snapshot (`ctx.processes`), `select.c`'s bit table, `--sort`, one row of
  `proc.process@1` per process. Values the formatter needs and the rows do not carry (the
  time, `pid_max`, the page size) travel in a shared cell, wc's `TextWidth` pattern. The
  zone is not one of them: it is in `args`, because `ParseCtx::tz` is where the core reads
  it, and the time columns ask it about each instant (`cols::local_day`, `Tz::offset_at`).
- Threads (0.1.4, api-0.114): with `-L`/`-T`/BSD `H`, each chosen process is read again
  as its threads (`ctx.threads`) and every thread is a row: its own `stat`/`status` fields,
  its group's `ppid`/`pgid`/`sid` (the kernel writes them so), the process's `cmdline`.
  A process whose threads cannot be read keeps its own row.

## Open questions for review

1. **The group pid of a thread row.** `PID` must print the group's pid (card §7.8) while
   the schema (`proc.process@1`) carries no thread id and api-0.114 puts the thread's own
   id in `ProcInfo::pid`. `run()` therefore keeps the group pid in `RunState::tgid` beside
   each row, and the `PID` column reads it from there — the formatter is handed `&RunState`
   for the row being formatted, the same cell the time, `pid_max` and the page size travel
   in. The alternative — an API field for the thread id (`tgid` on the row) — would need an
   api bump; the card's api-0.114 was written without it, so the shared cell stayed. It only
   affects the text columns: a thread row's `pid` field is the thread's id, as the API says.
