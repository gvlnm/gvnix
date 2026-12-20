# vmstat — implementation notes

What this applet is, where the numbers come from, and the places where the port and the
reference disagree or the reference's own arithmetic is surprising. Line numbers are
procps-ng 4.0.4's `src/vmstat.c` and `library/*.c` as vendored in the reference image
(`tests/gnu-ref/Dockerfile` pins `procps=2:4.0.4-4ubuntu3.3`); every measurement below was
taken with `cargo xtask gnu-run vmstat -- ARGS` unless said otherwise.

## The shape of the tool

One action, `vmstat.read` (class Read, cost Free everywhere): read `/proc/stat`,
`/proc/vmstat`, `/proc/meminfo`, `/proc/uptime` (and `/proc/diskstats`, `/proc/slabinfo`,
`/sys/block` for the modes that need them), render one or more reports. There is no input
file and no operand but the two numbers `delay` and `count`, so the structured surface is
the default report's 18 fields (`schema.rs`, id `gvnix.vmstat@1`); `-s`, `-d`, `-D`, `-p`,
`-f`, `-m` are text-only in 0.1 — their tables are not relational output and
`text_formatter` returns `None` for them (plan.rs).

The report loop is vmstat.c:451-546 exactly: the first report is the since-boot average
(new_format's printf block, vmstat.c:390-449), every later report is a delta over the
measured sleep (the loop body, vmstat.c:451-546), `count` 0 or 1 means one report, N≥2 means
N reports with
the delay between them, and a delay operand without a count means run forever.

## Known differences from GNU

Where the reference's behaviour is surprising. Every one below is **kept** by the port
(measured on the reference image, pinned by goldens or unit tests); the deliberate
deviations from the reference are the next section.

1. **The first report divides context switches by the full interval** (vmstat.c:433:
   `SYSv(stat_CTX) / Div` with no `+ divo2` rounding, while every other CPU column goes
   through `(100*x + Div/2)/Div`). With the fixture's `ctxt 54321` and `Div = 10080` that
   is 5, where the rounded formula would say 5.39→5 anyway on this data — but the fixture
   in `text.yaml` is built so the two differ nowhere, and the unit test
   `first_report_matches_procps_formulas` pins the unrounded division directly.
2. **`si`/`so` are pages per second times `kb_per_page`** (vmstat.c:428-429 on the first
   report, 514-516 in a delta), where `kb_per_page = sysconf(_SC_PAGESIZE) / 1024`
   (vmstat.c:358) — 4 on x86_64, so the two agree here and the fixture is written for 4 KiB.
   gvnix hard-codes 4 KiB/page: on a 64 KiB-page host the reference would scale `si`/`so`
   differently, which no gate in this project measures (kept in NOTES rather than coded:
   the hard-code is the simplification).
3. **A zero interval becomes 1, not an error** (vmstat.c:414-417 in `first()`, 495 in
   `delta()`: `if (!Div) { Div = 1; cpu_idl = 1; }`): two identical reads give a report of
   zeros with `id = 100` and `gu = 0` — the guest column is a delta like every other CPU
   counter in a delta report (`cpu_gue = d(guest) + d(guest_nice)`, vmstat.c:466; review
   round 1 #2, recorded from procps). See `vmstat-delta`.
4. **Guest time is subtracted from user time before the percentages** (vmstat.c:419 in
   `first()`: `cpu_use = (cpu_use >= cpu_gue)? cpu_use - cpu_gue : 0`, and the same in
   `delta()` at vmstat.c:500-501), so
   `us + sy + id + wa + st + gu` sums to 100 only because `gu` is reported separately.
   Pinned by `first_report_matches_procps_formulas`.
5. **Negative counts wrap** (vmstat.c:1057: `num_updates = strtol_or_err(...)` into an
   `unsigned`): `vmstat -- -1` as a count is `u64::MAX` reports. Reachable only after
   `--`, because a leading `-1` is parsed as the delay and refused (`delay must be
   positive integer`, vmstat.c:1049). The unit test `invalid_count_forms` (args.rs)
   pins the wrap; the edge suite does not run it, because it is an infinite run by
   design.
6. **`-0` is an invalid option, not a negative delay**: the getopt string is
   `"afmnsdDp:S:wthVy"` (vmstat.c:970), so `-0` faults with glibc's
   `invalid option -- '0'` + usage. A negative delay needs `--`.
7. **`-f` prints and exits inside the option loop** (vmstat.c:984-987: `case 'f':
   fork_format(); exit(0);`), so options after it
   are never read: `vmstat -f -S x` prints the forks count, exit 0 (measured), while
   `vmstat -S x -f` fails on the unit first (measured; procdiff's `unit-before-forks`).
8. **`-S` validates where it is read** (vmstat.c:1004-1022), and accepts `b B m M` as well
   as `k K` even though the refusal message names only `k, K, m or M` (measured:
   `-S b`, `-S B`, `-Sm` all run). Lowercase `m` is 10^6, `M` is 2^20 (`UNIT_m`/`UNIT_M`,
   vmstat.c:55-59).
9. **`-p` loses a leading `/dev/`** (vmstat.c:998-1003) and the device is looked up in
   `/proc/diskstats` by name; an unknown name is `Disk/Partition %s not found`, exit 1
   (vmstat.c:587, 593).
10. **`-m` needs `/proc/slabinfo`, which is root-only** (`-r-------- 1 root root` on
    every machine measured, container included): `Unable to create slabinfo structure:
    Permission denied`, exit 1. The golden is fixture-based; the refusal is measured in
    `errors.yaml`.
11. **Slab rows truncate the name to 24 columns** (`%-24.24s`, vmstat.c:786) and the
    columns are `Num Active Num Total Size Pages` right-aligned in 6; slab values go
    through `unitConvert` with the `*1024` suppressed (vmstat.c:333-338: the slab branch
    divides by `dataUnit` only), so `-Sm` turns a 64-byte object size into 0.
12. **The header repeats every `winhi() - 3` rows** (vmstat.c:453-455:
    `if (moreheaders && ((i % height) == 0))`, height from vmstat.c:1063-1065): the
    terminal's rows minus 3, 22 when that is ≤ 0, and 21 when stdout is not a terminal
    (`winhi()`'s `TIOCGWINSZ` ioctl fails — as it does on every pipe and file, the
    reference container included — and the 24-row fallback gives `24 - 3 = 21`). gvnix
    reads the same measurement through the core's `ParseCtx::term_size` (api-0.129), as
    `ps` and `ls` do (review round 1 #6; unit test `header_height_follows_the_terminal`
    in args.rs), so an interactive run repeats the header exactly where the reference
    does. The `-d`, `-D` and `-m` loops use the same height. A terminal reporting 0
    rows keeps the same 24-row fallback — `winhi()` takes `ws_row` only when
    `0 < ws_row` (vmstat.c:926-935) — so it repeats every 21 rows, not 22 (review
    round 2 #2).
13. **`-w` widens the columns and `-t` appends the timestamp column**; the two combine
    (edge's `vmstat-edge-wide-timestamp`). The UTC label right-aligns under the wide
    header, as the reference prints it.
14. **`-y` skips the first (since-boot) report and runs the loop one more time**
    (vmstat.c:448 `num_updates++` before the loop) — but the baseline snapshot is still
    taken before the loop (vmstat.c:387-388, 468-469), so the report is a real delta over
    the delay, not the totals (review round 1 #3, recorded from procps; edge's
    `vmstat-edge-no-first`).
15. **`--version` is the core's version text** (api-0.137, `gvnix_applet_api::version_text`
    over `Vmstat::META`, as `free` does it — review round 1 #7): the procps-ng version
    this port was tested against, in procps's shape. `--help` is the reference's text byte
    for byte (procps's help has no FSF line to strip), recorded from the reference image
    as `vmstat-help`.
16. **`-D` sums disks and partitions from `/sys/block` membership** (vmstat.c:800-850):
    a name in `/sys/block` counts as a disk, everything else as a partition. The runner's
    `/sys/block` is not fixture-controllable, so `vmstat-disk-sum`'s golden says
    `0 disks / 3 partitions` for the fixture's devices (`zdk0`, `zdk0p1`, `zdt0` are in
    no runner's `/sys/block`); the arithmetic is pinned by the unit test
    `disksum_sums_like_procps` (text.rs).
17. **`bi`/`bo`/`in`/`cs` print as 32-bit unsigned** (`%5lu` over a `long` truncated by
    C on the reference's build; review round 1 #10a): with `pgpgin` reaching
    98765432109876 over 100 s (the `fx/wide` fixture), procps prints `4106810314` and
    gvnix the true `987654321098`. Reaching the wrap takes more than 4·10⁹ blocks per
    second on average — kept, not copied: gvnix prints the 64-bit value.
18. **`vmstat 1 ""` carries an errno text the reference omits** (review round 1 #10b):
    procps prints `failed to parse argument: ''` there, gvnix appends
    `: No such file or directory` (a leftover errno from the reference's own library —
    the reference appends it for `"" 1`, so the text is not even stable on its side).
    Kept as the port prints it; do not chase the omission.
19. **An empty `/proc/slabinfo` (fixture only) says `Invalid argument`, the reference says
    `Inappropriate ioctl for device`** (review round 1 #10d): the reference's message is
    a stale errno from its own failure path. Both refuse with exit 1; left as measured
    divergence, not copied.
20. **Every report is flushed before the loop sleeps** (review round 2 #1): procps
    line-buffers stdout (`setlinebuf`, vmstat.c:1067) and flushes in `-d` too
    (vmstat.c:725), so `vmstat 1 > f` or `vmstat 1 | grep` shows every report as it
    prints, and a kill or Ctrl-C loses nothing. gvnix flushes before every `ctx.sleep`
    in all four report loops (report, `-d`, `-p`, `-m`; run.rs), as `ping` and
    `tail -f` do. Pinned by `every_report_is_flushed_before_the_sleep` (run.rs — a
    writer counting flush calls between reports; it fails without the flush).

## Deliberate deviations (for Claude's review)

1. **Under the test-only sleep cap, the report loop stops after 100 reports per run**
   (`MAX_UPDATES`, run.rs — rewritten after review round 1 #5). `report_bound` clamps
   only when `ctx.sleep_is_capped()` (api-0.144) is true — i.e. only when
   `GVNIX_TEST_MAX_SLEEP` shortens every sleep, which is how docs/05 §G9 runs the edge
   suite (10 s wall) and how the fuzz runner runs (libFuzzer `-timeout=5`). There an
   unbounded loop (`vmstat 2147483647`, `vmstat 1 2147483647`) streams ~84 bytes per
   10 ms and never reaches the suite's 1 MiB cut, so §G9's approved answers (reject,
   clamp or stream) need the clamp: an infinite run and any count above the bound stop
   after `MAX_UPDATES` = 100 reports. 100 reports cost ~1 s of capped sleep, under both
   budgets (the original bound of 500 made even `vmstat 4000` — a fuzz artifact, deep
   round 2 — a "timeout" finding).
   **A production run is unbounded, exactly like the reference**: `vmstat 5` runs forever
   and a count is used as given (the round-1 build wrongly stopped `vmstat 5` after 100
   reports). `Vmstat::unbounded` answers true for delay-without-count (run.rs, lib.rs),
   so the core refuses whole-input operations at plan time as it does for `tail -f`.
   Pinned by `report_bound_uncapped_returns_what_was_given` and
   `report_bound_clamps_huge_and_infinite_shapes` (run.rs) and
   `test_huge_operands_are_clamped` (tests/uutils.rs — those run with the cap on, so
   they stay green by design).

## The fixture tree

`tests/fixtures/proc/` holds the six files the report reads (`stat`, `vmstat`, `meminfo`,
`uptime`, `diskstats`, `slabinfo`), served through `GVNIX_TEST_PROC` (every `/proc` read
goes through `RunCtx::proc_read`/`proc_list`, api-0.131 — never `std::fs` for `/proc`).
The numbers are chosen so every column is non-trivial and the arithmetic is checkable by
hand; `tests/golden/text.yaml`'s header comment derives every expected line from them
(`Div = 10080`, `divo2 = 5040`, `us = 10`, `id = 79`, …). `tests/fixtures/empty-vmstat`
and `tests/fixtures/empty-meminfo` hold zero-byte `vmstat`/`meminfo` files with otherwise
valid trees — the fixture-only refusal shapes (quirk-adjacent, review round 1 #9). `/sys/block` is listed through
`ctx.fs().open_dir` with a `GVNIX_TEST_SYSBLOCK=FILE` hook (one device name per line, the
`ss` precedent), so the `-D` golden's "all devices are partitions" expectation replays on
any host (`procfs.rs::sys_block_names`); `tests/fixtures/sysblock` holds the file the
text goldens point at.

## What is not here in 0.1

- No color, no interactive refresh. The header height does follow the terminal
  (`ParseCtx::term_size`, quirk 12); the rest of `winhi()`'s surface is unused.
- No `--unit`/`-S` for the disk tables beyond what `unitConvert` does (the disk columns
  are sector counts and are never converted, as in the reference).
- The structured surface is the default report only; the six text-only modes emit rows
  through the text formatter, not the schema.