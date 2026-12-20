# `ps` upstream reuse record (08 §1.1)

Upstream: uutils/procps `src/uu/ps` @ `7d9faf8e9d47f3bcedfed857d14cc4d63dc5b61c` (main; `vendor/uutils-procps/src/uu/ps`)

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| Option grammar (`args.rs`) | `parser.rs`, `ps.rs` `uu_app` | fresh | uutils parses with clap; procps reads UNIX, BSD and GNU words itself and retries a failed line as BSD words (`parser.c` `arg_parse`). Matching procps's messages and its BSD retry needs its own walk over the raw words; upstream has neither. |
| Column table (`cols.rs`) | `mapping.rs` | fresh | upstream maps keys to headers only; procps's `format_array` (`output.c`) gives widths, `PIDMAX`, justification and each `pr_*` formatter, which the text needs byte for byte. Written from `output.c`. |
| Default formats | `mapping.rs` (`default_codes`, `full_format_codes`, `long_format_codes`, …) | adapted (the key lists) | the lists agree with procps's `generate_sysv_list`; ours is written from `sortformat.c` and checked by the namespace differential. |
| Layout (`text.rs`) | `picker.rs` | fresh | procps's `show_one_proc` (a wide value takes padding from the next column, the last column takes the rest of the line); upstream pads each column on its own. |
| Selection (`run.rs`) | `process_selection.rs` | fresh | procps's `select.c` bit table (`select_bits_setup`, `table_accept`); the process list comes from `ctx.processes()`, never `/proc`. |
| Sorting (`run.rs`) | `sorting.rs` | fresh | `--sort` over the schema's values. |

## Excluded upstream tests

| Test | Reason |
|---|---|
| `test_job_format` | `-j` is outside the pilot (card §3) |
| `test_long_format_with_y` | `-y` is outside the pilot |
| `test_psr_format` | `-P` is outside the pilot |
| `test_signal_format` | `-s` is outside the pilot |
| `test_virtual_memory_format` | `-v` (BSD `v`) is outside the pilot |
| `test_register_format` | `-X` is outside the pilot |
| `test_deselect` | `-N`/`--deselect` is outside the pilot |
| `test_sid_selection` | `--sid` is outside the pilot |
| `test_effective_group_selection` | `--group` is outside the pilot |
| `test_real_group_selection` | `--Group` is outside the pilot |

## Upstream differences found

uutils' ps words some errors differently from procps-ng 4.0.4 (measured in the reference
container): a pid that is not a number (`process ID list syntax error`, uutils: `invalid
number`), pid 0 (`process ID out of range`, uutils lists nothing), an unknown user
(`user name does not exist`, uutils: `invalid user name`). The ported tests assert procps's.
