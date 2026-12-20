# `env` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/env` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69`
(tag 0.12.0; `vendor/uutils-coreutils/src/uu/env`, its tests in
`vendor/uutils-coreutils/tests/by-util/test_env.rs`).

Reference: GNU coreutils 9.4 — the pinned container (`cargo xtask gnu-run env -- …`,
`cargo xtask gnu-diff env`, `cargo xtask golden env --record-from-gnu`). Every behaviour
claimed below was measured there; the wording of `src/env.c` is cited where the port follows
the C source's structure (`build_argv`, `scan_varname`, `check_start_new_arg`).

Commands used: `cargo xtask upstream env --tests` (106 upstream test functions — one,
`test_change_directory`, exists twice upstream, once per platform),
`cargo xtask uutils-tests env` (106 upstream, 57 ported, 49 excluded, 0 unaccounted;
`cargo xtask gnu-diff env` (246 cases, all identical), `cargo xtask golden env` (text 37,
errors 54, structured 22, pipeline 21, edge 106 — the generated rows of that suite
included).

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `command()` | `uu_app()` (`src/uu/env/src/env.rs:344-443`) | **reused with the argument table corrected** (08 §1.1 approach 3) | Kept: every option id, `-i`, `-0`, `-u NAME`, `-C DIR`, `-S S`, the four signal options with their optional values (`--block-signal[=SIG]`), `-v/--debug`, `infer_long_args(true)`, and upstream's help wording. Changed: the long options are declared in **GNU's `long_options` order** (the order of its `--help`), because the core lists glibc's ambiguity candidates in declaration order (measured `env --i` → `possibilities: '--ignore-environment' '--ignore-signal'`, where upstream's order would answer `ignore-environment` alone); `--help`/`--version` are long-only and disable clap's own flags (GNU's optstring has no `-h`/`-V`, measured `invalid option`); `-a/--argv0` and `-f/--file` are **not declared** — they are upstream's, not GNU 9.4's (measured `env -a x /bin/true` and `env -f x` → `invalid option`), so glibc's message is the answer; `-u`, `-C` and `-S` take a hyphen-leading value (04 §2), because glibc does (`-S '-i true'`); `trailing_var_arg` models GNU's `"+iu:0vC:S:"`. |
| the option loop → `args::scan` | `uumain` (`env.rs:1292-1415`), `make_options` (`1005-1075`) | **fresh replay of `ctx.args`** (approach 2 where upstream's shape holds) | clap cannot splice a `-S` string into the argument list and restart option processing there, which is what `env.c` does with `argv`/`optind` (measured: `env -S 'echo a' -S 'b'` runs `echo` with the arguments `a -S b`; `env -S '-i true'` takes `-i` as an option). The replay answers glibc's messages, in glibc's order, from the core's own `OptTable`. |
| `parse_name_value_opt`, `parse_program_opt` | `env.rs:124-149` | **adapted** (`args::split_operands`, `split_assignment`) | Same split at the first `=`, same "first operand without `=` is the command, everything after it is its argument". Corrected: a lone `-` implies `-i` only as the **first** operand, where GNU's usage line puts it (measured `env A=1 -` → `env: ‘-’: No such file or directory`, exit 127; upstream takes it anywhere in that region). |
| `split_iterator` (`split`, `SplitIterator`, `check_and_replace_ascii_escape_code`, the seven `state_*` functions, the escape table) | `split_iterator.rs` | **reused with the I/O adapted, and corrected in three places** (`src/upstream/split_iterator.rs`) | The state machine, its method names and its escape table are upstream's. Adapted: the input and the words are **bytes** (upstream's are its `NativeIntStr`), and `${VAR}` is looked up through a parameter instead of the process environment (04 §7, card §7.1). Corrected to the reference: `\<newline>`, `#`, and an unset `${VAR}` — see "Upstream bugs found" 1-3, each with its measurement. |
| `string_parser` (`StringParser`, `Chunk`, `consume_one_ascii_or_all_non_ascii`, `peek_chunk`, `set_pointer`) | `string_parser.rs` | **rewritten on bytes, same names and same unit rule** | Upstream parses a `Vec<NativeCharInt>` (UTF-16 on Windows). `env.c`'s `build_argv` walks the *bytes* of the argument, so this does too; one unit is one ASCII byte or one whole run of non-ASCII bytes, which is upstream's rule and equivalent for the splitting because every special character of GNU's grammar is ASCII. Positions are byte offsets. |
| `string_expander` (`StringExpander`, `skip_one`, `take_one`, `put_string`, `take_collected_output`) | `string_expander.rs` | **reused with the output as bytes** | Only the collected-output buffer changed (`Vec<u8>`); the method names, the skip/take unit rule and the parser hand-off are upstream's. |
| `variable_parser` (`VariableParser`, `parse_variable`, `parse_braced_variable_name`) | `variable_parser.rs` | **adapted; four error variants become one** | GNU answers every rejected reference with the same line — `only ${VARNAME} expansion is supported, error at: <the rest>` (`src/env.c:443-468`, measured for `$x`, `${FOO`, `${1FOO}`, `${FOO?}`) — and its `scan_varname` is exactly the grammar this keeps, including the C-locale `isalpha`/`isalnum` (no `$1`, no `${A-B}`, no `${VAR:-def}`). |
| `native_int_str` (`NativeIntStr`, `NCvt`, `Convert`, `from_native_int_representation*`) | `native_int_str.rs` | **not used** | It exists to keep a string in the platform's native form. The reference walks bytes (`src/env.c:349-485`) and the contract keeps data as `OsStr`/bytes (04 §7), so `string_parser.rs` is the byte cursor in its place; upstream's eight unit tests of it are excluded (see below) and the behaviour they pin is covered by the `split_*` ports and the `-S` goldens. |
| `diagnostics` (`diagnostics.rs`, the snippet renderer) | `diagnostics.rs` | **not used** | Upstream's optional `feat_diagnostics` prints a source snippet with a caret and its own help line. The reference prints one line (`env: <reason>`, measured), which `run.rs`/`args.rs` produce; its six tests are excluded. |
| `EnvError` and its messages (`diagnostics`' wording, `at position N`) | `env.rs:63-90` | **fresh, GNU's wording** (`SplitError::message`) | GNU's five `-S` refusals carry no position and no snippet (measured all five); the payload of ours is exactly what its message needs (the byte after a backslash, the offset of the `$`). |
| `Options`, `apply_removal_of_all_env_vars`, `apply_unset_env_vars`, `apply_specified_env_vars`, `apply_change_directory` | `env.rs:993-1158` | **not used; the core's `EnvDelta` and `RunCtx`** | They all mutate the process environment through `env::set_var`/`remove_var`/`set_current_dir`, which 04 §7 forbids and card §7.1 names as the pitfall. The changes are an `EnvDelta` for the child (`ctx.spawn_external`, `ctx.run_applet`) and a computed list for printing (`run::env_entries`). |
| `print_all_env_vars` (`uucore::display`) | call at `env.rs:1352` | **fresh** (`run::env_entries`, `io.out().line_with`) | `uucore` is a forbidden dependency (04 §1). The order is GNU's `environ` arithmetic, which uucore does not reproduce either: replace an existing name **in place**, append a new one, and let `unsetenv` remove the entry so a later assignment goes to the end (measured `env -i A=1 Z=2 B=3`, `env -i A=1 A=2`, `env -u LC_ALL LC_ALL=x`). |
| `execvp` / the `126`/`127` handling | `env.rs`'s `exec` path | **fresh** (`run::exec_failed`, `ctx.spawn_external`) | Upstream's messages go through `uucore`'s `show_error!` and its `Quotable` (`'x'`); GNU prints `‘x’` (locale quoting) and adds `use -[v]S to pass options in shebang lines` when the name holds a C `isspace` byte — measured for a space, tab, newline, `\v`, `\f`, `\r`, and *not* for `Permission denied`. |
| the shebang note after an option error | not in upstream | **fresh** (`args::usage_note`, `usage_error`) | `env.c` prints it between the glibc complaint and the `Try` line when the option character was white space (measured `-v `, `-v\tx`; not `-Z `, not `'--bogus x'`). Reached through `AppletImpl::usage_note` because the core's option check answers those errors (04 §2). |
| `-0`, `-i`, `-u`, `-C`, `-S`, `NAME=VALUE`, `COMMAND` argument tests | `tests/by-util/test_env.rs` | **56 ported, same names** (`tests/uutils.rs`) | The ports are upstream's text with `uutests` → `gvnix_test` and with `// gvnix:` where upstream's expectation is not the reference's — quoting, the missing `at position N`, `=a` accepted, `-u`'s invalid name depending on `-i`, `--split-string <value>` inside one token, and `\<newline>`/`#`/unset-variable (the three splitter fixes). The `split_*` ports call the ported splitter through the crate's `#[doc(hidden)]` module, with an environment closure in place of `getenv`. |
| upstream's `quote`/`join` helpers in `mod tests_split_iterator` | `test_env.rs:1153-1450` | **ported verbatim into `tests/uutils.rs`** | They are the test file's own shell-quoting utilities, not product code, and `join_followed_by_split_is_identity` is the property the splitter tests check themselves against. It holds for the reference too: `-S` is not `sh` word splitting (`\ ` is an *invalid sequence*, not an escaped space), but every word `join` produces re-splits to itself. |
| upstream's `Target`, `SigpipeGuard`, `run_sigpipe_script` | `test_env.rs:34-71, 1097-1133` | **not used** | They drive the out-of-scope signal options (card §3). |

## Excluded upstream tests

Out of scope for the pilot (spec card §3), not GNU 9.4's options, not this port's data
structures, or not something a gvnix stage has. 49 of upstream's 106.

| Test | Reason |
|---|---|
| `test_debug_1` | `-v/--debug` is out of scope (card §3); upstream asserts its step-by-step trace |
| `test_debug_2` | `-vv`, the same option |
| `test_debug1_part_of_string_arg` | `-v` reached through a `-S` string; the flag is out of scope |
| `test_debug2_part_of_string_arg` | `-vv` likewise |
| `test_split_string_into_args_debug_output_whitespace_handling` | `-vvS`: the split half is covered by `test_split_string_into_args_s_whitespace_handling`; the trace is `-v` |
| `test_file_option` | `-f/--file` is upstream's, not GNU 9.4's (measured `env -f x` → `invalid option -- 'f'`) and not in card §2 |
| `test_combined_file_set` | `-f` |
| `test_combined_file_set_unset` | `-f` (the `-u` half is `test_unset_variable`) |
| `test_chdir_happens_after_relative_file_loading` | `-f` with `-C` (the `-C` half is `test_change_directory`) |
| `test_env_overwrite_arg0` | `-a/--argv0` is not GNU 9.4's (measured `env -a x /bin/true` → `invalid option -- 'a'`) and not in card §2 |
| `test_env_arg_argv0_overwrite` | `-a/--argv0` |
| `test_env_arg_argv0_overwrite_mixed_with_string_args` | `-a/--argv0`, reached through `-S` as well |
| `test_env_arg_ignore_signal_invalid_signals` | `--ignore-signal` is out of scope (card §3) |
| `test_env_arg_ignore_signal_special_signals` | `--ignore-signal` |
| `test_env_arg_ignore_signal_valid_signals` | `--ignore-signal`, and it drives a live `sleep` with signals |
| `test_env_arg_ignore_signal_empty` | `--ignore-signal` |
| `test_env_arg_ignore_signal_all_signals` | `--ignore-signal` |
| `test_env_default_signal_pipe` | `--default-signal` |
| `test_env_default_signal_all_signals` | `--default-signal` |
| `test_env_block_signal_flag` | `--block-signal` |
| `test_env_block_realtime_signal` | `--block-signal` |
| `test_env_list_signal_handling_reports_ignore` | `--list-signal-handling`, `--ignore-signal` |
| `test_ignore_signal_pipe_broken_pipe_regression` | `--ignore-signal=PIPE`; a SIGPIPE regression of the signal handling itself |
| `test_env_disallow_double_underscore_all` | `__ALL__` as a signal name, in all three signal options |
| `test_ascii_only_take_one_look_at_correct_data_and_end_behavior` | upstream's `NativeIntStr` cursor, which this port does not have; `string_parser.rs` is the byte cursor, and the `split_*` ports plus `env-err-S-*` cover what it pins |
| `test_multi_byte_codes_take_one_look_at_correct_data_and_end_behavior` | `NativeIntStr` |
| `test_multi_byte_codes_put_one_ascii_start_middle_end_try_invalid_ascii` | `NativeIntStr` |
| `test_multi_byte_codes_skip_one_take_one_skip_until_ascii_char_or_end` | `NativeIntStr` |
| `test_multi_byte_codes_skip_multiple_ascii_bounded_good_and_bad` | `NativeIntStr` |
| `test_multi_byte_codes_put_string_utf8_start_middle_end` | `NativeIntStr` |
| `test_multi_byte_codes_look_at_remaining_start_middle_end` | `NativeIntStr` |
| `test_deal_with_invalid_encoding` | `NativeIntStr`'s round trip through the platform's native form; the byte behaviour it stands for is measured in `env-S-*` and the `-S` refusals, including a non-ASCII byte after a backslash |
| `test_simulation_of_terminal_false` | hands the command a pty (`TerminalSimulation`); a gvnix stage's command gets pipes (04 §4 `ExternalChild::run_with`), and the stage's own terminal state is `ParseCtx::{stdout_tty,stdin_tty}`, not inherited by the command |
| `test_simulation_of_terminal_true` | pty |
| `test_simulation_of_terminal_for_stdin_only` | pty |
| `test_simulation_of_terminal_for_stdout_only` | pty |
| `test_simulation_of_terminal_for_stderr_only` | pty |
| `test_simulation_of_terminal_size_information` | pty, and `COLUMNS`/`LINES` ioctls on it |
| `test_simulation_of_terminal_pty_sends_eot_automatically` | pty |
| `test_simulation_of_terminal_pty_pipes_into_data_and_sends_eot_automatically` | pty; the pipe half is `env-cmd-stdin` and `env-early-close` |
| `test_simulation_of_terminal_pty_write_in_data_and_sends_eot_automatically` | pty |
| `test_env_french` | locale-dependent (05 G5): it asserts upstream's *translated* clap error under `LANG=fr_FR`; gvnix's usage messages are GNU's English wording (04 §2) |
| `test_if_windows_batch_files_can_be_executed` | `#[cfg(windows)]`: a `.bat` file run through `cmd.exe`. Linux is the pilot's test target; Windows only has to compile (G1) |
| `test_snippet_points_at_the_unterminated_quote` | upstream's optional `feat_diagnostics`: a snippet, a caret and a help line. The reference prints one line, which `env-err-S-quote` pins byte for byte |
| `test_snippet_points_at_the_invalid_escape` | `feat_diagnostics`; `env-err-S-sequence` pins the line |
| `test_snippet_points_at_the_whole_variable_reference` | `feat_diagnostics`, and its message text (`a variable name cannot start with a digit`) is upstream's, not GNU's; `env-err-S-digit` pins GNU's |
| `test_snippet_follows_the_string_when_it_is_glued_to_the_option` | `feat_diagnostics` |
| `test_snippet_points_into_the_right_argument` | `feat_diagnostics` |
| `test_plain_message_when_stderr_is_a_pipe` | `feat_diagnostics`: asserts the message *without* the snippet when stderr is a pipe; the message it compares against carries upstream's `at position 18 for quote '''`, which GNU does not print |

## Upstream bugs found

Each of these is a place where the pinned upstream code answers differently from the pinned
reference. All are fixed in this applet's copy and marked `gvnix: fix` there, so they can be
reported upstream as they stand.

1. **`\<newline>` is read as a line continuation.** `split_iterator.rs`,
   `state_unquoted_backslash`/`state_double_quoted_backslash`/`split_single_quoted_backslash`.
   `env.c:405-441` has no case for a newline in that switch, so it is the
   `invalid sequence '\%c' in -S` error like any other unknown escape. Measured:
   `env -S $'echo a\\\nb'` answers `invalid sequence '\` + the newline byte + `' in -S`: the
   message holds the byte itself (`od -c` shows `\` then a newline), exit 125 — the bytes
   are in the golden case `env-err-S-newline`. Upstream
   skips both characters and prints `a b`. Inside single quotes GNU keeps the backslash
   (`src/env.c:398-401`), which is why `'\a'` prints `\a` there.
2. **`#` reads a comment to the end of the line and parsing continues.**
   `split_iterator.rs`, `state_delimiter`. `env.c:393-396` jumps to the end of the whole
   string (`goto eos`). Measured: `env -S 'echo a #b c\nd'` runs `echo a`; upstream yields
   `a`, `b`, `c`, `d`. Fixed in `split_comments`.
3. **An unset `${VAR}` starts an empty argument.** `split_iterator.rs`,
   `substitute_variable`/`push_word_to_words`. GNU's `check_start_new_arg` (`src/env.c:295-308`)
   counts an argument when a byte is appended or a quote opens one; an expansion that appends
   nothing creates nothing. Measured: `env -S 'echo ${NOPE}x'` runs `echo` with the one
   argument `x`; upstream passes `''` and `x`.
4. **`NAME=VALUE` with an empty name warns and drops the entry.** `env.rs`,
   `apply_specified_env_vars`, which says so in its own comment. GNU's `putenv` accepts it:
   measured `env -i =xyz` prints `=xyz` (exit 0, nothing on stderr), and `env -i =a printenv`
   shows `=a` in the child's environment too.
5. **`-u` refuses a name that is empty or holds `=`.** `env.rs`, `apply_unset_env_vars`
   (`cannot unset ‘’: Invalid argument`). GNU calls `unsetenv` and ignores its failure:
   measured `env -i -u ''`, `env -i -u 'A=B'` and `env -i --unset=` all exit 0 in silence.
   The same is why `-u=` and `-u=A1B2C3` are accepted (`disallow_equals_sign_on_short_unset_option`).
6. **A lone `-` implies `-i` wherever it appears among the operands.** `env.rs`,
   `make_options`. GNU's usage line puts `[-]` before the `NAME=VALUE` operands, and it is the
   first operand only: measured `env - A=1 printenv A` prints `1`, while `env A=1 -` and
   `env - -` answer `env: ‘-’: No such file or directory`, exit 127.
7. **`--split-string <value>` is accepted inside one argument.** Upstream's clap reads
   `--split-string printf x` as the option with the value `printf x`; glibc never splits a
   long option name at a space. Measured: `env '--split-string printf x%sx\n A '…'` →
   `env: unrecognized option '--split-string printf …'`, exit 125 (`=` and a separate
   argument are the two spellings GNU allows, and both work here).
8. **`-S` refusals carry a position, and the failed `exec` is quoted `'x'`.**
   `env.rs`'s `EnvError` display strings and `uucore::display::Quotable`. GNU prints
   `no terminating quote in -S string` (no position) and `env: ‘nosuchcommand’: No such file
   or directory` (locale quoting) — measured, and the difference is visible in
   `env-err-S-*`, `env-not-found*` and `test_env_permissions`.
9. **`\` before a non-ASCII byte is reported as `'\u{FFFD}'`.** `env.rs`'s
   `EnvInvalidSequenceBackslashXInMinusS` holds a `char`. GNU prints `%c` of the byte
   (`src/env.c:438-440`), so the message holds that byte: measured
   `env -S $'\\\360\237\246\211'` prints the byte itself: `env: invalid sequence '\` + 0xF0 + `' in -S`
   (`od -c` shows `\ 360`). This applet's copy
   keeps the byte; what it cannot do is print it, because a usage message is text in the
   contract (NOTES.md, "A non-UTF-8 byte in a message"; CONTRACT_REQUEST.md 4).
10. **The shebang note after a white-space option character is missing.** GNU prints
    `env: use -[v]S to pass options in shebang lines` between `invalid option -- ' '` and the
    `Try` line (measured `env -i '-v '`, `env -i $'-v\tx'`); upstream prints its debug trace
    for `-v` and nothing of the sort. Implemented here through `AppletImpl::usage_note`.
11. **A short option's value is everything after its letter.** `disallow_equals_sign_on_short_unset_option`
    expected `-u=A1B2C3` to name `A1B2C3`; glibc gives `-u` the rest of the token, so the name
    is `=A1B2C3` and GNU answers `cannot unset ‘=A1B2C3’: Invalid argument` (measured; the same
    reason `-u=` names `=`). The port keeps GNU's answer and says so with `// gvnix:`.

## What the line numbers are line numbers into

`src/env.c` is the file of the same name in the unpacked GNU coreutils 9.4 sources (the
`coreutils-9.4.tar.xz` the reference wrapper uses, as rm's and chown's UPSTREAM.md cite their
unpacked sources). Every `env.c:NNN` above and in the code was read from that file: the option
string `src/env.c:76`, `unset_envvars` 173-184, `scan_varname` 193-205, `check_start_new_arg`
295-308, `build_argv` 349-485, `main` 749-902. The `env -x …` measurements were made with
`cargo xtask gnu-run env -- …` against the reference binary, which is the same release.
