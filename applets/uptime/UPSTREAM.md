# `uptime` upstream reuse record (08 §1.1)

## Derivation from the reference (08 §2)

The behaviour reference is procps-ng 4.0.4's `uptime` (GPL-2.0-or-later, Ubuntu's
`/usr/bin/uptime`). The files that translate or adapt its code carry the docs/08 §2 header
(`// Derived from procps-ng 4.0.4 <file>, Copyright (C) the procps-ng authors,
GPL-2.0-or-later.`):

| Applet file | Reference file | What it gives |
|---|---|---|
| `src/args.rs` | `src/uptime.c` (`main`, `usage`) | the `getopt_long` loop over `-p/-s/-h/-V` and the measured usage block |
| `src/run.rs` | `src/uptime.c` (`main`, `print_uptime_since`) | the run's shape, the `(time_t)` arithmetic and the `localtime` failure |
| `src/text.rs` | `library/uptime.c` (`procps_uptime_sprint`, `procps_uptime_sprint_short`) | both wordings' `sprintf` sequences |
| `src/utmp.rs` | `library/uptime.c` (`count_users`) | the `USER_PROCESS` count over 384-byte records |

Upstream: uutils/coreutils `src/uu/uptime` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/uptime`, vendored 2026-12-07)

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `uu_app()` (clap `Command`) | `src/uu/uptime/src/main.rs` | fresh | Upstream declares `-p/--pretty`, `-s/--since`, `-h/--help` and takes the utmp **file as an operand**; the reference (procps-ng 4.0.4, `src/uptime.c:64-93`) drives glibc's `getopt_long` over the four flags and exits 1 on any leftover operand. The option loop in `src/args.rs` is procps's loop, word for word: `-h`/`-s`/`-V` return from *inside* the scan, so a word after them is never an option. |
| usage text | `src/uu/uptime/src/main.rs` (clap-generated) | fresh | clap's usage block is not procps's; `args::USAGE` is the measured `usage()` block from `src/uptime.c:96-122`, printed raw (no `prog:` prefix) behind every rejection. |
| version line | `src/uu/uptime/src/main.rs` | fresh | `uptime from procps-ng 4.0.4` (the reference's `PROCPS_NG_VERSION`), not uutils' version string. |
| uptime line | `vendor/.../src/main.rs` `uptime_str` / procps `library/uptime.c` | adapted from the reference | Both build `HH:MM:SS up …` from `/proc/uptime`, but the card's wording is procps 4.0.4's (`%2d:%02d` clock, `%2d ` users, `user`/`users`, two-decimal loads); `src/text.rs` follows `library/uptime.c:118-165` and the vendored source only for the idea. |
| pretty string | procps `library/uptime.c` `procps_uptime_sprint_short` | adapted from the reference | Upstream prints no procps `-p` wording (its `--pretty` delegates to the same builder); `src/text.rs` follows the vendored `if (uptime_secs > UNIT)` thresholds exactly — exactly one day is *not* more than a day, so it prints `24 hours, 0 minutes`. |
| since line | procps `src/uptime.c:37-62` | adapted from the reference | `now − uptime` formatted `%Y-%m-%d %H:%M:%S` in the local zone, via `gnu::format_gnu_time`. Upstream's differs only in its error text. |
| user count | procps `library/uptime.c:51-69` (`count_users`) | adapted | Upstream counts `USER_PROCESS` records of the utmp **operand file**; procps counts them in `/run/utmp` via `getutxent`. `src/utmp.rs` reads the 384-byte record by hand (`ut_type == USER_PROCESS` and a non-empty `ut_user`) through `ctx.fs()`, `GVNIX_TEST_UTMP` redirecting it for the tests, 0 on any failure (pitfall 4). |
| `/proc` reads | upstream `std::fs` / procps `sysinfo.c` | fresh | Rule: every `/proc` file goes through `RunCtx::proc_read` (api-0.131), so `GVNIX_TEST_PROC=DIR` fixes the numbers (`src/run.rs`). |

## Excluded upstream tests

The reference takes no operand, so every upstream test that feeds `uptime` a file is out of
scope; those wordings are compared against the GNU reference in `tests/gnu-diff.yaml` and
`tests/procdiff.yaml` instead. All five tests that survive the no-operand reference are
ported under their upstream names in `tests/uutils.rs`.

| Test | Reason |
|---|---|
| `test_uptime_for_file_without_utmpx_records` | feeds `uptime` a file operand; procps prints the usage block, exit 1 (`gnu-diff.yaml` has the operand cases) |
| `test_uptime_with_fifo` | same, via a FIFO operand (`feature = "cp"`; no such operand exists in the reference) |
| `test_uptime_with_non_existent_file` | same; upstream's `couldn't get boot time: No such file or directory` is not the reference's wording |
| `test_uptime_with_file_containing_valid_boot_time_utmpx_record` | same; the utmp file is not an operand in the reference (the record parsing it ported is `src/utmp.rs`, driven by `GVNIX_TEST_UTMP` and the unit tests) |
| `test_uptime_with_extra_argument` | upstream expects clap's `unexpected value 'b'`; the reference prints the usage block, exit 1 (recorded golden `uptime-operand`, and `gnu-diff.yaml`) |
| `test_uptime_with_file_windows` | Windows-only, and `uptime` is Linux-only (card §6) |
| `test_uptime_with_dir` | a directory operand; the reference has no operand (see above) |
| `test_uptime_check_users_openbsd` | OpenBSD-only utmp variant |
| `test_uptime_macos_reliability` | macOS-only (sysctl `kern.boottime` fallback; the reference is Linux's `/proc`) |
| `test_uptime_since_macos` | macOS-only, same fallback |
| `test_uptime_macos_output_format` | macOS-only, same fallback |

## Upstream bugs found

None. (Upstream's operand design is a divergence from the reference, not a bug; where the
two disagree on the in-scope flags the reference wins, per the card §1.1.)