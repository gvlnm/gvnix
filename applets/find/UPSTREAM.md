# `find` upstream reuse record (08 §1.1)

Upstream: uutils/findutils `src/find` @ `2cb3adea013fbbe4c01750224183c95d8900416f` (tag 0.11.0; `vendor/uutils-findutils/src/find`)

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `command()` / argument handling | `find/mod.rs` (`parse_args`) | fresh | upstream has no `uu_app()` either: it parses the expression by hand on `&str` (UTF-8 only); gvnix needs `OsString` bytes, `ParseCtx::args` (reserved options removed) and GNU 4.9's messages, measured in the reference container |
| expression parser (`build_top_level_matcher`, `build_matcher_tree`) | `find/matchers/mod.rs` | fresh (same grammar) | upstream builds boxed `Matcher` trait objects over walkdir entries; gvnix keeps a plain tree (`expr.rs`) that `plan.rs` and `actions.rs` can inspect, and returns GNU's wording (`paths must precede expression`, the unquoted-pattern hint, which needs a run-time `stat`) |
| glob matching (`glob.rs`) | `find/matchers/glob.rs` | fresh | upstream translates globs to onig BRE; gvnix has no onig: a byte-safe `fnmatch` (UTF-8 characters when both sides are valid, bytes otherwise, as glibc) |
| `-regex` dialects (`regex.rs`) | `find/matchers/regex.rs` | fresh | onig syntaxes are not available; `re.rs` translates emacs / POSIX basic / extended to `regex::bytes` (back-references refused) |
| walk (`find_main` over walkdir) | `find/mod.rs` | fresh | walkdir stats eagerly and has no `-L` loop report or fts ordering; gvnix's walk stats lazily (`d_type`), reads each directory whole like fts, and goes through `AuthFs` (authorization) |
| tests (`name`, `type_matcher`, `size`, `time`, `perm`, `user`, `group`, `samefile`, `access`, `empty`, `lname`, `stat`) | `find/matchers/*.rs` | fresh, semantics checked against GNU | upstream's time windows and some size and perm rules differ from GNU 4.9; gvnix follows measurements in the reference container (NOTES.md) |
| `-printf` (`printf.rs`) | `find/matchers/printf.rs` | adapted (directive table, flags) | upstream formats with chrono and uucore; gvnix uses the core's `format_gnu_time` and GNU's numeric conversions for `%d %m %S` only |
| `-ls` (`ls.rs`) | `find/matchers/ls.rs` | adapted (column layout) | GNU's `list_file` widths and its own name quoting (`print_name_with_quoting`), not uucore's |
| `-exec`/`-execdir` (`exec.rs`) | `find/matchers/exec.rs` | fresh | runs through `RunCtx::spawn_external_in` (api-0.42) so the `Exec` action is authorized and the child's output takes its place in the stage's output |
| `-delete` (`delete.rs`) | `find/matchers/delete.rs` | fresh | `AuthFs::remove_file`/`remove_dir` (runtime Delete check) |

## Excluded upstream tests

| Test | Reason |
|---|---|
| `find_ok_confirmed` | `-ok` is refused in this build (needs a tty; spec card §3: `UsageError::unsupported`); also drives `find_main` with fake confirm() answers |
| `find_ok_declined` | `-ok` is refused in this build (needs a tty; spec card §3: `UsageError::unsupported`); also drives `find_main` with fake confirm() answers |
| `expression_diagnostics_underline_the_bad_argument` | uucore-only `UUTILS_DIAG=always` report (underline, "did you mean"); GNU 4.9 has no such report and prints only "find: unknown predicate `-nmae'" |
| `files0_empty_file` | `-files0-from` is not implemented in this build (gvnix: "unknown predicate `-files0-from'") |
| `files0_file_basic_success` | `-files0-from` is not implemented in this build (gvnix: "unknown predicate `-files0-from'") |
| `files0_invalid_utf8_fails` | `-files0-from` is not implemented in this build (gvnix: "unknown predicate `-files0-from'") |
| `files0_empty_pipe` | `-files0-from` is not implemented in this build (gvnix: "unknown predicate `-files0-from'") |
| `files0_pipe_basic` | `-files0-from` is not implemented in this build (gvnix: "unknown predicate `-files0-from'") |
| `files0_pipe_double_nul` | `-files0-from` is not implemented in this build (gvnix: "unknown predicate `-files0-from'") |
| `files0_streams_before_invalid_utf8` | `-files0-from` is not implemented in this build (gvnix: "unknown predicate `-files0-from'") |
| `files0_stdin_with_ok_is_rejected` | `-files0-from` is not implemented in this build (gvnix: "unknown predicate `-files0-from'"); and `-ok`/`-okdir` are refused |
| `files0_file_with_ok_is_allowed` | `-files0-from` is not implemented in this build (gvnix: "unknown predicate `-files0-from'"); and `-ok` is refused |
| `files0_no_file` | `-files0-from` is not implemented in this build (gvnix: "unknown predicate `-files0-from'") |
| `files0_basic` | `-files0-from` is not implemented in this build (gvnix: "unknown predicate `-files0-from'") |
| `find_fs` | `-fstype` is refused in this build (spec card §3); also calls upstream's `get_file_system_type` |
| `find_ok_yes_runs_command` | `-ok` is refused in this build (needs a tty; spec card §3: `UsageError::unsupported`) |
| `find_ok_no_skips_command` | `-ok` is refused in this build (needs a tty; spec card §3: `UsageError::unsupported`) |
| `find_ok_prompt_format` | `-ok` is refused in this build (needs a tty; spec card §3: `UsageError::unsupported`) |
| `find_ok_empty_response_declines` | `-ok` is refused in this build (needs a tty; spec card §3: `UsageError::unsupported`) |
| `find_ok_accepts_y_variants` | `-ok` is refused in this build (needs a tty; spec card §3: `UsageError::unsupported`) |
| `find_okdir_yes_runs_command` | `-okdir` is refused in this build (needs a tty; spec card §3) |
| `find_ok_missing_semicolon` | `-ok` is refused in this build (needs a tty; spec card §3: `UsageError::unsupported`) before its arguments are parsed |

## Upstream bugs found

None.
