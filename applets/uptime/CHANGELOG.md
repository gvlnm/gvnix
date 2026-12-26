# `uptime` changelog

## 0.1.2 — Windows (api-0.157)

- **`uptime` runs on Windows**, with the people signed in. Windows measures no load average, so the
  line ends before it and `load1`, `load5` and `load15` are `platforms = UNIX`.
- Nothing changes on Linux and macOS.
- A note names the load averages that are missing (api-0.158).

## 0.1.1 — unreleased

- **A partial `infinity` word in `/proc/loadavg` fails the conversion, as glibc's does**
  (`src/run.rs`): a word that starts `infinity` but stops short (`infi`…`infinit`) is no
  assignment at all, so `infin 1 2` reads as three 0.0 loads and `1 infin 2` as
  `1.00, 0.00, 0.00` (G12 round 4 follow-up, measured from procps-ng 4.0.4). `inf`,
  `infx` and `infinity` are unchanged.

## 0.1.0 — unreleased

Initial implementation: procps-ng 4.0.4's `uptime` (`src/uptime.c`, `library/uptime.c`), the
binary Ubuntu ships as `/usr/bin/uptime`.

- **The option loop is procps' loop, word for word** (`src/args.rs`): glibc `getopt_long`'s
  scan over `-p/-s/-h/-V`, where `-h`, `-s` and `-V` return from *inside* the scan — a word
  after them is never an option, so `-p -s` prints the since line and `-s -Q` exits 0 — long
  options match by prefix with getopt_long's ambiguity and `--flag=value` wordings, and any
  leftover operand is the usage block alone, exit 1 (glibc's per-option messages first). The
  usage block is the measured `usage()` text, printed raw: GNU's block has no `prog:` prefix.
- **The default line is `library/uptime.c`'s `sprintf` sequence** (`src/text.rs`): the leading
  space, `%02d:%02d:%02d up `, the days clause, `%2d:%02d, ` hours or `%d min, `, `%2d ` users
  with the 4.0.4 singular/plural rule, `  load average:` with three `%.2f` loads. `-p` follows
  `procps_uptime_sprint_short`'s strict `>` thresholds to the last clause — exactly one day is
  not more than a day, so 86400 s prints `24 hours, 0 minutes`.
- **`-s` is now minus the uptime** (`src/run.rs`), formatted `%Y-%m-%d %H:%M:%S` in the local
  zone through `gnu::format_gnu_time` (`src/uptime.c:37-62`).
- **The user count is utmp's** (`src/utmp.rs`): 384-byte records through `ctx.fs()`,
  `USER_PROCESS` entries with a non-empty `ut_user`, 0 when the file cannot be read (card §7
  pitfall 4, what a container without utmp shows). `GVNIX_TEST_UTMP` redirects it for the tests
  (NOTES.md deviation 1).
- **`/proc/uptime` and `/proc/loadavg` go through `RunCtx::proc_read`** (api-0.131), never
  `std::fs`, so `GVNIX_TEST_PROC=DIR` fixes the numbers; an unreadable `uptime` file is
  `Cannot get system uptime`, exit 1, and an unreadable `loadavg` reads as three 0.0 loads.
- **`proc.uptime@1`** (`src/schema.rs`): `{ time, up_secs, users, load1, load5, load15 }`, all
  `Free`, all always present (card §4/§4.1); `lowering: opaque`, no pushdown (§4.2/§4.3).
  `up_secs` is the fractional F64 `/proc/uptime` gives (review B2b; API_VERSION 0.98 → 0.99).
  The default and `-p` wordings render through a `TextFormatter`, so `--sql`, `--select`,
  `--emit` and routing see the same one row the line prints.
- **One action** (`src/actions.rs`): `uptime.read`, `Read`, no resources, always (§5), with the
  G3 unit test the card asks for per row.
- **Tests.** 36 lib tests (the option loop's corners, both wordings' formulas, the utmp record
  parsing, the run's error paths); `tests/uutils.rs` ports the 5 upstream uutils tests that
  survive the no-operand reference, `UPSTREAM.md` excludes the 11 that take a file operand;
  63 golden cases over the five suites, including the six ids of card §8; `tests/gnu-diff.yaml`
  is 11 deterministic cases, `tests/procdiff.yaml` 9 live cases, both 0 different (`-V` is in
  neither: gvnix's version text is its own, NOTES.md).