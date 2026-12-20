# `ls` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/ls` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/ls`)

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `version_cmp` (`-v`) | `src/uucore/src/lib/features/version_cmp.rs` | verbatim (`src/upstream/version_cmp.rs`); the three `unreachable!()` arms return `Equal` (`// gvnix:`, 04 §7 forbids the macro; they are unreachable: equal strings return first) | pure code, GNU `filevercmp` |
| `command()` | `src/uu/ls/src/ls.rs` `uu_app()` | adapted | the option set and names start from upstream; GNU's `long_options` order (the core's ambiguity messages), English help, no localization, `-h` freed for `--human-readable`, out-of-scope options declared and refused |
| option decoding (`args.rs::parse`) | `src/uu/ls/src/config.rs` `Config::from` | fresh | upstream reads clap matches option by option; GNU's `decode_switches` is order-dependent (`-1` after `-l`, `-f`, `-u`/`-c`/`--time`), so `parse()` replays argv order. argmatch prefixes and its messages, and the `die()`s without a Try line, are GNU's (ls.c 9.4:1902-2480) |
| quoting (`quote.rs`) | uucore `quoting_style` | fresh: a port of gnulib `quotearg_buffer_restyled` and ls.c `quote_name_buf` | uucore is a dependency an applet may not take; the API's `quote_name` has only the message styles |
| listing, stat rules, sorting (`run.rs`) | `src/uu/ls/src/ls.rs` `list`, `enter_directory`, `sort_entries` | fresh, from GNU `gobble_file`/`print_dir`/`cmp_*` | upstream writes to stdout as it walks and stats every entry; gvnix emits rows with projection pushdown, and follows GNU's `format_needs_stat` rule (no stat for `ls -L d`, so no error for a dangling link) |
| text (`text.rs`) | `src/uu/ls/src/display.rs` | fresh, from GNU `print_long_format`/`calculate_columns`/`indent` | upstream's grid is the `uutils_term_grid` crate (not an allowed dependency) and its long format reads metadata while printing; gvnix's formatter works from rows alone |
| `mode_string`, `major_minor`, `type_indicator` | uucore `fs::display_permissions`, `display.rs` | fresh (small) | gnulib `filemode.c` / ls.c `get_type_indicator`; the uucore versions are not copyable without uucore |

## Excluded upstream tests

Every upstream test not in `tests/uutils.rs`. Tests ported with pieces removed or adapted
to GNU 9.4 are marked `// gvnix:` in `tests/uutils.rs` and are not listed here.

| Test | Reason |
|---|---|
| `test_acl_display` | not supported in the pilot: the ACL `+` marker after the mode string (and `setfacl` on the test host) |
| `test_acl_display_symlink` | not supported in the pilot: the ACL `+` marker after the mode string (and `setfacl` on the test host) |
| `test_acl_display_symlink_without_dereference` | not supported in the pilot: the ACL `+` marker after the mode string (and `setfacl` on the test host) |
| `test_acl_padding_not_inflated` | not supported in the pilot: the ACL `+` marker after the mode string (and `setfacl` on the test host) |
| `test_dereference_dangling_color` | out of scope (spec card §3): `--color=always/auto`, LS_COLORS |
| `test_dereference_symlink_dir_color` | out of scope (spec card §3): `--color=always/auto`, LS_COLORS |
| `test_dereference_symlink_file_color` | out of scope (spec card §3): `--color=always/auto`, LS_COLORS |
| `test_dired_write_error` | out of scope (spec card §3): `-D/--dired` |
| `test_explicit_color_always_works_with_f` | out of scope (spec card §3): `--color=always/auto`, LS_COLORS |
| `test_localized_possible_values` | locales: runs with `LANG=fr_FR.UTF-8` and checks clap's "error: invalid value … [possible values:" wording; gvnix is always C.UTF-8 and answers as GNU does ("invalid argument ‘…’ for ‘--color’", covered by `test_invalid_value_returns_1`) |
| `test_ls_a_dotdot_no_error_on_wasi` | WASI-only: gvnix has no WASI target |
| `test_ls_across` | out of scope (spec card §3): `-x` / `--format=across` |
| `test_ls_al_no_capabilities_insufficient_on_wasi` | WASI-only: gvnix has no WASI target |
| `test_ls_allocation_size` | needs the `truncate`, `dd` and `df` utilities (upstream gates it on those features; they are not gvnix applets yet), and most of it is `--block-size`, `-k`, `BLOCK_SIZE`, `LS_BLOCK_SIZE`, `POSIXLY_CORRECT` (not supported in the pilot) |
| `test_ls_block_size_override` | out of scope (spec card §3): `--block-size`, `-k` |
| `test_ls_block_size_override_self` | out of scope (spec card §3): `--block-size`, `-k` |
| `test_ls_block_size_si_file_size` | out of scope (spec card §3): `--block-size`, `-k` |
| `test_ls_capabilities` | out of scope (spec card §3): `--color=always/auto`, LS_COLORS |
| `test_ls_color` | out of scope (spec card §3): `--color=always/auto`, LS_COLORS |
| `test_ls_color_clear_to_eol` | out of scope (spec card §3): `--color=always/auto`, LS_COLORS |
| `test_ls_color_do_not_reset` | out of scope (spec card §3): `--color=always/auto`, LS_COLORS |
| `test_ls_color_does_not_make_quoted_names_align_as_unquoted` | out of scope (spec card §3): compares `--color=always` with `--color=never` output; nothing left without colour |
| `test_ls_color_empty_style` | out of scope (spec card §3): `--color=always/auto`, LS_COLORS |
| `test_ls_color_norm` | out of scope (spec card §3): `--color=always/auto`, LS_COLORS |
| `test_ls_commas` | out of scope (spec card §3): `-m` / `--format=commas` |
| `test_ls_commas_trailing` | out of scope (spec card §3): `-m` / `--format=commas` |
| `test_ls_context1` | out of scope (spec card §3): `-Z/--context` (SELinux) |
| `test_ls_context2` | out of scope (spec card §3): `-Z/--context` (SELinux) |
| `test_ls_context_format` | out of scope (spec card §3): `-Z/--context` (SELinux) |
| `test_ls_context_long` | out of scope (spec card §3): `-Z/--context` (SELinux) |
| `test_ls_dangling_symlink_blank_or_in_directory_listing` | out of scope (spec card §3): `--color=always/auto`, LS_COLORS |
| `test_ls_dangling_symlink_blank_or_still_emits_reset` | out of scope (spec card §3): `--color=always/auto`, LS_COLORS |
| `test_ls_dangling_symlink_ln_and_missing_colors` | out of scope (spec card §3): `--color=always/auto`, LS_COLORS |
| `test_ls_dangling_symlink_ln_or_priority` | out of scope (spec card §3): `--color=always/auto`, LS_COLORS |
| `test_ls_dangling_symlink_or_and_missing_colors` | out of scope (spec card §3): `--color=always/auto`, LS_COLORS |
| `test_ls_dangling_symlink_uses_ln_when_or_blank` | out of scope (spec card §3): `--color=always/auto`, LS_COLORS |
| `test_ls_directory_dangling_symlink_uses_ln_when_or_blank` | out of scope (spec card §3): `--color=always/auto`, LS_COLORS |
| `test_ls_dired_and_zero_are_incompatible` | out of scope (spec card §3): `-D/--dired` |
| `test_ls_dired_complex` | out of scope (spec card §3): `-D/--dired` |
| `test_ls_dired_hyperlink` | out of scope (spec card §3): `-D/--dired` |
| `test_ls_dired_implies_long` | out of scope (spec card §3): `-D/--dired` |
| `test_ls_dired_leading_info_offsets` | out of scope (spec card §3): `-D/--dired` |
| `test_ls_dired_name_boundaries` | out of scope (spec card §3): `-D/--dired` |
| `test_ls_dired_normal_style_offsets` | out of scope (spec card §3): `-D/--dired` |
| `test_ls_dired_order_format` | out of scope (spec card §3): `-D/--dired` |
| `test_ls_dired_outputs_parent_offset` | out of scope (spec card §3): `-D/--dired` |
| `test_ls_dired_outputs_same_date_time_format` | out of scope (spec card §3): `-D/--dired` |
| `test_ls_dired_recursive` | out of scope (spec card §3): `-D/--dired` |
| `test_ls_dired_recursive_multiple` | out of scope (spec card §3): `-D/--dired` |
| `test_ls_dired_simple` | out of scope (spec card §3): `-D/--dired` |
| `test_ls_dired_subdired_multiple_dirs_non_recursive` | out of scope (spec card §3): `-D/--dired` |
| `test_ls_dired_symlink_name_only` | out of scope (spec card §3): `-D/--dired` |
| `test_ls_hidden_link_windows` | Windows-only (`attrib +h`): the Windows hidden attribute is not implemented; cannot run on Linux |
| `test_ls_hidden_windows` | Windows-only (`attrib +h`): the Windows hidden attribute is not implemented; cannot run on Linux |
| `test_ls_hyperlink` | out of scope (spec card §3): `--hyperlink` |
| `test_ls_hyperlink_dirs` | out of scope (spec card §3): `--hyperlink` |
| `test_ls_hyperlink_encode_link` | out of scope (spec card §3): `--hyperlink` |
| `test_ls_hyperlink_recursive_dirs` | out of scope (spec card §3): `--hyperlink` |
| `test_ls_hyperlink_symlink_target_handling` | out of scope (spec card §3): `--hyperlink` |
| `test_ls_hyperlink_utf8_encoding` | out of scope (spec card §3): `--hyperlink` |
| `test_ls_ignore_backups` | out of scope (spec card §3): `-B/--ignore-backups` |
| `test_ls_ignore_explicit_period` | out of scope (spec card §3): `--hide`, `-I/--ignore` |
| `test_ls_ignore_hide` | out of scope (spec card §3): `--hide`, `-I/--ignore` |
| `test_ls_ignore_negation` | out of scope (spec card §3): `--hide`, `-I/--ignore` |
| `test_ls_invalid_block_size` | out of scope (spec card §3): `--block-size`, `-k` |
| `test_ls_invalid_block_size_in_env_var` | not supported in the pilot: the `BLOCK_SIZE`, `LS_BLOCK_SIZE` and `POSIXLY_CORRECT` environment variables (and `-k`, `--block-size`, spec card §3) |
| `test_ls_long_dangling_symlink_color` | out of scope (spec card §3): `--color=always/auto`, LS_COLORS |
| `test_ls_long_symlink_color` | out of scope (spec card §3): `--color=always/auto`, LS_COLORS |
| `test_ls_quoting_and_color` | out of scope (spec card §3): `--color=always/auto`, LS_COLORS |
| `test_ls_quoting_color` | out of scope (spec card §3): `--color=auto`; the rest is `test_ls_quoting`, which is ported |
| `test_ls_selinux_context_format` | out of scope (spec card §3): `-Z/--context` (SELinux) |
| `test_ls_selinux_context_indicator` | out of scope (spec card §3): `-Z/--context` (SELinux) |
| `test_ls_sort_dot_first_utf8_locale` | locales: expects `en_US.UTF-8` collation (`.`, `..` before `#asdf`); gvnix is always C.UTF-8 and sorts by bytes |
| `test_ls_sort_width` | out of scope (spec card §3): `--sort=width` |
| `test_ls_subdired_complex` | out of scope (spec card §3): `-D/--dired` |
| `test_ls_symlink_to_dir_with_mi_colors` | out of scope (spec card §3): `--color=always/auto`, LS_COLORS |
| `test_ls_time_style_posix_locale_override` | locales: `LC_ALL=POSIX` makes GNU's `posix-*` styles fall back to the locale format; gvnix is always C.UTF-8 and does not read the locale variables |
| `test_ls_walk_glob` | out of scope (spec card §3): only `-B/--ignore-backups` |
| `test_ls_zero` | out of scope (spec card §3): `--zero` (and `-m`, `--color=always`) |
| `test_no_extra_stat_without_recursion` | asserts uutils' syscall pattern under `strace`: one stat whose path is the literal `"some-dir"`. gvnix stats the operand once, but by its resolved path (`statx(AT_FDCWD, "/…/some-dir", …)`), so the count is 0; not GNU-observable output. (`--color=always` in it is also refused) |
| `test_plain_message_when_stderr_is_a_pipe` | out of scope (spec card §3): `--block-size` (upstream `diagnostics` module, its `feat_diagnostics` caret snippets) |
| `test_posixly_correct_and_block_size_env_vars` | not supported in the pilot: the `BLOCK_SIZE`, `LS_BLOCK_SIZE` and `POSIXLY_CORRECT` environment variables (and `-k`, `--block-size`, spec card §3) |
| `test_posixly_correct_and_block_size_env_vars_with_k` | not supported in the pilot: the `BLOCK_SIZE`, `LS_BLOCK_SIZE` and `POSIXLY_CORRECT` environment variables (and `-k`, `--block-size`, spec card §3) |
| `test_snippet_points_at_the_unknown_unit_of_block_size` | out of scope (spec card §3): `--block-size` (upstream `diagnostics` module, its `feat_diagnostics` caret snippets) |
| `test_snippet_underlines_a_zero_block_size` | out of scope (spec card §3): `--block-size` (upstream `diagnostics` module, its `feat_diagnostics` caret snippets) |
| `test_suffix_case_sensitivity` | out of scope (spec card §3): `--color=always/auto`, LS_COLORS |
| `test_symlink_chain_target_color` | out of scope (spec card §3): `--color=always/auto`, LS_COLORS |
| `test_symlink_target_extension_color` | out of scope (spec card §3): `--color=always/auto`, LS_COLORS |
| `test_term_colorterm` | out of scope (spec card §3): `--color=always/auto`, LS_COLORS |

## Upstream bugs found

From the test port (GNU 9.4 in the reference container is the reference; the ported tests
carry `// gvnix: GNU 9.4 prints …` where the assertion was changed):

- `--sort=name` is not a GNU 9.4 option (`test_ls_sort_name`, `test_long_options_detached`,
  `test_f_flag_disables_sorting`): GNU answers "invalid argument ‘name’ for ‘--sort’".
- `--time-style=+FMT1\nFMT2`: FMT1 is for old files and FMT2 for recent ones (ls.c 9.4
  `long_time_format[0]` is the non-recent one); upstream's tests have them swapped
  (`test_ls_time_recent_future`, `test_ls_time_styles`).
- `-w=N` is an error in GNU (getopt's value is `=N`); upstream accepts it.
- `--long` is not a GNU option.

None.
