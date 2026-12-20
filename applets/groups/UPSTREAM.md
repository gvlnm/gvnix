# `groups` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/groups` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag
0.12.0; `vendor/uutils-coreutils/src/uu/groups/src/groups.rs`, 94 lines, and
`tests/by-util/test_groups.rs`, 75 lines). Both were read in full here.
`tests/fixtures/groups/` does **not** exist upstream (only `test_groups.rs` covers this
utility), and this record says so in the test section below.

Reference: GNU coreutils 9.4 — the pinned container
(`cargo xtask gnu-run groups -- …`, `cargo xtask gnu-diff groups`,
`cargo xtask golden groups --record-from-gnu`), and the unpacked sources, quoted by file
and line throughout: `src/groups.c` (133 lines), `src/group-list.c` (129; `print_group_list`
is the one function `groups` and `id -G` share), `lib/mgetgroups.c` (197). Every quoted line
was read in that tree (the reference GNU 9.4 tree).

Commands used: `cargo xtask upstream groups --tests` (4 upstream test functions),
`cargo xtask uutils-tests groups` (4 upstream tests, 4 ported, 0 excluded, 0 unaccounted),
`cargo xtask gnu-diff groups` (47 cases, all identical), `cargo xtask golden groups` (text
8, errors 16, structured 14, pipeline 7, edge 51 written cases plus the generated rows).

## Approach per function

| Function / item | Upstream | Approach | Reason |
|---|---|---|---|
| `mod options` (`USERS`) | `groups.rs:20-22` | **verbatim** | Same id (`"USERNAME"`), so `command()` and `parse()` read as upstream's. `help`/`version` are ours: upstream takes clap's automatic `-h`/`-V`, GNU has neither (below). |
| `command()` | `uu_app()` (`groups.rs:80-94`) | **adapted** (08 §1.1 approach 3) | Kept: the one positional (`USERNAME`, `Append`), `infer_long_args(true)`. Changed: `disable_help_flag`/`disable_version_flag` plus long-only `--help`/`--version`, because GNU's optstring is `""` (`groups.c:87`) and its `long_options` are help and version only (`groups.c:82-83`) — measured: `groups -h` → `invalid option -- 'h'`; the `about`/`override_usage` are GNU's `usage()` text (`groups.c:52-57`), not the translation files' strings; upstream's `value_hint(ValueHint::Username)` is dropped — a shell-completion hint, not a parse rule; `args_override_self(true)` is `id`'s, added for the repeated-flag shape GNU gives its two long options. |
| the user-operand parser | `Passwd::locate(user.as_str())` (`groups.rs:65`) | **not reused — fresh look-up** (`src/run.rs`) | The card suggests copying `id`'s `userspec.rs`; GNU's `groups` does not go through it: `groups.c:113` is `getpwnam (argv[optind])`, the operand as typed — no numeric form, no `+` prefix, no separator rules (`lib/userspec.c` is `id`'s, not this program's). Measured: `groups 1000` → `groups: ‘1000’: no such user` even though uid 1000 exists; `groups +0`, `groups " 1000"` the same. The gnu-diff rows `["1000"]`, `["+0"]`, `[" 1000"]`, `["0x10"]`, `["4294967295"]`, `["18446744073709551616"]` pin it. Copying `userspec.rs` would fail G5; GNU wins (card §1.1). The core's `passwd_by_name` (api-0.46) is the look-up; upstream's `uucore::entries` is a forbidden dependency (04 §1) anyway. |
| the group list of the current process | `get_groups_gnu(None)` (`groups.rs:58`) | **reused in shape, adapted** (`src/upstream/groups.rs::mget_groups`) | Same job — the effective gid first, then `getgroups()` — but upstream's helper (`uucore::entries::get_groups_gnu` → `sort_groups`) rotates the effective gid to the front of `getgroups()`, while GNU's `xgetgroups(nullptr, egid)` → `mgetgroups` prepends the requested id and drops repeats of the first element and of the one just kept (`lib/mgetgroups.c:158-196`); `id`'s copy of that (`applets/id/src/upstream/id.rs`) is the one reused here, and the gnu-diff no-operand rows agree. |
| the group list of a named user | `p.belongs_to()` (`groups.rs:67-68`) | **not reused; `RunCtx::user_groups`** (`src/run.rs`) | `belongs_to` reads `/etc/group` itself and cannot see the test fakes (docs/04 §0 row 0.46); `user_groups` is the core's `getgrouplist` (api-0.46), the same one `id` uses. The order matches: GNU's `xgetgroups(username, pw_gid)` answers with the login group first, then the group database's own order (`lib/mgetgroups.c:73-96`). |
| the list order and the name-or-number | `infallible_gid2grp` (`groups.rs:38-46`) and `print_group_list` (`src/group-list.c:31-81`) | **reused in shape, adapted** (`src/upstream/groups.rs::sort_real_gid_first`, `src/run.rs::group_list`, `src/text.rs`) | Same complaint (`cannot find name for group ID %u`, via `show!` there, `err_record` here) and the same number-when-nameless. The order is GNU's, not upstream's: the real gid, then the effective one when it differs, then the list without those two (`group-list.c:42-77`) — upstream prints its list as it gets it. The reports go to the stage's error port so both paths (text and rows) answer from one run (04 §9). |
| `uumain`'s user loop | `groups.rs:49-78` | **adapted** (`src/run.rs::Run::run`) | Kept: one line per operand in the order given, a failed operand reported and skipped, `user : ` prefix (`groups.c:120` is `printf ("%s : ", argv[optind])`), the current-process line without it. Changed: rows instead of `writeln!(stdout(), …)`, and the ids and databases come from `RunCtx` rather than `uucore::entries`. |
| `GroupsError`, `handle_clap_result` | `groups.rs:25-36, 50` | **not used** | The messages are GNU's, said with `error (…)` (`groups.c:114-116` for the user, `group-list.c:59-70, 96-104` for the groups); clap's parse errors become glibc's words through the core's getopt model (04 §2). |

## Notes on the two group lists

`groups` and `id -Gn` share `print_group_list` (`src/group-list.c:31-81`), so the two
commands agree by construction — and the agreement is what `id`'s goldens already pin
(`applets/id/tests/golden/text.yaml::id-user-Gn`). Card §7 pitfall 5 asks for a unit test
comparing the two through the hooks; card §11 forbids any dependency beyond
`gvnix-applet-api`, so the comparison is not a link between the two crates: `src/run.rs`'s
tests pin the outputs `id -Gn [USER]` gives for the same hook values (the ones `id`'s own
goldens record), and `cargo xtask gnu-diff groups` pins `groups` against GNU for the same
arguments in the same container.

## Excluded upstream tests

None — the file has four tests and all four are ported (see `tests/uutils.rs`):
`test_invalid_arg`, `test_groups`, `test_groups_username`,
`test_groups_username_multiple`. Upstream marks all four `#[cfg(unix)]`; the ports drop the
attribute because the whole applet is UNIX-only (spec card §6) and the gate checks that, and
they pin `LC_ALL=C.UTF-8` for both sides through `expected_result` so the operand quoting is
byte-for-byte (as `applets/id/tests/uutils.rs` does for the same reason).

## Upstream bugs found

None beyond the recorded differences: upstream's `test_groups_username_multiple` asserts
`fails()` because some of its users (`postfix`, `sshd`) are usually absent — on a host where
all five exist the test would pass trivially, and GNU's `groups` (which upstream's assertion
compares against) behaves the same way, so this is a note, not a difference.