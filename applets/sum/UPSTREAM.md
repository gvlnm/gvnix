# `sum` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/sum` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/sum`, vendored 2026-12-05)

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| the BSD and System V sums | `src/uu/sum/src/sum.rs` (`bsd_sum`, `sysv_sum`) | adapted | the same 16-bit BSD sum (`acc.rotate_right(1)` then `wrapping_add`, counted in 1024-byte blocks) and the folded System V sum (512-byte blocks), but computed by the core's `gvnix_applet_api::checksum::Algo::Bsd`/`Algo::Sysv` hashers (api-0.110) rather than a copy of uutils' loop, so `cksum -a bsd|sysv` and `sum` cannot drift apart |
| the block count | `src/uu/sum/src/sum.rs` | adapted | `bytes.div_ceil(1024)` for BSD and `div_ceil(512)` for System V, as upstream's, taken from the digest's `size` |
| the output line | GNU `src/sum.c` (`output_bsd`, `output_sysv`) | fresh | GNU's `%05u %5u` (BSD) and `%u %u` (System V), the name only when the command line named files; uutils has no line of its own, and the core's `checksum` module has no `sum` line to reuse |
| argument parsing | `src/uu/sum/src/sum.rs` | adapted | `-r`, `-s`/`--sysv`, `--help`, `--version`, with the last of `-r`/`-s` winning (spec card §7 pitfall 3), parsed by the applet's own clap table over the core's `getopt` |
| the tests | `tests/by-util/test_sum.rs` | ported | every test is ported under its upstream name into `tests/uutils.rs`, except the one below |

## Excluded upstream tests

| Test | Reason |
|---|---|
| `test_filename_proc_self_mem` | it sums `/proc/self/mem` and asserts the read fails with `Input/output error` or `I/O error`. That is a kernel/procfs regression test for uutils issue #12949, not a behaviour of `sum`: the errno string is platform-specific and the file is not something a portable test should open. `sum`'s own handling of an unreadable operand (report it, carry on, exit 1) is covered by the golden cases `sum-missing`/`sum-dir` and by `test_invalid_file`/`test_invalid_metadata`. |

## Upstream bugs found

None.