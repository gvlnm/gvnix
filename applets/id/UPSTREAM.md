# `id` — upstream reuse record

Upstream: `uutils/coreutils` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0),
vendored read-only at `vendor/uutils-coreutils` — `src/uu/id/src/id.rs` (803 lines) and
`tests/by-util/test_id.rs` (583 lines). Both were read in full here.

Reference: GNU coreutils 9.4 — the pinned container
(`cargo xtask gnu-run id -- …`, `cargo xtask gnu-diff id`,
`cargo xtask golden id --record-from-gnu`), and the unpacked sources, quoted by file and
line throughout: `src/id.c` (460 lines), `src/group-list.c` (129), `lib/userspec.c` (335),
`lib/mgetgroups.c` (197), `lib/getugroups.c`, `lib/xgetgroups.c`, `lib/xstrtol.c`. Every
quoted line was read in that tree (the reference GNU 9.4 tree).

Commands used: `cargo xtask upstream id --tests` (22 upstream test functions),
`cargo xtask uutils-tests id` (22 upstream tests, 17 ported, 5 excluded, 0 unaccounted),
`cargo xtask gnu-diff id` (135 cases, all identical),
`cargo xtask golden id` (text 29, errors 24, structured 31, pipeline 11, edge 18 written
cases plus the generated rows), `cargo xtask coverage id` (1656/1700 lines = 97.41%, floor 85%).

## Approach per function

| Function / item | Upstream | Approach | Reason |
|---|---|---|---|
| `mod options` (argument ids) | `src/uu/id/src/id.rs:88-100` | **verbatim** | Same ids — `ignore`, `context`, `group`, `groups`, `name`, `real`, `user`, `zero`, `ARG_USERS` (ours is `users`) — so `command()` and `parse()` read as upstream's. `audit`, `human_readable`, `password` are dropped with the flags themselves (below); `help`/`version` are ours, because upstream takes clap's automatic `-h`/`-V`. |
| `command()` | `uu_app()` (`id.rs:349-435`) | **reused with the option set corrected** (08 §1.1 approach 3) | Kept: every option id and both spellings of the in-scope flags, the help wording, `infer_long_args(true)`, `args_override_self(true)`, and the `-a`-with-no-long-name shape. Changed: declared in GNU's `long_options` order (`id.c:73-85`), because the core prints glibc's ambiguity list in declaration order (04 §2) — measured `--g` → `possibilities: '--group' '--groups'`; `disable_help_flag`/`disable_version_flag` plus long-only `--help`/`--version`, because GNU's optstring is `"agnruzGZ"` (`id.c:137`) and has no `h`/`V` (measured: `id -h` → `invalid option -- 'h'`); upstream's `-A`, `-p`, `-P` are **not declared** — GNU has no such option (measured: `id -p` → `invalid option -- 'p'`); upstream's `conflicts_with*` graph is **dropped**: GNU answers its own sentence after parsing (`id.c:191-192`), which clap cannot produce. |
| the option checks → `parse()` | `uumain`'s pre-run checks (`id.rs:157-176`) | **adapted** (`args::check`) | Same three conditions and the same order — more-than-one-choice, names/real in the default format, `--zero` in the default format — with GNU's words and, unlike upstream's `USimpleError` (which prints no `Try` line and status 1 by accident of `uucore`), expressed as `UsageError::fatal(msg, 1)`: the core then writes exactly `<prog>: <msg>` with no hint and status 1. `-Z` is refused first, as GNU decides `-Z` inside the option loop (`id.c:145-158`) before any of these. |
| the user-operand parser | `Passwd::locate(users[i].as_str())` (`id.rs:229`) | **reused in shape, with the behaviour corrected** (`src/upstream/userspec.rs`) | Kept the two-step "name, else number" order and the single failure name. Replaced with GNU's rules from `lib/userspec.c` + `lib/xstrtol.c`, each measured — see "Upstream bugs found" 4-7. Upstream's `uucore::entries` is a forbidden dependency (04 §1). |
| `sort_real_gid_first` | `id.rs:593-604` | **reused with the behaviour corrected** (`src/upstream/id.rs`) | Same name, same job (`-G`'s order), same head (`rgid`, then `egid` when it differs). The tail follows GNU's two steps instead of upstream's single set-dedup — see "Upstream bugs found" 3. |
| `group_list_real_gid_first` | `id.rs:585-591` | **not used; `xgetgroups` + `mget_groups`** (`src/run.rs`, `src/upstream/id.rs`) | Its job is done by `RunCtx::user_groups` (`getgrouplist`, api-0.46) or by `mget_groups` over `RunCtx::process_ids().groups` (`getgroups`), because which of the two applies depends on whether a USER operand was given (`id.c:388-393`, `group-list.c:62`) — upstream decides the same way, but reaches the system through `uucore::entries`. |
| `entries::get_groups_gnu` / `sort_groups` | `src/uucore/src/lib/features/entries.rs:84-99` | **not used; `mget_groups`** | It rotates the effective gid to the front of `getgroups()`; GNU prepends the requested id and then drops repeats of the first element and of the previous one (`lib/mgetgroups.c:158-196`) — see "Upstream bugs found" 2. |
| `id_print` | `id.rs:606-700` | **fresh** (`src/text.rs::Full::text`) | Upstream's default-format printer is close in shape, and was used as the checklist of parts; it differs where GNU does: it prints `egid={egid}` under a `egid=` label while its own comment marks that a bug ("BUG? printing egid={euid}"), and its name lookups report through `show_error!` (process stderr) rather than the stage's error port. The rules here are `id.c:358-417` line by line. |
| `print_user` / `print_group` / `print_group_list` | `id.rs:262-330` | **adapted** (`src/run.rs` for the lookups and the reports, `src/text.rs` for the text) | Same choice of name-or-number and the same complaints (`cannot find name for user ID %s`, `cannot find name for group ID %N`), driven by the row rather than written directly: `run` emits one row and the `TextFormatter` renders it (04 §9), so the same bytes answer the rows path too (04 §9.1). Upstream writes to `io::stdout().lock()` and sets the exit code with `set_exit_code`; here the status follows from `err_record` (04 §4). |
| `uumain`'s user loop | `id.rs:222-330` | **adapted** (`src/run.rs::Run::run`) | Kept: one record per operand in the order given, a failed operand reported and skipped, the double-NUL record end for `-Gz` with several users (`id.c:451-455`). Changed: rows instead of `write!(lock, …)`, and the group list of a USER operand is asked from the core (`user_groups`) rather than from `Passwd::belongs_to`, which reads `/etc/group` itself and cannot see the test fakes. |
| `pretty`, `pline`, `auditid`, the SELinux/SMACK blocks | `id.rs:180-215, 337-480, 655-700` | **not used** | They belong to `-p`, `-P`, `-A` and `-Z`. `-p`/`-P`/`-A` are not GNU's options at all; `-Z` is out of scope (card §3). |
| the `cstr2cow!` macro, `getlogin` | `id.rs:50-60, 405` | **not used** | Only `-p` uses them. |
| `Ids` / `State` structs | `id.rs:102-131` | **not used; `run::Subject`, `text::IdText`** | Upstream's `State` mixes flags, ids and the "user specified" flag in one value that `id_print` reads. Here the flags choose a `Mode` once (`schema::Mode`), a `Subject` carries one subject's ids, and the row carries the values — which is what makes the structured path and the text path the same run. |

## Notes on the two group lists

`id`'s two lists are not reorderings of one another, and both were written out from the
reference's code before being implemented:

* the default format's `groups=` — `xgetgroups(username, primary)` (`id.c:393`) with
  `primary = egid` for the current process and `primary = pwd->pw_gid` for a named user
  (`id.c:388-391`); with no user, `mgetgroups` uses `getgroups()` and puts `primary` first,
  dropping any element equal to the first or to the one just kept
  (`lib/mgetgroups.c:158-196`); with a user it is `getgrouplist`
  (`lib/mgetgroups.c:73-96`), which answers with the id it is given first and then the group
  database in its own order — the same shape as the fallback `getugroups`
  (`lib/getugroups.c:66-71`, `:73-110`), and what `gvnix_sys::grouplist` gives on Linux.
* `-G`'s list — `print_group_list` prints the real gid, then the effective one if it
  differs, then the same `xgetgroups` answer without those two (`src/group-list.c:49-83`).

Whether `getgrouplist` or `getgroups()` is used depends on `username` being non-null, and
`id.c:252-253` makes it non-null for **every** operand that resolved — a numeric operand
takes the name of the entry it resolved to. So `id 1000` and `id ubuntu` agree, and only the
no-operand case reads this process's supplementary list. (A first version of this applet
followed upstream's comment on the difference between `id` and `id $USER` and got that
wrong; the pair `id-user-G-numeric` (`id -G 1000`) and `id-user-Gn` (`id -Gn ubuntu`) is what found it.)

## Upstream bugs found

Each was measured against the pinned reference (`cargo xtask gnu-run id -- …`).

1. **`-A`, `-p` and `-P` are not GNU's options.** Upstream declares them (`id.rs:361-384`).
   The reference's optstring is `"agnruzGZ"` (`id.c:137`): measured `id -p` →
   `id: invalid option -- 'p'` + Try line, status 1; likewise `-A`, `-P`. Our `command()`
   does not offer them.
2. **The default `groups=` order.** `entries::sort_groups`
   (`uucore/src/lib/features/entries.rs:92-99`) rotates the effective gid to the front of the
   `getgroups()` result; `mgetgroups` *prepends* the id it was given and then removes
   elements equal to the first or to the previous kept one (`lib/mgetgroups.c:158-196`). For
   a list that already contains the effective gid twice, upstream keeps the second copy and
   GNU does not. Not observable through `getgroups()` on Linux (the kernel's group list has
   no duplicates — measured: `setpriv --groups=4,20,4 --reuid 1000 --regid 1000 id -G`
   prints `1000 4 20`), but the difference is real in the code, so the applet follows GNU's
   two steps.
3. **`-G` drops what is not in its head.** `sort_real_gid_first` (`id.rs:593-604`) skips a
   group already in the result; GNU filters exactly `rgid` and `egid` out of the
   `mgetgroups` list (`src/group-list.c:78`). Same answer for every list a kernel gives (see
   2), different for a hypothetical `getgroups()` with a non-adjacent duplicate. Kept
   upstream's name, GNU's rule.
4. **`+1000` is not accepted.** Upstream's `Passwd::locate(&str)` tries `getpwnam` and then
   `str::parse::<u32>()` (`entries.rs:277-305`), which rejects a leading `+`. The reference
   skips the name look-up for a `+` and lets `strtoul` take the sign
   (`userspec.c:156, 170`). Measured: `id +0` prints root.
5. **A leading blank is not accepted, and a trailing one is.** Same
   `str::parse::<u32>()` fallback. `xstrtoul`/`strtoul` skip leading blanks
   (`xstrtol.c:102`) and reject a character after the digits when no suffix is valid
   (`xstrtol.c:129-139`). Measured: `id ' 1000'` → root's ids; `id '1000 '` →
   `no such user`.
6. **`4294967295` is accepted as a uid.** Upstream's fallback parses it; the reference
   requires `(uid_t) tmp != (uid_t) -1` (`userspec.c:171`). Measured: `id 4294967295` →
   `id: ‘4294967295’: no such user`.
7. **A `.` in a USER operand.** GNU passes no `gid` to `parse_user_spec` (`id.c:243`), so
   the `:`/`.` separator logic never runs (`userspec.c:261, 266`): `root.wheel` and
   `root:wheel` are names, and are reported as `no such user`. Upstream's `locate` treats
   the whole operand as a name too, so this row happens to agree — kept as a test
   (`a_dot_or_a_colon_is_part_of_the_name`) because it is a difference from `chown`, which
   does take a separator.
8. **`cannot print only names or real IDs…` has different words.** Upstream:
   `id: printing only names or real IDs requires -u, -g, or -G` (`id.rs:160-166`,
   `id-error-names-real-ids-require-flags`). The reference: `id: cannot print only names or
   real IDs in default format` (`id.c:199-201`). Measured; the ported
   `test_id_name_or_real_with_default_format` and `test_id_zero_with_name_or_real` use
   GNU's.
9. **`-u -g` is refused by clap, not by `id`.** Upstream's `conflicts_with*` produce
   `the argument '--group' cannot be used with '--user'`; the reference says
   `id: cannot print "only" of more than one choice` (`id.c:191-192`), with status 1 and no
   hint. Measured; the ported `test_id_default_format` has an added row for it, and the
   golden `id-err-two-only-flags` records the reference.
10. **The upstream comment on `id $USER`'s group list.** `id.rs:110-119` documents that
    `getgroups()` is "only used without a specified user" — true — but its `State.ids` /
    `possible_pw.belongs_to()` reading suggests the *operand's* text decides. In GNU the
    name handed to `getgrouplist` is filled from the resolved entry for a numeric operand
    too (`id.c:252-253`), which is what the two golden cases named above pin.

## Excluded upstream tests

`tests/by-util/test_id.rs` has 22 test functions. 17 are ported into `tests/uutils.rs`
under their upstream names. The other 5:

| Test | Reason |
|---|---|
| `test_id_pretty_print` | `-p`. Not a GNU option at all (item 1); it is not even compiled for Linux upstream (`#[cfg(not(any(target_os = "linux", target_os = "android")))]`), so it does not run in the upstream tree on this platform either. |
| `test_id_password_style` | `-P`: same reason — upstream-only, not GNU's, and not compiled on Linux. |
| `test_id_pretty_print_password_record` | Asserts that upstream's own `-p` and `-P` conflict. Neither flag exists here, so there is nothing to conflict. |
| `test_id_pretty_print_suid_binary` | `-p` again, plus a root-owned setuid copy of the whole `coreutils` binary and `run_ucmd_as_root`. Out of scope with the flag; the setuid *situation* (real and effective ids differing) is covered instead by the measured golden cases `id-edge-effective-ids-differ` and its rows in the edge suite, produced with a setuid/setgid copy of the reference's own `id`. |
| `test_id_context` | `-Z`/`--context`, out of scope (card §3), and `#[cfg(all(feature = "selinux", …))]`: it does not run in the upstream build here either. What we do with those spellings is pinned by `id-err-z-refused` and `id-err-context-refused` in the errors suite. |

## Rows not kept inside ported tests

* `test_id_no_specified_user` / `test_id_no_specified_user_posixly`: the SELinux half
  (`#[cfg(feature = "selinux")]` blocks, `is_selinux_enabled()` assertions) is not compiled
  here; the strip of ` context=` from the reference's expectation is kept, so the
  comparison holds whichever kernel the host runs.
* `test_id_default_format`: the `[opt2, opt2]` rows (a flag twice) are kept — the reference
  accepts a repeated flag (`id.c:137-183` sets the same variable twice), and
  `args_override_self(true)` is upstream's answer, kept for that reason.
* Ported tests run against the *host's* GNU through `expected_result`, re-asked in the
  reference container's `C.UTF-8` locale so that quoting matches ours (see the helper in
  `tests/uutils.rs`).
