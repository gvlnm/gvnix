# `chmod` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/chmod` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69`
(tag 0.12.0; `vendor/uutils-coreutils/src/uu/chmod`, its tests in
`vendor/uutils-coreutils/tests/by-util/test_chmod.rs`).

Reference: GNU coreutils 9.4 — the pinned container (`cargo xtask gnu-run chmod -- …`,
`cargo xtask gnu-diff chmod`, `cargo xtask golden chmod --record-from-gnu`) and the
unpacked sources, which are quoted by file and line throughout:
`src/chmod.c` (571 lines), `lib/modechange.c`, `lib/root-dev-ino.h`,
`lib/stat-macros.h`. Every quoted line was read in that tree.

Commands used: `cargo xtask upstream chmod --tests` (63 upstream test functions),
`cargo xtask uutils-tests chmod` (63 upstream tests, 42 ported, 25 rows in the exclusion
table below, 0 unaccounted — of those 25 rows 21 are not ported at all and 4 are ported
with a subset of their rows, so 42 + 21 = 63),
`cargo xtask gnu-diff chmod` (208 cases, all identical), `cargo xtask golden chmod` (text
37, errors 17, structured 21, pipeline 10, edge 82 — 16 written here plus the rows xtask
generates for that suite).

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `mod options` (argument ids) | `src/uu/chmod/src/chmod.rs:61-71` | **verbatim** | Same ids, so `command()`/`parse()` read as upstream's. `MODE`/`FILE` are replaced by one `operands` positional (see `command()`); `HELP`/`VERSION` are ours (upstream takes them from clap). |
| `command()` | `uu_app()` (`chmod.rs:207-283`) | **reused with the I/O adapted** (08 §1.1 approach 3) | Kept: every option id, short and long spelling, `--quiet` with the visible alias `silent`, the help texts, `args_override_self(true)`, `infer_long_args(true)`, `--reference`'s `value_parser(OsString)`. Changed: GNU's `long_options` order (`chmod.c:100-111`) instead of upstream's, because the core prints glibc's ambiguity list in declaration order (04 §2) — measured, `--r` → `possibilities: '--recursive' '--reference'`, `--v` → `'--verbose' '--version'`; GNU's wording for `--reference` (two sentences, `chmod.c:470-472`); `disable_help_flag/disable_version_flag` plus `--help`/`--version` as `ArgAction::Help/Version` (GNU's optstring has no `h`/`V` — measured `invalid option -- 'h'`); `.version(META.version)` (clap debug-asserts it); GNU's usage line and its `Each MODE is of the form …` after-help (`chmod.c:453-478`). Removed: `uucore::perms::common_args()`, which brings `-H`, `-L`, `-P`, `--dereference` and `--no-dereference` — GNU's `chmod` has none of them, so they are absent, not refused (card §3: every GNU option is in scope). Added: the mode characters of GNU's optstring as hidden short options with `num_args(0..=1).require_equals(true)`, so the core's glibc model accepts `chmod -w f` and `chmod -w,-r f` and rejects `chmod -Z f` with glibc's message. |
| `uumain`'s option part → `parse()` | `chmod.rs:141-199` | **adapted** | Same flags and values, and the same split of the mode from the operands; upstream runs clap itself after rewriting the argument list, while the core runs clap here (04 §2), so `parse()` reads the *raw* arguments (`ParseCtx::args`, api-0.3) for what glibc decided and the `ArgMatches` for the values. `-c`/`-v` and `--preserve-root`/`--no-preserve-root` write one variable each, last option wins (`chmod.c:417-437`, measured: `-v -c` reports like `-c`). The `missing operand` / `missing operand after ‘x’` / `invalid mode: ‘x’` / `cannot combine mode and --reference options` messages and their exit code 1 with the Try line are GNU's (`chmod.c:516-553`). |
| `extract_negative_modes` | `chmod.rs:74-131` | **reused with the logic extended** (`src/upstream/chmod.rs`) | Kept its shape: walk the arguments, stop at `--`, collect every `-`-headed argument that starts with a mode letter, join with `,`. Changed, each measured: the letter set is GNU's whole `r w x X s t u g o a , + = 0…7` (upstream's predicate at `chmod.rs:78-87` omits `a`, `,`, `+`, `=`, so it reads `chmod -a+w f` as an unknown option where glibc makes `-a+w` the mode); a cluster is read left to right up to the first optional-value option, so the flag letters before it still count (`-vc755` sets changes *and* is the mode); a long option's separately-written value is skipped (`--reference -w f` makes `-w` RFILE, measured `failed to get attributes of ‘-w’`, where upstream takes it as a mode); no pseudo `w` operand is inserted (the core needs none); it also reports the last `-c`/`-v` and the last `--[no-]preserve-root`. |
| `display_permissions_unix` | `src/uucore/src/lib/features/fs.rs:573-617` | **verbatim** (bytes instead of `String`) | The nine permission characters GNU's `strmode` writes (`chmod.c:163-168`), `s`/`S`/`t`/`T` for an unusual bit. Pure code; only the output type changes because the applet writes bytes (04 §7). |
| `Chmoder::chmod` / `walk_dir_with_context` / `safe_traverse_dir` → `run::Walker` | `chmod.rs:381-455`, `588-720` | **fresh** (the walk follows GNU's `fts`) | Upstream opens the file list by testing `path.try_exists()`, then walks with its own recursion; the reference walks with `fts` opened with `FTS_COMFOLLOW \| FTS_PHYSICAL \| FTS_DEFER_STAT` (`chmod.c:571-573`), and the difference is observable: an operand that is a symbolic link is *followed* and reported under the operand's own name (`mode of 'ld' changed …`), a link met inside the tree is left alone with its `neither symbolic link … nor referent has been changed` line (`chmod.c:281-315`), the entries come in the order the file system returns them, and a directory that cannot be read produces `cannot read directory` *after* the directory itself was changed (`chmod.c:245-249`). Upstream prints its own strings for those cases (see "Upstream bugs found"). The walk keeps the handle of each level (`AuthFs::open_dir`, api-0.53) except for the listing itself — see "Notes on the walk". |
| `Chmoder::calculate_new_mode` | `chmod.rs:300-355` | **fresh, using the core's `parse_gnu_mode`** | Upstream splits the mode on `,` and calls `uucore::mode::parse_numeric`/`parse_symbolic` per clause, with `mode::get_umask()` for the process umask. The core's `parse_gnu_mode(spec, st_mode, umask)` *is* gnulib's `mode_compile` + `mode_adjust` (docs/04 §4), which takes the whole comma-separated specification at once and needs the file's own `st_mode` with its type bits for `X` and for the directory setuid/setgid rule (card §7.3); splitting first would apply the umask and the `omit_change` rule clause by clause against a changing base. |
| `Chmoder::report_permission_change`, `change_file`, `print_neither_changed` → `run::Walker::{change,report}` + `src/text.rs` | `chmod.rs:356-395`, `723-780` | **adapted** | Same five messages and the same choice between them, from the same conditions (`chmod.c:151-199`, `317-353`); written as rows rendered by the applet's `TextFormatter` (04 §9) instead of `println!`, with the row's four fields carrying GNU's `change_status` (documented in `src/schema.rs`). Upstream's conditions differ: it reports "changed" from the mode it asked for and never re-stats, and its `change_file` skips the `chmod` call when the bits are equal — the reference always calls it and then re-reads the mode when the requested one has unusual bits (`mode_changed`, `chmod.c:120-145`). |
| `ChmodError` variants | `chmod.rs:34-58` | **not used; fresh error records** | Upstream's strings come from its own i18n (`locales/en-US.ftl`) and differ from the reference: `cannot stat attributes of X` for what GNU calls `cannot access X: <errno>` or `cannot read directory X: <errno>`; `it is dangerous to operate recursively on X (same as '/')` for every spelling including a bare `/`; `failed to change mode of X from 0000 (…) to 1500 (…)` as the `-v` line of a dangling link, which GNU prints as `'X' could not be accessed`. Every one is measured; the records are built with `ErrRecord::new(…).path(p).io(&e)` so the errno and code are carried (04 §8). |
| `Chmoder::is_root` / `path_is_root_dir` | `chmod.rs:459-461`, uucore | **fresh, two lines** | `FileMeta::identity()` (dev, ino) against `/`'s, exactly `ROOT_DEV_INO_CHECK` (`lib/root-dev-ino.h:30-31`); uucore's `FileInformation` is not available (04 §1). |
| `Chmoder::locate_clause`, `uucore::diagnostics` | `chmod.rs:368-395`, `150-152` | **not used** | The terminal diagnostic with a source snippet and a caret column, behind upstream's `feat_diagnostics` feature. The reference prints one line and no caret (`chmod: invalid mode: ‘g+rw?x’`, measured); gvnix has no caret report, so there is nothing to place. |
| `TraverseSymlinks`, `configure_symlink_and_recursion` | `uucore/src/lib/features/perms.rs` | **not used** | They exist for `chown`'s `-H/-L/-P`, which `chmod` does not have. |
| `uumain`'s `fmode` for `--reference` | `chmod.rs:153-158` | **adapted** | Same idea — `stat` RFILE once, and use its bits for every file — but as `mode_create_from_ref` does it (`lib/modechange.c:316-323`: `make_node_op_equals(st_mode, CHMOD_MODE_BITS)`), and with the reference's error (`failed to get attributes of ‘x’: <errno>`, one line, no Try, exit 1, `chmod.c:540-544`). Upstream reports `CannotStat` from `ChmodError`. |

## Notes on the walk

* Listing, statting and changing are all done through the directory's handle
  (`DirHandle::entries`, `metadata_at`, `set_mode_at` — the last two from api-0.53/api-0.55).
  Nothing below an entered directory is ever named by path, so a directory renamed and replaced
  by a symbolic link while the walk runs cannot move a later `chmod` out of the tree: the
  review's `chmod-review/race.sh` measured 8,362 of a victim's 20,000 files set to 777 by the
  path route, where GNU set none (PR.md "Review round 1" has the same race at this tip: 0 in
  every run). It also matches the reference for a directory that may be read but not searched
  (`chmod -R o=r d` → `cannot access 'd/no-x/y': Permission denied`; golden
  `chmod-err-permission`, recorded from the reference), because `entries()` reads the held
  descriptor and only the entries' stats need the search bit — CONTRACT_REQUEST.md 3's answer.
  A directory the run has just blinded to 000 fails at the *open*, for the reference exactly as
  for us (`chmod-err-blinded-directory`, now recorded from it). Only an operand is reached by
  path, because `FTS_COMFOLLOW` follows a link given on the command line.
* The walk is recursive in the tree's depth, one frame per level, holding one directory
  handle and one listing. `test_chmod_hyper_recursive_directory_tree_does_not_fail`
  (400 levels) and the edge case `chmod-edge-deep-400` both pass; 05 §G9's fuzz runs
  never build a deeper tree than the file system allows.

## Excluded upstream tests

`cargo xtask uutils-tests chmod` counts these; 42 of the 63 upstream tests are ported in
`tests/uutils.rs` under their upstream names. Four of them (`test_chmod_dangling_symlink_recursive_combos`,
`test_chmod_traverse_symlink_combo`, `test_chmod_recursive_symlink_to_directory_command_line`,
`test_chmod_recursive_symlink_during_traversal`) keep only their rows for in-scope
arguments; the dropped rows are listed here as the reason of the option they need.

| Test | Reason |
|---|---|
| `test_chmod_umask_expected` | Asserts that `uucore::mode::get_umask()` equals the system umask: a unit test of a uucore function. `uucore` is a forbidden dependency (04 §1); the applet reads the umask from `RunCtx::sys().umask()` (04 §4), and its effect is pinned by `test_chmod_error_permissions`, `test_umask_conflict_reported_only_for_option_like_mode` (both set a umask for the run) and the gnu-diff rows for `+x`, `-w` and `=rwx`. |
| `test_chmod_dereference_symlink` | `--dereference` is not a GNU chmod option (`chmod.c:100-111` lists every long option it has), so it is not in scope; the equivalent behaviour (the operand's link is followed) is ported in `test_chmod_recursive_symlink_to_directory_command_line`. |
| `test_chmod_no_dereference_symlink` | `--no-dereference`, same reason. |
| `test_chmod_symlink_to_dangling_target_dereference` | `--dereference`, same. |
| `test_chmod_symlink_target_no_dereference` | `--no-dereference`, same. |
| `test_chmod_symlink_recursive_final_traversal_flag` | `-H`, `-L`, `-P`, same. |
| `test_chmod_symlink_to_dangling_recursive_no_traverse` | `-P`, same. |
| `test_chmod_dangling_symlink_recursive_combos` | **ported with its `-R` row only**: the `-H` and `-L` rows need options GNU does not have. |
| `test_chmod_traverse_symlink_combo` | **ported with its `-R` row only**: `-H`, `-L`, `-P` rows dropped, same reason. |
| `test_chmod_recursive_symlink_to_directory_command_line` | **ported with its `-R` row only**: `-H`, `-L`, `-P` rows dropped, same reason. |
| `test_chmod_recursive_symlink_during_traversal` | **ported with its `-R` row only**: `-H`, `-L`, `-P` rows dropped, same reason. |
| `test_chmod_recursive_symlink_combinations` | `-R -L`: with `-L` every link is followed, which GNU's `chmod` never does (`FTS_PHYSICAL`, `chmod.c:572`). The in-scope half — a link inside the tree is left alone — is ported in `test_chmod_recursive_symlink_during_traversal`. |
| `test_chmod_symlink_cycles` | `-vRL`: cycle detection only matters when links are followed, and `chmod` has no `-L`. The no-follow case is `test_chmod_recursive_symlink_during_traversal`, and the golden `chmod-edge-loop` walks a directory containing `.` and `..` links. |
| `test_chmod_symlink_two_links_same_dir` | `-vRL`, same. |
| `test_chmod_preserve_root_symlink_during_recursion` | `-R -L --preserve-root`: needs `-L`. The in-scope part of the failsafe is ported in `test_chmod_preserve_root` and `test_chmod_preserve_root_with_paths_that_resolve_to_root`. |
| `test_chmod_colored_output` | Upstream's own feature: colourised `--help` and clap's localized error text (`error:`/`erreur:` in colour). `--help` text is gvnix's (NOTES.md "Known differences"), and `--version` prints gvnix's banner; the options themselves are pinned by the `--help`/`--version` rows of `src/args.rs::help_lists_every_option` and by glibc's option checks in `errors` (`chmod-err-usage-option`, `chmod-err-usage-ambiguous`). |
| `test_snippet_points_at_the_bad_operator` | Upstream-only: its `feat_diagnostics` caret report (`test_chmod.rs:1723`), which the reference does not produce. What we print is `chmod: invalid mode: ‘g+rw?x’` (measured) — pinned by `test_gnu_invalid_mode`, the golden `chmod-invalid`, and `args::tests::bad_modes_are_gnus_invalid_mode`. |
| `test_snippet_points_into_the_second_clause` | Same (caret column). |
| `test_snippet_marks_a_clause_with_no_operator` | Same. |
| `test_snippet_marks_a_non_octal_mode` | Same. |
| `test_snippet_points_into_a_negative_mode` | Same. |
| `test_snippet_points_into_the_right_negative_mode` | Same. |
| `test_snippet_points_at_the_mode_not_a_file_with_the_same_name` | Same. That a mode and a file may have the same name *is* ported: `test_gnu_special_filenames` and the golden `chmod-edge-mode-like-names`. |
| `test_plain_message_when_stderr_is_a_pipe` | Same feature: it checks that the caret report disappears when stderr is a pipe. Piped stderr with the one-line message is what every golden case and every gnu-diff row checks (both runners pipe it). |
| `test_quiet_stays_quiet` | Same feature, and its expectation is not the reference's: with `-f` the reference still prints `invalid mode: ‘…’` and the Try line (measured: `cargo xtask gnu-run chmod -- -f 999 f`). `-f` behaviour that *is* ported: `test_chmod_non_existing_file_silent`, the golden `chmod-dangling-silent` and `chmod-err-silent`. |

## Upstream bugs found

Differences between upstream's `chmod` and the pinned GNU 9.4 that we do not copy. Each
was measured with `cargo xtask gnu-run chmod -- …`; the ported tests carry the
reference's expectation with an `// gvnix:` marker.

1. **A mode above `0o7777` gets its own message.** Upstream:
   `chmod: mode is too large (10777 > 7777)`. The reference: `chmod: invalid mode:
   ‘10777’` plus the Try line, exit 1 (`mode_compile` returns null, then
   `chmod.c:549-552`). Ported as `test_chmod_permissions_too_large`.
2. **A dangling symbolic link asked for by name prints a mode it never had.**
   Upstream's `-v` line is `failed to change mode of 'X' from 0000 (---------) to
   1500 (r-x-----T)` (`locales/en-US.ftl:chmod-verbose-failed-dangling`, with the two
   values hard-coded). The reference's `fts` gives the entry `FTS_SLNONE`, diagnoses
   `cannot operate on dangling symlink 'X'`, and its `-v` line is the `CH_NO_STAT` one,
   `'X' could not be accessed` (`chmod.c:247-249`, `170-173`). Ported in
   `test_chmod_symlink_non_existing_file` and `test_chmod_file_symlink_after_non_existing_file`.
3. **A directory the walk cannot read is reported as `cannot access`.** Upstream's
   `test_chmod_recursive_correct_exit_code` expects `chmod: cannot access 'a': Permission
   denied`. The reference says `cannot read directory 'a': Permission denied` — its
   `FTS_DNR` case (`chmod.c:245-249`), which is a different message from `FTS_NS` — and
   with `-v` adds `'a' could not be accessed`. The distinction matters when the *entries*
   are the problem: with a `0600` directory the reference lists them and names
   `d/no-x/y`, while upstream names `d/no-x` (its `safe_traversal` stats the entry
   before reading). Ported in `test_chmod_recursive_correct_exit_code`,
   `test_chmod_recursive`, `test_permission_denied`.
4. **`--preserve-root` says "(same as '/')" for a plain `/` too.** Upstream's
   `ChmodError::PreserveRoot` and `PreserveRootSameAs` split the two wordings, and its
   test asserts the `(same as '/')` form for `//`. The reference's macro compares the
   *spelling*: only a name equal to `/` is printed plain, everything else gets the
   suffix (`lib/root-dev-ino.h:33-45`). We follow the reference; the bare-`/` wording is
   pinned by `test_chmod_preserve_root` and the golden `chmod-preserve-root`.
5. **`-f` hides the mode-compile error.** Upstream returns `ExitCode::new(1)` with no
   message for a bad mode under `--quiet` (`calculate_new_mode`, `chmod.rs:330-332`).
   The reference compiles the mode before parsing any file and prints the message
   whatever `-f` says (`chmod.c:546-553`). Pinned by the golden `chmod-invalid` and by
   the gnu-diff rows for `999`, `""`, `17777`.
6. **An option-shaped mode hides the flags in its own cluster.** Upstream's
   `extract_negative_modes` treats the whole argument as the mode and never looks at the
   letters before the mode letter, so `chmod -vc755 f` gives it no `-c`/`-v`. glibc
   processes `-v` and `-c` and only then the `7` (`chmod.c:395-451`). Measured with
   `chmod -vc755 f`: the reference reports the mode error and *is* quiet/changes-only
   about it; our `extract_negative_modes` records both. Covered by
   `upstream::chmod::tests::the_last_of_a_repeated_setting_wins`.
