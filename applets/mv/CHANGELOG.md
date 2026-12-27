# `mv` changelog

## 0.1.4 — paths with `\` on Windows

- On Windows, `mv C:\a\f.txt C:\b` works. It took `\` for a part of the name and failed.
- There, a path that is written with `\` goes on with `\` (`C:\a\b`); it was a mix (`C:\a/b`).
- No change on Linux and macOS.

## 0.1.3 — a move to another file system keeps its directories open

- Security: while a directory is copied to another file system, every file, link, hard link,
  mode, owner, time and attribute is reached through the open source and destination
  directories. Another user who swaps a subdirectory of either for a symbolic link can no longer
  redirect the copy, or have the link's target copied (CVE-2026-35364 in uutils). GNU mv 9.4 loses
  both races.
- Security: the same when another real directory or file is put at the name. The owner, mode and
  times go to what was made; a source directory that is not the one looked at is skipped; a
  further hard link must be the file that was copied; and the removal of the source enters only
  directories that were copied.
- Security: an existing target directory is entered once, and every operand goes into it. One
  swapped for a link after the first operand redirected the rest. GNU's does not have this.
- A directory whose listing ends with an error is not removed from the source: what the listing
  left out had not been copied.
- On Windows (experimental) a move to another drive works.
- FIFOs, sockets and, with the privilege for it, devices are made anew on the other file system,
  as GNU's mv does. They were refused.
- A tree deeper than about 2 000 directories can be moved to another file system.

## 0.1.2 — unreleased

- Security: moving a directory to another file system no longer tries a `rename` for each file in
  it. With a link swapped in for a subdirectory of the source while the move ran, that rename took
  files out of the directory the link points to. (GNU's has the same fault with `mv DIR INTO/`,
  not with `mv DIR NEWNAME`.)
- Something that appears at the name of a file about to be copied, inside the new directory, is an
  error and is left alone. GNU's replaces it. (The second and later names of a hard-linked file
  still replace what is there, as GNU's do.) On a file system that ignores case this also reports
  two source names that differ only in case, where GNU's keeps one of the two files.
- Extended attributes (`user.*`) are kept when a move goes to another file system (CVE-2026-35354
  is uutils' version of this).
- `tests/security.yaml`: CVE-2026-35351, 35354, 35364 and 35365, and more races.

## 0.1.1 — unreleased

- Moving to another file system: when the destination cannot keep the times, the owner or the
  mode, `mv` prints GNU's message and exits 0, as GNU does. It exited 1, although the move had
  succeeded.
- When the mode cannot be set, `mv` now says so: `preserving permissions for ‘NAME’: …`. It said
  nothing before.

## 0.1.0 — unreleased

First implementation. Spec card: `docs/applets/mv.md`; GNU 9.4 is the behaviour,
uutils 0.12.0 is the starting point for `command()` (see `UPSTREAM.md`).

- `args.rs`: `command()` from upstream's `uu_app()`, in GNU's `long_options` order;
  `parse()` walks the raw arguments the way `mv.c`'s `getopt_long` loop does, so the
  last of `-f`/`-n`/`--update=all|none` wins, a second `-t` and `-t` with `-T` are
  diagnosed where GNU diagnoses them, and `--update=PARAMETER` is matched by
  `xargmatch` (unambiguous prefixes accepted, ambiguous ones named in table order).
  `-i`, `-b`/`--backup`, `-S`/`--suffix`, `-Z`/`--context`, `--debug`, `--no-copy`
  and `--exchange` are listed in `--help` and refused. `USAGE_EXIT` is 1
  (`mv.c:281`, `usage (EXIT_FAILURE)`).
- `run.rs`: the operand layout of `mv.c:443-553` — two operands, `-t DIR`, `-T`, and a
  last operand that is a directory — with the rename attempted before that decision
  (`mv.c:464-467`) and `--strip-trailing-slashes` applied after it (`mv.c:505-507`).
  The move itself is `copy.c` in move mode: a no-replace rename; for `EXDEV`, a copy
  that keeps the mode, the times, the owner and the hard-link groups, walks the
  directory in `d_ino` order, and announces every copy before `rm` removes anything;
  the source is removed with `rm`'s post-order and wording. The gnulib name helpers
  (`last_component`, `base_len`, `file_name_concat`, `same_name`,
  `strip_trailing_slashes`) are reimplemented over bytes, because the diagnostics
  print names as they were written.
- `schema.rs`, `plan.rs`, `actions.rs`: `coreutils.mv@1` (`src`, `dst`, `op`) and the
  card's three actions — `mv.move` (Write, the destination), `mv.remove_source`
  (Delete, each source), and `mv.overwrite` (Delete, the destination) only with `-f`.
- `text.rs`: GNU's `-v` wording with gnulib's `quoteaf` quoting, one implementation
  shared by the text and rows paths.
- The tree walks (copy and removal) use an explicit frame stack instead of recursion, and
  a copied directory is widened to `S_IRWXU` while its contents are written (both found
  by fuzzing and by measuring against the reference; the unit test
  `an_unwritable_source_directory_is_left_where_it_is` pins the second).
- Tests: 48 unit tests; 193 golden cases over five suites (text 40, structured 18,
  pipeline 10, errors 71, edge 54) recorded from GNU 9.4, including every case id the
  card requires; a 177-row `cargo xtask gnu-diff mv` matrix, all identical; 90 of
  upstream's 140 tests ported, the other 50 listed with reasons in `UPSTREAM.md`, two
  left ignored for the missing `mknod`.
- Known differences from the reference: a FIFO cannot be re-created on another device,
  and extended attributes are not carried across a copy. Both are contract gaps, not
  design choices — `CONTRACT_REQUEST.md`, and `NOTES.md` for the measurements.

Review round 1 (of `0.1.0` at `25a433b`; the branch stays at 0.1.0, not merged yet):

- `run.rs`: the removal phase of a cross-device move walks the source by directory
  handle (`AuthFs::open_dir`, `DirHandle.entries/metadata_at/open_dir_at/remove_at`,
  api-0.53) instead of resolving each name by path again, as `rm`'s `fts` does; each
  `RmFrame` owns its directory's handle, and the handle opened for a directory is
  compared with the `(dev, ino)` that directory was described as — the copy's for the
  source, the parent's `fstatat` for an entry — and on a difference the walk does not
  descend and answers the `ENOENT` that `fts_safe_changedir` calls "disinformation"
  (lib/fts.c:2039-2098). Display paths, the listing order and the ancestor marking
  are unchanged. Found by review round 1, FINDING 1: with `t/a` renamed and replaced
  by a link to `victim` during `mv t /dev/shm/…`, 13 of `victim`'s 20 000 files
  went away where the reference leaves all of them.
- `run.rs`: the mode a copied directory was widened to is put back on **every** exit
  from it, including the one where the source could not be listed
  (`copy.c:3246`, `delayed_ok`) — `mv -v u X/` with `u` at mode 000 left `X/u` at
  700 where the reference leaves 000 (FINDING 4).
- Tests: every scratch directory, unit and ported, is a guard that chmods the tree
  back to `u+rwx` and removes it, and reports a removal that failed (FINDING 2:
  413 `/tmp/gvnix-mv-unit-*`, 74 `/dev/shm/gvnix-mv-unit-*` and 95
  `/dev/shm/gvnix-mv-test-*` left behind, 21 of the last holding a mode-555
  directory); `test_special_file_different_filesystem` no longer uses the fixed name
  `/dev/shm/tmp`; two tests are added (`a_source_directory_swapped_for_a_link_mid
  removal_stays_in_the_tree`, `an_unreadable_source_directory_keeps_its_mode`), so
  50 run. `fuzz/fuzz_targets/fuzz_args.rs`: the comment now says the sandbox
  (api-0.52, api-0.54) is the protection and the hand guard is for useful inputs
  (FINDING 3). `NOTES.md`, `PR.md`, `GATES.md`, `CONTRACT_REQUEST.md` §0 updated.

Review round 2 (of `0.1.0` at `920c6f1`, `mv-review` round 2; the branch stays at
0.1.0, not merged yet). Merged first: `api-0.78` and `api-0.79`
(`WriteHandle::set_mode`/`set_owner`/`set_times`, `AuthFs::open_read_nofollow`) and
the card (§2's last row and §7 item 4, `Input ports: in`).

- `run.rs`: the copy of a file to another device goes through descriptors, as
  `copy_reg` does (FINDINGS 1 and 2, both blocking, security). The source is opened
  `O_NOFOLLOW` and its `fstat` compared with the `lstat` that chose the branch
  (copy.c:1258-1283; on a difference GNU's `skipping file %s, as it was replaced
  while being copied`, and the entry fails); the destination is *created*
  (`WriteOpts {create, exclusive, mode}`, no truncate) with
  `dst_mode & ~omitted_permissions`, i.e. the source's permission bits with group
  and other off until the owner is set (copy.c:1450-1457, computed at
  copy.c:2899-2904 with `preserve_ownership = true` from `mv.c:134`), and an `EEXIST` is reported as
  the reference's, since `x->move_mode` skips the dangling-link retry (copy.c:1460-1489);
  the times, ownership and mode then go to the `WriteHandle` in copy.c's
  order, never by path. Measured with `mv-review/dstrace.py` (an attacker keeps
  planting `dst -> victim`: 299 of 300 runs overwrote it before, 0 after; the
  reference 0) and `mv-review/srcrace.py` (`f` and a link to `secret` exchanged:
  84 of 400 delivered `secret` before, 0 after; the reference 0).
- `run.rs`: one decision for a failed chown (`set_owner`, `chown_failure_ok`) that
  also answers whether the owner was set, and `mode_after_owner(mode, owner_set)`
  for the mode that follows: `S_ISUID | S_ISGID | S_ISVTX` come off when the owner
  could not be set (copy.c:1645-1658, copy.c:3264-3277) — for a file, a directory and
  `restore_dir_attrs`. A setuid file of another user moved by you across devices
  used to become setuid *you* (FINDING 3); `mv-review/setuid.sh` in the reference
  container now says `755 755 755` and `777` for a `6777` directory, as GNU does.
  The mode decision is a pure function, so it is unit-tested without another user's
  file.
- `args.rs`, `lib.rs`, `run.rs`: the prompt `mv` issues with **no option** before
  replacing a destination the user cannot write, on a terminal (FINDING 4, blocking,
  data loss): `abandon_move`'s `I_UNSPECIFIED && x.stdin_tty && !writable_destination`
  (copy.c:2061-2076), `overwrite_ok` with GNU's `strmode` (copy.c:1987-2013) and
  `yesno()` reading a line of stdin. `MvArgs.stdin_tty` comes from `ParseCtx`
  (api-0.53); `META` becomes `input: Bytes`, `inputs: [IN]` as the card now says.
  `-f`, `-n`, `--update=…` and their last-wins order are unchanged:
  `mv-review/prompts.py` (540 runs, stdin a pty and a pipe) now differs only in
  `--help` (6 runs).
- `args.rs`: the `--update` refusal quotes the option and the value list by the
  run's locale (`quote_arg`/`QuoteStyle::Locale`), as `du` and `ls` do for their
  `xargmatch` tables (FINDING 5c); under `LC_ALL=C` GNU uses ASCII throughout.
- `run.rs`: `cannot open '%s' for reading` (copy.c:1263) and, for a name ending in
  a slash that cannot be created, `ENOTDIR` instead of `EISDIR` (copy.c:1491-1495)
  (FINDINGS 5a, 5b). `mv-review/xerr.sh`: 35 cross-device cases, 0 differ.
- Tests: 56 unit tests (the two race shapes of `dstrace.py`/`srcrace.py`, the
  mode decision, the unreadable-file wording, the tty prompt with both answers plus
  `-f` and a pipe) and 91 of upstream's 140 ported —
  `test_mv_prompt_unwriteable_file_when_using_tty` is now one of them
  (`gvnix-test` does hand a stage a real pty, and none of the three prompt tests
  uses `-i`; UPSTREAM.md's row is corrected). The test guards' `chmod_rwx` changes
  only directories: `set_permissions` follows a symbolic link, so a link out of the
  scratch used to have its mode changed (the review's not-blocking item).
- `NOTES.md`: "Review round 2 — the answers", with every measurement above.

Review round 3 (of `0.1.0` at `92a5961`, `mv-review` round 3; the branch stays at
0.1.0, not merged yet). Merged first: `origin/main` (`applet/id` 0.1.0, api-0.79
under it). Nothing here needs a core change. The difference in exit status that the same
measurement showed is corrected in 0.1.1.

- `run.rs`: `failed to preserve ownership for` quotes the name where the reference
  quotes it (item 4, blocking, wording). The `chown_failure_ok` block is written
  twice in `copy.c` and the copies differ in that one place: `set_owner`'s own
  (copy.c:957-963, `quoteaf (dst_name)`), which is what a file's chown
  (copy.c:1645-1658) and a directory's (copy.c:3264-3277) reach, and the
  symbolic-link block's inline `lchownat` (copy.c:3179-3189), which prints
  `dst_name` raw (copy.c:3185-3186). `set_owner`/`preserve_owner` take a `ChownSite`
  so the message follows the call site. Measured in the reference image as root
  without `CAP_CHOWN` (`docker run --rm --cap-drop CHOWN`, sources under a setgid
  `tmpfs` so the kernel refuses the `chown`): GNU answers `'/x/f'` for a file and
  `'/x/dir'` for a directory, `/x/l` for a link; the applet now matches all three.
  The round-1 review accepted the unquoted form for every case; that was its mistake.
- Tests: the threaded `a_source_exchanged_mid_copy_is_not_read_in_its_place` (round
  2's, in the shape of `mv-review/srcrace.py`) is **removed** and replaced by two
  deterministic tests of `copy_reg` itself (item 1: with `open_read_nofollow`
  replaced by `open_read` and the identity comparison disabled, it passed 20 of 20
  runs, and on correct code it failed 1 of 20 for a dangling relative link — it
  protected neither half of copy.c:1258-1283): a source replaced by a symlink must
  answer `cannot open … for reading: Too many levels of symbolic links`, and a
  source replaced by another regular file must answer
  `skipping file '…', as it was replaced while being copied` with no `dst`
  (`a_source_replaced_by_a_symlink_is_not_read_through_it`,
  `a_source_replaced_by_another_file_is_not_read_in_its_place`). FINDING 3 is now
  pinned at its call sites too, without a container or a second user: a group
  this process may not give a file to (group 0, asked by trying it on a scratch
  file, never by the uid) is refused by the kernel itself — `2755` → `755` through
  `copy_reg`, `1777` → `777` through `restore_dir_attrs`, each with a case that
  keeps the bit when the group is our own; setgid and sticky only, never setuid,
  and only inside a `Scratch`. 61 unit tests run.
- Proof by mutation (item 3): each of the four defects — `O_NOFOLLOW` off, the
  identity comparison off, `mode_after_owner` off in `copy_reg`, off in
  `restore_dir_attrs` — makes one of the new tests fail on **20 of 20** runs, and
  the whole library test binary passes 20 times on the real code. No mutation was
  committed; the four diffs and their output are in `PR.md`.
- Documents: `USAGE.md` describes the prompt `mv` asks with no option, with the
  measured example, next to `-f`/`-n`, and keeps `-i` under refused (two sentences
  round 2 had made false: "Nothing prompts, so on a terminal GNU's implicit …
  question is not asked either" and "refused today (card §3)"); `NOTES.md` and
  `CONTRACT_REQUEST.md` gain the round-3 answers, including the exit-code
  difference the same measurement showed (GNU exits 0 where a report sets the stage
  status to 1). Every `copy.c`/`mv.c` line number this branch added was re-checked
  against the reference GNU tree's `src` and corrected: a systematic few
  lines off (`mv.c:150`→`:143`, `mv.c:232`→`:152`, `copy.c:1264`→`:1263`,
  `copy.c:1436-1444`→`1450-1457`, `copy.c:2895-2906`→`2899-2904`,
  `copy.c:3452-3461`→`3456-3464`, `copy.c:974`→`965`).
