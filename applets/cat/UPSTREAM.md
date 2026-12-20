# `cat` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/cat` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/cat`)

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `LineNumber` (`new`, `increment`, `to_str`, `write`) | `src/uu/cat/src/cat.rs` | verbatim | pure |
| `fast_inc_one` | `src/uucore/src/lib/features/fast_inc.rs` | adapted | saturates instead of indexing out of bounds (no panics in applet code) |
| `NumberingMode`, `OutputOptions` (`tab`, `end_of_line`, `can_print_fast`) | `src/uu/cat/src/cat.rs` | verbatim | pure |
| `OutputState` | `src/uu/cat/src/cat.rs` | verbatim (+ `new`) | pure |
| `print_lines` → `render_lines` | `src/uu/cat/src/cat.rs` | adapted | the per-buffer loop body, unchanged; reading, buffering, and flushing moved to `run.rs` (`StageIo`) |
| `write_new_line`, `write_end`, `write_to_end`, `write_tab_to_end`, `write_nonprint_to_end` | `src/uu/cat/src/cat.rs` | verbatim (interactive flush removed) | pure; the terminal case is handled by the core's eager output |
| `uu_app` → `args::command` | `src/uu/cat/src/cat.rs` | adapted | GNU `long_options` order (ambiguity messages list options in that order), English help, no uucore localization |
| `uumain` option mapping → `args::parse` | `src/uu/cat/src/cat.rs` | adapted | typed `CatArgs` |
| `cat_files`, `cat_path`, `print_fast`, `print_unbuffered` | `src/uu/cat/src/cat.rs` | fresh (`run.rs`) | upstream writes to process stdout, uses `splice`, and collects errors until the end; gvnix reports each error as it happens (GNU order) through `soft_error` and writes through `io.out()` |
| `get_input_type` | `src/uu/cat/src/cat.rs` | not needed | opening a directory/socket and reading it yields the same GNU messages (`Is a directory`, `No such device or address`) through `soft_error` |
| `is_safe_overwrite` (platform) | `src/uu/cat/src/platform/unix.rs` | fresh (same rule) | uses `FileMeta::identity` and `Output::target_position` instead of `rustix`; inputs are read from offset 0 |
| unit tests in `cat.rs` | `src/uu/cat/src/cat.rs` | verbatim (writers are `Vec<u8>`) | |

## Excluded upstream tests

None: every test in `tests/by-util/test_cat.rs` is ported verbatim (only the `uutests` → `gvnix_test` imports changed; `rlimit` and `regex` come through `gvnix_test` and the prelude). `test_write_error_handling` keeps its upstream `#[ignore]`.

## Upstream bugs found

None.
