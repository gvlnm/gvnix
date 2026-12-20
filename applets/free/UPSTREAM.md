# `free` upstream reuse record (08 §1.1)

Upstream: uutils/procps `src/uu/free` @ `7d9faf8e9d47f3bcedfed857d14cc4d63dc5b61c` (`vendor/uutils-procps/src/uu/free`, vendored 2026-12-07)

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `FreeArgs` / parsing | `src/uu/free/src/free.rs` (`parse`) | fresh | uutils parses with clap and invents its own error texts; the reference (`getopt_long` + `local/strutils.c` parsers) reports in command-line order with procps's messages, and `free -V extra` must succeed — clap cannot express that (same choice as `ps`) |
| `MemInfo` | `src/uu/free/src/free.rs` (`parse_meminfo`) | adapted | uutils reads `/proc/meminfo` with `std::fs` (banned; must go through `RunCtx::proc_read`) and its values are not scaled at parse; the field set and the `kB`→bytes conversion follow `library/meminfo.c`, unit-tested in `text.rs`/`args.rs` |
| `used` formula | `free.rs` (`get_used`) | fresh | uutils keeps 3.x's `total − free − buffers − cache`; 4.0.4's `meminfo.c:713-716` is `total − available` with the `memfree` fallback — measured against the pinned reference |
| print loop | `free.rs` (`print_table`/`print_head`) | fresh | uutils' column widths and human shapes differ from procps's (`scale_size`, the 15/8/8/6/… header runs); byte-for-byte against `free.c` |
| `-h` (`scale_size`) | — | fresh | procps-derived: uutils' `humanized` diverges from procps twice over (unit picked by magnitude instead of the column-fit walk; integer form from the f32-rounded value instead of the double division), so the whole loop is procps's — see "procps-derived code" |
| `--help`/`-V` text | — | fresh | procps's `usage()` block, verified byte for byte (1155 chars); uutils prints clap's |

## Excluded upstream tests

None — all 12 tests of `vendor/uutils-procps/tests/by-util/test_free.rs` are ported in
`tests/uutils.rs` under their upstream names. Three carry reference-derived
expectations instead of upstream's:

| Test | Difference | Why |
|---|---|---|
| `test_count_zero` | message: `free: failed to parse count argument: '0': Numerical result out of range` (upstream expected `free: count argument must be greater than 0`) | uutils' text is not procps's; the reference (`free.c:288-297` via `strtol_or_err`) wins |
| `test_seconds_zero` | message: ``free: seconds argument `0' is not positive number`` (upstream expected `free: seconds argument must be greater than 0`) | same: reference wins (`free.c:271-287`) |
| `test_line`, `test_count_line` | patterns take an optional trailing space (`MemFree +\d+ ?`) | procps 4.0.4 prints a space after the last `-L` value (measured with `cargo xtask gnu-run free -- -L \| cat -A`); uutils prints none, so upstream's own regex would not pass the reference |

## procps-derived code (GPL-2.0-or-later)

| Item | procps source | Where | Note |
|---|---|---|---|
| `strtod_nol` | 4.0.4 `local/strutils.c` (`strtod_nol_or_err`) | `src/args.rs`, credited in place | the `-s`/`--seconds` number grammar (optional comma separator, no exponent); procps is GPL-2.0-or-later and gvnix GPL-3.0-or-later, so this is allowed under docs/08 §2 with the credit (review round 1, LICENCE note) |
| `scale_size` (the `-h` walk) | 4.0.4 `src/free.c` (`scale_size`, free.c:141-166) | `src/text.rs` (`scale_human`), credited in place | the unit walk from B up, first text that fits the column (≤ 4 chars, the minus counting toward it), `%.1f` of the float then `(long)` of the double division; review round 2 #1/#2: uutils' `humanized` (magnitude-picked unit, f32-truncated integer form) diverges on negatives (`0Mi` vs `-100Ki`) and on ~1 TB (`999G` vs `1000G`), so the uutils port was dropped and the loop is procps's |

## Upstream bugs found

`humanized` (uutils' `-h` shaping, free.rs:455-481) diverges from procps-ng's `scale_size`
review round 1 #3: uutils computes in f64 and prints a decimal whenever `value * 10 < 100`
(round-half-up), while procps prints `%.1f` of an f32 (ties-to-even) and falls back to the
integer form only when the string does not fit the column (≤ 5 chars, ≤ 4 with `--si`).
Measured against procps-ng 4.0.4: 288 of the reviewer's 1080 tie fixtures differ —
1310720 kB gives `1.3Gi` (uutils) vs `1.2Gi` (procps), 9716797 kB with `--si -h` gives
`9G` vs `9.9G`. Review round 2 #1/#2 found two more divergences of the uutils shape that
the round-1 port kept: the unit is picked by magnitude instead of walking B→P for the
first text that fits the column (a −100 kB column prints `-100Ki` where procps prints
`0Mi`), and the integer form truncates the f32-rounded value instead of the double
division (976562499 kB with `--si -h` prints `1000G` where procps prints `999G`). The
whole loop is therefore procps-derived now (`src/text.rs` `scale_human`, credited) and the
uutils port is gone; all reviewer fixtures and goldens pass. Upstream (uutils/procps) has
not been notified.