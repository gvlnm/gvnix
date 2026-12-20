# `sync` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/sync` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69`
(tag 0.12.0; `vendor/uutils-coreutils/src/uu/sync`, vendored 2026-12-05)

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `sync(2)` for the no-FILE shape | `src/uu/sync/src/sync.rs::main` (`sync()` arm) | fresh | 04 §5: the syscall goes through the core — `fs::sync_all_filesystems()` (api-0.123), never `std::fs` or `libc`. Upstream's shape (no operands → one `sync(2)`, exit 0) is reproduced in `src/run.rs`. |
| the per-FILE open and flush | `src/uu/sync/src/sync.rs::sync` / `open_and_reset_nonblock` | fresh | The core's `AuthFs::open_for_sync` (api-0.123) does exactly upstream's dance — read-only open with `O_NONBLOCK`, `EACCES` → write-only retry (the read error wins, pitfall 6), clear the flag — as a class-`Read` checked open, and `SyncHandle::{sync_all, sync_data, sync_file_system}` are the `fsync`/`fdatasync`/`syncfs` arms. The applet maps them to GNU's `error syncing '%s': %s` text; upstream's `uucore::translate!` messages are not ours (GNU's wording wins). |
| options (`-d`, `-f`, `--help`, `--version`) | `src/uu/sync/src/sync.rs::options` | adapted | clap `command()` in `src/args.rs` with GNU's wording and GNU's optstring behaviour (no `-h`/`-V`, options may follow operands, repeated flags are the flags). The two `die()`s (`--data needs at least one argument`, `cannot specify both --data and --file-system`, checked before the operands) are `UsageError::fatal` in `parse()`, not clap's conflict machinery — they have no "Try" line (measured). |
| `main` loop, error text | `src/uu/sync/src/sync.rs::main` | adapted | GNU wording and GNU's `quoteaf` quoting (`error opening %s`, `'…'` / `"…' "` / `$'\n'`), via `quote_name(ShellEscapeAlways)` + `error_text`; every failure named, loop continues, status 1 — the same shape as upstream's `error()` per failure. |
| structured plan | `src/uu/sync/src/sync.rs` (nothing) | fresh | Upstream has no structured output at all; the schema/lowering/`actions` (card §4/§5) are gvnix's, from the spec card. |

## Excluded upstream tests

None: 17 upstream tests, 17 ported, 0 excluded, 0 unaccounted
(`cargo xtask uutils-tests sync`).

Two ports carry a `// gvnix:` marker where the test needed adapting:

- `tempfile::tempdir()` → the local `TempDir` (an applet may not add dependencies, card
  §11); `ts.ccmd("chmod")` → `std::fs::set_permissions` with the same bits (fixtures are
  test code, 04 §5 does not apply to them).
- `test_sync_data_fifo_fails_immediately` asserts `Invalid input` (Rust's EINVAL wording);
  the pinned GNU prints `Invalid argument`, and GNU's output wins.

## Upstream bugs found

None.