# `mkfifo` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/mkfifo` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/mkfifo`, vendored 2026-12-05)

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `mkfifo(name, mode)` | `src/uu/mkfifo/src/mkfifo.rs::mkfifo` | fresh | 04 §5: the syscall goes through `AuthFs::mknod` (api-0.87), never `std::fs` or `libc`. Upstream's shape (one `mknod` per operand, `error()` per failure, exit 1) is reproduced in `src/run.rs::make_one`. |
| mode calculation | `src/uu/mkfifo/src/mkfifo.rs::main` (`Mode`/`mode()` → gnulib `mode_adjust`) | adapted | The same `parse_gnu_mode` the core provides `mkdir` with (api-0.51): base `a=rw` (0o666), the run's umask, `mkfifo: mode must specify only file permission bits` for `-m` naming the special bits, `invalid mode` otherwise. |
| options (`-m`, `-Z`, `--context`, `--help`, `--version`) | `src/uu/mkfifo/src/mkfifo.rs::options` | adapted | clap `command()` in `src/args.rs` with GNU's wording and GNU's optstring behaviour (no `-h`/`-V`, `-m` takes hyphen values, options may follow operands, repeated `-m`: last wins). `-Z`/`--context` are out of scope (card §3): refused with `UsageError::unsupported`. |
| `main` loop, error text | `src/uu/mkfifo/src/mkfifo.rs::main` | adapted | GNU wording and GNU's `quoteaf` quoting (`cannot create fifo %s`, `'…'` / `"…"` / `$'\n'`), via `UBoxShell::quote_name(ShellEscapeAlways)`; pinned row by row in `tests/gnu-diff.yaml` and the recorded goldens. |

## Excluded upstream tests

| Test | Reason |
|---|---|
| `test_mkfifo_selinux` | Gated on upstream's `selinux` feature; needs an SELinux kernel to assert the context of the created FIFO. `-Z`/`--context` are out of scope options (card §3): refused with `UsageError::unsupported`, not half-implemented (08 §2). |
| `test_mkfifo_selinux_invalid` | Same gating and same reason. |
| `test_snippet_points_at_the_bad_operator` | Upstream-only feature: `#[cfg(feature = "feat_diagnostics")]` terminal diagnostics with a source snippet and a caret column. The reference prints one line (`mkfifo: invalid mode`, measured), which is what we print; there is no caret to place. |
| `test_plain_message_when_stderr_is_a_pipe` | Same: upstream checks that its caret report disappears when stderr is a pipe; gvnix has no caret report. The message with a piped stderr is pinned by the golden cases (`mkfifo-bad-mode`) and by gnu-diff (the runner pipes stderr). |

## Upstream bugs found

None.
