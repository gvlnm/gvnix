# `pgrep` upstream reuse record (08 §1.1)

Upstream: uutils/procps `src/uu/pgrep` @ `7d9faf8e9d47f3bcedfed857d14cc4d63dc5b61c` (main; `vendor/uutils-procps/src/uu/pgrep`)

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `any_matches` | `process_matcher.rs` | verbatim | the selection-list test ("no list, or the id is in it") is exactly upstream's; only the import line changed |
| `process_flag_o_n` | `process_matcher.rs` | adapted | procps keeps one candidate while reading the table (`select_procs`, pgrep.c:743-812): on an equal start time the higher pid wins for `-n`, the lower for `-o`. Upstream sorts a `Vec` of owned rows and returns a slice; the snapshot here is borrowed and in pid order, so the fold is the same answer without copying rows. The comparison functions (`newer`/`older`) are new for that reason |
| `is_long_match` | `process_matcher.rs` (`find_matching_pids`) | fresh (procps' own test) | procps' `is_long_match` (pgrep.c:647-659) reads the *pattern text* and suppresses the warning when it holds `[` or `|`; upstream measures its own post-`-x` pattern string. See "Upstream bugs found" |
| `clap_args`, `uu_app` | `process_matcher.rs`, `pgrep.rs` | fresh | the behaviour to match is procps' own option loop (`parse_opts`, pgrep.c:900-1050): operands between options, values inside a cluster (`-d,`), last value wins, the `-` operand, `--`. The core's `OptTable` still builds the declaration (help text, `OPTIONS_IN_ORDER`, the byte cut), from the applet's `SPECS` table, which is a transcription of pgrep.c:861-890 |
| `find_matching_pids` / `collect_matched_pids` | `process_matcher.rs` | fresh | upstream walks `/proc` itself (`process.rs`, 1037 lines) and keeps its own `ProcessInformation`; here the process table is the API's `ProcInfo` snapshot (`gvnix-applet-api::procs`), read once through the plan's `Want`. The matching rules themselves follow `select_procs` |
| `search_key` (`-f`, `-x`, `-i` choice of what the pattern is matched against) | `process_matcher.rs` | adapted | same rule (full command line for `-f`, else the 15-byte name; `^…$` for `-x`; case folding for `-i`), read from `ProcInfo`'s fields instead of `/proc` by hand, and on bytes rather than `String` so a non-UTF-8 command line still matches |
| output (`format_pid`, task/`-l`/`-a` formatting) | `process_matcher.rs`, `pgrep.rs` | fresh | procps' `output_numlist`/`output_strlist` (pgrep.c:566-605) plus `escape_command` with `ESC_BRACKETS | ESC_DEFUNCT` for `-a` (library/escape.c:130-157); the empty-command-line brackets are procps' text, not upstream's |
| `get_our_ancestors`, namespace/cgroup/env/pidfile/older/runstates handlers | `process_matcher.rs`, `process.rs` | not used | those options are out of scope (docs/applets/pgrep.md §3) |

## Excluded upstream tests

| Test | Reason |
|---|---|
| `test_older` | -O/--older is out of scope (§3): declared in `--help`, refused by `parse()` |
| `test_older_matching_pattern` | -O/--older is out of scope (§3): declared in `--help`, refused by `parse()` |
| `test_older_non_matching_pattern` | -O/--older is out of scope (§3): declared in `--help`, refused by `parse()` |
| `test_older_compares_process_age` | -O/--older is out of scope (§3): declared in `--help`, refused by `parse()` |
| `test_runstates` | -r/--runstates is out of scope (§3) |
| `test_runstates_invalid_runstate` | -r/--runstates is out of scope (§3) |
| `test_require_handler` | -H/--require-handler is out of scope (§3); matching on signal handlers belongs to the utilities that send signals, which pgrep is not |
| `test_signal_that_never_matches` | -H/--require-handler is out of scope (§3); matching on signal handlers belongs to the utilities that send signals, which pgrep is not |
| `test_lone_require_handler_is_allowed` | -H/--require-handler is out of scope (§3); matching on signal handlers belongs to the utilities that send signals, which pgrep is not |
| `test_nonexisting_cgroup` | --cgroup is out of scope (§3) |
| `test_cgroup` | --cgroup is out of scope (§3) |
| `test_threads` | -w/--lightweight (threads instead of processes) is out of scope (§3) |
| `test_pidfile_match` | -F/--pidfile and -L/--logpidfile are out of scope (§3) |
| `test_pidfile_no_match` | -F/--pidfile and -L/--logpidfile are out of scope (§3) |
| `test_pidfile_invert` | -F/--pidfile and -L/--logpidfile are out of scope (§3) |
| `test_pidfile_invalid_content` | -F/--pidfile and -L/--logpidfile are out of scope (§3) |
| `test_pidfile_nonexistent_file` | -F/--pidfile and -L/--logpidfile are out of scope (§3) |
| `test_pidfile_not_locked` | -F/--pidfile and -L/--logpidfile are out of scope (§3) |
| `test_pidfile_flock_locked` | -F/--pidfile and -L/--logpidfile are out of scope (§3) |
| `test_pidfile_fcntl_locked` | -F/--pidfile and -L/--logpidfile are out of scope (§3) |
| `test_ignore_ancestors` | -A/--ignore-ancestors is out of scope (§3) |
| `test_env_nonexistent` | --env is not an option of the reference (procps-ng 4.0.4's pgrep has none); it is refused as an unknown option, so there is nothing to compare |
| `test_env_nonmatching_value` | --env is not an option of the reference (procps-ng 4.0.4's pgrep has none); it is refused as an unknown option, so there is nothing to compare |
| `test_env_key_match` | --env is not an option of the reference (procps-ng 4.0.4's pgrep has none); it is refused as an unknown option, so there is nothing to compare |
| `test_env_key_value_match` | --env is not an option of the reference (procps-ng 4.0.4's pgrep has none); it is refused as an unknown option, so there is nothing to compare |
| `test_env_multiple_filters` | --env is not an option of the reference (procps-ng 4.0.4's pgrep has none); it is refused as an unknown option, so there is nothing to compare |
| `test_pool_workqueue_release` | asserts that a kernel worker thread named `pool_workqueue_release` exists, which depends on the kernel; the same rendering — a kernel thread with an empty command line — is covered by the ported `test_list_full_process_with_empty_cmdline` and by the fixture case `pgrep-jsonl-list-full` |

## Upstream bugs found

- The long-pattern warning (`find_matching_pids`, `process_matcher.rs:157-176`). Upstream decides from
  `settings.regex` — the pattern after `-i` lowercasing and `-x`'s `^…$` wrapping, which it strips
  back off with `trim_matches` — and not from the pattern text as the user wrote it. Two visible
  consequences: a pattern longer than 15 bytes that contains `[` or `|` warns there and does not
  warn with procps (whose `is_long_match`, pgrep.c:647-659, keeps quiet about anything that may be
  a regex); and `trim_matches('^')` also removes a pattern's own leading `^`, so
  `^123456789012345` (16 bytes) stops being "long" there. Procdiff cases `long-bracket-pattern`
  and `long-caret-pattern` show gvnix following procps. Not carried: this applet follows the
  reference.
