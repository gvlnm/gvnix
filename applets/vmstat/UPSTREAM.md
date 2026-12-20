# `vmstat` upstream reuse record (08 §1.1)

Upstream: uutils/procps `src/uu/vmstat` @ `7d9faf8e9d47f3bcedfed857d14cc4d63dc5b61c` (`vendor/uutils-procps/src/uu/vmstat`, vendored 2026-12-07).

The reference is **procps-ng 4.0.4** (`src/vmstat.c` plus its `library/` stat, meminfo, vmstat,
diskstats and slabinfo readers), measured case by case in the pinned reference image
(`tests/gnu-ref/Dockerfile`, `procps=2:4.0.4-4ubuntu3.3`); the measurements are
`applets/vmstat/tests/procdiff.yaml`, the recorded GNU rows in `tests/golden/errors.yaml` and
the matrix in `tests/gnu-diff.yaml`. The uutils port was read for structure — which options a
vmstat has, which `/proc` files each mode reads, the order its CLI tests exercise — and for its
test suite (`tests/by-util/test_vmstat.rs`, all 14 tests ported into `tests/uutils.rs`), and not
for behaviour. Where uutils and procps disagree, procps won, as the card instructs (card §7).

No code was copied: `src/upstream/` is empty and every file below is a fresh port of the
procps source. The one place the two agree against their own naming — `vmstat -s`'s
"non-nice user cpu ticks" line is the raw `user` field of `/proc/stat`, not `user - nice`
(procps `library/stat.c:200` maps `TIC_USER` to `user` directly, `src/vmstat.c:886` prints it) —
is asserted by the ported upstream test `stats_user_ticks_use_raw_user`
(`vendor/uutils-procps/src/uu/vmstat/src/picker.rs`), which is why it is ported black-box
rather than excluded.

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `command` (the option table) | `vmstat.rs::uu_app` | fresh | the table is a transcription of procps's optstring `"afmnsdDp:S:wthVy"` (`src/vmstat.c:970`) and its `longopts` array, through the shared `SPECS` table (`args.rs`); `-p`/`-S` are required-value options (`p:S:` in the optstring) so glibc's own `option requires an argument` faults and `-Sx`'s inline value reach the core's `OptTable` (procdiff `unit-missing`, `unit-cluster`), which a clap `num_args(0..=1)` flag hides |
| `walk`, `parse` | `parser.rs::parse` | fresh | procps parses in its own `getopt` loop's order (vmstat.c:968-1030): `-f` exits inside the loop (`-f -S x` prints forks, exit 0 — unit test `forks_wins_wherever_it_sits`; `-S x -f` fails on the unit — procdiff `unit-before-forks`), the operand parse is `strtol_or_err` on the delay then the count (vmstat.c:1046-1061), `--` switches to operands only, and `-Sp`/`-Sy` take the rest of the cluster as the value (glibc). `ArgMatches` cannot answer "which option came first" or "what did glibc fault on" without the walk; `args.rs`'s header says what each piece is for |
| `usage`, the help text | `vmstat.rs::usage` | fresh (procps's `usage`) | procps prints the usage block from `usage()` and exits 1 there (vmstat.c:222-240); `USAGE_TEXT` reproduces it byte for byte (the `vmstat-help` golden records it from the reference). The upstream clap `override_usage` differs in shape and is not comparable |
| CPU percentages, memory, swap (`first`, `delta`) | `picker.rs::get_stats_from` | fresh (procps's formulas) | `Div = use+sys+idl+iow+sto` (0 ⇒ `Div = 1`, `idl = 1`), `use` includes nice, the guest subtraction (`cpu_gue`), `(100*x + Div/2) / Div` per column, `cs / Div` unrounded on
the first report (vmstat.c:433), `si`/`so` scaled by `kb_per_page` — `sysconf(_SC_PAGESIZE)/1024`,
4 on x86_64 (vmstat.c:358, 428-429, 514-516) — unsigned wraparound in the printed cells; `meminfo`'s derived lines (`used`, `active`, …) follow `library/meminfo.c`. uutils scales `si`/`so` by elapsed time (`picker.rs`'s `get_swap_info`
divides the pswp deltas by the period) where procps scales them by page count at a
hard-coded 4 KiB/page (same value on x86_64); procps's arithmetic is the one measured |
| the `-s` block | `picker.rs::get_stats_from` | fresh (procps's `sum_format`) | the 28 lines of vmstat.c:854-913 in procps's order, `%13lld`/`%13lu` widths kept (the `vmstat-stats` golden and `stats_lines_have_13_wide_numbers` pin them); the two tick lines agree with uutils' test (see above) |
| `-d`, `-D`, `-p` | `picker.rs::get_disk_sum`, `vmstat.rs`'s disk arms | fresh (procps's `disk_format`/`disksum_format`) | `library/diskstats.c`'s major/minor rule for what is a disk (`is_disk`: minor 0 or a whole-disk name), partitions counted but never summed (vmstat.c:815-835 — `disksum_sums_like_procps` pins it), the `/dev/` strip on `-p` (vmstat.c:998-1003, in the getopt switch), the three in-flight/time columns divided by 1000 in C's integer arithmetic |
| `-m` | `picker.rs`'s slab arm | fresh (procps's `slab_format`) | the slabinfo parse (header lines, the `#` comment, the `: slabdata` tail), name-sorted caches, root-only denial measured (the `vmstat-err-slabinfo-denied` error row; the fixture case is hand-derived since the reference container runs as uid 1000) |
| the report loop | `vmstat.rs::uumain`'s loop | fresh (procps's main loop) | first report is the since-boot averages and is printed before the first sleep; `-y` skips it and runs the loop once more (`else num_updates++`, vmstat.c:448) so it sleeps one delay; `-d`/`-p`/`-m` sleep after each report but the last; the header repeats every 21 rows (NOTES.md quirk 12: `winhi()`'s 24-row default minus 3 on a pipe); `-n` stops the repeats |
| `-t` | `vmstat.rs`'s timestamp arm | fresh (procps's `strftime` arms) | the ` -----timestamp-----` header column (vmstat.c:256-267) and the `%Y-%m-%d %H:%M:%S` cell with the zone name the header shows (vmstat.c:474-481, 318-320); the clock comes from `RunCtx::wall_clock()` (G2: no `SystemTime::now` in applets) |

## Excluded upstream tests

None: all 14 upstream tests (`vendor/uutils-procps/tests/by-util/test_vmstat.rs`) are ported
into `tests/uutils.rs` under their upstream names, and `picker.rs`'s
`stats_user_ticks_use_raw_user` is ported as well. `cargo xtask uutils-tests vmstat`:
14 upstream tests, 14 ported, 0 excluded, 0 unaccounted.

## Upstream bugs found

None found. The two places where uutils could have been read as authority — the `-s` tick
lines (raw `user`, as procps) and the disk sum (partitions counted, never summed) — both
agree with procps 4.0.4, and the ported tests pin the agreement.