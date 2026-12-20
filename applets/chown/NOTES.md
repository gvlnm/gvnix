# `chown` notes

Everything claimed below was measured, in the pinned reference container
(`cargo xtask gnu-run chown -- …`, `cargo xtask gnu-diff chown`,
`cargo xtask golden chown --record-from-gnu`) or on the host against the host's GNU 9.4
(`/usr/bin/chown`, coreutils 9.4). Source references are to the unpacked GNU 9.4 tree, by file and line, and every one
of them was read.

## How the walk reaches an entry (not a difference)

Nothing the *walk* found is reached by path, which is the reference's shape: every call it
makes while walking is at-family against the directory `fts` is holding
(`chown-core.c:421-423` `lchownat (fts->fts_cwd_fd, file, …)`, 445-455 `chownat (…)`,
399 `fstatat (…, file, …, 0)`, and `xfts.c`'s `open_dir_at` descent). In `run.rs`,
`process`, `walk`, `change_file` and `change_unstat` carry
`at: Option<(&DirHandle, &OsStr)>`:

* the descent: `DirHandle::open_dir_at(name)` (api-0.53), or
  `open_dir_at_following(name)` (api-0.56) when the traversal follows links — `-L` at
  every level, and never below an operand for `-H` (`chown.c:163-241`);
* the change: `DirHandle::set_owner_at(name, uid, gid, follow)` (api-0.56), in
  `change_file` and in the `FTS_NOSTAT` `change_unstat`;
* the dereferencing `stat`: `metadata_at(name, true)` on the same handle.

`None` is an operand named on the command line, and only that one is reached by path
(`AuthFs::set_owner`, `open_dir`, `metadata`), because that is the one entry
`FTS_COMFOLLOW` follows a link for. The *spelling* in the diagnostics and the `-v`/`-c`
rows is the path built from the operand in both cases, as `ent->fts_path` prints it; the
difference is only in which file the syscalls name.

Measured with the review's race script, not shipped (`chown -R :adm t`,
20 000 files in `t/a`, `t/a` renamed away and replaced by a link to `victim/` when a
quarter of it is group `adm`): the by-path walk of the previous tip gave 6,403 and 5,710
of `victim`'s 20,000 files group `adm` and exit 1, where GNU gave none and exit 0. At this
tip every run prints `victim files changed 0/20000` with `rc=0` (PR.md has the six lines),
and `a_directory_swapped_for_a_link_mid_walk_stays_in_the_tree` pins the same shape as a
G3 test at 4,000 files, in-process: the swap is placed on the walk's own descriptor
(`/proc/self/fd`), and the entries named afterwards are those of the directory the walk
entered, now `held/`, not those of the link's target.

What the at-family call does **not** close is GNU's `restricted_chown`
(`chown-core.c:229-275`), which the reference uses whenever the request dereferences or
carries `--from`: it opens the entry, `fstat`s it, compares `SAME_INODE` with the earlier
`stat`, and only then calls `fchown`; if the name was replaced in between it reports
nothing and fails the run (`RC_inode_changed`, `chown-core.c:462-466`), where we change
the replacement. That stays a **documented deviation** (the card's schema has no way to
report it and no golden can reach it: it is a race between two syscalls). What changed is
its size: with `set_owner_at` only a file *replaced under the same name in the same
directory* between the `stat` and the `chown` can be hit — no intermediate component is
re-resolved, which is what the by-path form let move — and a hard link to someone else's
file is kept out of that window by `fs.protected_hardlinks`, which is `1` here and in the
reference container (`/proc/sys/fs/protected_hardlinks`, measured in both): a process may
not link a file it does not own into a directory it may write, so what can appear at that
name is a file we own — one whose owner and group we may set anyway. The mechanism itself
is the core's test `an_owner_set_through_a_handle_is_not_redirected` (api-0.56).

## Known differences from GNU

Four. The first is the same in every applet; the other three are each a case where there
is no GNU answer to copy, or an order of work that the contract fixes.

1. **`--help` and `--version` print gvnix's text**, as in every applet. The *descriptions*
   are GNU's word for word (`chown.c:74-135`), in GNU's `long_options` order
   (`chown.c:54-67`) — which is also the order of glibc's ambiguity list, and that part
   *is* identical: `--r`, `--v` and `--n` produce, here and in the reference, byte for
   byte,

   ```text
   chown: option '--r' is ambiguous; possibilities: '--recursive' '--reference'
   chown: option '--v' is ambiguous; possibilities: '--verbose' '--version'
   chown: option '--n' is ambiguous; possibilities: '--no-dereference' '--no-preserve-root'
   ```

   and `--p --q --s --c --d` are unambiguous prefixes in both, `--f` reaches `--from`.
   The two usage lines and the trailing `Owner is unchanged if missing…` grammar block
   (`chown.c:82, 137-141`) are GNU's too. What the core's renderer changes around them is
   not ours to change: an `Arguments:` section listing the positional, `--from <VALUE>`
   where GNU writes `--from=VALUE`, `-f, --silent` and `--quiet` as two entries rather
   than GNU's merged `-f, --silent, --quiet` line, and none of the prose between the
   option list and the grammar block (`The following options modify how a hierarchy is
   traversed…`, the `Examples:` section, the footer). `--help` and `--version` are not
   `gnu-diff` rows for that reason.

2. **`chown --from=<bad>` with no file operands reports the missing operand, not the bad
   name.** GNU resolves `--from` *inside the option loop* (`chown.c:201-207`), before the
   operand count is checked (`chown.c:275`); `parse()` here is pure and reaches no user
   database (04 §2), so the resolution happens in `run()`, after the operand check.

   ```console
   $ chown --from=nouser                       # the reference
   chown: invalid user: ‘nouser’
   $ gvnix chown --from=nouser
   chown: missing operand
   Try 'chown --help' for more information.
   ```

   Both exit 1. Every command line that has the operands GNU would have gone on to use
   agrees, including the `--from` failures themselves — `chown --from=nouser 1000 f` and
   `chown --from=:nogr 1000 f` give `invalid user: ‘nouser’` and `invalid group:
   ‘:nogr’` on both sides (goldens `chown-invalid-user-from`, `chown-invalid-group`, and
   `chown-invalid-spec-from` for `--from=1000:`). `--reference` has no such
   difference: its `stat` happens after the operand check in GNU as well
   (`chown.c:275-291`), and `chown --reference=nope` with no operands is `missing operand`
   on both sides.

3. **A `-v` line for a link that cannot be dereferenced names an owner the reference did
   not read.** `change_file_owner`'s `FTS_NS`-with-dereferencing branch keeps the
   `struct stat` it failed to fill (`chown-core.c:396-410`, `file_stats = &stat_buf` on
   the failure path) and `describe_change` prints ids from it. In the container, twice,
   the same command:

   ```text
   $ cargo xtask gnu-run chown -- -RHv 1000:1000 dt
   failed to change ownership of 'dt/dl' from root:954246144 to 1000:1000
   $ cargo xtask gnu-run chown -- -RHv 1000:1000 dt
   failed to change ownership of 'dt/dl' from root:3065660416 to 1000:1000
   ```

   There is nothing to match there, so `old_owner` is null (as it is for every file whose
   attributes were not read) and the line takes the form `describe_change` uses when
   `old` is null — `failed to change ownership of 'dt/dl'` (`chown-core.c:166, 172`).
   Everything else about that case is the reference's: that a line is printed at all, the
   `cannot dereference 'dt/dl': No such file or directory` diagnostic that precedes it, and
   status 1. The situation is golden-recorded wherever the reference's own line is
   defined: `chown-R-L-dangling` (the walk meeting a dangling link, without `-v`),
   `chown-h-dangling` and `chown-h-dangling-R` (with `-h`, where the link's own ids are
   read and the line is GNU's). The `gnu-diff` rows for `-H`/`-L` use `-c` or no report
   flag, for the same reason.

4. **The cycle warning is not printed.** `chown-core.c:359-365` prints it only when
   `cycle_warning_required` says so, and that is *only* for a physical traversal
   (`lib/xfts.c:55-64`): with `-L`, or with `-H` at an operand, a cycle is normal and the
   entry is simply not entered again. A physical traversal can meet a directory cycle only
   through a hard link to an ancestor directory, which on Linux only root can create — the
   pinned container runs as `ubuntu`, so no golden, no `gnu-diff` row and no ported
   upstream test can reach it, and `chown-core.c`'s `WARNING: Circular directory
   structure…` (`src/system.h:753-762`) is the one line of `chown-core.c` this applet has
   no code for. What *is* implemented, and measured against the reference, is the other
   half of the branch: not descending into a directory whose identity is already on the
   path (golden `chown-R-L-cycle`; upstream's `test_chown_symlink_cycles`, and
   `test_chown_symlink_two_links_same_dir` for the case that is *not* a cycle).

Everything else measured is identical:

- `cargo xtask gnu-diff chown`: **300 cases** (every spec form × every traversal and
  report flag, alone and combined, over the `tree` directory corpus and a plain file), 300
  identical in stdout, normalized stderr and exit status. Two row shapes are left out with
  their reasons written in `tests/gnu-diff.yaml`: `-v` with `-H`/`-L` (difference 3 above)
  and `-R --no-preserve-root 0 /` (the container's `/proc` differs between the two runs of
  one row — 79 042 lines against 79 035, all of it in `/proc/<pid>`).
- `cargo xtask golden chown`: text 54, errors 41, structured 27, pipeline 11, edge 86 —
  every non-`skip_gnu` expectation recorded from the reference.
- `cargo xtask uutils-tests chown`: 33 upstream tests, 33 ported, 0 excluded.

One thing about the goldens rather than about the applet: any case whose output names a
user or a group pins the databases (`env: GVNIX_TEST_PASSWD`/`GVNIX_TEST_GROUP`) and is
recorded from the container. The host's names and the container's are not the same (here
uid 1000 carries a host name, there `ubuntu`/1000), and an unpinned `-v` line would be a golden that
depends on who owns the machine. `tests/golden/text.yaml` explains per case. The
`pipeline` suite's live-vs-GNU comparisons use the no-op spec `:` for the same reason —
nothing changes, so there is no name to disagree about.

## Deliberate deviations

One, and the review accepted it in round 1. (The two others this section used to carry are
gone: the `:` marker in `new_owner`, which api-0.56's answer made unnecessary, and the
by-path `chown` in the walk, which is above as the reference's own shape.)

1. **The action's `uid`/`gid` attributes are recorded only when the arguments give them.**
   A numeric spec (`1000`, `:50`, `1000:50`) carries them; a name, or `--reference=RFILE`,
   does not, because `actions()` is pure and `PlanCtx` reaches no user database and no
   `stat` (04 §2). The alternative — resolving names at plan time through a side channel —
   would make `actions()` depend on the host's `/etc/passwd`, which is the thing 04 §2
   forbids. `chown-actions-names` is the golden for the name case; `chown-actions-1`,
   `-group-only`, `-recursive` are the numeric ones (one per row of card §5).

## Open questions, and the review's answers (round 1)

1. **The `:` marker in `new_owner`: removed.** `new_owner` is now GNU's `spec` text and
   nothing else — `4` for `:4`, which is what `chown-core.c:120-137` builds — and the
   wording that distinguishes `chown 4 f` from `chown :4 f` comes from the request, as it
   does in GNU (`describe_change`'s `user ?`/`group ?`, `chown-core.c:176-196`), read from
   the arguments by `text::parts_of_request`. The schema is append-only after the merge, so
   this could not wait: a field reading `4:` tells anyone filtering on it "owner 4, empty
   group", which is a string GNU never prints.
2. **`--from`'s ids as attributes: no.** `--from` narrows the change; it is not part of
   what is asked for, and a policy decides on what is asked for. `actions()` stays as it
   is (deviation 1 above for the ids of the request).
3. **`--from` before the operands (difference 2): accepted as it stands.** No core change,
   and no change here: every command line that has operands GNU would have used agrees.
4. **A failed dereference (difference 3): `old_owner: null` and the short line, as it
   was.** Not the reference's uninitialized ids: that would mean inventing a value to
   print, which the field's help text would then have to explain.

## G10 numbers

Card §10 waives G10 ("trivial or side-effect only") and asks for one timing in NOTES.md
instead. The gate ran `benches/bench.yaml` anyway (hyperfine, 3 warm-up + 10 measured runs
in the reference container, a fresh writable copy of the corpus per run), and `GATES.md`
is the record of the last one:

| row | wall | GNU 9.4 | ratio | peak RSS | limit |
|---|---|---|---|---|---|
| `chown-R-tree` (`-R : tree-10k`, 11 001 paths) | 45.54 ms | 43.05 ms | **×1.06** | 5632 KiB | 11 776 KiB |
| `chown-Rv-tree` (same, 11 001 report lines) | 293.77 ms | 250.96 ms | **×1.17** | 5888 KiB | 12 288 KiB |
| `chown-R-from-no-match` (`-R --from=1:1 :`, nothing changed) | 34.51 ms | 33.26 ms | **×1.04** | 5632 KiB | 11 776 KiB |

At the round-0 tip the same three rows were **×1.17**, ×1.18 and **×1.17** at 52.04 ms,
294.87 ms and 38.14 ms. The two rows that do no reporting got about ten per cent faster
(52.04 → 45.54 ms, 38.14 → 34.51 ms) and their ratios went to ×1.06 and ×1.04, which is
the path resolution api-0.56 removed — the same move `chmod` made at api-0.55. The run before that one was ×1.21, ×1.20
and ×1.13 with 5632 KiB, so the spread between gate runs is a few percent and the ceiling is
not near.

The rows use the specification `:`, which asks for neither an owner nor a group and always
succeeds, so no row depends on the container's uid and every run is the same walk. The work
is 11 001 `fchownat` calls, 11 001 `statx` calls through held descriptors and one listing
per directory; the middle row adds 11 001 report lines, which is where the extra 250 ms is
and why its ratio did not move: nothing in the walk's syscalls changed there. The RSS is the
gvnix binary's own baseline, the same 5632 KiB every applet measures, well under the 2×+8 MiB
ceiling. The walk now does one syscall per entry where the reference does one, and the only
call it makes by path is the operand's own.

## Notes for the reviewer

* `src/args.rs` is the option table and the traversal rules; `src/upstream/userspec.rs`
  is the owner/group parser (the only file with an "upstream" name, and its header says
  which four rules follow GNU's `lib/userspec.c` rather than uutils'); `src/run.rs` is
  the walk; `src/text.rs` is the report line. Each of those four files opens with the
  GNU file and line ranges it implements.
* `applets/chown/tests/golden/text.yaml` has a header explaining the name-pinning rule
  and, for each case that prints a name, which id it pins. `tests/gnu-diff.yaml` has the
  two omissions and their measurements.
* The row for a file whose `stat` failed is `changed: null` with `old_owner: null`; the
  row for a `--from` miss is `changed: false`, because GNU's `do_chown` is false and
  `changed` is `do_chown && ok && …` (`chown-core.c:497-501`). That distinction is what
  makes `--sql "WHERE changed"` mean what `-c` means.
* One thing that looks like a trap and is not: `chown`'s default really is
  `--no-preserve-root` (`chown.c:157`, `bool preserve_root = false`, the same initial value
  `chmod.c:423` has), so `chown -R 0 /` walks `/` and only an explicit `--preserve-root`
  refuses it — which is what GNU's own help line says (`chown.c:110`,
  `do not treat '/' specially (the default)`). It cost us a G9 finding all the same: the
  input `.`, `/`, `-R`, `!` is a valid command line — the `.` spec takes GNU's
  `'.' should be ':'` warning path — whose second operand is `/`, and it runs for tens of
  seconds here and in the reference, over libfuzzer's 5 s per-input limit.
  `fuzz/fuzz_targets/fuzz_args.rs` explains that and keeps absolute operands out of the
  mutation, which is what `find`'s target does for the same reason.
