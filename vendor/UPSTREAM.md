# Vendored upstream sources (read-only)

These trees are **verbatim snapshots** of upstream at the commits below, trimmed to the
utilities gvnix needs. Nothing here is compiled; it is reference and copy source for
`applets/<name>/src/upstream/` (see [08 §1.1](../docs/08-qwen-applet-playbook.md#11-reuse-uutils-code-and-tests-mandatory-first-choice)).

**Never edit a file under `vendor/`.** `cargo xtask vendor-check` verifies every file against
`vendor/CHECKSUMS.sha256` and runs in `ci-full`. To move a pin: replace the tree with a new
snapshot, update this table, regenerate the checksums with `cargo xtask vendor-check --update`
(Claude only), and re-check the spec cards that reference the old commit.

| Tree | Upstream repo | Ref | Commit | License | Contents kept |
|---|---|---|---|---|---|
| `uutils-coreutils/` | https://github.com/uutils/coreutils | tag `0.12.0` | `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` | MIT | `src/uucore/`, `src/uu/<util>/` and `tests/by-util/test_<util>.rs` + `tests/fixtures/<util>/` for the 39 in-scope coreutils (plus `base32`, `checksum_common`, which `base64`/`sha256sum` depend on) and, from 2026-12-01 (M5.8, same commit), `tac`, `yes`, `true`, `false`, `printenv`, `pwd`, `readlink`, `nproc`, `whoami`, `truncate`, `expand`, `unexpand`, `tsort`, `md5sum`, `sha1sum`, `sha512sum`, `b2sum`, `cksum`, and from 2026-12-05 (M5.8 batch 5, same commit) `basenc`, `rmdir`, `unlink`, `link`, `mkfifo`, `sha224sum`, `sha384sum`, `sum`, `logname`, `tty`, `arch`, `hostid`, `groups`, and from 2026-12-06 (M5.8 batch 6, same commit) `chgrp`, `mknod`, `sync`, `pathchk`, and from 2026-12-06 (M5.8 batch 7, same commit) `factor`, `expr`, `numfmt`, `fmt`, and from 2026-12-07 (M5.8 batch 8, same commit) `test`, `od`, `pr`, `csplit`, `dircolors`, `install`, `hostname`, `uptime`, `shred`, `tests/uutests/` (the test harness gvnix-test is adapted from) |
| `uutils-findutils/` | https://github.com/uutils/findutils | tag `0.11.0` | `2cb3adea013fbbe4c01750224183c95d8900416f` | MIT | `src/find/`, `src/lib.rs`, `tests/` |
| `uutils-sed/` | https://github.com/uutils/sed | tag `0.3.0` | `3b464d115afddedf2271ff7b3d9564aa2103d752` | MIT | `src/`, `tests/` |
| `uutils-grep/` | https://github.com/uutils/grep | tag `0.2.0` | `2ff48db61cb0588a89115461db1c0baf686bce83` | MIT | `src/`, `tests/` |
| `uutils-util-linux/` | https://github.com/uutils/util-linux | `main` (no release contains `rev`) | `bd51b51d7588b50ab80b5703497bf3a7f31bde8d` | MIT | `src/uu/rev/`, `tests/by-util/test_rev.rs` |
| `uutils-procps/` | https://github.com/uutils/procps | `main` (its only tag, `0.0.1`, predates ps and pkill) | `7d9faf8e9d47f3bcedfed857d14cc4d63dc5b61c` | MIT | `src/uu/{ps,pgrep,pkill,pidof}/` (and from 2026-12-07, M5.8 batch 8, same commit: `src/uu/{free,vmstat,sysctl,pwdx,pmap}/`), `tests/by-util/test_{ps,pgrep,pkill,pidof}.rs`, `tests/tests.rs` (M5.5; `ps`, `pkill` and `pidof` use `pgrep`'s process code) |
| `urlx/` | https://github.com/jonwiggins/urlx | tag `v0.3.1` (2026-08-10) | `7df8bb38f2d38cd756383a127426f303df8dacfa` | MIT | `crates/liburlx/` (src, tests, benches, fuzz), `crates/urlx-cli/`, workspace `Cargo.toml`/`Cargo.lock`/lint configs, `tests/excluded-tests.txt`, `scripts/{run-curl-tests.sh,urlx-as-curl}`, `.gitmodules` (its curl test-suite submodule is at curl `015f1c7de40839b6681b7dde7371093319c22e64`, not vendored). Left out: `crates/liburlx-ffi` (the libcurl C ABI) and release tooling. Owner 2026-12-05 (docs/13-curl.md): copy source for `crates/gvnix-urlx` and `applets/curl` (after release 0.1) |
| `tzdata/2026f/` | https://www.iana.org/time-zones (as packaged by Ubuntu: `tzdata 2026f-0ubuntu0.24.04.1`, compiled "fat" TZif files from `/usr/share/zoneinfo`) | release `2026f` | — | public domain | 29 zone files, symlinks resolved: `UTC`, `Etc/{UTC,GMT+5,GMT-14}`, `GMT`, `posixrules`, `EST5EDT`, `CET`, and zones chosen for their rules (DST gaps and overlaps, half-hour and 45-minute offsets, negative DST, skipped days, LMT): New York, Los Angeles, St. John's, São Paulo, Santiago, London, Dublin, Berlin, Moscow, Lisbon, Casablanca, Sydney, Lord Howe, Apia, Chatham, Kiritimati, Troll, Kolkata, Kathmandu, Tehran, Tokyo. Test data only: `TZDIR` of every golden and differential run, mounted in the reference container (xtask `exec::tzdata_dir`). gvnix itself reads the system's zone files |

Each tree keeps its upstream `LICENSE`, `Cargo.toml`, and `README.md`.

## Per-applet upstream

| Applet(s) | Source | Tests |
|---|---|---|
| coreutils applets (`cat`, `ls`, `head`, …, `sort`) | `uutils-coreutils/src/uu/<name>/` | `uutils-coreutils/tests/by-util/test_<name>.rs` |
| `find` | `uutils-findutils/src/find/` | `uutils-findutils/tests/test_find.rs`, `find_exec_tests.rs` |
| `sed` | `uutils-sed/src/sed/` | `uutils-sed/tests/by-util/test_sed.rs` |
| `grep` | `uutils-grep/src/` | `uutils-grep/tests/test_grep.rs` |
| `rev` | `uutils-util-linux/src/uu/rev/` | `uutils-util-linux/tests/by-util/test_rev.rs` |
| `ps`, `pgrep`, `pkill` (M5.5) | `uutils-procps/src/uu/<name>/` (the matcher: `src/uu/pgrep/src/process_matcher.rs`) | `uutils-procps/tests/by-util/test_<name>.rs` |
| `curl` (after 0.1; docs/13-curl.md) | `urlx/crates/urlx-cli/src/`; the library as `crates/gvnix-urlx` from `urlx/crates/liburlx/src/` | `urlx/crates/liburlx/tests/`, curl's own suite via `urlx/scripts/run-curl-tests.sh` |
| `from`, `to`, `sql`, `map`, `route` | none (gvnix-native, `fresh`) | — |

`cargo xtask upstream <name> [--tests]` resolves these paths for you.
