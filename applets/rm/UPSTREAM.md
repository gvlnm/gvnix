# `rm` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/rm` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69`
(tag 0.12.0; `vendor/uutils-coreutils/src/uu/rm`). Reference: GNU coreutils 9.4
(`gvnix-gnu-ref`, and the unpacked `coreutils-9.4.tar.xz` sources cited below —
`src/rm.c`, `src/remove.c`, `src/remove.h`, `src/system.h`, `lib/fts.c`,
`lib/root-dev-ino.h`, `lib/dir-status.c`'s `directory_status` inline in `src/system.h`).

Commands used: `cargo xtask upstream rm --tests`, `cargo xtask uutils-tests rm`
(67 ported, 13 excluded below), `cargo xtask gnu-diff rm`, `cargo xtask golden rm
--record-from-gnu …` for every case of the `text`, `errors` suites, and a large number of
`cargo xtask gnu-run rm -- …` measurements (each claim of the form "measured" below is one
of those).

## Why the walk is GNU's, not upstream's

`rm`'s observable behaviour *is* its traversal: which name is reported, in which order,
which errno, and which parent is silently left alone after a child failed. GNU builds that
out of `fts` (`src/remove.c:604-648`, `lib/fts.c`) — `FTS_CWDFD | FTS_NOSTAT |
FTS_PHYSICAL`, plus `FTS_XDEV` for `--one-file-system` — and upstream reimplements it in
`src/uu/rm/src/rm.rs` (`remove`, `handle_dir`, `remove_dir_recursive`) plus a second
implementation in `src/uu/rm/src/platform/unix.rs` (`safe_remove_dir_recursive`, over
`openat`/`unlinkat`/`fstatat` directory descriptors). The two differ from the reference in
the places listed under "Upstream bugs found", and the second one needs system calls the
contract does not offer (`AuthFs` takes paths, not descriptors: 04 §4).

So `src/run.rs` follows `src/remove.c` step by step and keeps upstream's *names* for the
parts that are upstream's. Everything that is pure is copied verbatim into
`src/upstream/rm.rs`.

Since api-0.53 the contract does offer the descriptor-relative calls (`AuthFs::open_dir`,
`DirHandle::{entries, metadata_at, open_dir_at, remove_at}`), which is what
`src/run.rs::walk_tree` uses now: one open directory per level, names resolved through it,
never spelled out as a path. That is both the depth (`PATH_MAX`) and the redirection
property the reference gets from `fts`' `FTS_CWDFD`.

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `options` (`OPT_*` ids) | `src/uu/rm/src/rm.rs:221-234` | **verbatim** | Same ids in `args.rs` (`mod options`), so `command()`/`parse()` read as upstream's. Added `HELP`/`VERSION` (upstream gets them from clap) and `PRESERVE_ROOT_BARE` (see the `--preserve-root` row). |
| `command()` | `uu_app` (`src/uu/rm/src/rm.rs:367-484`) | **reused with the option list adapted** (08 §1.1 approach 3) | Kept: every option id, the short/long spellings including `-R` as a visible alias, `infer_long_args(true)`, `args_override_self(true)`, `num_args(1..)` on the `files` positional, `--interactive`'s and `--preserve-root`'s optional attached values (`num_args(0..=1).require_equals(true)`). Changed: GNU's help wording (`usage()`, `src/rm.c:126-176`) instead of `translate!` (no uucore), GNU's `long_opts` order (`src/rm.c:63-79`) because the core prints glibc's ambiguity list in declaration order (04 §2), `disable_help_flag/disable_version_flag` + `--help`/`--version` as `ArgAction::Help/Version` (GNU's optstring is `"dfirvIR"`, so `-h` is an invalid option — measured), `.version(META.version)` (clap debug-asserts it), and **no `.required(true)` on the operands**: GNU has its own `missing operand` (`src/rm.c:321-327`), which `parse()` produces and the `-f` variant of it does not exist there at all. Dropped: `-g/--progress` and the hidden `---presume-input-tty` — neither is an option of the reference (`rm --help` of 9.4 lists no `-g`), and an option we refuse must not appear in `--help` (G11). |
| `--preserve-root[=all]` value | `uu_app`'s `OPT_PRESERVE_ROOT` | **adapted** | Upstream restricts the value with `value_parser(["all"])`, so clap answers its own text; the reference answers `unrecognized --preserve-root argument: 'bogus'` with exit 1 and no Try line (`src/rm.c:272-274`, measured). The value is therefore taken as a plain string and checked in `parse()`. `default_missing_value(PRESERVE_ROOT_BARE)` (a NUL, which no argv can carry) keeps `--preserve-root` distinguishable from `--preserve-root=`, which the reference rejects as an empty value (measured). |
| `--no-preserve-root` abbreviation check | `uumain` (`src/uu/rm/src/rm.rs:287-290`) | **adapted** | Same test on the arguments as given (`ParseCtx::args`, api-0.3), but keyed to the *option occurrence*: upstream tests the resulting `preserve_root` value, so `rm --no-preserve-root --preserve-root x` would answer "you may not abbreviate" for a spelled-out option. `parse()` also orders the option errors by their position, as `getopt_long` reaches them (see "Usage errors come in option order"). |
| `parse()` | `uumain` (the option part) | **adapted** | Same flags and values. `-i`, `-I` and `--interactive[=WHEN]` are the option loop of `src/rm.c:235-286` transcribed: the four are walked in command-line order (the index clap records per occurrence), and each writes `interactive`, `ignore_missing_files` and `prompt_once` as the C does \u2014 so the last one wins, and `--interactive=never` is the one that leaves `ignore_missing_files` alone. A bad WHEN is gnulib's own error (`argmatch`, `lib/argmatch.c:79-119`, and `argmatch_invalid`/`argmatch_valid` at `:141-177`), copied here as `argmatch`/`argmatch_error` in the shape `applets/ls/src/args.rs` already has for its `XARGMATCH` options. `missing operand` is produced here against `ignore_missing_files`, not against `-f` (`src/rm.c:328-337`). |
| `Options` struct | `src/uu/rm/src/rm.rs:170-202` | **not used as such** | Its fields live in `args::RmArgs` (the contract's typed arguments). `interactive` is carried as `Interactive` (the `rm_interactive` of `src/remove.h:23-30`) with `prompt_once` and `stdin_tty`, because those three are what `prompt()` reads; `progress` is not carried: it is not an option of the reference. |
| `path_is_current_or_parent_directory`, `is_separator` (`src/upstream/rm.rs`) | `src/uu/rm/src/rm.rs:960-988` | **verbatim** (import and byte access only) | Takes the path's bytes instead of a `&Path` (`OsStr::as_encoded_bytes`; `os_str_as_bytes` is a uucore helper) and uses `std::path::is_separator` instead of `MAIN_SEPARATOR` + `cfg!(windows)`, because 04 §6 keeps platform tests in `src/platform/` (`applets/mkdir/src/run.rs:470` does the same). |
| `clean_trailing_slashes` (`src/upstream/rm.rs`) | `src/uu/rm/src/rm.rs:1077-1108` | **verbatim, with one fix** | See "Upstream bugs found" 1: a path made only of separators (`///`) is left unchanged upstream, where `lib/fts.c:475-478` maps it to `/`. Returns the length to keep; the caller keeps its `Path`. |
| `is_root_path` (`src/upstream/rm.rs`) | `src/uu/rm/src/rm.rs:760-780` | **reused with the I/O adapted** | The name test stays (it is what `lib/fts.c:469-478` leaves behind); `uucore::fs::path_is_root_dir` (which `stat`s `.` itself) is replaced by comparing the `(dev, ino)` the caller took once from `/` — exactly GNU's `ROOT_DEV_INO_CHECK` (`src/remove.c:483-488`, `lib/root-dev-ino.h:30-31`). Upstream's `#[cfg(not(unix))]` canonicalize fallback is dropped: where `FileMeta::identity()` is `None`, `/` is not recognisable by identity either. |
| `remove`, `handle_dir`, `remove_dir`, `remove_file`, `excise`, `is_dir_empty` (`src/run.rs`: `run`, `walk_operand`, `walk_dir`, `walk_tree`, `try_remove`, `dir_status`) | `src/uu/rm/src/rm.rs:551-901`, `624-627` | **reused with the I/O adapted, and the order GNU's** | Kept upstream's split and names where they map one-to-one, and its messages (which are GNU's, from `locales/en-US.ftl`). Changed to GNU's order and detail where upstream differs: the trailing-slash trim happens before anything else (`lib/fts.c:469-478`); the "is it a directory" question is asked by `lstat`+`d_type` the way `fts` asks it (FTS_NOSTAT); the `EISDIR`/`ENOTEMPTY` answer is produced *before* the `.`/`..` and `/` checks (that is what makes `rm -d .` say `Directory not empty` and `rm -rd .` say `refusing…`, both measured); a directory whose listing failed is still attempted, with the *listing's* errno in the message (`src/remove.c:421-429`); `-f` ignores only `nonexistent_file_errno` (`src/remove.c:329-354`), not every error; the `--one-file-system` skip does not attempt the directory (upstream's fallback branch does); and `excise`'s `EROFS` re-stat (`src/remove.c:405-416`), which uutils does not have — a read-only file system answers `EROFS` for `unlinkat` of a name that is not there, and the re-stat is what makes `rm -f <missing>` silent there (measured with the corpus mounted `:ro`; NOTES.md). All I/O goes through `ctx.fs()` / `ctx.authorize_path()` (04 §4, §7), and every diagnostic is an error record with its errno and code (04 §8). |
| the recursive descent (`walk_tree`) | `remove_dir_recursive` (`rm.rs:657-758`) + `platform/unix.rs`'s `safe_remove_dir_recursive` | **fresh** (an explicit stack of `DirHandle`s) | Upstream's portable form recurses in Rust — its own `test_rm_recursive_very_deep_hierarchy` exists because that overflowed the stack at ~20 000 levels — and its non-recursive form walks with `openat`/`unlinkat`/`fstatat` on directory descriptors, which is what api-0.53 made reachable from an applet (`DirHandle`), so the walk is that shape now: one handle per level, `entries()` for the listing, `open_dir_at` for a subdirectory, `remove_at` for every entry. The stack holds the same state `fts` holds (the entries left, the parent's device, `fts_number`, the failed listing), and the *order* is `fts_read`'s, which is what the messages and the "only the first error per subtree" behaviour depend on. |
| `prompt_dir`, `prompt_file`, `prompt_descend`, `handle_writable_directory`, `InteractiveMode` | `src/uu/rm/src/rm.rs:134-160, 903-1005, 1027-1075, 1110` | **not used; `src/run.rs::prompt` is `src/remove.c:188-324` instead** | Upstream asks its own questions (`prompt_file`, `prompt_descend`, `prompt_dir`, `handle_writable_directory`) with its own conditions and its own wording from `locales/en-US.ftl`, and its `InteractiveMode` has no `SOMETIMES`/terminal case. `src/run.rs::prompt` is a line-by-line transcription of the reference: `write_protected_non_symlink` (`src/remove.c:95-160`, with `AuthFs::access(p, Write)` for `faccessat(…, W_OK, AT_EACCESS)`), the `RMI_ALWAYS || stdin_tty` condition (lines 212-221), the DT_LNK / DT_DIR cases (lines 244-261), `get_dir_status` (lines 167-173) with the `directory_status` of `src/system.h:302-327`, the five question texts (lines 273-319, with `c_file_type` from `lib/c-file-type.c:28-111` as `file_type`), `yesno()` as `ask` (`lib/yesno.c:31-63`: one line from the stage's stdin, yes = the first byte is `y`/`Y`, EOF = no), and `mark_ancestor_dirs`' `ent->fts_number` guard (line 206-207). The two calls in `rm_fts` (line 526 before descending, line 571 before excising) are `descend_prompt` and the prompt inside the removal paths, so the order of questions is the order of the walk. What is upstream's is the shape of the question set (a per-kind prompt helper) and nothing else. |
| `create_progress_bar`, `count_files`, `count_files_in_directory` | `src/uu/rm/src/rm.rs:488-549` | **not used** | `-g/--progress` is not an option of the reference and is not in spec card §2. |
| `report_verbose_write_error`, `VERBOSE_WRITE_FAILED` | `src/uu/rm/src/rm.rs:56-103` | **not used** | A process-global `AtomicBool` is forbidden (04 §7); the core owns the write error and reports it once, at the end of the stage (04 §4). |
| `handle_parse_error`, `diagnose_leading_hyphen` | `src/uu/rm/src/rm.rs:338-366` | **the second one adapted: `src/args.rs::usage_note`** | Usage errors are the core's (04 §2), so upstream's `handle_parse_error` is not used. Its advice line — `Try 'rm ./-foo' to remove the file '-foo'.` — is `diagnose_leading_hyphen` (`src/rm.c:101-122`), and api-0.53's `AppletImpl::usage_note(args, ctx)` (`crates/gvnix-applet-api/src/applet.rs:103`) is the hook for it: the same scan of the arguments in order, the same two quoting styles (`shell-escape` inside the suggested command, `quoteaf` for the name), placed between the error and the "Try" line as `registry.rs:178-186` composes it. The three `test_dash_hint_*` tests are ported; golden case `rm-leading-hyphen`, recorded from the reference. |
| verbose line (`text::RmText`) | `verbose_removed_file`, `verbose_removed_directory` (`rm.rs:69-89`) | **adapted** | Same text, same `quoteaf` quoting (`src/remove.c:396-401`), but no program-name prefix: GNU prints these with `printf`, not with `error`/`prog_fprintf` — recorded from the reference in golden `rm-v`. Written as rows rendered by the `TextFormatter` (04 §9), not `stdout!`. Upstream's `normalize_path` of the path is not used (see "Upstream bugs found" 2). |
| `show_removal_error`, `show_permission_denied_error`, `RmError` | `rm.rs:35-52, 105-121` | **adapted** | The messages are GNU's (`cannot remove %s`, `refusing to remove '.' or '..' directory: skipping %s`, `it is dangerous to operate recursively on '/'`, `use --no-preserve-root to override this failsafe`, `skipping %s, since it's on a different device`, `and --preserve-root=all is in effect`), built with the core's `quote_name(.., ShellEscapeAlways)` = `quoteaf`, and emitted as error records carrying `errno`/`code` (04 §8). Upstream's `CannotRemoveNoSuchFile`/`CannotRemoveIsDirectory`/`CannotRemovePermissionDenied` variants hard-code three strerror strings; we print the system's `error_text(e)` so the errno is never guessed. |
| `is_symlink_dir`, `is_readable_metadata`, `is_writable_metadata`, `is_readable` | `rm.rs:629-648, 1115-1123` | **not used** | They read the mode bits (`is_writable_metadata`) or `Metadata::is_readonly`, where the reference asks `faccessat` with the effective ids — that is `AuthFs::access(p, Access::Write)` (api-0.42, `crates/gvnix-applet-api/src/fs.rs:288`), which is what `write_protected` uses. On a link the answer is 0 before any permission is looked at, as `src/remove.c:104-105` does, so `rm`'s rule that a link is never write-protected needs none of them. |
| `platform/unix.rs` (`safe_remove_file`, `safe_remove_empty_dir`, `DirFd` handling) | 668 lines | **not used** | Its `openat`/`unlinkat`/`fstatat` walk is what `DirHandle` (api-0.53) now gives an applet, but `run.rs` follows `src/remove.c`/`lib/fts.c` order and messages, not upstream's; see the `walk_tree` row. |

## Usage errors come in option order

GNU reports argument problems as `getopt_long` reaches them (`src/rm.c:223-301`), so with
`-i --no-preserve x` the refusal is `-i` and with `--no-preserve -i x` it is the
abbreviation. `parse()` collects the candidates with the index clap recorded for each
occurrence and reports the earliest; `args::tests::option_errors_come_in_getopt_order`
pins it, and the golden cases `rm-err-*` cover the messages and exit code 1.

The one thing `getopt_long`'s `default:` case does before `usage (EXIT_FAILURE)` is
`diagnose_leading_hyphen (argc, argv)` (`src/rm.c:322-324`); that is
`AppletImpl::usage_note` (api-0.53). The note is a plain string the core appends to the
failure it is already printing, so the order of the three lines is the reference's —
option error, advice, "Try 'rm --help'" (golden `rm-leading-hyphen`, recorded).

## Excluded upstream tests

`xtask uutils-tests rm` counts 80 upstream test functions, because upstream declares
`test_symlink_dir` twice (`vendor/uutils-coreutils/tests/by-util/test_rm.rs:426-430 and
441-444`, one `#[cfg(not(windows))]` and one `#[cfg(windows)]` body under the same name) and
the count is per declaration. 66 distinct upstream names are ported in `tests/uutils.rs`
under their upstream names — the tool reports "67 ported" because those 66 cover 67 of the
80 declarations. (One of the 66 has no `test_` prefix upstream:
`no_preserve_root_may_not_be_abbreviated`, `test_rm.rs:1496`; it is ported under that name.)
Three of them are behind `#[cfg(windows)]`, which Linux CI does not run:
`test_directory_with_trailing_backslash`, `test_current_or_parent_dir_rm4_windows`,
`test_dot_protection_windows_edge_cases` — the `/`-separated forms of all three are ported
and do run, and the gate runs the other 63. The other 13:

| Test | Reason |
|---|---|
| `test_silently_accepts_presume_input_tty2` | `---presume-input-tty` is not an option we offer. It is GNU's hidden test hook (`src/rm.c:70-74`, "This is solely for testing. Do not document.") and upstream's; the card (\u00a73) says to refuse it, so it is not in our `--help` and `parse()` answers `unrecognized option`. Measured: the reference *accepts* it and sets `x.stdin_tty` \u2014 which is the one thing our `stdin_tty` path cannot otherwise be reached with in a harness that pipes stdin. The same behaviour is reached by the ported tests with a real answer on stdin, and by `run::tests::a_write_protected_file_is_asked_about_only_on_a_terminal`, which builds the `ParseCtx` with `stdin_tty: true` (api-0.53). |
| `test_prompt_write_protected_yes` | Needs `---presume-input-tty` (same reason). The behaviour it pins \u2014 the `remove write-protected regular empty file` question and what yes/no do with it \u2014 is ported in two other forms: `run::tests::a_write_protected_file_is_asked_about_only_on_a_terminal` (a `ParseCtx` with `stdin_tty: true`) and the golden cases `rm-i-write-protected`, `rm-i-empty-file` (a prompt of the same shape reached with `-i`). |
| `test_prompt_write_protected_no` | Same. |
| `test_symlink_to_readonly_no_prompt` | Same option. Ported as the last part of `run::tests::a_write_protected_file_is_asked_about_only_on_a_terminal`: a link to a read-only file is never asked about, because `write_protected_non_symlink` returns 0 for a link (`src/remove.c:104-105`). |
| `test_preserve_root_bind_mount_of_root` | Besides prompting (now in scope), it needs `unshare --user --map-root-user --mount` plus `mount --rbind /` in the CI sandbox, which the runner does not have (NOTES.md, cross-device measurements). The rule it exists for \u2014 the failsafe compares `(st_dev, st_ino)`, not the name \u2014 is pinned by the ported `test_preserve_root_symlink_to_root` and `test_preserve_root_nested_symlink_to_root`, and by `upstream::rm::tests::root_paths`. |
| `test_progress_flag_short` | `-g` is not an option of the reference (not in spec card \u00a72), and is not in our `--help` (G11). |
| `test_progress_flag_long` | Same: `--progress`. |
| `test_progress_with_recursive` | Same. |
| `test_progress_with_verbose` | Same. |
| `test_progress_no_output_on_error` | Same. |
| `test_verbose_write_error_does_not_panic_dir` | Upstream asserts that a *directory* is still removed after the failed write to a full stdout. For us the stage ends at `Flow::Stop` (04 §6: "stop all work and return `Ok(Status::OK)` promptly"), which is what the `rm-early-close` pipeline case requires; the difference from GNU is recorded in NOTES.md. The half that this test shares with `test_verbose_write_error_does_not_panic` (no panic, exit 1, the message) is ported and runs. |
| `test_verbose_write_error_reported_once` | Same reason (it also asserts the whole tree is gone). "Reported once" holds for us by construction: the core reports the stage's stdout write error once, at the end of the stage (04 §4). |
| `test_uchild_when_run_no_wait_with_a_blocking_command` | Not about the child machinery, which the harness has: it asserts that the `-v` line `removed 'a/empty'` is readable from a *pipe* while the process is still waiting at the next prompt, and gives exact byte counts at each step. The pinned reference does not do that: its stdout is block-buffered on a pipe, so mid-run the pipe holds only the prompts. Measured with `rm -riv a` under `script`-free shell timing \u2014 three seconds after two answers the file `out.txt` held 126 bytes, all of them `rm: descend into directory 'a'? rm: remove regular empty file 'a/empty'? rm: remove directory 'a'? `, and `removed 'a/empty'` appeared only after the process exited. We buffer like the reference (the core owns the write buffering), so this row would fail against GNU too. What the test is really after \u2014 that rm blocks at each prompt and asks the questions one at a time, not up front \u2014 is ported and runs as `test_descend_directory` and `test_prompts`, which feed the answers through a pipe one at a time. |

## Upstream bugs found

Differences between the pinned upstream and the pinned reference that the port fixes.
Each is marked `// gvnix: fix …` at the code or `// gvnix:` in the ported test, so Claude
can report it upstream.

1. **`clean_trailing_slashes` leaves `///` alone** (`src/uu/rm/src/rm.rs:1077-1108`).
   It looks for the first non-separator and keeps it; for a name made only of separators
   there is none, so `///` stays `///`. `lib/fts.c:469-478` trims from the end instead:
   `"don't change // to /, and do map /// to /"`. Measured: `rm -rv e///` reports
   `removed directory 'e/'`; upstream's code would print `e///`. Fixed in
   `src/upstream/rm.rs::trimmed_path_len` and pinned by
   `upstream::rm::tests::trailing_slashes_collapse_to_one` and the golden case
   `rm-trailing-slashes-many`.
2. **The `-v` line prints a normalized path** (`verbose_removed_file`,
   `src/uu/rm/src/rm.rs:69-89`, via `uucore::fs::normalize_path`). GNU prints
   `ent->fts_path` (`src/remove.c:396-401`) — the argument as the user wrote it, with the
   trailing-slash trim of `fts_open` and nothing else. Measured: `rm -rv d/` reports
   `removed directory 'd/'`; `rm -rv ./d` reports `removed './d/f'`. Upstream answers
   `removed directory 'd'` and `removed 'd/f'`. Pinned by the ported `test_verbose_slash`
   (marked) and by the golden cases `rm-trailing-slash`, `rm-trailing-slashes-many`,
   `rm-path-as-given`.
3. **`rm -d` on a directory that cannot be listed reports `Directory not empty`**
   (`test_inaccessible_dir_nonempty`). The reference could not read the directory either,
   and its message carries the *listing's* errno (`src/remove.c:421-429`): measured
   `rm: cannot remove 'dir': Permission denied` after `chmod 333 dir; touch dir/f`.
   Upstream's own `test_unreadable_and_nonempty_dir` expects that answer for the `-r`
   form; the `-d` form disagrees with it. Ported with the measured expectation.
4. **`--preserve-root=bogus` gets clap's message** (`uu_app`'s `value_parser(["all"])`,
   `src/uu/rm/src/rm.rs:434-444`). The reference: `unrecognized --preserve-root argument:
   'bogus'`, exit 1, no Try line (`src/rm.c:272-274`). Ported with the measured text
   (`test_preserve_root_rejects_unknown_value`, marked) and recorded as the golden case
   `rm-err-preserve-root-value`.
5. **`---presume-input-tty` and `-g/--progress` are offered** (`uu_app`): neither is in
   the reference's option list (`src/rm.c:63-79` has `-presume-input-tty` as a hidden
   test hook and no `progress` at all; `rm --help` of 9.4 lists no `-g`). Not offered by
   us, so the option-related tests above are excluded.
6. **Upstream's `-v` lines reach a pipe one line at a time; the reference's do not.**
   Upstream prints them with `println!` (`verbose_removed_file`,
   `src/uu/rm/src/rm.rs:69-89`), and Rust's stdout is line-buffered, so a `-v` line is
   visible in a pipe the moment it is printed. The reference's `printf`
   (`src/remove.c:396-401`) goes through C stdio, which block-buffers a pipe: measured,
   three seconds into `rm -riv a` with two answers given, the pipe held only the 126 bytes
   of the three prompts and `removed 'a/empty'` appeared at exit. We write the `-v` rows
   through the core's buffered output (04 §4), which is the reference's behaviour; this is
   what makes `test_uchild_when_run_no_wait_with_a_blocking_command` unportable.
