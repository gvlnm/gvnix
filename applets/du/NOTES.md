# `du` notes

## Known differences from GNU

1. **`TZ` with a zoneinfo name — CLOSED in 0.1.3 (api-0.92).** The core reads `TZ`, `TZDIR`
   and `/etc/localtime` as glibc 2.39 does (`crates/gvnix-applet-api/src/gnu/tz.rs:1-9`:
   zone files, POSIX strings with DST rules, glibc's fallbacks), and `du` takes the run's
   zone from `ParseCtx::tz` (`src/args.rs:728`), so `du --time` with `TZ=Europe/Berlin`
   prints Berlin time — `+0200 CEST` in July, `+0100 CET` in January — and a machine whose
   `/etc/localtime` is not UTC prints that zone with no `TZ` set at all. Pinned by
   `args::tests::the_time_zone_comes_from_the_environment` and by the goldens
   `du-time-tz-*`/`du-time-style-tz-*` (recorded from GNU with `TZDIR=vendor/tzdata/2026f`,
   the same files the reference container mounts). Every test run still carries `TZ=UTC`
   (06 §2) — which is why the old fixed-offset reading passed the suite at all — and
   `--time` remains the only feature that reads the zone. The number stays here so the
   references to differences 2, 7 and 8 keep pointing where they do.
2. **`--help` and `--version` are gvnix's text**, not GNU's (the option names, help strings
   and usage line are GNU's; `tests/gnu-diff.yaml` says why they are not rows).
3. **Platforms without `st_blocks`.** Where the platform reports no block count there is
   nothing to add, so device usage is 0; the card already marks `blocks` as a UNIX field
   (§4 row 4) and `blocks` is absent from the mask elsewhere. Windows additionally has no
   `(dev, inode)` pair, so nothing is deduplicated and no cycle can be recognised —
   `run::already_counted` and `run::tight_cycles` answer from `FileMeta::identity()`, which
   is `None` there. Nothing is tested on Windows beyond compiling (G1).
4. **A cycle that crosses a mount point.** `du.c:555-564` prints its "Circular directory
   structure" warning only when `mount_point_in_fts_cycle` says the cycle does not simply
   cross a mount; that function reads `fts`' mount information, which our walk does not
   carry (it has no `st_dev` history per level beyond `-x`). So with a bind mount in the
   walked tree we may warn where GNU stays silent. Not reproducible in a test (a bind mount
   needs privileges); the warning itself is exercised by
   `walk::a_directory_loop_is_stopped_by_the_tight_cycle_check` and the ported
   `test_du_bind_mount_simulation`. *Review round 1: accepted, keep as documented.*
5. **`-L` on a hierarchy deeper than `PATH_MAX` measures more than GNU does.** `deep.sh`
   row `-sL lB` (`lB` a link to a 400-level tree, an 8.4 KB path): GNU 9.4 prints `780` and
   fails with `File name too long`, because `FTS_LOGICAL` resolves the followed links by
   path (`lib/fts.c:491`, `2104-2110`). The port follows the link once, at the operand, and
   every name below it through a descriptor, so it prints `1612` — the whole tree — with rc
   0. This is the one row of `deep.sh` where the two differ, and the port is the one that
   finishes; the other five rows are identical. `walk::a_tree_deeper_than_path_max_is_measured_by_descriptor`
   pins the deep measurement.
6. **A `btime` asked for by a consumer is looked up by path.** A descriptor stat cannot carry
   a birth time: `DirFd::stat` and `DirFd::stat_at` are `libc::fstat`/`libc::fstatat`
   (`gvnix-sys/src/unix.rs:1242`, `1252`), whose `struct stat` has no such field on Linux,
   while the path stat builds its `FileMeta` from `std::fs::Metadata` and does
   (`gvnix-sys/src/unix.rs:42-43`). `btime` is a field no argument activates — it is present
   only because a downstream consumer reads it (§4.1) — so `run::birth_time` fills in that
   one field, for a row that is actually being emitted, when the descriptor's answer is
   `None`. Nothing else about the row comes from a path: the sizes, the identity, the times
   `--time` uses, and the descent all stay with the descriptor. Past `PATH_MAX` the lookup
   fails and `btime` is `null` there, as it is for a file system with no birth time. The
   request for the core is CONTRACT_REQUEST §2.
7. **`-X`'s file error is in the loop but cannot be answered there.** `case 'X'` (du.c:
   883-890) opens the pattern file inside the option loop and on failure prints
   `error (0, errno, "%s", quotef (optarg)); ok = false` (887-888) — so GNU prints it
   before a later getopt error. But the check reads the file system, and `parse()` is
   pure (04 §3; `ctx.rs:33` "Data, not I/O"), so the read stays a run()-time
   `Step::ReadExclude` exactly as today; under a cut only the core's error prints.
   This is the ONLY in-loop message the api-0.81 chain cannot carry, and the only
   `KNOWN` shape left in `tests/tools/order-diff.sh` (11 rows): the shape with no
   following getopt error is pinned by `du-err-x-missing-file`, `du-err-x-directory`,
   `du-err-two-x-files` and `du-err-x-before-summarize`, the one with a getopt error
   by the golden `du-order-x-file-unknown-short`; the ask is CONTRACT_REQUEST §4.
   Before api-0.81 the same gap showed for `-d` too — that half is closed (see the
   section "Deferred and fatal checks on a cut").

## In-loop and post-loop checks (api-0.80, `OPTIONS_IN_ORDER`)

glibc reports a getopt error when its loop *reaches* the option, and `du.c` checks its
option values inside that same loop — the `while (true) { int c = getopt_long (…)`
of `du.c:754-924` (`getopt_long` at 757, the switch at 759-923). The applet opts in
(`src/lib.rs`: `const OPTIONS_IN_ORDER: bool = true;`), so when the core's option-table
check fails at argument *k* it first parses the arguments before *k* with `ctx.options_cut`
set (`crates/gvnix-applet-api/src/registry.rs:341-360`); an `Err` from there is what the
user sees, an `Ok` leaves the core's own message (04 §2). `args::parse` splits its checks
exactly where `du.c` runs them (`src-ref/gnu94/coreutils-9.4/src/du.c`, cited `du.c:…`;
`OptTable::check_at` — `crates/gvnix-applet-api/src/getopt.rs:276-363` — owns the
getopt-side rows):

| Where | Check | In `args::parse` |
|---|---|---|
| in the loop, ends the run (no `Try`) | du.c:838-851 `case 't':` — `xstrtoimax` (841-842), `xstrtol_fatal (e, oi, c, …)` 843-844 → `xstrtol-error.c:75` `error (EXIT_FAILURE, …)`; and `-t -0`'s `error (EXIT_FAILURE, 0, …)` 845-849, whose text is the *literal* `invalid --threshold argument '-0'` (848) — the long name and '-0' whatever was typed and whichever spelling matched, unlike every other value message, which names the option as getopt saw it and quotes the value (review round 2). The THRESHOLD branch. | `Err(UsageError::fatal(msg, 1))` on a cut — GNU's one line, exit 1, no `Try` (goldens `du-order-threshold-*`, and `du-order-threshold-neg-zero-unknown-short` for the `-0` form) |
| in the loop, ends the run (no `Try`) | du.c:857-864 `case 'B':` — `human_options` then `xstrtol_fatal` 861-862, the same exit. | `Err(UsageError::fatal(msg, 1))` (goldens `du-order-block-size-*`) |
| in the loop, ends the run WITH `Try` | du.c:904-911 `case TIME_OPTION:` — `XARGMATCH ("--time", …)` 907-908: argmatch block then `usage (EXIT_FAILURE)`. | `Err(UsageError::new(msg).with_code(1))` (goldens `du-order-time-word-*`) |
| in the loop, deferred (`ok = false`, the loop keeps reading) | du.c:807-823 `case 'd':` — `error (0, 0, "invalid maximum depth %s")` 818-819, `ok = false` 820; one `usage (EXIT_FAILURE)` after the loop closes it: 926-927. | a `UsageError::deferred` item of the chain on a cut (api-0.81: the core prints the getopt error after it and its own `Try` line, goldens `du-order-depth-*` recorded from GNU); without a cut unchanged: `Step::Say` + `EndLoop` (`du-err-bad-depth`) — see the section "Deferred and fatal checks on a cut" |
| in the loop, deferred, needs the file system | du.c:883-890 `case 'X':` — `add_exclude_file` 884-885, `error (0, errno, …); ok = false` 887-888. | not a `parse()` check: stays `Step::ReadExclude` for `run()` (parse is pure, 04 §3) — known difference 7 |
| in the loop, getopt's own | du.c:757 `getopt_long` and the switch's `default: ok = false` 921-922 (unknown option, missing value) | core-owned: `OptTable::check_at` produces the message and the cut index; the applet never does. Under a cut with no applet error the core prints it (goldens `du-order-post-*`, `du-order-getopt-wins-*`) |
| after the loop | du.c:926-927 `if (!ok) usage (EXIT_FAILURE)` — the close of every deferred in-loop error | api-0.81: the core's own `Try` line, printed once after the last error of the loop; a `UsageError::deferred` chain carries none (`UsageError::deferred` marks it, `errors.rs:34`). Without a cut the same line is the `EndLoop` step |
| after the loop | du.c:929-933 `-a` with `-s` (`cannot both summarize and show all entries`); 935-945 `-s` with `--max-depth` (the `same as`/`conflicts with` messages); 947-957 the `--inodes`/`--apparent-size` warning; 962-1000 the time-style block and its `XARGMATCH ("time style")` 993 (a `--time-style` value is only *stored* in the loop, du.c:913-915); 1013-1021 the extra-operand check and 1024-1025 `cannot open F for reading`; 1032, 1036-1042 the `optind`/`hash_all` comparisons (report nothing) | all after the loop: on a cut `parse()` returns before the block that builds those steps (`if cut { … }` after the replay loop) — the value it returns is dropped (`ctx.rs:57`); measured: each with `-Q` after it is exactly getopt's line + `Try` (goldens `du-order-post-*`) |

That is the whole division for this applet. Both halves are load-bearing, which the
mutations in `PR.md` show (with `OPTIONS_IN_ORDER` false the in-loop goldens fail;
forcing `options_cut` on every parse fails the post-loop goldens, including the
pre-existing `du-err-*` ones that pin the conflict messages).

## Deferred and fatal checks on a cut (api-0.81, `GETOPT_CONTINUES`)

The switch's last arm is `default: ok = false;` (`src-ref/gnu94/coreutils-9.4/src/du.c:921-922`),
not `usage (EXIT_FAILURE)`: glibc's loop goes on after a bad option, and so does `du.c` after
a value it refuses with `error (0, …)`. ONE `usage (EXIT_FAILURE)` after the loop
(du.c:926-927) closes the run however many errors there were. The applet therefore answers a
cut with EVERY message the loop made for the arguments it was given, in order
(`UsageError::chain`, 04 §2 "Errors GNU prints and reads on"), and opts into the core printing
every getopt error in order between them (`src/lib.rs`: `const GETOPT_CONTINUES: bool = true;`,
04 §2 "Option loops that go on after getopt errors"; the core's side is
`crates/gvnix-applet-api/src/registry.rs:284-330` with `OptTable::check_all` at
`crates/gvnix-applet-api/src/getopt.rs:384-470`). Each check is answered where `du.c` runs it:

| Check (GNU file:line) | deferred / fatal | In `args::parse` |
|---|---|---|
| du.c:818-820 `case 'd':` — `error (0, 0, "invalid maximum depth %s")` (818-819) then `ok = false` (820) | **deferred** — the loop reads on; the `Try` line is the one at 926-927, so the core supplies it | `cut_errors.push(UsageError::deferred(msg))`, the walk continues: `du -d x -Q` prints value line, getopt line, one `Try` (goldens `du-order-depth-*`, `du-order-deferred-then-getopt`, `du-order-two-deferred`, `du-order-getopt-wins-depth`) |
| du.c:843-844 `case 't':` — `xstrtol_fatal (e, oi, c, long_options, optarg)` → `xstrtol-error.c:75` `error (EXIT_FAILURE, …)` | **fatal** — leaves the loop inside it, one line, no `Try` | `cut_errors.push(UsageError::fatal(msg, 1))` then `return Err(UsageError::chain(cut_errors).unwrap())`: `du -d x -t y -Q` prints the depth line, then `-t`'s, and `-Q` is never reached (goldens `du-order-depth-then-threshold*`, `du-order-getopt-wins-threshold`) |
| du.c:845-849 `-t`'s `-0` — `error (EXIT_FAILURE, 0, "invalid --threshold argument '-0'")` (the string at 848) | **fatal** — same shape, its one fixed literal for every spelling | the same THRESHOLD branch (goldens `du-order-threshold-neg-zero-*`) |
| du.c:861-862 `case 'B':` — `human_options` then `xstrtol_fatal` | **fatal** | the same as `-t`: `UsageError::fatal(msg, 1)` closes the chain (goldens `du-order-block-size-*`) |
| du.c:907-908 `case TIME_OPTION:` — `XARGMATCH ("--time", …)`: message + valid-argument list, then `usage (EXIT_FAILURE)` **inside** the loop | **fatal WITH the `Try` line** (it is `usage`, not plain `error`) | `cut_errors.push(UsageError::new(msg).with_code(1))` then the chain returns (goldens `du-order-time-word-*`, `du-order-depth-then-threshold-getopt`'s sibling `--time=bogus`) |
| du.c:887-888 `case 'X':` — `error (0, errno, "%s", quotef (optarg))`, `ok = false` | **deferred**, but not answerable in `parse()` (pure, 04 §3): the read is a run-time `Step` | stays `Step::ReadExclude` for `run()`; under a cut the line is lost — known difference 7, the ask is CONTRACT_REQUEST §4 |
| du.c:921-922 the switch's `default: ok = false` | the loop goes on after EVERY getopt error: glibc's messages, in order, one `Try` after the loop | core-owned (`OptTable::check_all` + `GETOPT_CONTINUES`); the applet never generates these (goldens `du-order-two-getopt-errors`, `du-order-cluster-bad-char-depth`, `du-order-*-then-help`) |
| du.c:926-927 `if (!ok) usage (EXIT_FAILURE)` | the single close of every deferred error | the core's `Try` line; a chain of deferred items carries none of it (`UsageError::deferred`'s `hint` is the core's question, not ours) |
| du.c:917-919 `case_GETOPT_HELP_CHAR` / `case_GETOPT_VERSION_CHAR` | the loop REACHES them, so an error printed earlier does not stop the run: messages to stderr, the help to stdout, exit 0 | core-owned (`Checked.ends`, `ParseFailure::DisplayAfter`) — goldens `du-order-deferred-then-help`, `du-order-getopt-then-help` |
| after the loop: du.c:929-933 `-a` with `-s`; 935-945 `-s` with `--max-depth`; 947-957 the `--inodes` warning; 962-1000 the time-style block (`XARGMATCH ("time style")` 993); 1013-1021 the extra operand; 1024-1025 `cannot open F for reading`; 1032, 1036-1042 the `optind`/`hash_all` comparisons | none is in the loop | unchanged: skipped under a cut, still `Step`s without one (goldens `du-order-post-*`) |

The chain is returned WHOLE for every cut: the core calls `parse()` on the arguments before
each getopt error and then on those after the last one — longer and longer prefixes — and
prints only the messages a longer answer adds (`registry.rs:296-300`). A prefix walk that
returned just its first message would drop the rest. The naming of `-B`/`-t` follows the
same rule: `xstrtol-error.c:66-77` prints the option as getopt saw it at the occurrence its
loop REACHED, so `OptNames::names` walks the arguments with the core's own table
(`OptTable::short`/`lookup_long`) — a token that is an earlier option's value is not an
occurrence (`du -d -t -a -S --threshold=x` says `--threshold`, golden
`du-order-value-token-threshold*`).

Mutations that prove both flags are load-bearing (never committed): with `GETOPT_CONTINUES`
`false`, five goldens fail, among them `du-order-two-getopt-errors` (`-Q -W` → only the
first line); with every `UsageError::deferred` turned into `UsageError::new`, five other
goldens fail (`du-order-depth-*`, `du-order-deferred-then-getopt`, `du-order-deferred-then-help`)
and the two chain unit tests fail. See PR.md for the runs.

## What the walk holds per level

Per level of *depth*, not per entry: one open directory descriptor (the `DirHandle`) and the
list of names it returned (`Vec<DirEntry>` of `{name, d_type, d_ino}`) plus the four
accumulators `du.c:76-117` keeps. A level's list is read in one go, before its entries are
walked — `DirHandle::entries()` — which is what `fts` does too: `fts.c:1306` opens the
directory and the `readdir` loop after it builds an `FTSENT` for every entry before any
descent (`fts.c:1440-1560`). So the memory is the same shape as GNU's, and both are
proportional to the widest directory on the path down, not to the tree. What is *not*
held is a path — neither per pending entry nor per level. A frame keeps the one name
the listing above it called it (`run.rs`, `Frame.name`; at depth 0 that is the operand
as `fts_open` trimmed it), and the spelling a row or a message prints is joined from
those names by `run.rs`, `entry_path` — once, for the row that needs it. That is the
pattern `rm` 0.1.1 uses; its core half is api-0.68, which stopped `DirHandle` storing
a path per level for the same reason.

Measured on the 32 768-level tree `rm`'s ported upstream test builds (one entry per
level, a 65 KiB path): `du -s` peaks at **44 MB** against GNU's 14 MB and takes 4.6 s
against GNU's 0.38 s. Both numbers were worse until both halves were in: with a second
path per frame (`Frame.path`, a `Vec<u8>`) and the pre-api-0.68 core, 2.2 GiB; with the
applet's half only, 1.2 GiB — `sum(path length)` over the levels is the depth squared,
which is what api-0.68 names for `rm`. The wall is the descriptor budget climbing back
through 32 Ki closed levels, the cost api-0.67 records for `rm -rf` on the same tree (5.1 s); GNU keeps a few
fds and `chdir`s. A shallow tree pays none of this: G10's 200 k-file corpora run at x1.08
GNU's wall and 6 MB, and `deep.sh`'s 1500-level row under `ulimit -n 64` is `6004 A`
for both.

`api-0.66` is what makes holding one `DirHandle` per level safe under a small
`RLIMIT_NOFILE`: `crates/gvnix-applet-api/src/dirfd.rs` keeps at most `dirfd::limit()`
descriptors open (a quarter of the soft limit, 8..=256), closes the least recently used,
and opens it again by `(dev, inode)` when it is next used. `deep.sh`'s last line — 1500
levels under `ulimit -n 64` — is `6004 A` for GNU 9.4 and for the port; before api-0.66 the
port answered `224 A`. The walk itself has no budget code.

## Deliberate deviations (approved by Claude)

None yet.

## Open questions for review

1. **`du-hardlinks` is not a hard link.** *Answered by review round 1 and closed:* `xtask`
   grew `{hardlink: TARGET}` (554d21d) and the case now uses real hard links — two names in
   one tree and a third through a second operand — with `du-hardlinks-l` for the `-l` row
   and `du-hardlinks-two-names` kept as the old stand-in. Recorded from GNU: `8 d`, `4 e`,
   `12 total`, and `12 d`, `8 e`, `20 total` with `-l`.
2. **No golden case can walk the case directory.** `du` with no operand, or `du .`, is
   `du` of the test's working directory, and the host run finds the runner's `.home` and
   `.gvnix-home` there (`xtask/src/exec.rs:135-136`) while the container recording does not
   — so the two sides can never agree. The no-operand path is covered by
   `actions::tests::no_operand_is_the_current_directory` and by the ported upstream tests
   (`test_du_basics`, `test_du_d_flag`, `test_du_inodes*`), which run in their own scenario
   directory. *Review round 1: this is the reviewer's own follow-up, a later `xtask`
   change; the coverage above stays as it is and the question remains open.*
3. **`--time=atime` cannot be pinned.** `set_mtime` in the port sets mtime only (std has no
   `atime` call and 06 §2 has no hook for it), so `test_du_time` and `test_du_time_atime`
   compare against the host's GNU `du` instead of a literal, as upstream's Linux branch does.
   *Review round 1: accepted.* (The `TZ` question above (1) went the other way: the core
   answered it in api-0.92, and `du` moved to `ctx.tz()` in 0.1.3.)
4. **A directory's own apparent size is 0.** Not a deviation — recorded here because it
   surprises: `usable_st_size` (`system.h:731-736`) excludes directories, so
   `du --apparent-size` counts a directory as nothing and its total is only its files'
   bytes. Measured, and pinned by `du-apparent`, `du-b`,
   `walk::apparent_size_uses_st_size_except_for_directories`.
5. **CONTRACT_REQUEST §1, a numeric comparison fragment for `-t`.** *Review round 1:
   accepted as a core request.* The opaque lowering stays, with the test that pins it; the
   core answers it later.

- **Open: `du-cancel` is slow now and then** (CI, `du -a / | cat`, SIGINT after 300 ms, limit
  1.5 s): 8.1 s on 2026-12-10 and 4.4 s on 2026-12-23. Not reproduced on 2026-12-23: 48 runs from
  dropped caches stopped within 16 ms, and so did a directory of 100,000 files and runs during a
  large copy. The limit stays. Next time: what the threads wait on (`/proc/PID/task/*/stack`).
