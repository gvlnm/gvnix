# `sed` upstream reuse record (08 §1.1)

Upstream: evaluate uutils/sed @ `3b464d115afddedf2271ff7b3d9564aa2103d752` (tag 0.3.0; `vendor/uutils-sed`) at M5; otherwise fresh. Behaviour reference: GNU sed 4.9

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `uu_app()` → `command()` | `src/sed/mod.rs` | adapted | the same options and GNU 4.9's help texts; `-i` takes its suffix inline only (the core now passes `-iSUFFIX` to clap as `-i=SUFFIX`) |
| script compiler (`compiler.rs`, `delimited_parser.rs`, `script_*_provider.rs`) | `src/sed/` | fresh (GNU `compile.c` structure) | upstream reports errors as `<script argument N>:L:C` with its own wording; GNU's are `-e expression #N, char C` / `file F line L`, measured case by case. The program is a flat list with block and branch indices, which `actions()` and `plan.rs` can read |
| regex (`fast_regex.rs`, fancy-regex) | `src/sed/fast_regex.rs` | fresh, in the core | fancy-regex is not an allowed dependency; the core's `gnu::posix_regex` (api-0.43) translates BRE/ERE with sed's escapes and gives POSIX leftmost-longest matches, which fancy-regex (leftmost-first) does not |
| execution (`processor.rs`, `command.rs`) | `src/sed/` | fresh (GNU `execute.c` semantics) | GNU's `chomped` flag per buffer, the append queue, ranges reached late, `-s`/`-i` file boundaries: each checked against GNU in the reference container |
| I/O (`fast_io.rs`, memmap2, `in_place.rs`, `named_writer.rs`) | `src/sed/` | fresh | input through the core's operands (rows or bytes), output through the stage output; `-i` through `AuthFs` (temporary file, rename), so the Write action is authorized |

## Excluded upstream tests

| Test | Reason |
|---|---|
| `test_debug` | `--debug` is out of scope (refused: "option '--debug' is not supported by gvnix yet", exit 1) |
| `subst_backref` | back-reference `\1` inside the regex pattern (refused: "back-references are not supported by gvnix") |
| `subst_backref_rejected_in_c_locale` | back-reference inside the regex pattern (refused by gvnix in every locale); the uutils byte-mode message is uutils-only |
| `subst_backref_allowed_in_c_utf8_locale` | back-reference `\1` inside the regex pattern (refused: "back-references are not supported by gvnix") |
| `test_subst_e_flag_basic` | `s///e` is out of scope in this build (refused: Exec) |
| `test_subst_e_flag_preserves_unmatched_lines` | `s///e` is out of scope in this build (refused: Exec) |
| `test_subst_e_flag_strips_trailing_newline` | `s///e` is out of scope in this build (refused: Exec) |
| `test_subst_e_flag_multiline_output` | `s///e` is out of scope in this build (refused: Exec) |
| `test_subst_e_flag_combined_with_g` | `s///e` is out of scope in this build (refused: Exec) |
| `test_subst_flags_ep_execute_then_print` | `s///e` is out of scope in this build (refused: Exec) |
| `test_subst_flags_pe_print_then_execute` | `s///e` is out of scope in this build (refused: Exec) |
| `test_subst_e_flag_rejected_with_posix` | `s///e` is out of scope in this build (refused: Exec) |
| `test_subst_e_flag_command_failure` | `s///e` is out of scope in this build (refused: Exec) |
| `test_subst_e_flag_no_match_no_exec` | `s///e` is out of scope in this build (refused: Exec) |
| `test_subst_e_flag_rejected_with_sandbox` | `s///e` is out of scope in this build (refused: Exec); `--sandbox` is out of scope |
| `test_e_command_with_arg_basic` | the `e` command is out of scope in this build (refused: Exec) |
| `test_e_command_with_arg_no_space_required` | the `e` command is out of scope in this build (refused: Exec) |
| `test_e_command_with_arg_runs_real_shell_command` | the `e` command is out of scope in this build (refused: Exec) |
| `test_e_command_no_arg_pattern_space_becomes_command` | the `e` command is out of scope in this build (refused: Exec) |
| `test_e_command_no_arg_strips_one_trailing_newline` | the `e` command is out of scope in this build (refused: Exec) |
| `test_e_command_with_arg_does_not_strip_trailing_newline` | the `e` command is out of scope in this build (refused: Exec) |
| `test_e_command_with_address` | the `e` command is out of scope in this build (refused: Exec) |
| `test_e_command_semicolon_is_part_of_argument` | the `e` command is out of scope in this build (refused: Exec) |
| `test_e_command_recognized_escape_decoded` | the `e` command is out of scope in this build (refused: Exec) |
| `test_e_command_unrecognized_escape_falls_back_to_literal` | the `e` command is out of scope in this build (refused: Exec) |
| `test_e_command_backslash_continuation` | the `e` command is out of scope in this build (refused: Exec) |
| `test_e_command_dangling_backslash_falls_back_to_no_arg` | the `e` command is out of scope in this build (refused: Exec) |
| `test_e_command_rejected_with_posix` | the `e` command is out of scope in this build (refused: Exec) |
| `test_e_command_with_arg_command_failure` | the `e` command is out of scope in this build (refused: Exec) |
| `test_e_command_no_arg_command_failure` | the `e` command is out of scope in this build (refused: Exec) |
| `test_e_command_no_arg_non_utf8_output_passthrough` | the `e` command is out of scope in this build (refused: Exec) |
| `test_e_command_with_arg_non_utf8_output_passthrough` | the `e` command is out of scope in this build (refused: Exec) |
| `test_execute_command_output_is_copied_unchanged` | the `e` command is out of scope in this build (refused: Exec) |
| `test_e_command_rejected_with_sandbox` | the `e` command is out of scope in this build (refused: Exec); `--sandbox` is out of scope |
| `test_e_command_rejected_with_sandbox_no_side_effect` | the `e` command is out of scope in this build (refused: Exec); `--sandbox` is out of scope |
| `diagnostics_stay_out_of_the_way_of_scripts` | uutils-only rich diagnostics (`UUTILS_DIAG`, `<script argument N>:L:C` locations); GNU 4.9 has neither |
| `diagnostics_underline_the_offending_character` | uutils-only rich diagnostics (`UUTILS_DIAG`, `<script argument N>:L:C` locations); GNU 4.9 has neither |
| `diagnostics_can_point_past_the_end_of_the_line` | uutils-only rich diagnostics (`UUTILS_DIAG`, `<script argument N>:L:C` locations); GNU 4.9 has neither |
| `diagnostics_count_columns_in_bytes_like_the_message` | uutils-only rich diagnostics (`UUTILS_DIAG`, `<script argument N>:L:C` locations); GNU 4.9 has neither |
| `diagnostics_reach_errors_raised_after_the_line_was_read` | uutils-only rich diagnostics (`UUTILS_DIAG`, `<script argument N>:L:C` locations); GNU 4.9 has neither |
| `diagnostics_line_up_under_wide_characters` | uutils-only rich diagnostics (`UUTILS_DIAG`, `<script argument N>:L:C` locations); GNU 4.9 has neither |
| `diagnostics_underline_a_wide_character_across_its_columns` | uutils-only rich diagnostics (`UUTILS_DIAG`, `<script argument N>:L:C` locations); GNU 4.9 has neither |
| `diagnostics_keep_tabs_and_widen_the_gutter` | uutils-only rich diagnostics (`UUTILS_DIAG`, `<script argument N>:L:C` locations); GNU 4.9 has neither |
| `diagnostics_skip_scripts_that_are_not_utf8` | uutils-only rich diagnostics (`UUTILS_DIAG`, `<script argument N>:L:C` locations); GNU 4.9 has neither |
| `sandbox_rejects_read_command` | `--sandbox` is out of scope in this build |
| `sandbox_rejects_subst_write_flag` | `--sandbox` is out of scope in this build |
| `sandbox_rejects_write_command` | `--sandbox` is out of scope in this build |
| `sandbox_rejects_first_line_write_command` | `--sandbox` is out of scope in this build |
| `sandbox_rejects_read_one_line_command` | `--sandbox` is out of scope in this build |
| `list_unicode` | `--uutil-extensions` is a uutils-only option GNU does not have |
| `in_place_edit_follow_symlink_edits_target` | `--follow-symlinks` is out of scope in this build |
| `in_place_edit_follow_symlink_with_backup` | `--follow-symlinks` is out of scope in this build |
| `hanoi` | hanoi.sed uses a back-reference inside a regex pattern (`/\([a-z]\).*\1/`; refused: "back-references are not supported by gvnix") |
| `test_bach_prelude_matches` | bach.sed uses back-references inside regex patterns (refused: "back-references are not supported by gvnix"); upstream also marks it slow |
| `test_fancy_regex_is_match_error` | back-reference `\1` inside the regex pattern (refused: "back-references are not supported by gvnix"); the fancy-regex backtracking limit is uutils-only |
| `test_fancy_regex_find_error` | back-reference `\1` inside the regex pattern (refused: "back-references are not supported by gvnix"); the fancy-regex backtracking limit is uutils-only |
| `test_fancy_regex_captures_error` | back-reference `\1` inside the regex pattern (refused: "back-references are not supported by gvnix"); the fancy-regex backtracking limit is uutils-only |
| `test_fancy_regex_captures_iter_error` | back-reference `\1` inside the regex pattern (refused: "back-references are not supported by gvnix"); the fancy-regex backtracking limit is uutils-only |

## Upstream bugs found

None.
