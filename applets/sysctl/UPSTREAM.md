# `sysctl` upstream reuse record (08 §1.1)

Upstream: uutils/procps `src/uu/sysctl` @ `7d9faf8e9d47f3bcedfed857d14cc4d63dc5b61c` (`vendor/uutils-procps/src/uu/sysctl`, vendored 2026-12-07)

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `uu_app()` | `sysctl.rs` | adapted | Adapted to use gvnix-applet-api's clap re-export and added out-of-scope flag stubs |
| `get_sysctl_variables()` | `sysctl.rs` | fresh | Uses `RunCtx::proc_list` instead of `walkdir` and `std::fs` |
| `get_sysctl()` | `sysctl.rs` | fresh | Uses `RunCtx::proc_read` instead of `std::fs` |
| `format_variable()` | `sysctl.rs` | adapted | Logic preserved, adapted for gvnix's output interface |
| `handle_one_arg()` | `sysctl.rs` | fresh | Simplified for read-only 0.1 (no write support) |
| `walk_sys()` | n/a | fresh | Recursive directory walk using `proc_list` API |

## Excluded upstream tests

| Test | Reason |
|---|---|
| `test_invalid_arg` | Tests clap's error handling for unknown flags - covered by gvnix's core |
| `test_get_simple` | Requires live `/proc/sys` - covered by golden tests with fixtures |
| `test_get_value_only` | Requires live `/proc/sys` - covered by golden tests with fixtures |
| `test_get_key_only` | Requires live `/proc/sys` - covered by golden tests with fixtures |
| `test_continues_on_error` | Requires live `/proc/sys` - covered by golden tests with fixtures |
| `test_names_with_quiet` | Requires live `/proc/sys` - covered by golden tests with fixtures |
| `test_ignoring_errors` | Requires live `/proc/sys` - covered by golden tests with fixtures |
| `test_get_directory` | Requires live `/proc/sys` - covered by golden tests with fixtures |
| `test_get_directory_names` | Requires live `/proc/sys` - covered by golden tests with fixtures |
| `test_noop_flags_do_not_take_a_value` | Tests BSD compatibility flags - not in gvnix's scope for 0.1 |
| `test_fails_on_unsupported_platforms` | Tests non-Linux platforms - gvnix is Linux-only per spec card |

## Upstream bugs found

None.