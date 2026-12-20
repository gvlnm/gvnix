# `updatedb` notes


## Known differences from GNU

Reference: plocate 1.1.19's `updatedb` (`tests/gnu-ref`, image `gvnix-gnu-ref:72a9779a6837`).
Each of these is a decision of the card, cited where it is; the ones the card leaves open are
marked.

1. **The database is gvnix's own.** `gvnix.locate@1` (sqlite through `gvnix snapshot`), not
   plocate's compressed suffix-array file. So an gvnix database feeds `gvnix locate` and nothing
   else, and plocate's `locate` cannot read it or vice versa — the formats are not
   interchangeable in either direction. (Card §2, §7.)
2. **The default output is this week's file in the caller's place**: `$GVNIX_HOME/locate/
   <week>.sqlite` at `0600` for a user, `/var/lib/gvnix/locate/<week>.sqlite` for root.
   plocate's default is `/var/lib/plocate/plocate.db`, which a non-root run answers
   `/var/lib/plocate/: Permission denied`. With no `-o` the run also trims the week list —
   `--keep N` (default 4) and `--plain N` (default 2), weeks beyond the plain count going to
   zstd — which is §2's housekeeping and has no plocate equivalent; both options are refused
   with an explicit `-o`, since a named file is not a week list. (Card §2, §7.3.)
3. **`-l`/`--require-visibility` is accepted and inert.** plocate's default makes the builder
   `fchown` the new database to the `plocate` group at mode `0640` (`updatedb.cpp:809`,
   `database-builder.cpp:512`) and store per-entry visibility, so that `locate` may answer from
   a setuid helper without leaking unreadable paths. gvnix's database belongs to whoever wrote
   it and `gvnix locate` runs as them, so there is nothing to grant. One consequence for the
   tests: a non-root plocate run with visibility on fails at that `fchown`
   (`fchown: Operation not permitted`, exit 1) wherever gvnix succeeds, so every `gnu-diff` and
   `locatediff` row that reaches a write carries `-l 0`. (Card §7.1.)
4. **`-b`/`--block-size` is accepted and inert** — it sizes a compression block in a format
   gvnix does not write. plocate accepts any value the integer parser takes; gvnix accepts and
   ignores the same values, so `-b x`, `-b -1` and `-b 1x` are not errors on either side.
   (Card §7.1.)
5. **`-D` and `--debug-pruning` are refused** ("not supported by gvnix yet"), because what they
   dump is statistics of plocate's own index. Nothing else in plocate's `getopt` string is
   refused. (Card §3, §7.)
6. **`-h`/`--help` and `--version` print gvnix's text.** The help *is* plocate's `help()` text,
   measured from the reference image, with the differences above said inside it and its `-o`
   line describing gvnix's default place; `--version` prints
   `updatedb (gvnix 0.1.0) (plocate 1.1.19)` where plocate prints its copyright and the GPL
   notice. Neither is a `gnu-diff` row, as in `du` and `stat`. plocate's `-h` prints no version
   line, so neither does gvnix's, and the option list the applet keeps next to its usage
   (`args.rs`'s `HELP_OPTIONS`, clap's `after_help`) uses plocate's wording and does not invent
   short options plocate's optstring (`U:Ve:f:hl:n:o:vb:D`) does not have: `-B`, `-F`, `-N` and
   `-P` are `invalid option` there and here.
7. **An `-o` naming a directory or another non-regular file fails with gvnix's words, not
   plocate's.** plocate's builder opens the output as its *previous* database first, so
   `-o somedir` answers `pread(header): Is a directory` and then `linkat: File exists`, and
   `-o /dev/null` answers `pread(header): Invalid argument`; gvnix's writer answers
   `updatedb: somedir: Is a directory`. Same refusal, same exit 1, and the failure plocate
   reports is of its file format rather than of the walk. An `-o` whose *directory* will not
   take it is matched exactly, including the bare `perror` of the directory with the trailing
   slash and no program name, before the walk prints a single line.
8. **A root that exists but is not a directory** is plocate's late failure: the database is
   already built by then, and `main`'s failed `opendir` of the root is `perror(".")` — so the
   message names `.`, not the root (`updatedb.cpp:822-826`). gvnix says the same. A root that is
   simply not there fails earlier and differently on both sides, in the option parsing
   (`No such file or directory: invalid value `x' of --database-root`, the value in
   backquotes).
9. **Every run reports rows.** plocate prints nothing unless `-v`. The rows go out in
   `readdir`'s order — where plocate's `-v` prints from, before its sort (`updatedb.cpp:654-656`)
   — and the database file is written in plocate's sorted order all the same; `--sql`'s
   `ORDER BY` is how to ask for another order out. A row consumer that stops ends the walk with
   no database written. (Card §5.)
10. **No incremental update.** plocate re-reads the output file as its old database and its
    trained dictionary to index a delta (`existing_db`, `dict_builder`); gvnix writes the week's
    database from the walk each time. What a user can see of this is the time an `-o` of an
    existing file takes, and that plocate's second run can differ from its first where a
    directory's times are involved. (Card §2; the card's own §7 does not list it — the format
    difference makes it unavoidable.)
11. **Exit 126**: a run the policy refuses stops at 126 before anything is read. plocate has no
    policy layer, so there is no reference for it.
12. **The database being written is a named file here, an anonymous one there.** plocate stages
    it with `O_TMPFILE` (`database-builder.cpp:482-497`): no directory entry, so `readdir`
    never meets it and a run cannot index its own output. gvnix's core writer makes a real name
    beside its target (`.out.db.tmp-<pid>`), and gvnix opens the writer *before* the walk, so a
    run with `-o` inside `-U` would otherwise print and store the file it is writing. The walk
    therefore leaves the output directory's staging names out (`db::staged`,
    `walk::WalkOpts::skip_in`); the three `-v` rows of `tests/gnu-diff.yaml` that write into
    the tree are what says so. A staging file a killed run left behind is passed over the same
    way, and plocate cannot leave one. CONTRACT_REQUEST.md asks for the anonymous file, which
    would make the rule unnecessary.


13. **plocate stats no files; we stat every path, because the card's file has columns plocate's
    has no room for.** Card §4 wants `size`, `mode`, `uid`, `gid`, `mtime`, `ctime`, `inode` and
    `nlink` for each row; plocate's database stores names and directory structure and nothing
    measured, so its walk takes `d_type` from `getdents64` and reaches for `stat` only when the
    listing answers `DT_UNKNOWN` (`updatedb.cpp:637-649`) — which on a normal file system is
    never. `strace -c` of our run over `tree-200k` (202 201 paths) counts **204 405 `statx`**: one
    per path plus one per directory, the minimum, each `fstatat`-style against an open directory
    handle (`walk.rs`'s `DirHandle::metadata_at(name, false)` for an entry, the walker's own
    `Entry::lstat` for a directory — never a path-rooted stat except the root's own open).
    That is where §10's wall budget goes, and it is not recoverable in this applet. Since 0.1.1
    `-v` doubles the per-entry half of that count, because the two orders its rows are read in
    are the two orders a directory has (15).

14. **A directory whose subdirectories are more than the process may open file descriptors.**
    plocate opens every subdirectory of a directory before descending into the first
    (`updatedb.cpp:678-748`, under the comment "Hopefully, we won't go out of file descriptors
    here"; the builder keeps one fd per directory of the walk in its `dir_fds`, and those are
    what fill the table) and puts no ceiling on that set. An open
    that answers `EMFILE`/`ENFILE` ends the run where it stands, in `util.h`'s `exit_on_error`:
    a `perror` of the *child's* path, with no program name in front of it, then a hint naming the
    doubled soft limit — with plocate's own unbalanced backtick:

    ```
    /work/tree/d0026: Too many open files
    Hint: Try `ulimit -n 64 or similar (current limit is 32).
    ```

    exit status 1, and no database at all: the run stops before the builder's `commit()`, so its
    anonymous file is discarded. Measured on the pinned image over a directory of 500
    subdirectories with the container's `nofile` lowered: `--ulimit nofile=32` fails at `d0026`
    and names 64, `--ulimit nofile=128` fails at `d0122` and names 256 — that is, plocate is at
    its limit once it holds roughly `nofile - 6` directory descriptors, and the number in the
    hint is twice the *soft* limit. Any other errno from that open stays silent: an unreadable
    child keeps its row and loses its subtree, which is §2's "walk as the invoking user"
    (`an_unreadable_directory_is_passed_over_in_silence`).

    gvnix 0.1.1 answers `EMFILE`/`ENFILE` with those same two lines, status 1, and the writer
    dropped so that no file appears (`walk`'s `Visitor::error`, `Walked::failed`). It is brought
    there less often than plocate is, and that is the walker's doing rather than the applet's:
    the shared walker's descriptors are capped by `gvnix_applet_api::dirfd`'s budget at a quarter
    of the soft limit (at least 8, at most 256), so the 2000-subdirectory directory that stops a
    `ulimit -n 1024` plocate costs gvnix some reopens and loses nothing. Where a directory open
    genuinely does answer `EMFILE`/`ENFILE` — the process is short of descriptors for another
    reason, or the system is (`ENFILE`) — 0.1.0's silence lost the subtree; 0.1.1 refuses the run
    as plocate does. `tests/emfile.rs` puts the applet there with the budget knob
    (`GVNIX_TEST_DIR_FDS`, raised above the limit, so the walk holds a descriptor per
    subdirectory as plocate's does) under a lowered `ulimit -n`; it is not a golden case because
    the golden `Case` has no way to lower a resource limit of the case it runs
    (`xtask/src/golden.rs`, `#[serde(deny_unknown_fields)]`; `xtask/src/locatediff.rs` can, since
    it builds a shell script, and a `nofile:` knob there is the follow-up this row would want).
    When the limit is not a number — `RLIM_INFINITY`, or no `/proc/self/limits` to read — gvnix
    prints the `perror` line on its own, where plocate's infinity branch prints a hint reading
    `<something large>` and `unlimited`; no harness run reaches an infinite limit, and the number
    gvnix prints comes from `/proc/self/limits` the way `sort`'s `--batch-size` ceiling does.

15. **What one directory costs, and how many times an entry is `lstat`ed.** 0.1.0 held a
   directory's whole listing while it sorted it — a `Vec` of every entry, each carrying a
   complete `FileMeta` and a complete path — so the one place the walk grew was with the size of
   the largest directory. 0.1.1 holds the walker's listing instead (a name, a `d_type` and a
   `d_ino` per entry), sorts that, and builds, reports, stores and drops each row inside the
   callback that sorted it. Measured over a directory of 1 000 000 empty files — a tree no gate
   uses, generated for this row and removed after it, `release` profile, `/usr/bin/time -v`, the
   same command twice with the two binaries: peak RSS **477 440 KiB before, 90 112 KiB after**,
   wall 9.41 s against 8.02 s, and the million stored rows identical: `path,name,depth,kind,
   size,mode,uid,gid,mtime,ctime,inode,nlink,target from rows`, dumped from both databases in
   stored order, `cmp`s equal (the files themselves differ in their `meta` header alone).
   The listing of one directory is what the 90 MiB is, and it is the only part of the walk that
   scales with a directory: the same 1 000 000 files spread over 1 000 directories of 1 000,
   same binary, same command, peak at **12 288 KiB** in 5.61 s. Bound by the largest directory,
   not by the tree —
   which is the claim "The shape of a run" makes, now measured on the shape that can show it.

   The price is one `lstat` per entry on a `-v` run where 0.1.0 spent one. A directory has two
   orders (9): `-v`'s, which is `readdir`'s (`updatedb.cpp:654-655`), and the file's, which is
   name order (`:757-760`) — and a row is built from the `lstat`, which 0.1.0 could read once
   because the entry it measured was still in the `Vec`. Measured with `strace -f -e
   trace=statx` over a tree of 40 empty subdirectories: 128 `statx` quiet, 168 with `-v`, 41
   names stat'ed twice. 22 of the 32 `locatediff` cases run `-v`, which is where those syscalls
   go; the quiet run, which is `benches/bench.yaml`'s shape, still stats each entry once.
   plocate pays one pass because it keeps its `struct entry` per directory, which is also why
   `G10` records GNU at 152 400 KiB where it records gvnix at 10 752 KiB over `tree-200k`.

## The shape of a run

The walk stores as it goes — one `lstat` per path, one row into the writer, then dropped — so
what a run holds is one directory's entries plus one open handle per level of the tree, not a
function of the tree's size. plocate works the same way, and it is not a detail: `/` on the
host this was developed on has 29 511 941 paths a user can read, and a `Vec` of every path at
a few hundred bytes each is gigabytes. Over a fixture of 303 061 entries (303 060 rows, the
root not among them), writing the same database in the same order. Checked `rowid` against
`rowid`: 303 060 rows identical and the directory table identical, both between the two shapes
below and between the quiet run and the `-v` run — the fast path of §9.1 changes no byte of the
file. The only difference in the two files is the command line recorded in `meta`:

| | rows kept in a `Vec` | streaming | plocate 1.1.19 |
|---|---|---|---|
| peak RSS | 145 408 KB | 28 672 KB | 27 136 KB |
| wall clock | 2.91 s | 2.43 s | 1.24 s |

What is left of the time is in the writer: our database is sqlite (`gvnix.locate@1`, card §2)
and plocate's is a compressed byte stream, so a row costs a prepared `INSERT` here and a
`push_back` there. Memory is the half `G10`'s `peak_rss_ratio` measures, and it is now of
plocate's order.

0.1.1 moved the walk onto `ctx.walk` (04 §4, 08 §5.1) and took the last of the `Vec` out of it,
so the streaming column above is now the only column: what a run holds is the walker's listing
of the directory it is in, plus one open handle per level of the tree, and the rows pass through
one at a time (15). The handle of every level is the walker's business, budgeted by
`gvnix_applet_api::dirfd`; `open_children_first` is what keeps plocate's descriptor shape, and
with it plocate's `EMFILE` (14).

04 §9.1 the other way round: when the sink renders text with our own `text::Quiet`, a row would
render to no bytes at all, so the walk builds none (`WalkOpts::wants_rows`). That is a fast
path allowed by identity of output — here the identity is that neither path writes a byte.
`GVNIX_TEST_FORCE_ROWS=1` makes the sink read rows instead, so G4 and G7 still put every case
through the row path, and `text::tests` compares the two streams.


## What a 200k-path run costs, measured (deep stage, round 2)

`cargo xtask bench updatedb` on the release build, `tree-200k`, `-l 0`, `writable: true`:

| | gvnix | plocate 1.1.19 | card §10 |
|---|---|---|---|
| wall | 679.71 ms | 226.68 ms — **3.00×** | ≤ 2× ✗ |
| peak RSS | 10 496 KiB | 152 400 KiB — 0.07× | reported, rows stream ✓ |

Inside our own 555 ms host run of the same tree (one binary, two experiment switches fitted and
removed, never committed): walk only 85 ms, walk+stat 370 ms, walk+row store 270 ms. And the
syscalls measured where they are cheap or dear: 740 ns for a dirfd-relative `statx` of a basename,
1.63 µs for `stat`, 1.81 µs for an absolute `statx`, `statx` and `fstatat` within 8% of each other.
So: ~150–290 ms of kernel `stat` time that plocate does not spend at all, ~185 ms in the core's
`snapshot::Writer::add`, ~85 ms of ours. `CONTRACT_REQUEST.md` §3 and §4 carry both, with the
`io_uring` route that would buy the 2× without dropping a §4 field. `max_ratio_wall` is still the
card's 2.0 in `benches/bench.yaml`: the row fails rather than hides.

The row itself was the round's real bug: `benches/bench.yaml` said `args: ["-U"]` — `-U` with no
value — so `updatedb-1` had never run, in any round, and round 1's streaming work had never been
measured. `G10`'s "benchmark did not run" was that, not a slow walk.


## Deliberate deviations (approved by Claude)

1., 2., 3. and 4. above are the card's decisions (§2's database and place, §7.1's inert `-l`
and `-b`), not drift. Nothing outside them: the option parsing, the prunes, the refusals and
`-v`'s order are plocate's, and `tests/gnu-diff.yaml` (43 rows) and
`applets/updatedb/tests/locatediff.yaml` (32 cases) compare them side by side.


## Open questions for review

- ~~A directory with more subdirectories than the process has file descriptors.~~ Answered in
  known difference 14 (0.1.1): plocate's two lines, its status and its absent database, measured
  against the pinned image; `walk.rs`'s `Visitor::error`, `tests/emfile.rs`.

- `xtask`'s generated `edge-stdin-*` rows (`xtask/src/edge.rs:67-79`) run the applet with no
  arguments at all, which by the card means indexing `/`: 29 511 941 readable paths on this
  host. `G9` went green in deep round 2 (48 edge cases, 600 s of fuzzing, no findings), so the
  streaming walk settled these rows where they are run. Locally they still report `hang`, and
  that is this laptop's `/` rather than the applet: no implementation of `updatedb` clears 29
  million paths in the harness's 30 s here. The `CONTRACT_REQUEST.md` §1 ask — let a
  walk-the-world applet pin the generated rows' arguments — still stands, because a row that
  walks the developer's whole file system is a poor edge case whatever its timeout.
- `updatedb.prune` and the weekly `updatedb.write` each name *both* places the week file can
  live in (`/var/lib/gvnix/locate` and `$GVNIX_HOME/locate`) because the applet asks the core for
  "this week's file in the locate place" and cannot know which one it will get. Is a
  two-resource action the shape the authorization layer wants, or should the applet resolve the
  place itself and name one?
- Whether `-l` should be refused outright rather than accepted-and-inert. The card says accept
  (§7.1); plocate's own behaviour of chowning to a `plocate` group has no gvnix meaning, and a
  user who means "make this database group-readable" would get silence. `--help` says it in
  words; is that enough?
- Should `G10`'s wall half of §10 be measured against plocate as it runs in production — root,
  visibility checking on? The container cannot run it that way: `exec::docker_run` passes
  `--user $(id -u)` and plocate `fchown`s the database to the `plocate` group at
  `database-builder.cpp:480-512`, so the row has to pass `-l 0`, and `-l 0` also switches off the
  visibility machinery whose per-entry cost I did not measure. What I *did* measure is in the
  table above, and it is enough to show where our 680 ms goes; whether the card's 2× was meant
  against plocate with that machinery on is a question for whoever owns the card
  (`CONTRACT_REQUEST.md` §4). `max_ratio_wall` stays at 2.0 meanwhile, so the row fails rather
  than hides.
