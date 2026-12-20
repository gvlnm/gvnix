# `grep` upstream reuse record (08 §1.1)

Upstream: evaluate uutils/grep @ `2ff48db61cb0588a89115461db1c0baf686bce83` (tag 0.2.0;
`vendor/uutils-grep`). **Decision: fresh**, exactly as the spec card §1.1 states
("Source: none. Fresh implementation … `UPSTREAM.md` just says "fresh" with the reason.
Tests: none (GNU grep's own test-suite cases may be adapted as golden cases)").
Behaviour reference: GNU grep 3.11 (`cargo xtask gnu-run grep -- …`).

## Why fresh, function by function

| Function / item | Upstream file | Approach | Reason |
|---|---|---|---|
| `args::command`/`parse` | `vendor/uutils-grep/src/lib.rs` (`uu_app`) | fresh | The card §2 requires GNU's option surface with `grep.c`'s semantics: `-e`/`-f` pattern concatenation in option order, `-C` as the default an unset `-A`/`-B` falls back to, `-m`/`-A`/`-B` value checks *inside* the option loop (`OPTIONS_IN_ORDER`, api-0.80), `--color=WHEN` printing the help for an unknown WHEN. uutils 0.2.0's `uu_app()` has no `-u`, no `-X`, no `--no-ignore-case`, and its `-A/-B/-C` parse with clap value parsers that reject GNU's `-A -1`. |
| `matcher` (pattern compile/match) | `vendor/uutils-grep/src/matcher.rs` | fresh | The card §1 requires the core's `gnu::posix_regex` (api-0.43): POSIX leftmost-longest, BRE/ERE dialects, `-F` via `fgrep_to_grep_pattern`, glibc's error texts. uutils matches with the `regex` crate (leftmost-first, no `\{m,n\}` BRE, no `-F`→BRE path), so its matcher cannot produce GNU's `-o`/`-w` spans or messages. |
| `run` (the line machine) | `vendor/uutils-grep/src/{searcher,output,context_buffer,line_buffer}.rs` | fresh | grep.c's semantics are the contract: buffer-granular binary detection, `zap_nuls`, `prtext`'s group separator and `lastout` adjacency, the `-c`/`-l`/`-L`/`-q`/`-m` interplay of grep.c:2953-2971, and the exit-code rule of grep.c:3032. uutils' `Searcher`/`Output` implement its own subset (measured differences: `grep -A1` across two files, `-o -b`, `-z -b -A1`). |
| `exclude` (`--include`/`--exclude`/`--exclude-dir`) | uutils uses the `glob` crate | fresh | The card §11 does not allow `glob`; the rules are gnulib `lib/exclude.c` + `fnmatch` (anchored for tree entries, unanchored for command-line operands). `applets/du/src/exclude.rs` is the same fresh matcher; CONTRACT_REQUEST.md asks the core to own it. |
| `text` (the formatter) | `vendor/uutils-grep/src/output.rs` | fresh | 04 §9: byte-identical to GNU, driven by the row's `kind` field. |
| `plan`/`schema`/`actions` | — | fresh | gvnix-only (card §4, §5). |

## Excluded upstream tests

The spec card §1.1 puts upstream tests out of scope ("Tests: none"), and every behaviour
they cover is a golden case recorded from GNU 3.11 (the behaviour reference), which is the
stronger oracle: `tests/golden/{text,errors,structured,pipeline,edge}.yaml` and
`tests/gnu-diff.yaml` (the full in-scope option matrix against the corpus). The uutils
tests assert uutils' own messages and its `regex`-crate match semantics, which differ from
GNU's in the areas the card puts in scope (leftmost-longest `-o` spans, `-w` word bodies,
glibc's pattern-error texts, `-q`'s exit status after a file error). Listed per test as
`cargo xtask uutils-tests grep` requires.

| Test | Reason |
|---|---|
| `bre_default_metacharacters` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `bre_gnu_extensions` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `gnu_buffer_anchors` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `ere_metacharacters` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `ere_invalid_pattern_is_error` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `reversed_range_endpoints_match_gnu_message` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `unreadable_pattern_file_is_error` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `misspelled_character_class_is_error` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `max_count_rewinds_seekable_stdin` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `quiet_match_overrides_file_error` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `initial_tab_skips_empty_lines` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `ere_leading_repeat_operators_warn_and_match_empty` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `fixed_string_is_literal` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `conflicting_matcher_flags_are_rejected` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `pcre_features` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `perl_regexp_rejects_multiple_patterns` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `posix_character_classes` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `longest_match_semantics` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `ignore_case_and_override` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `ignore_case_does_not_expand_single_atom_to_multiple_chars` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `invert_match` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `word_regexp` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `line_regexp` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `max_count` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `pattern_sources` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `empty_pattern_file_matches_nothing` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `empty_pattern_matches_every_line` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `inverted_empty_pattern_short_circuits` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `pattern_starting_with_dash_needs_double_dash` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `no_pattern_is_usage_error` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `count_modes` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `files_with_and_without_matches` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `files_with_and_without_matches_mutually_exclusive` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `count_combined_with_listing_flags` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `only_matching` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `quiet_modes` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `auto_filename_prefix` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `force_filename_flags` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `label_only_applies_to_stdin` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `line_number_and_byte_offset_prefixes` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `null_filename_separator` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `after_before_combined_context` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `num_shorthand_is_context` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `context_line_prefixes_use_dash` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `group_separator_behavior` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `adjacent_context_groups_do_not_get_separator` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `overlapping_context_not_duplicated` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `color_always_emits_sgr_el_sequence` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `color_never_emits_no_escapes` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `grep_colors_mt_sets_match_color` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `grep_color_env_is_deprecated_with_warning` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `grep_color_env_no_warning_without_color` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `color_line_number_uses_green` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `color_with_ignore_case_preserves_original_text` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `color_anchored_pattern_no_rematch_at_match_end` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `grep_colors_env_overrides` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `legacy_grep_color_env` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `binary_detection_via_nul_byte` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `binary_detection_via_invalid_utf8` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `lone_control_byte_is_still_text` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `invalid_utf8_on_nonmatching_line_does_not_poison_file` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `binary_files_text_forces_text_mode` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `binary_files_without_match_skips` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `recursive_default` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `recursive_no_file_defaults_to_cwd_not_stdin` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `recursive_implicit_cwd_strips_dot_prefix` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `recursive_with_include_exclude` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `recursive_exclude_from_file` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `dereference_recursive_follows_symlinks` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `directories_skip_silently` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `directories_read_errors` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `directories_recurse_equivalent_to_dash_r` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `recursive_skips_fifos_by_default` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `device_skip_on_explicit_special_file_arg` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `nonexistent_file_is_error` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `nonexistent_file_error_has_no_os_error_suffix` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `dash_argument_means_stdin` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `empty_file_exits_one` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `empty_stdin_exits_one` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `missing_trailing_newline_still_matched` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `crlf_line_endings_are_stripped_on_output` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `empty_line_matches_anchored_empty_pattern` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `unicode_literal_matches` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `null_data_mode_records` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `exit_codes_basic_triad` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `error_outranks_match_in_exit_code` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `help_and_version` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `repeated_options_are_accepted` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `literal_buffer_path_prefixes_and_max` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `literal_buffer_path_spans_many_chunks` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `slow_path_list_and_quiet_modes` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `slow_path_binary_handling` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `fast_path_binary_detected_after_a_printed_line` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
| `only_matching_with_context` | card §1.1: no upstream tests; the behaviour is a golden case recorded from GNU 3.11 |
