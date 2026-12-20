# `mknod` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/mknod` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/mknod`, vendored 2026-12-06)

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `mknod(path, kind, mode, rdev)` | `src/uu/mknod/src/mknod.rs::mknod` | fresh | 04 §5: the syscall goes through `AuthFs::mknod` with the device number from `fs::makedev` (api-0.123, card §1), never `std::fs` or `libc`. Upstream's shape (parse all operands, then one `mknod` per node, `error()` per failure, exit 1) is reproduced in `src/run.rs::run`. |
| mode calculation | `src/uu/mkfifo`'s rows (mkfifo is the template, card §1) | adapted | The same `parse_gnu_mode` the core provides `mkdir` with (api-0.51): base `a=rw` (0o666, upstream's `MODE_RW_UGO` too), the run's umask, `mode must specify only file permission bits` for `-m` naming the special bits, `invalid mode` otherwise; with `-m` the exact bits go on with `set_mode` afterwards (GNU's `lchmod`). |
| options (`-m`, `-Z`, `--context`, `--help`, `--version`) | `src/uu/mknod/src/mknod.rs::uu_app` | adapted | clap `command()` in `src/args.rs` with GNU's wording and GNU's optstring behaviour (no `-h`/`-V`, `-m` takes hyphen values, options may follow operands, repeated `-m`: last wins). `-Z`/`--context` are out of scope (card §3): refused with `UsageError::unsupported`. Upstream's positional ids `TYPE`, `MAJOR`, `MINOR` become one `Append` list dispatched in `parse()` in GNU's order (mode, then operand count, then TYPE, then the numbers). |
| `main` dispatch and error text | `src/uu/mknod/src/mknod.rs::main` + GNU `src/mknod.c` (9.4) | adapted | GNU wins on every `gnu-run` check: the operand-count errors (`missing operand [after ‘X’]`, `extra operand ‘X’` and the "Special files"/"Fifos" note lines), `invalid device type ‘X’`, `invalid major/minor device number ‘X’` (all GNU's `quote()` = `‘…’`, via `quote_name(QuoteStyle::Locale)`), and the system errors printing the node name bare with `quotef` quoting (`mknod: NAME: <strerror>` — no "cannot create" prefix; mkfifo's message differs). The numbers are GNU's `xstrtoumax` base-0 (`0x`/`0X` hex, leading `0` octal, else decimal) with the 32-bit range check; the `rdev` is `fs::makedev(major, minor)`. |

## Excluded upstream tests

| Test | Reason |
|---|---|
| `test_mknod_mode_permissions` | Needs root: it runs `mknod --mode N NAME c 1 3` (a null char device) under `run_ucmd_as_root` and skips itself when that fails; unprivileged, `mknod(2)` refuses with EPERM (card §7 pitfall 3, card §1.1: "device nodes: needs root"). The mode parser itself is ported as `test_mknod_invalid_mode` and `test_mknod_fifo_read_only` in `tests/uutils.rs` and unit-tested in `src/args.rs`/`src/run.rs`. |
| `test_mknod_selinux` | Gated on upstream's `selinux` feature; needs an SELinux kernel to assert the context of the created FIFO. `-Z`/`--context` are out of scope options (card §3): refused with `UsageError::unsupported`, not half-implemented (08 §2). |
| `test_mknod_selinux_invalid` | Same gating and same reason. |
| `test_mknod_selinux_invalid_cleanup` | Same gating and same reason. |
| `test_snippet_points_at_the_bad_operator` | Upstream-only feature: `#[cfg(feature = "feat_diagnostics")]` terminal diagnostics with a source snippet and a caret column. The reference prints one line (`mknod: invalid mode`, measured), which is what we print; there is no caret to place. |
| `test_plain_message_when_stderr_is_a_pipe` | Same: upstream checks that its caret report disappears when stderr is a pipe; gvnix has no caret report. The message with a piped stderr is pinned by the golden case (`mknod-bad-mode`) and by gnu-diff (the runner pipes stderr). |

## Upstream bugs found

None.