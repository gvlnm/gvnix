# `mv` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/mv` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69`
(tag 0.12.0; `vendor/uutils-coreutils/src/uu/mv`: `mv.rs` 1571 lines, `hardlink.rs`
327, `error.rs`, `main.rs`). Reference: GNU coreutils 9.4 (the `gvnix-gnu-ref` image,
and the unpacked `coreutils-9.4.tar.xz` sources cited below — `src/mv.c`,
`src/copy.c`, `lib/copyparent-fault.c`, `lib/filenamecat-lgpl.c`,
`lib/basename-lgpl.c`, `lib/savedir.c`, `src/remove.c`, `lib/targetdir.c`,
`lib/xstrdupcat.c`).

Commands used: `cargo xtask upstream mv --tests`, `cargo xtask uutils-tests mv`
(140 upstream tests: 90 of them present in `tests/uutils.rs` — 88 run, 2 are
`#[ignore]`d for the missing `mknod`, listed below; the other 50 are listed as
excluded with their reasons), `cargo xtask gnu-diff mv`
(177 rows, all identical), `cargo xtask golden mv --record-from-gnu …`, and
`cargo xtask gnu-run mv -- …` for every behaviour quoted below.

The card's scope is GNU's: options are GNU's (`mv.c:63-81`) and the observable
behaviour is GNU's (`mv.c`, `copy.c`). uutils' `mv` diverges from 9.4 in the
diagnostics (it uses clap's and its own strings), in the `-v` text of a copied
directory, and in a few cross-device details, so most of the run side is fresh code
that follows GNU. Where upstream's structure *is* the same shape as GNU's, it was
used as the starting point and the differences are marked `// gvnix:` in the code and
listed below. There is no `src/upstream/` for this applet: the only code that is
pure in upstream — `hardlink.rs`, `get_dir_size`, the `Options`/`OverwriteMode`
types — is either tied to `std::fs`/uucore error types (approach 2 cannot keep it
running) or describes behaviour the card puts out of scope. That is recorded per item
below, as 08 §1.1 requires.

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `args::options::*` (option ids) | `mv.rs:70` (`Options`), `uu_app`'s `Arg::new(…)` names | **verbatim** | Upstream's ids (`backup`, `force`, `interactive`, `no-clobber`, `no-target-directory`, `strip-trailing-slashes`, `suffix`, `target-directory`, `update`, `verbose`, `files`) are GNU's long names; `command()` and `parse()` read as upstream's. `HELP`/`VERSION` were added (upstream gets those from uucore). |
| `args::command()` | `mv.rs:233-348` (`uu_app`) | **reused with the I/O adapted** (08 §1.1 approach 3) | Kept: every option name, short and long spelling, help text (upstream's strings are GNU 9.4's English text), `allow_hyphen_values` on `-t`/`-S`, `infer_long_args(true)`, the `files` positional with `num_args(1..)`, and the out-of-scope options present so `--help` lists them (08 §2). Changed: GNU's `long_options` order (`mv.c:63-81`) instead of upstream's, because the core's glibc-style ambiguity messages list the possibilities in that order (pinned by the golden case `mv-err-usage-ambiguous`); `-Z` and `--context` are one `Arg` (GNU's table has one entry for both, `mv.c:65`); `--backup=CONTROL` and `--update=UPDATE` as `require_equals + default_missing_value` (GNU's `optional_argument`), the same shape upstream uses for `--backup`; `.args_override_self(true)` and no `.required()` on the positional (see "Upstream bugs found" 1); `disable_help_flag/disable_version_flag` with `--help`/`--version` as actions, because GNU's optstring `"bfint:uvS:TZ"` has no `-h`/`-V` (measured: `mv -h` is an invalid option); `.version(META.version)` because clap debug-asserts it; `--exchange` kept with a help text that says it is not a GNU option (card §3). |
| `args::events`, `args::parse` | `uumain` + clap's `get_matches` | **fresh** | GNU's option handling is a `getopt_long` loop whose *order* is observable, and clap's matches are not ordered: the last of `-f`/`-n`/`--update=all`/`--update=none` wins only in argument order (`mv.c:395-409`), a second `-t` is diagnosed while the options are read (`mv.c:370-376`, golden `mv-err-multiple-targets`), `-t` with `-T` is diagnosed by GNU's own text (`mv.c:377-385`, golden `mv-err-t-and-T`), `--update=PARAMETER` is matched by `xargmatch` with GNU's "ambiguous" wording (`mv.c:400-409`), and an unknown or missing-value option, a missing operand, and `-h` are one line plus `Try 'mv --help' …` with exit 1. All of that is the glibc walk reimplemented over the raw `argv` with the core's `OptTable` (`crates/gvnix-applet-api/src/getopt.rs`), not a clap parse. `command()` still feeds `--help`; `parse()` walks. |
| `args::update_value` | `mv.c`'s `xargmatch (update_options)` | **fresh** | `xargmatch` accepts an unambiguous prefix and names the possibilities in the table's order (`lib/xmatch.c:118-170`): `--update=non` is `none`, `--update=` is ambiguous, `--update=o` is `older`. Upstream parses the value by exact match
   (`uucore/src/lib/features/update_control.rs:64-80`), which accepts its own `none-fail`
   (not in 9.4) and rejects every abbreviation the reference accepts. |
| `args::MvArgs` | `mv.rs:70` (`Options`) | **adapted** | Same flags minus the out-of-scope ones; `Interactive` (the three-valued `x.interactive` of `copy.h`, `I_ALWAYS_NO`/`I_ALWAYS_YES`/`I_PROMPT`) instead of upstream's `OverwriteMode`, because `mv.c:395-409` sets that field from three different options and `--update=all` resets it. |
| `schema::with_present`, `plan::describe` | — | **fresh** | Upstream has no structured output; the fields are the card's §4 (`src`, `dst`, `op`). |
| `actions::layout`, `actions::actions` | — | **fresh** | The card's §5 action table. `layout()` re-derives the operand layout from the parsed arguments so the plan and the run agree (see below); upstream computes the same thing in `parse_paths`/`move_files_into_dir`, but only at run time. |
| `run::Mover::run` (the operand layout) | `mv.rs:366-376` (`parse_paths`), `573-587` (`handle_multiple_paths`), `670` (`move_files_into_dir`) | **fresh, following `mv.c:443-555`** | GNU's layout is decided in `main`, and the decision is observable in three ways upstream does not reproduce: with exactly two operands `rename` is attempted **before** the last operand is examined as a directory (`mv.c:464-467`), so `--strip-trailing-slashes` sees the errno of a rename of the names as typed (golden `mv-err-source-symlink-slash`); a trailing operand that is a directory becomes the target *and the rename is retried against it* (`mv.c:468-478`); the destination is `file_name_concat(DIR, last_component(SOURCE))` with the slashes handled inside the concatenation (`mv.c:540-545`), which is why `mv -v l/ d2/` names `d2/l` (measured). Upstream's `assert_not_same_file`/`handle_two_paths` do none of this. |
| `run::Mover::do_move` | `mv.rs:795` (`rename`) | **adapted in name, fresh in body** | It is GNU's `do_move` (`mv.c:167-241`): copy, and remove the source **only** when the copy did not end in `rename`. Upstream's `rename` decides with `fs::rename` + `fs::copy`, and its error strings are its own (`mv.rs:813-905`). |
| `run::Mover::copy_entry`, `copy_one`, `copy_reg`, `copy_dir` | `mv.rs:1182-1461` (`copy_dir_contents`, `copy_dir_contents_recursive`, `copy_file_with_hardlinks_helper`) | **fresh, following `copy.c`** | The card's §2 requires the copy path to behave like GNU's: the `RENAME_NOREPLACE`-style attempt and its `EXDEV` fallback (`copy.c:2404-2464`); the destination's identity checked before anything is written (`copy.c:2270-2380`, which is what makes `mv a a`, or `mv f d/f` where `d/f` is the *same* inode, behave as they do); `--update` comparing times at the destination's own timestamp granularity across devices (`copy.c:2985-3010`, `dst_not_older` below); `--no-clobber`'s `not replacing` error (exit 1) versus `--update=none`'s silent success (measured — upstream exits 0 for both); removing an existing destination for `-f` only (`mv.c:213-225`); the `created directory '…'` / `copied '…' -> '…'` / `removed '…'` sequence; and **every copy announced before any removal**, because `mv.c:229-241` calls `rm` over the source once the copy has finished. Two more of `copy.c`'s details are in there: a newly created directory is widened to `mode \| S_IRWXU` while its contents are written and its mode put back afterwards (`copy.c:2950-2972`, measured with a source directory of mode 555), and the walk of a tree uses a frame stack rather than the call stack, because a 1 500-level tree aborted the recursive version (`src/run.rs::pump_dirs`, NOTES.md). Upstream walks the tree and removes as it goes, and prints `'src' -> 'dst'` for directories ("Upstream bugs found" 4). |
| `run::Mover::copy_dir`'s entry order | `mv.rs:1182-1220` | **fresh** | `copy_dir` calls `savedir (src, SAVEDIR_SORT_FASTREAD)` (`copy.c:834`), and on Linux that mode is `SAVEDIR_SORT_INODE` (`lib/savedir.h:34-41`): the entries are `qsort`ed by `d_ino` (`lib/savedir.c:127,153`). So the copy phase walks a directory in inode order while the removal phase (`src/remove.c`'s `fts`, and our `remove_tree`) walks it in listing order — visible in `-v` output, measured with `mv -v s /tmp/x` against the reference. Upstream uses `fs::read_dir` order for both. This is the `read_dir_all` API (`crates/gvnix-applet-api/src/fs.rs:102-108`, api-0.24), the one that carries `d_ino`. |
| `run::Mover::remove_tree` | — | **fresh, following `src/remove.c`** | `mv.c:229-241` runs `rm` with `recursive=unconditional, dereference=logical, force=false, verbose=x.verbose` (`mv.c:87-113`): post-order, `removed '…'` for a file and `removed directory '…'` for a directory. Three details of `src/remove.c` are what make the output right, and none of them is "stop at the first failure": a failed unlink marks every ancestor directory of the failed entry (`mark_ancestor_dirs`, `src/remove.c:373-384`), and a marked directory is then *not* attempted at all and nothing is printed for it (`src/remove.c:206` in `prompt`, so no `ENOTEMPTY` follow-up lines); a directory whose listing failed (`FTS_DNR`) is still attempted, and when the `rmdir` answers the meaningless `ENOTEMPTY`/`EISDIR`/`ENOTDIR`/`EEXIST` the earlier `opendir` errno is reported instead (`src/remove.c:420-431`); an entry whose `stat` failed (`FTS_NS`) is attempted as a file, so the diagnostic names the unlink's errno (`src/remove.c:545-575`). The frame stack is ours, not GNU's recursion (see the copy row). Pinned by `run::tests::an_unwritable_source_directory_is_left_where_it_is`, measured against the reference. |
| `run::same_file_ok` | `mv.rs:490-571` (`assert_not_same_file`) | **fresh, following `copy.c:1870-1930`** | The reference distinguishes four cases and says different things about each: same *name* after normalisation (`'a/./b'` and `'a//b'`), same `(dev,ino)` with one link (`are the same file`), same `(dev,ino)` with more links (`same file … not replacing` for `-n`, hard-link handling in `copy.c:2440-2465`), and a symlink that stands for its own destination (`copy.c:1896-1925`). Upstream compares `fs::canonicalize` results and prints one message. The golden cases `mv-err-same-file{,-dots,-link,-v}` pin ours. |
| `run::Mover::remember_copied`, `lookup_copied`, `create_hard_link`, `seen_dst`, `forget_created` | `hardlink.rs:110-296` (`HardlinkTracker`, `HardlinkGroupScanner`), `mv.rs:1326-1461` | **fresh** | Upstream pre-scans each source directory for hard-link groups (`HardlinkGroupScanner`) and keeps a `path → (dev,ino)` map. GNU keeps two tables built while copying: `dcbr_table` keyed by `(dev, cb, ino)` of the *source* (`copy.c:1146-1163`, `remember_copied` at `2663-2667`) and, for several sources, a `dest_info` set of destination identities (`copy.c:1980-2010`, `mv.c:505-510`) so a second source that would land on a file just created is refused (`copy.c:2295-2310`, golden `mv-err-just-created`). The two behave differently when a hard link is reached through a symlink or a nested directory, and ours follows GNU's tables; measured against the ported `test_mv_preserves_*_hardlinks*_across_partitions` and `test_mv_symlink_to_hardlinked_sibling_across_partitions`. |
| `run::Mover::preserve_times`, `preserve_owner` | `mv.rs:1462-1500` (`preserve_ownership`), `preserve_` helpers | **adapted** | Same intent, GNU's conditions: times are restored with `set_times` on the *destination as written*, with `AT_SYMLINK_NOFOLLOW` for a symlink (`copy.c:3175-3195`, `3247-3260`); owner/group are attempted only when the copy can own them, and a failed `chown` is what makes GNU drop setuid/setgid (`copy.c:3205-3245`). Upstream restores ownership through its own `uucore::perms` path. Both ported tests pass (`test_mv_cross_device_preserves_ownership{,_recursive}`, `test_mv_inter_partition_keeps_setuid_when_ownership_preserved`). |
| `run::strip_trailing_slashes`, `last_component`, `base_len`, `file_name_concat`, `same_name`, `join` | `mv.rs:366-376` uses `Path` components | **fresh, following gnulib** | These are the gnulib helpers GNU builds names with — `lib/basename-lgpl.c:45-70` (`last_component`, `base_len`, which keep the trailing slashes of the base), `lib/filenamecat-lgpl.c:39-83` (`file_name_concat`, which cuts the *directory's* trailing slashes but keeps `//` and inserts a `.` when the base is absolute), and `same_name` (`lib/samename.h`), which ignores `./` and repeated slashes but not `..`. `Path` components collapse all of that, and the bytes are what the diagnostics print (see the `mv-err-*` cases above). Unit-tested in `run::tests::the_name_helpers_are_gnus`. |
| `run::dst_not_older` | — | **fresh** | `copy.c:2985-3010`'s `utimecmpat`: same device compares nanosecond timestamps; across devices the comparison is rounded to the *destination's* granularity, so a source written in the same second as the destination does not replace it. Unit-tested in `run::tests::the_update_comparison_uses_times`. |
| `text::MvText` (`renamed`, `copied`, `created directory`, `removed`, `quoted`) | `mv.rs`'s `writeln!(stdout(), …)` calls | **adapted** | Same text as GNU (`copy.c:2540-2560`, `2870-2880`, `3006-3009`, `remove.c`) and gnulib's `quoteaf` quoting (only quoted when it would be ambiguous), rendered as rows by the `TextFormatter` (04 §9) instead of `stdout!`. `-v` output is not prefixed with `mv:` because GNU uses `printf`, not `error()` (measured: `mv -v a d` prints `renamed 'a' -> 'd/a'`). |
| error records (`Mover::err`) | `mv.rs`'s `show_error!` / `MvError` (`error.rs`) | **adapted** | GNU's wording (`copy.c`, `mv.c`: `cannot move`, `cannot stat`, `cannot create`, `not replacing`, `same file`, …) with `quoteaf`, and every record carries the errno and the numeric code (04 §8, api-0.32) — upstream's `MvError` strings differ (`mv: failed to rename …`, measured) and carry no errno. |
| `exchange_paths`, `exchange_two_paths` (`mv.rs:618-669`) | — | **not used** | `--exchange` is not a GNU option and the card puts it out of scope (§3): it is listed in `--help` and refused (golden `mv-err-exchange-refused`). |
| `Options`/`OverwriteMode`'s backup fields, `make_backup` | `mv.rs:100-133` | **not used** | `-b`/`--backup`/`-S`/`--suffix` are out of scope (card §3). |
| `rename_fifo_fallback` (`mv.rs:1002-1021`) | — | **not used** | It re-creates a FIFO by writing to it with a helper thread; that is upstream's own behaviour, not 9.4's, and it needs `mknod`, which the contract does not offer (applets/mv/CONTRACT_REQUEST.md). We answer GNU's message for the failing `mknodat` (`cannot create fifo …: Operation not permitted`) — see NOTES.md, "A special file cannot be re-created". |
| `get_dir_size`, `create_dir_fail_closed`, `is_directory_not_empty_error` (`mv.rs:911-1180`) | — | **not used** | They serve upstream's `--debug`/`--progress` output and its ENOTEMPTY special-casing; `--debug` and `--progress` are out of scope (card §3), and the reference's ENOTEMPTY diagnosis is GNU's own (`copy.c:3060-3075`, golden `mv-err-source-is-dir-dest-exists`). |
| `copy_symlink`, `copy_reg` structure | `mv.rs:1270-1330` | **adapted in shape only** | The order of operations (link, then attributes, then the source removal) is GNU's (`copy.c:3120-3260`); the code is ours because the I/O goes through `ctx.fs()` and the announcements go through rows. |

| The three prompt tests with **no option**: `test_mv_prompt_unwriteable_file_when_using_tty` (`test_mv.rs:3086`), `test_mv_force_no_prompt_unwriteable_file` (`:3110`), `test_mv_no_prompt_unwriteable_file_with_no_tty` (`:3135`) | `tests/by-util/test_mv.rs` | **verbatim** (all three; the first added in review round 2) | None of them is an `-i` test: they are the question `mv` asks on its own before replacing a destination the user cannot write — `abandon_move`'s `I_UNSPECIFIED && stdin_tty && !writable_destination` (copy.c:2070-2074) — which is in scope (card §2's last row, clarified with api-0.79). A stage can be given a real terminal: `gvnix-test` opens a pty and hands the child its slave (`crates/gvnix-test/src/util.rs:2066-2085`), which is what `crates/gvnix-applet-api/src/registry.rs:295` and so `ParseCtx::stdin_tty` read. The same behaviour is pinned in-unit by `run::tests::an_unwritable_destination_is_asked_about_on_a_terminal` (both answers, `-f`, and a pipe), because the unit test does not need the process's own stdin. |


## Excluded upstream tests

| Test | Reason |
|---|---|
| `test_mv_interactive` (`test_mv.rs:241`) | `-i`/`--interactive` is out of scope (card §3): `parse()` refuses it (`UsageError::unsupported`), so *its* prompt can never be reached — the prompt `mv` asks with no option is implemented, two rows above. Refusal pinned by the golden case `mv-err-interactive-refused`; the in-scope half of the option's interaction — the last of `-f`, `-n`, `--update=…` wins — is ported as `test_mv_interactive_no_clobber_force_last_arg_wins`. |
| `test_mv_interactive_with_dir_as_target` (276) | Same: a prompt with `-i`. |
| `test_mv_interactive_dir_to_file_not_affirmative` (296) | Same: a prompt with `-i`. |
| `test_mv_arg_update_interactive` (351) | Combines `--update` with `-i`; the `-i` half is out of scope. The `--update` half is ported (`test_mv_arg_update_*`, 5 cases) and the option order is covered by `test_mv_interactive_no_clobber_force_last_arg_wins`. |
| `test_mv_arg_update_older_dest_older_interactive` (1408) | Same (`-i` with `--update=older`); the `--update=older` half is ported as `test_mv_arg_update_older_dest_older`. |
| `test_mv_interactive_error` (1711) | `-i` out of scope: refused. It also drives a prompt through a pty — which `gvnix-test` *can* do (`crates/gvnix-test/src/util.rs:2066-2085`, `TerminalSimulation { stdin: true }`): the pty is not the reason this one is excluded, `-i` is. |
| `test_mv_arg_interactive_skipped` (1736) | `-i` with `--update=none`: the "skipped" line is upstream's, and GNU's `-i` is out of scope. |
| `test_mv_arg_interactive_skipped_vin` (1748) | Same (`-vin`). |
| `test_mv_same_hardlink_backup_simple` (704) | `-b`/`--backup` out of scope (card §3); refused, golden `mv-err-backup-refused`. |
| `test_mv_same_hardlink_backup_simple_destroy` (720) | Same. |
| `test_mv_backup_simple_guard_ignores_spelling` (739) | Same (the "simple" backup control). |
| `test_mv_backup_simple_guard_allows_unrelated_source` (763) | Same. |
| `test_mv_backup_simple_guard_allows_symlink_source` (781) | Same. |
| `test_mv_backup_simple_guard_allows_hardlink_source` (797) | Same. |
| `test_mv_simple_backup` (834) | Same. The in-scope half — the destination being replaced — is covered by `test_mv_overwrite_nonempty_dir_into_dir` and the golden cases `mv-f`, `mv-f-dir`. |
| `test_mv_simple_backup_for_directory` (853) | Same. |
| `test_mv_simple_backup_with_file_extension` (877) | Same. |
| `test_mv_arg_backup_arg_first` (896) | Same. |
| `test_mv_custom_backup_suffix` (911) | `-S`/`--suffix` out of scope; refused, golden `mv-err-suffix-refused`. |
| `test_suffix_without_backup_option` (932) | Same. |
| `test_mv_custom_backup_suffix_hyphen_value` (952) | Same. |
| `test_mv_custom_backup_suffix_via_env` (973) | Same, plus `VERSION_CONTROL` in the environment, which only the backup code reads. |
| `test_mv_backup_numbered_with_t` (993) | `--backup=numbered`, out of scope. |
| `test_mv_backup_numbered` (1012) | Same. |
| `test_mv_backup_existing` (1031) | Same. |
| `test_mv_backup_nil` (1050) | Same. |
| `test_mv_numbered_if_existing_backup_existing` (1069) | Same. |
| `test_mv_numbered_if_existing_backup_nil` (1090) | Same. |
| `test_mv_backup_simple` (1111) | Same. |
| `test_mv_backup_never` (1130) | Same. |
| `test_mv_backup_none` (1149) | Same. |
| `test_mv_backup_off` (1168) | Same. |
| `test_mv_backup_conflicting_options` (1187) | Same: it asserts upstream's conflict text between `--backup=none` and `--backup=numbered`. GNU 9.4 has no such conflict — the last `--backup=CONTROL` wins (`mv.c:345-355`) — and `--backup` is refused here. |
| `test_mv_backup_dir` (1594) | Same. |
| `test_mv_backup_existing_mode_protects_source` (3611) | Same. |
| `test_mv_backup_existing_mode_protects_source_even_with_numbered_present` (3631) | Same. |
| `test_mv_backup_numbered_allows_source_named_like_backup` (3649) | Same. |
| `test_acl` (1938) | ACL preservation: upstream calls `getfacl`/`setfacl`, an external program the card does not scope (no `--a*` option, and 04 §7 forbids a subprocess from an applet). GNU's `copy.c` copies ACLs through libattr, which the contract does not expose. |
| `test_mv_selinux_context` (2951) | `-Z` out of scope (card §3): refused. It also drives the prompt through a pty. |
| `test_mv_xattr_enotsup_silent` (3154) | Extended attributes: GNU's copy preserves them through `getxattr`/`setxattr`; the contract has no xattr call (applets/mv/CONTRACT_REQUEST.md) and no xattr option is in scope. |
| `test_mv_cross_device_dir_xattr_preserved` (3180) | Same. |
| `test_mv_hardlink_progress_indication` (2740) | `--progress` is not a GNU option and is out of scope; the hard-link behaviour it also checks is ported as `test_mv_preserves_hardlinks_across_partitions`. |
| `test_mv_exchange_file_and_dir` (3660) | `--exchange` is upstream's own option, not GNU 9.4's; the card puts it out of scope (§3). Refused, golden `mv-err-exchange-refused`. |
| `test_mv_exchange_verbose` (3680) | Same. |
| `test_mv_exchange_wrong_operand_count` (3698) | Same: it asserts clap's "requires at least 2 values" text under `--exchange`; the operand-count messages are GNU's and are ported (`test_mv_error_usage_display_*`) and pinned by golden `mv-err-missing-*`. |
| `test_mv_exchange_multiple_operands_into_directory` (3728) | Same. |
| `test_mv_exchange_same_file` (3759) | Same. |
| `test_mv_exchange_not_supported` (3775) | Same (the non-Linux branch of upstream's own option). |
| `test_mv_exchange_missing_target` (3793) | Same. |

Two upstream tests are ported but left `#[ignore]`, both for the same missing call:

| Test | Reason |
|---|---|
| `test_special_file_different_filesystem` (`test_mv.rs:2812`) | Upstream's own `#[ignore]` (it needs a second file system) **and** ours: re-creating a FIFO at the destination needs `mknod`, which `AuthFs` does not offer (applets/mv/CONTRACT_REQUEST.md). We answer the reference's message for a failed `mknodat` and fail the move, where 9.4 succeeds. |
| `test_mv_dir_with_fifo_across_partitions` (2597) | Same `mknod` gap. The rest of what it checks — a directory tree moved across devices with an ordinary file inside — is ported and runs (`test_mv_preserves_hardlinks_in_directories_across_partitions`) and is asserted in `run::tests::cross_device_directory_copy_announces_like_gnu`. |

## Upstream bugs found

1. **Argument and usage errors are clap's, not GNU's** (`mv.rs:233-348`, and the
   `#[derive(Parser)]`-style required positional). With upstream, `mv --target-directory=.`
   answers `error: the following required arguments were not provided: <files>…` and
   `-t x -T` answers clap's conflict text. The reference answers
   `mv: missing file operand` / `mv: cannot combine --target-directory (-t) and
   --no-target-directory (-T)` (measured: `cargo xtask gnu-run mv -- …`), which is what
   GNU's source produces (`mv.c:377-385`, `453-560`). Ported as
   `test_mv_error_usage_display_{missing_arg,too_few}` and in the `-t`/`-T`
   half of `test_mv_errors`, with the reference's bytes and `// gvnix:`.
2. **Two `test_mv_directory_self` cases expect a trailing newline in the message**
   (`test_mv.rs:1196-1250`): upstream's `#[case]` strings end `\n` inside the quoted
   message, so they cannot match GNU, whose `error()` puts the newline *after* the text
   and never inside it. The seven cases are ported with the reference's bytes
   (`cargo xtask gnu-run mv -- mv-dir mv-dir`, …), which are upstream's words with the
   newline where it belongs.
3. **`test_mv_permission_error` is gated on upstream's own `mkdir` feature**
   (`test_mv.rs:1141`): `#[cfg(feature = "mkdir")]` exists because uutils' test crate
   builds one utility at a time. The `mkdir` the test drives is the applet, which
   `TestScenario::new("mkdir")` runs through `GVNIX_TEST_BIN`, so the gate was removed
   in the port and the test runs.
4. **Upstream announces the destination with its own names, not GNU's.** Two places,
   both observable only when the destination name is *built* or the object is a
   directory:
   * a same-file diagnosis against a directory target prints the operand as typed
     (`mv . .` → `'.' and '.'`); the reference prints the name it built
     (`'.' and './.'`), because `mv.c:540-545` forms `DEST` with
     `file_name_concat (DIR, last_component (SOURCE))` and the diagnosis uses that
     (measured: `cargo xtask gnu-run mv -- . .`). Ported in
     `test_mv_same_file_dot_dir`.
   * a copied directory is announced as `'src' -> 'dst'`; the reference announces a
     created directory by its own name — `created directory '/tmp/x/sub'` — and only
     files as `copied 'src' -> 'dst'` (`copy.c:3006-3009`, `remove.c`'s `rm` for the
     removals), all before any removal line. Ported in
     `test_mv_verbose_directory_recursive` (measured: `mv -v mv-dir /dev/shm/…`),
     and the exact sequence including the removals is measured against the reference in
     `run::tests::cross_device_directory_copy_announces_like_gnu`.
