# `vmstat` changelog

## 0.1.0 — unreleased

Initial implementation: procps-ng 4.0.4's `vmstat` (`src/vmstat.c`), the version the
reference container pins. Review round 1 (G12, 2026-12-09) fixed ten findings — tests
first, and every touched fixture golden re-recorded from procps 4.0.4 itself through the
review harness (a userns bind-mounts the fixture tree over `/proc`), not hand-derived:

Review round 2 (G12, 2026-12-10) fixed the flush bug and the 0-row terminal:

- **Every report is flushed before the loop sleeps** (run.rs, all four loops: report,
  `-d`, `-p`, `-m`): procps line-buffers stdout (`setlinebuf`, vmstat.c:1067) and flushes
  in `-d` too (vmstat.c:725), so every report reaches a pipe or a file as it prints.
  Without it nothing appeared until exit and a kill/Ctrl-C lost it all (`timeout 3.5
  vmstat 1 > f`: procps 6 lines, gvnix 0). Regression: `every_report_is_flushed_before
  _the_sleep` (run.rs — a writer counting flush calls between reports).
- **A terminal reporting 0 rows repeats the header every 21 rows**, not 22:
  `winhi()` takes `ws_row` only when `0 < ws_row` (vmstat.c:926-935), so `rows == 0`
  keeps the 24-row fallback like a pipe does (review round 2 #2; case added to
  `header_height_follows_the_terminal`).

Round 1 findings:

- **`r` is `procs_running − 1`, floored at 0** (vmstat.c:401, 476): procps excludes
  itself from the running count; the port printed the raw kernel number.
- **The delta reports' `gu` is a delta** (`d(guest) + d(guest_nice)`, vmstat.c:466), not
  the running guest total — a static `vmstat 1 2` prints `gu 0` (and no longer subtracts
  the guest total from `us`), as procps does.
- **`-y` takes its baseline**: the snapshot before the loop is recorded (vmstat.c:387),
  so the skipped-first-report loop reports a real delta over the delay instead of the
  totals since boot.
- **`-p DEV` and `-m` re-read every pass** (`/proc/diskstats`, `/proc/slabinfo`), as
  `-d` and the reference do; the not-found check still precedes the header.
- **No production report bound**: the 100-report clamp applies only when
  `RunCtx::sleep_is_capped()` (api-0.144) — the G9/fuzz sleep budget. A production
  `vmstat 5` runs forever and a count is used as given; `unbounded()` is true for
  delay-without-count, so the core refuses whole-input operations at plan time.
- **The header repeat height is `winhi() - 3`** (vmstat.c:1063-1065) from
  `ParseCtx::term_size` (api-0.129), for the report and the `-d`/`-m` loops: the
  terminal's rows − 3, 22 when ≤ 0, 21 on a pipe — not a constant 21.
- **`-V` is the core's version text** (api-0.137, `gvnix_applet_api::version_text` over
  `META`, as `free` does), not a private one-line banner.
- **Unique long-option prefixes resolve** (`--vers`, `--st`, `--par=zdk0`, …): the walk
  takes the exact name first, then a unique prefix of its long table, as glibc's
  `getopt_long` does; ambiguous prefixes keep glibc's ambiguity message.
- **A zero-byte `/proc/meminfo` or `/proc/vmstat` is the missing-file refusal**
  (`vmstat: Unable to create meminfo structure` / `… vmstat structure`, exit 1) — a
  fixture-only shape, measured on procps.
- NOTES records the kept reference quirks it had been silent on (32-bit `bi bo in cs`
  on the reference, the empty-operand errno text, the empty-slabinfo errno) and the
  docs follow the behaviour.
