# `chown` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/chown` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69`
(tag 0.12.0; `vendor/uutils-coreutils/src/uu/chown`, its tests in
`vendor/uutils-coreutils/tests/by-util/test_chown.rs`, the shared walking code it calls in
`vendor/uutils-coreutils/src/uucore/src/lib/features/perms.rs`).

Reference: GNU coreutils 9.4 — the pinned container (`cargo xtask gnu-run chown -- …`,
`cargo xtask gnu-diff chown`, `cargo xtask golden chown --record-from-gnu`) and the
unpacked sources, quoted by file and line throughout: `src/chown.c` (330 lines),
`src/chown-core.c` (571), `lib/userspec.c` (335), `lib/root-dev-ino.h`, `lib/xfts.c`.
Every quoted line was read in that tree.

Commands used: `cargo xtask upstream chown --tests` (33 upstream test functions),
`cargo xtask uutils-tests chown` (33 upstream tests, 33 ported, 0 excluded, 0 unaccounted
— the rows dropped from four of the ported tests are listed below),
`cargo xtask gnu-diff chown` (300 cases, all identical), `cargo xtask golden chown`
(text 54, errors 41, structured 27, pipeline 11, edge 86 — the generated rows of that
suite included), `cargo xtask coverage chown` (93.99%).

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `mod options` (argument ids) | `src/uucore/src/lib/features/perms.rs:816-843` | **verbatim** | Same ids (`FROM`, `REFERENCE`, `preserve_root::*`, `traverse::{H,L,P}`, `verbosity::{CHANGES,QUIET,SILENT,VERBOSE}`, …), so `command()`/`parse()` read as upstream's. `ARG_OWNER`/`ARG_GROUP`/`ARG_FILES` are replaced by one `operands` positional (see `command()`). `HELP`/`VERSION` are ours; upstream takes them from clap with `-h`/`-V`, which `chown` does not have. |
| `command()` | `uu_app()` (`src/uu/chown/src/chown.rs:84-166`) | **reused with the I/O adapted** (08 §1.1 approach 3) | Kept: every option id, short and long spelling, the help wording, `infer_long_args(true)`, `--reference`'s `value_name`/`value_hint`, `--from`'s `CURRENT_OWNER:CURRENT_GROUP`, and `uucore::perms::common_args()` (`perms.rs:987-1030`) for `-H`, `-L`, `-P`, `--dereference`, `--no-dereference`, which are in scope. Changed: GNU's `long_options` order (`chown.c:53-67`) instead of upstream's, because the core prints glibc's ambiguity list in declaration order (04 §2) — measured `--r` → `possibilities: '--recursive' '--reference'`, `--v` → `'--verbose' '--version'`, `--n` → `'--no-dereference' '--no-preserve-root'`; `--quiet` and `--silent` as **two** ids (they are two entries of GNU's table, both `'f'`), where upstream has two as well but only spells `-f` on one; `disable_help_flag`/`disable_version_flag` plus `--help`/`--version` with no short forms (GNU's optstring is `"HLPRcfhv"`, `chown.c:196`; measured `chown -q f` → `invalid option -- 'q'`); `.version(META.version)`; GNU's usage line and its `Owner is unchanged if missing…` after-help (`chown.c:82, 137-141`). Removed: upstream's separate `ARG_OWNER`/`ARG_FILES` positionals and the pre-scan that adds one only when `--reference` is absent (`perms.rs:907-939`): glibc permutes, so `parse()` splits the one positional list as `chown.c:267-301` does. |
| `chown_base`'s option part → `parse()` | `perms.rs:900-985` | **adapted** | Same flags and values, same `VerbosityLevel`-style last-write-wins reading of `-c`/`-v` and `--preserve-root`/`--no-preserve-root`, same `configure_symlink_and_recursion` rules (`perms.rs:855-890`) for `-h`/`--dereference`/`-H`/`-L`/`-P` and the `-R` forcing. Fresh `scan()`: `ArgMatches` keeps values, not the order options came in, so it cannot answer "which of `-v` and `-c` was last" — upstream solves the same problem by walking `args` before clap (`perms.rs:907-920`, looking for `--reference` and `--help`), and this walks them the way glibc's option loop does (`chown.c:163-228`). The `missing operand` / `missing operand after ‘x’` messages with the Try line and exit 1 are GNU's (`chown.c:267-274`), raised as `UsageError` (which is why `USAGE_EXIT` is 1 here, not 2). |
| `parse_gid_uid_and_filter`, `parse_spec`, `parse_uid`, `parse_gid` | `chown.rs:19-63, 128-215` | **reused in shape, with the behaviour corrected** (`src/upstream/userspec.rs`) | Kept the three function names, the split by separator, the "name, else number" order, and the three error names. Changed to GNU's rules, each measured: the login group for `OWNER:` (`userspec.c:180-189`, card §7 pitfall 1 — upstream leaves the group alone); the `.` fallback after a failed whole-spec look-up, and that the *first* failure is what gets named when the second also fails (`userspec.c:261-285` — upstream reports the second); a leading `+` skipping the look-up (`userspec.c:156, 198` — upstream's `Passwd::locate`/`str::parse` reject `+1000`, which GNU accepts); the id range `0..=4294967294` (`userspec.c:170-172`: `xstrtoul` with an empty suffix set, `tmp <= MAXUID`, and `(uid_t) tmp != -1` — upstream's `str::parse::<u32>()` also accepts `4294967295`, which to `chown(2)` means "unchanged", and rejects nothing else). The databases are reached through a `Db` trait so the parser is testable against a pinned user list. |
| `ChownExecutor::{exec, traverse, dive_into, safe_chown_dir, safe_dive_into}`, `traverse_path` | `perms.rs:271-815` | **fresh** (`run::Walker`; the walk follows GNU's `fts`) | Upstream walks with `walkdir`/its own safe-traversal and its own idea of what a symbolic link means. The reference walks with `fts` opened with the flags `chown.c:163-241` chooses, and the difference is observable in six places, each measured against the reference and covered by a golden case: a directory named while walking is changed **after** its contents (`chown-core.c:303-321`, `FTS_D`/`FTS_DP`), where upstream changes it before; `-R` with no `-H`/`-L` also stops dereferencing (`chown.c:231-240`), so the links in the tree are changed themselves; `-H` dereferences only a command-line argument, including when opening it; a directory that cannot be opened is `FTS_DNR` and is **not** changed at all (`chown-core.c:352-357`); a directory whose entries cannot be statted names the entries (`cannot access 'd/no-x/y'`), not itself; and `FTS_NOSTAT` (`chown-core.c:546-552`) means that with no `-v`/`-c`, no `--from` and no dereferencing an entry is never statted, so the failure is reported as `changing ownership of …` rather than `cannot access …` (golden `chown-err-permission`). Upstream's own text for those cases differs again (see "Upstream bugs found"). The walk keeps the handle of each level (`AuthFs::open_dir`, api-0.53) — see "Notes on the walk". |
| `wrap_chown`, `ChownExecutor::chown_from_attr`, the `--from` test (`matched`, `IfFrom`) | `perms.rs:94-200, 388-460` | **adapted** | Same shape: compare the file's ids against `--from`, call, then report. Written as rows rendered by the applet's `TextFormatter` (04 §9) instead of strings returned to `show_error!`/`println!`. Upstream's conditions differ: it reports "changed" by comparing the ids it asked for with the ids it read *after* substituting them (`dest_uid.unwrap_or_else(|| meta.uid())`), which turns a `--from` miss into a "changed" line, and it always names both parts; the reference's `changed` is `do_chown && ok && symlink_changed && !ids_match` (`chown-core.c:497-501`) and its message names only the parts the request touches. |
| the report text (`chown-verbose-*` in `locales/en-US.ftl`) | `perms.rs:111-192` | **fresh** (`src/text.rs`) | Upstream builds `changed ownership of X from U:G to U:G` for every case. The reference has nine formats and picks between them by which parts the request touched and whether the file's ids were read at all (`chown-core.c:151-199`); six of them are reachable unprivileged and are recorded as goldens (`chown-v`, `chown-not-permitted*`, `chown-err-missing-file`, `chown-spec-nothing`, `chown-colon-group*`). |
| `entries::{Passwd, Group, Locate, uid2usr, gid2grp}` | `chown.rs:6`, `perms.rs:127-189` | **not used; the core's services** | `uucore` is a forbidden dependency (04 §1). The applet uses `RunCtx::passwd_by_name`/`group_by_name`/`passwd_by_uid`/`group_by_gid` (api-0.46) rather than the `Sys` traits of api-0.42, because the `RunCtx` ones honour `GVNIX_TEST_PASSWD`/`GVNIX_TEST_GROUP` — which is what makes a `-v` line recorded in the reference container mean the same thing on any host (docs/04 §0 row 0.46: "The `Sys` methods of the same names have defaults; applets call the `RunCtx` ones"). |
| `check_root`, `is_root`, `path_is_root_dir` | `perms.rs:223-260` | **fresh, two lines** | `FileMeta::identity()` (dev, ino) against `/`'s, exactly `ROOT_DEV_INO_CHECK` (`lib/root-dev-ino.h:30-31`); the wording follows the macro, which compares the *spelling*: only a name equal to `/` is printed plain (`root-dev-ino.h:36-42`, measured with `ld -> /` under `-RL`). uucore's `FileInformation` is not available (04 §1). |
| `Verbosity`, `VerbosityLevel::Silent` | `perms.rs:49-72` | **not used** | Upstream folds `-f` into the verbosity level, so `-f -v` reports nothing. The reference keeps them apart: `chopt.verbosity` is `V_off/V_changes_only/V_high` and `chopt.force_silent` is separate (`chown-core.h`, `chown.c:211-221`), so `-v -f` prints the report line and hides the diagnostic (measured; golden `chown-v-f`). |
| `TraverseSymlinks`, `configure_symlink_and_recursion` | `perms.rs:203-207, 855-890` | **adapted** (`args::Traverse`) | Same three states, named after the `fts` flags they stand for (`FTS_COMFOLLOW \| FTS_PHYSICAL`, `FTS_LOGICAL`, `FTS_PHYSICAL`), because it is `fts`'s behaviour that has to be matched, including `chown.c:205`, which forces `FTS_PHYSICAL` when `-R` was not given. |
| `ChownError` variants (`CHERR_STAT_FAIL`, `CHERR_OPTIONS`, …) | `perms.rs`/`chown.rs` | **not used; fresh error records** | Upstream's strings come from its i18n catalog and differ from the reference (`invalid user: x` with plain quotes, `Cannot find file for --reference`, `it is dangerous to operate recursively on X (same as '/')` for every spelling). Records are built with `ErrRecord::new(…).path(p).io(&e)` so `errno` and `code` are carried (04 §8). |
| upstream `mod test_passgrp` (4 unit tests of `uucore::entries`) | `test_chown.rs:55-86` | **ported as command tests** (`test_usr2uid`, `test_grp2gid`, `test_uid2usr`, `test_gid2grp`) | `uucore::entries` is not a dependency, so the same four claims are tested through the binary: a resolvable name reaches `chown(2)` (and is refused there by the system), an unresolvable non-number is `invalid user`/`invalid group`, and the id→name direction is exercised on a file the system owns (`/dev/null`, root's). See "Rows not kept". |

## Notes on the walk

* The listing, every entry's `stat`, the descent and the change all go through the
  descriptor of the directory that named it (`DirHandle::entries`, `metadata_at`,
  `open_dir_at` — api-0.53 — and `set_owner_at`, `open_dir_at_following`, answered by
  api-0.56 as CONTRACT_REQUEST.md 1 asked). Only an operand named on the command line is
  reached by path, because that is where `FTS_COMFOLLOW` follows a link — exactly the
  reference's split (`chown-core.c:421-455`). A walk that changed by path could be sent out
  of the tree by a directory swapped for a link mid-run: measured for `chmod` by the review
  (`chmod-review/race.sh`, 8,362 of 20,000), measured here by `chown-review/race.sh`
  (6,403 and 5,710), and 0/20000 at this tip. NOTES.md, "How the walk reaches an entry".
* `-R` recurses in the tree's depth, one frame per level, holding one directory handle and
  one listing; `ancestors` holds one `(dev, ino)` per level for the `-L` cycle rule. The
  ported `test_chown_symlink_cycles` and `test_chown_symlink_two_links_same_dir` and the
  golden `chown-R-L-cycle` pin the two sides of that rule: a link back to an ancestor is
  reported once and not entered; two links to the same directory are both entered.
* The row's two owner strings are GNU's `spec` and `old_spec` byte for byte, including the
  bare number of a group asked by number; which part the request touched is not in the row,
  and `text::parts_of_request` takes it from the arguments, as `describe_change` does
  (`chown-core.c:176-196`). The table is in `src/schema.rs`.

## Excluded upstream tests

None. `cargo xtask uutils-tests chown` counts 33 upstream test functions, all 33 are
ported under their upstream names in `tests/uutils.rs`, and all pass.

## Rows of a ported test that are not kept

| Test | Row | Reason |
|---|---|---|
| `test_uid2usr` | `assert!(uid2usr(88_888_888).is_err())` | Needs a file whose owner has no entry in the user database, which only root can create (card §7 pitfall 2: the goldens and the ported tests run unprivileged). The name half of the row is ported through `/dev/null`, which is root's. |
| `test_gid2grp` | `assert!(gid2grp(88_888_888).is_err())` | Same: a file whose group is unknown. |
| `test_chown_symlink_cycles` | the `target_vendor = "apple"`, `target_os = "openbsd"` and `android` branches | They expect a different set of names from a different traversal; gvnix builds the applet for UNIX with Linux as the reference (card §6), and the `else` branch — which is what the pinned reference does, and what we do — is ported. |
| `test_chown_only_owner`, `test_chown_only_owner_colon`, `test_chown_only_group`, `test_chown_only_group_id`, `test_chown_only_user_id`, `test_chown_owner_group`, `test_chown_owner_group_mix`, `test_chown_owner_group_id` | their `fails().stderr_contains("failed to change")` | Not kept as written: the reference prints that line on **stdout** (`chown-core.c:197`, `printf`), and the ported tests assert `stdout_contains`. See "Upstream bugs found" 1. |
| `test_chown_only_colon`, `test_chown_fail_id`, `test_chown_owner_group` | `..` → `invalid group`, `<id>.` → `invalid spec`, `root.root.root` → `invalid group` | Not kept as written: the reference names the first failed attempt. See "Upstream bugs found" 2. |
| `test_chown_only_colon` | `-v :` → `stdout_contains("retained as")` | Not kept as written: the reference prints `ownership of 'f' retained`, with no `as`, for a request that touches neither part. See "Upstream bugs found" 3. |
| `test_chown_no_change_to_group` | its expected line `ownership of 'N' retained as <group>` | Not kept as written: for `--from=… :43` the reference words the line `group of 'N' retained as <group>`. See "Upstream bugs found" 4. |
| `test_big_p` | the `rustix::process::geteuid()` guard | `rustix` is not a dependency (04 §1); the guard is `id -u`. The row itself is ported. |
| `test_chown_only_user_id_nonexistent_user`, `test_chown_only_group_id_nonexistent_group` | — | Ported exactly as upstream wrote them, including their own skip: `run_ucmd_as_root` answers `Err` under CI and prints "Test skipped; requires root user", so the root-only behaviour is not claimed here. The reference's answer for those two commands is golden-recorded where an unprivileged run can reach it (`chown-not-permitted*`). |

## Upstream bugs found

Differences between upstream's `chown` and the pinned GNU 9.4 that we do not copy. Each
was measured with `cargo xtask gnu-run chown -- …` unless it is marked *from source*; the
ported tests carry the reference's expectation with an `// gvnix:` marker.

1. **The report line of a failed change is expected on stderr.** Upstream asserts
   `.stderr_contains("failed to change")` in eight tests. The reference builds that line
   in `describe_change` with `printf` (`chown-core.c:197`), so it goes to **stdout**; only
   `changing ownership of X: <errno>` is an `error()` (`chown-core.c:443-448`). Measured:
   `chown -v 0 f` prints both, the first on stderr and the second on stdout, status 1.
2. **The message names the second failed reading, not the first.** For `..` upstream's
   `test_chown_only_colon` expects `invalid group: '..'`, for `1000.` its
   `test_chown_fail_id` expects `invalid spec`, and for `root.root.root` its
   `test_chown_owner_group` expects `invalid group`. The reference returns the error of the
   first `parse_with_separator` call and only replaces it if the `.`-split call *succeeds*
   (`userspec.c:262-285`). Measured: `chown .. f` → `invalid user: ‘..’`, `chown 1000. f`
   → `invalid user: ‘1000.’` (while `chown 1000: f`, a colon, is `invalid spec: ‘1000:’`),
   and `chown root.root.root f` → `invalid user: ‘root.root.root’`.
3. **A request that touches neither part is reported as if it named one.** Upstream expects
   `retained as` for `-v :`; the reference's format for `user == NULL && group == NULL` is
   `ownership of %s retained` (`chown-core.c:189`). Measured: `chown -v : f`.
4. **A group asked for as a number, with no owner part, is worded as the owner.** Upstream's
   `wrap_chown` chooses its wording from a `groups_only` flag that `chown` always passes as
   false (`chown.rs:63-70`), so it prints `ownership of …`. The reference chooses from
   whether `user` is null (`chown-core.c:157, 187, 443`), and for `:1000` it is: measured
   `chown -v :1000 f` → `group of 'f' retained as ubuntu`, and
   `chown -v :4 f` (a group this user has) → `changed group of 'f' from docker to 4`.
   `chown.c:294-299` is why the *named* form `:docker` is the other wording.
5. **`OWNER:` does not take the login group.** Upstream's `parse_spec` returns
   `(Some(uid), None)` for it. The reference sets the group to `pwd->pw_gid` and names it
   (`userspec.c:180-189`). Measured: `chown -v ubuntu: f` → `ownership of 'f' retained as
   ubuntu:ubuntu`, and `--from=ubuntu:` restricts the *group* to it as well. Card §7
   pitfall 1 asks for this.
6. **A leading `+` is not accepted.** Upstream's `parse_uid`/`parse_gid` call
   `Passwd::locate` and then `str::parse::<u32>()`; neither takes `+1000` (*from source*,
   `chown.rs:133-168`). The reference skips the look-up for a `+` and lets `strtoul` read
   the sign (`userspec.c:156, 198`). Measured: `chown -v +1000 f` succeeds.
7. **`4294967295` is accepted as a uid.** Upstream's fallback is `str::parse::<u32>()`
   (*from source*, `chown.rs:143`). The reference requires `(uid_t) tmp != (uid_t) -1`
   (`userspec.c:171`), so that number is not an id. Measured: `chown 4294967295 f` →
   `invalid user: ‘4294967295’`; the same for `:4294967295`.
8. **`-R --dereference` has the wrong message.** Upstream: `-R --dereference requires -H
   or -L` (`perms.rs:881`). The reference: `-R --dereference requires either -H or -L`
   (`chown.c:236`). Measured.
9. **`--from` and a filtered-out file are reported as changed.** Upstream's `matched` is
   not consulted by `wrap_chown`, which substitutes the file's own ids for the ones it did
   not ask for and then compares (`perms.rs:102-103, 148`); for `--from=42` that makes
   `changed` false by accident, which is why upstream's `test_chown_no_change_to_*`
   expectations happen to match. The reference computes `do_chown` first and reports from
   it (`chown-core.c:425-431, 497-501`). The `--from` rows are ported; the wording of one
   of them is not (row 4 above).
10. **`--reference` names the ids of the reference file with a different shape.** Upstream
    formats `raw_owner` as `uid2usr(uid):gid2grp(gid)` (`chown.rs:48-53`); the reference
    stores `chopt.user_name = uid_to_name(uid)` and `group_name = gid_to_name(gid)`
    separately (`chown.c:282-283`) and lets `user_group_str` join them — which matters
    when only one part is asked for. Not observable for `--reference` alone (it always asks
    for both), but it is the same code path as the spec forms above.

## Timing in the ported tests

Not an assertion change: `test_chown_no_dereference_symlink_to_dir` waits 20 ms between
creating the symlink and the chown (`// gvnix:`). The kernel stamps ctime from its coarse
clock (a tick of up to 10 ms), so a chown in the same tick as the link's creation left the
link's ctime equal and upstream's "ctime should have advanced" failed under ci-full's
parallel test binaries (f90712a). Both of upstream's assertions are kept as they are.
