# `sort` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/sort` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/sort`)

The bar is GNU sort 9.4's exact behaviour (card §7). Upstream's engine is built on
`rayon`, `bigdecimal`, `foldhash`, `rand`, `thiserror` and `uucore` (none allowed here,
card §11), writes to the process's stdout, and differs from GNU in the places proven
below; so the engine is fresh code and only the pure pieces that match GNU are copied.

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `uu_app()` → `args::command()` | `sort.rs` | adapted | GNU long-option order and help text, no uucore localization; `-c`/`-C` apart from `--check` as in GNU; hidden `-y` and `-0`…`-9` (the obsolete `-POS2`) |
| `version_cmp` | `uucore/src/lib/features/version_cmp.rs` | verbatim (`src/upstream/version_cmp.rs`) | GNU `filevercmp` (`-V`) |
| `custom_str_cmp` | `custom_str_cmp.rs` | verbatim + 1 fix (`src/upstream/custom_str_cmp.rs`) | `-d`/`-i`/`-f` on byte-ordered text; fix below |
| option parsing (`uumain`) → `args::parse`, `walk` | `sort.rs` | fresh | GNU processes options in order (keys and `+POS` keys interleave, an error is reported at the option causing it, `-S` takes the maximum); its messages differ from upstream's (`invalid -S argument`, `multi-character tab`, argmatch lists with status 1) |
| `FieldSelector::parse`, `KeyPosition` → `keys::parse_keydef`, `parse_plus_pos`, `parse_minus_pos` | `sort.rs` | fresh | GNU's field counts (`xstrtoumax`: blanks, `+`, saturation), inheritance of global options (only by keys with no option of their own, `-r` aside), obsolete `+POS1 -POS2` |
| `get_range`, `tokenize` → `Cmp::begfield`, `limfield`, `key_range` | `sort.rs` | fresh | GNU's blanks are space, tab and newline (upstream: all ASCII white space); GNU's end-position rules (`-t`, `.0`, `b` at the end) |
| `numeric_str_cmp`, `NumInfo` → `cmp::numcompare` | `numeric_str_cmp.rs` | fresh | GNU's thousands-separator rules and blank set differ from `NumInfo::parse` |
| `human_numeric_str_cmp` → `cmp::human_numcompare` | `numeric_str_cmp.rs` | fresh | GNU finds the unit right after the number; a zero has no unit; a trailing separator ends the number |
| `general_bd_parse`, `general_numeric_compare` → `gnum.rs` | `sort.rs` | fresh | GNU compares `strtold` values (x86 80-bit `long double`): numbers rounding to one `long double` are equal (upstream's exact `BigDecimal` orders them, see `test_g_arbitrary`); hex floats, `inf`, `nan(…)`, NaN sign |
| `month_parse` → `cmp::month_len` | `sort.rs` | fresh | GNU: blanks skipped, the abbreviation in any case, a longer word matches by its prefix |
| `random_shuffle` → `Cmp::compare_random`, `md5.rs` | `sort.rs` | fresh | GNU hashes the key with MD5 seeded by 16 random bytes (so `--random-source` gives GNU's exact order; outside the C locale the hashed key is `strxfrm`'s, ending in a NUL); upstream uses another hash |
| `write_debug`, `emit_debug_warnings` → `debug.rs` | `sort.rs` | fresh | GNU's underline rules (`debug_key`) and warnings (`key_warnings`), widths per locale |
| `check.rs` → `run::check` | `check.rs` | fresh | reads through `StageIo`; GNU's message (`FILE:N: disorder: LINE` + terminator) |
| `ext_sort`, `merge.rs`, `chunks.rs`, `tmp_dir.rs` → `engine.rs`, `store.rs` | several | fresh | a bounded buffer and unnamed temporary runs through `ctx.fs()`, no threads (04 §7); GNU's `mergefps` order (binary insertion), so `-m` of unsorted input merges as GNU; GNU's batching of merges |
| — → `rows.rs` | — | fresh | structured input (`-k NAME`): gvnix-only |

## Excluded upstream tests

Every other test of `test_sort.rs` is in `tests/uutils.rs` unchanged (imports, the
`rlimit` path, and a three-line `bytecount::count` stand-in).

| Test | Reason |
|---|---|
| `test_argument_suggestion` | uutils/clap "did you mean" suggestions; GNU prints glibc's `unrecognized option` (the core's) |
| `test_argument_suggestion_colors_enabled` | uutils colored clap output; not GNU |
| `test_clap_localization_help_message` | uutils localization (Fluent); not GNU |
| `test_clap_localization_invalid_value` | uutils localization; not GNU |
| `test_clap_localization_missing_required_argument` | uutils localization; not GNU |
| `test_clap_localization_unknown_argument` | uutils localization; not GNU |
| `test_color_environment_variables` | uutils colored output; not GNU |
| `test_error_colors_enabled` | uutils colored errors; not GNU |
| `test_error_colors_disabled` | uutils colored errors; not GNU |
| `test_help_colors_enabled` | uutils colored help; not GNU |
| `test_help_colors_disabled` | uutils colored help; not GNU |
| `test_french_translations` | locale-dependent: uutils' own message translations |
| `test_compress` | `--compress-program` is out of scope (card §3) |
| `test_compress_merge` | `--compress-program` is out of scope (card §3) |
| `test_compress_fail` | `--compress-program` is out of scope (card §3) |
| `test_snippet_points_at_the_stray_character` | uutils-only caret diagnostics (`feat_diagnostics`); GNU prints one plain line (error goldens) |
| `test_snippet_points_inside_a_detached_key` | as above |
| `test_snippet_points_at_a_zero_character_offset` | as above |
| `test_snippet_points_at_a_missing_number` | as above |
| `test_snippet_reports_contradicting_ordering_options` | as above |
| `test_snippet_ignores_a_file_that_ends_like_the_key` | as above |
| `test_snippet_ignores_the_program_name_as_a_key` | as above |
| `test_snippet_points_at_the_unknown_unit_of_a_buffer_size` | as above |
| `test_plain_message_when_stderr_is_not_a_terminal` | as above (part of the same uutils-only module) |
| `test_check_zero_terminated_failure` | upstream differs from GNU: GNU 9.4 echoes the line with its NUL (`sort -zc zero-terminated.txt` ends `…fixtures/du\0`); upstream expects `\n` (golden `sort-c-z`) |
| `test_conflict_check_out` | upstream differs from GNU: `sort -c=silent -o=/dev/null` is GNU's `invalid option -- '='` (`-c` takes no argument); upstream expects `options '-Co' are incompatible` |
| `test_failed_write_is_reported` | upstream differs from GNU: for a small output to `/dev/full` GNU 9.4 prints `sort: fflush failed: 'standard output': No space left on device` and `sort: write error` (status 2); upstream expects `write failed` alone |
| `test_merge_write_error_does_not_panic` | upstream differs from GNU: GNU exits 2 (`sort -m a b > /dev/full`); upstream expects 1 |
| `test_files0_from_reads_stdin_via_dash` | upstream differs from GNU: GNU 9.4 says `when reading file names from stdin, no file name of '-' allowed`; upstream has `standard input` (a later GNU) |
| `test_files0_from_unreadable_source` | upstream differs from GNU: GNU 9.4 says `cannot read file names from '.'` (no errno); upstream expects `cannot read: .: Is a directory` |
| `test_g_arbitrary` | upstream differs from GNU on purpose (its own comment says so): GNU orders these through `long double`; gvnix matches GNU 9.4 byte for byte on that input |
| `test_invalid_buffer_size` | upstream differs from GNU: GNU says `invalid -S argument 'asd'` (the option as spelled); upstream always says `--buffer-size` |
| `test_read_error_message` | upstream differs from GNU: GNU 9.4 prints `sort: read failed: /proc/self/mem: Input/output error`, as gvnix does; upstream expects another text |
| `test_separator_attached_equals_double` | upstream differs from GNU: GNU says `multi-character tab ‘==’`; upstream expects `separator must be exactly one character long` |
| `test_separator_attached_equals_multi_char` | as above (`‘=a’`) |
| `test_legacy_plus_minus_accepts_with_size_max` | needs a core change: the core's getopt check rejects `-1.18446744073709551615R` (`invalid option -- '.'`) before `parse()` sees the obsolete `-POS2` (CONTRACT_REQUEST.md §1); `+POS1 -POS2` without a `.` works |
| `test_merge_batch_size_with_limit` | needs a core change: it allows 7 descriptors, and a gvnix process holds 4 more than GNU's 3 before the applet runs (CONTRACT_REQUEST.md §2); with room left the same kind of merge passes (`test_merge_more_files_than_fd_limit`) |
| `test_tmp_files_deleted_on_sigint` | needs the `rustix`/`rand` crates (not dependencies here) to signal the child; gvnix's runs have no name from the moment they exist (`TmpDirs::create`), and G7's `sort-cancel-spilling` interrupts a spilling sort |
| `test_tmp_files_are_private` | as above (`rustix`); runs are created with mode 0600 and unlinked at once |

## Upstream bugs found

1. `custom_str_cmp` (`-d`) keeps every ASCII white space character; GNU's dictionary order
   keeps only letters, digits, blanks and newline: `printf 'a\rc\nab\n' | sort -d` gives
   `ab` first in GNU (`\r` ignored, `ac` > `ab`), `a\rc` first upstream. Fixed in our copy
   (`gvnix: fix`).
2. The excluded tests above marked "upstream differs from GNU" are upstream's own
   departures from GNU 9.4 (some match later GNU releases).
