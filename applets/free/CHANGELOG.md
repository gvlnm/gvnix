# `free` changelog

## 0.1.3 — Windows

- On Windows, "free" and "buff/cache" are the numbers of the Task Manager. "free" was often 0.
- Nothing changes on Linux.

## 0.1.2 — Windows (api-0.159)

- **`free` runs on Windows.** "available" is what Windows can give at once, "buff/cache" the part of it that
  still holds files, and swap the page files.
- Nothing changes on Linux.

## 0.1.1 — the parse stops at a NUL and ERANGE is not negated

Review round 3's two fixture-only findings (never produced by the kernel's
`/proc/meminfo`; measured against procps-ng 4.0.4), fixed tests-first — two unit tests
and four goldens over new fixtures under `tests/fixtures/proc-*`, recorded from procps
through the review harness, each failing before its fix:

- **A NUL byte ends the parse** (`run.rs`'s `MemInfo::parse`): procps makes its read
  buffer a C string (`buf[size] = '\0'`), so `strchr` stops at the first NUL — in
  `Mem\0Free:`, in a `\0` line and inside a value (`12\034567`) every field from the
  NUL on is lost. `MemInfo::parse` now cuts the text at its first NUL, after the
  8191-byte truncation.
- **`strtoul` does not negate an overflowing magnitude**: glibc's ERANGE returns
  `ULONG_MAX` whether the sign was there or not, so `-99999999999999999999` prints
  `-1`, not `1`. The saturation now remembers the overflow and skips the negation.

## 0.1.0 — unreleased

Initial implementation: procps-ng 4.0.4's `free` (`free.c`, `library/meminfo.c`,
`local/strutils.c`), the version the reference container pins.

- **The option walk is hand-written** (`args.rs`), as `ps`'s: `getopt_long`'s
  order-dependent errors, the unit-refusal, the display flags that exit the loop on the
  spot (`free -V extra` succeeds), and `-` counted as an operand. `--help` prints
  procps's own usage block, verified byte for byte; no error carries a "Try" line.
- **`-V`/`--version` print the core's version text** (08 §2, api-0.137): the procps-ng
  version it was tested against, in procps's shape; `--gvnix-version` prints gvnix's own.
- **`strtod_nol` is procps's parser** (`local/strutils.c:72-122`), not libc's: a
  fraction's `.` or `,` is required, `3x` fails EINVAL, `1.5x` fails with no suffix. The
  unit tests pin every branch — and caught the first-pass scaling bug (`-s 2.5` parsed
  as 0.7 s).
- **`used = MemTotal − MemAvailable`**, `meminfo.c`'s 4.x formula, not the card's stale
  3.x line (NOTES.md); the fields stay in kB through the derivation and each printed
  value is multiplied by 1024 (`free.c:117`, review round 2 #4), `buff_cache =
  Buffers + Cached + SReclaimable`, `available` defaulted to `MemFree` and lxc-guarded,
  and the C's unsigned-wrap arithmetic reproduced exactly (`meminfo.c:697-705`).
- **`gvnix.free@1`**: nine fields in bytes whatever `-h`/`-m` print; the presence mask is
  the card's §4.1, fields outside the row are `null`, never absent. The plan is opaque
  (§4.2); one action, `free.read`, a plain read with no resources.
- **Tests**: 97 goldens over `tests/fixtures/proc` (text 23, structured 3, errors 14
  recorded from the GNU reference, edge 57, pipeline 4 — the ten round-2 fixtures
  recorded from procps through the review harness, each failing before its fix),
  procdiff 29 rows and gnu-diff 28
  vectors — both 0 different — and all 12 upstream tests ported (three carry the
  reference's messages instead of uutils', UPSTREAM.md).