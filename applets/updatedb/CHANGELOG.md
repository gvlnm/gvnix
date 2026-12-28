# `updatedb` changelog

## 0.1.2 — an index of the whole computer

- **`updatedb` without `-U`, and `-U /`, store `/etc`, not `//etc`,** as plocate does (`path_plus_slash`,
  `updatedb.cpp:572`). With the second slash no folder of `-e` and `PRUNEPATHS`, no file system of `-f` and
  `PRUNEFS` and no bind mount was left out below `/`, so `/proc` and network disks were in the index, and
  `locate /etc/hosts` said `//etc/hosts`. Run `updatedb` again to have a right one. `-v` prints `//etc`,
  because plocate's does.
- `depth` of the entries of `/` is 1.
- Windows: paths are `C:\Users\me`, not `\\?\C:\Users/me`, and `-e c:/users` leaves out `C:\Users`.

## 0.1.1 — the shared walker, plocate's `EMFILE`, and a directory of 1 000 000 files

- **The walk is the core's.** `src/walk.rs` is a `Visitor` for `ctx.walk` with
  `Follow::Never` and `open_children_first` (04 §4, 08 §5.1, `docs/ideas/walker.md`'s first
  migration) where it was a hand-rolled recursion. `Visitor::listed` is where a directory's
  order lives: the listing is reported in `readdir`'s order (`-v`'s lines, `updatedb.cpp:654-655`),
  then sorted by name and every entry stored in that order (`:757-760`), and only its directories
  are left in the list the walk opens (`:762-772`). `Visitor::enter` answers the path, bind and
  filesystem prunes, which is where the walker decides what to open at all, so a pruned directory
  is never opened. Nothing below the root is opened, listed or stat'ed by path; the root's own
  `open_dir` stays, because its failure is the run's `perror(".")` and exit 1 (`updatedb.cpp:822-826`)
  and a walk that has begun cannot tell that open from a child's. Golden, `locatediff` and
  `gnu-diff` cases are unchanged and pass: 85 golden, 32 locatediff cases 0 different, 43 gnu-diff
  cases identical.
- **A directory whose opens run out of descriptors is refused as plocate refuses it.** An open
  answering `EMFILE`/`ENFILE` (`WalkError::Open`) prints a `perror` of the child's own path and
  the hint naming the doubled soft limit — plocate's two lines, unbalanced backtick included —
  exits 1, and leaves no database, where 0.1.0 lost the subtree in silence
  (`updatedb.cpp:678-748`, `util.h`'s `exit_on_error`; NOTES.md 14 has the measurement of the
  reference, taken on the pinned image at `nofile` 32 and 128). Any other errno from that open is
  still silence. The soft limit is read from `/proc/self/limits`, applets having no `getrlimit`.
  `tests/emfile.rs` is new: it lowers `ulimit -n` in a `sh` that then `exec`s the binary, with
  `GVNIX_TEST_DIR_FDS` lifted above the limit so the walk wants one descriptor per subdirectory as
  plocate's builder does; its other two cases are the same tree with the API's own budget (loses
  no subtree, refuses nothing) and with the limit untouched (writes the database).
- **Memory is bounded by the largest directory's listing, not by its entries.** Rows are built,
  reported, stored and dropped one at a time inside `listed`; what a directory holds across its
  sort is the walker's listing — a name, a `d_type`, a `d_ino` — and no `FileMeta`. Over a
  directory of 1 000 000 empty files (`release`, `/usr/bin/time -v`): peak RSS **477 440 KiB
  before, 90 112 KiB after**, wall 9.41 s against 8.02 s, and the million stored rows identical
  in content and in order, dumped from both databases and compared. The cost is one extra `lstat`
  per entry on a `-v` run, because a directory has two orders and 0.1.0's `Vec` was what let it
  measure an entry once (NOTES.md 9, 13, 15).

## 0.1.0 — unreleased

- Initial implementation.
