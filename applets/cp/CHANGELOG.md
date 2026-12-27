# `cp` changelog

## 0.1.6 — one separator in a path on Windows

- On Windows, a path that is written with `\` goes on with `\` (`C:\a\b`); it was a mix (`C:\a/b`).
- No change on Linux and macOS.

## 0.1.5 — a tree is copied through open directories

Security, where another user can write to the trees while `cp` runs (GNU 9.4 loses these races):

* `cp -R` keeps the directories of both trees open and reaches every entry below an operand
  through them, so a directory swapped there for a link, or for another directory, redirects
  nothing. The operands' own paths are looked up by name, as in GNU, and options that follow
  links (`-L`, `-rl`) follow one that was just put there. What `cp` made gets the owner, mode,
  times and attributes, not what has its name by then.
* The target directory is entered once for all operands, as in GNU; with `--parents` the
  directories below it are entered one by one, and once for all operands; `.` and `..` in an
  operand are asked of the open directory.
* A further hard link (`-a`, `--preserve=links`) is made to the file that was copied and to no
  other.

On Windows (experimental) `cp`, `cp -R` and `cp -p` work; before, every copy failed.

Fixed, all as GNU:

* `--parents` gives the directories it made their mode back when it had to widen it.
* `--parents` does not try the copy when a directory could not be made.
* `--parents -p` keeps the sticky bit of a directory whose owner cannot be kept.
* `--parents` handles one operand after the other, so the lines of `-v` come in GNU's order.
* A hard link replaces an existing destination in one step; that stays when the link fails.
* A target directory that may be entered but not listed (mode 300) works.
* A directory that can be listed only in part is an error, and an error of closing the new file
  is reported.

* `--update=none -u` keeps an existing file; `-u` had the last word.
* `cp -rL DIR LINK`, where LINK leads to DIR, stops with "cannot copy a directory into itself"; it
  filled itself until the path was too long.
* When the copy a further hard link is to be made to is gone, that is an error; `cp` said nothing
  and exited with 0, without the file.
* A source directory named again after a refused copy is not copied a second time.
* `cp -R` of a FIFO or device replaces a symbolic link that has its name, and `cp -dl LINK FILE`, where
  LINK leads to FILE, succeeds.
* `--parents -p` with `a/b/..` in an operand leaves `a` with its own mode, not that of the
  directory `b` leads to.
* `--remove-destination` refuses a link to another name of the file it would replace.
* `-v` reports a file that a hard link replaced, and a few messages name what GNU's do.

Copying deep trees is much faster, and many small files a little.

## 0.1.4 — regression tests for the uutils CVEs

Rows of `docs/etc/cve1.md` planted as permanent tests (job 381, for 0.1.1); no behaviour
changed — gvnix 0.1.3 already answered every row like GNU 9.4 (probed against the reference
container before the tests were written).

* CVE-2026-35357 (destination created wide, tightened later): golden
  `cve-2026-35357-new-dest-mode` (the file lands with its bytes, recorded from GNU) and
  unit test `cve_2026_35357_a_new_destination_of_a_0600_source_is_never_wider` (the mode:
  a new destination of a `0600` source carries no bit outside `0600`). The create-then-
  chmod window itself is a race: listed for the syscall harness (docs/etc/cve1.md step 2).
* CVE-2026-35358 (`cp -R` read the FIFOs it met and could block forever): unit test
  `cve_2026_35358_a_fifo_in_a_copied_tree_is_recreated_and_not_read` (the copy is under a
  5 s stopwatch, the destination holds a FIFO, the plain file beside it is copied). No
  golden case: the golden fixtures cannot make a FIFO (`materialize` writes regular files,
  dirs, links), and a pipeline that makes one races the copy.
* Zellic, `cp -rL` over a symlink loop: golden `zellic-cp-rL-symlink-loop` (GNU's message
  `cannot stat 's/loop': Too many levels of symbolic links`, exit 1, the rest of the tree
  copied; `timeout_ms: 5000` bounds it). The `..`-cycle shape stays with the existing
  `following_a_cyclic_link_terminates_with_a_name_too_long`.

## 0.1.3 — a later `--update=WHEN` cancels `-n` (review round 3)

### Fixed (review round 3, `applets/cp/REVIEW.md`, finding 1, measured against the
reference container before it was written)

* `-n` kept no-clobber through a later `--update=WHEN` that the reference lets reset the
  state: with a source newer than its destination, `cp -n --update=older s d`, `cp -n
  --update=all s d` and `cp --no-clobber --update=all s d` overwrite `d` in GNU and left it
  alone here. The replay of the option loop guarded `Spec::Update` with `if a.update !=
  Update::NoClobber`; the guard only ever *skipped*, so nothing was lost, but a script that
  counted on `--update=all` to override an earlier `-n` (an alias, say) got a different
  answer. `Spec::Update(v)` now sets the state from `v` whatever came before it;
  `Spec::NoClobber` (`-n`, `--no-clobber` and its unique prefixes) still sets no-clobber and
  prints its warning; `Spec::UpdateOlder` (`-u`, `--update` with no value) still leaves
  `-n` in charge, because cp.c:1217-1218 runs *after* the loop (measured: `-n -u` and `-n
  --update` both leave an existing destination alone, and a later `-n` wins again — `-n
  --update=all -n` skips and warns twice). The comment that said `cp -n --update=older`
  "leaves a newer destination alone" said the opposite of the reference and is gone.
  Pinned by the unit test `a_later_update_with_a_value_cancels_no_clobber`, which asserts
  the state and the warning count for every row of the review's table, and by ten goldens
  recorded from GNU that compare the destination's content — each with the source NEWER
  than the destination, or `older` does not discriminate: `cp-n-update-older`,
  `cp-n-update-all`, `cp-no-clobber-update-all`, `cp-n-update-all-update-older`,
  `cp-n-update-none-update-older`, `cp-n-update-all-u`, `cp-update-none-n-update-all`,
  `cp-n-u`, `cp-n-update-no-value`, `cp-n-update-all-n`.

## 0.1.2 — `--no-clobber` no-clobbers (review round 2)

### Fixed (review round 2, `applets/cp/REVIEW.md`, both findings measured against the
reference container before they were written)

* `--no-clobber` (and any unique prefix of it, `--no-clob`) overwrote the destination and
  said nothing: `cp --no-clobber s d` left `d` with `s`'s bytes — data lost in silence.
  `args::order`'s replay of the option loop had no arm for `"no-clobber"`, so the long
  spelling was accepted by the core's option check and then dropped; `Spec::NoClobber` was
  reachable only from `-n`. cp.c:1069-1071 is one `case 'n'` that both spellings reach, so
  the long one now produces exactly what `-n` does — the same no-clobber decision, and one
  warning per occurrence (`-a --no-clobber` and `--no-clobber -u` included: `-n` still
  wins over `-u`). Pinned by `no_clobber_leaves_the_destination_alone_in_every_spelling`
  (the destination's bytes, and the warning) and by four goldens recorded from GNU that
  compare the destination file: `cp-no-clobber`, `cp-no-clob`, `cp-a-no-clobber`,
  `cp-no-clobber-u`.
* every other entry of `LONG_OPTS` now has an arm in that replay as well: one returning a
  `Spec`, or one naming where the option is handled instead — the single-flag options
  (`-r`, `-v`, `-l`, `-s`, `-f`, `--remove-destination`, `--parents`, `-T`) are read from
  `ArgMatches` where `CpArgs` is built, the out-of-scope ones are refused after the loop
  (card §3), `--help`/`--version` never reach the applet (04 §2). The gap was invisible
  because a name with no arm is simply skipped; the guard test
  `every_long_option_has_an_arm_in_the_replay` fails if an entry of `LONG_OPTS` has
  neither an arm nor such a note.
* the `-n` warning comes before a usage error that the reference reaches after its option
  loop, as GNU prints it. `cp -n s/a` and `cp -rn s/a` printed only
  `missing destination file operand after 's/a'`; the reference prints its warning first,
  then the error and the `Try` line (round 1's finding 5, still open on this path). Every
  error `parse` reports from after that loop now carries the warnings in
  `UsageError::earlier` (api-0.81) — measured for `-n s/a`, `-rn s/a`, `-n`, `-n -t d`,
  `-n -T a b c`, `-n -l -s a b`, `-n -t d -T a` and `-n --preserve=context a b`. Two
  goldens recorded from GNU: `cp-n-no-dest`, `cp-rn-no-dest`; the ten vectors are a unit
  test.

### Fixed (G9, the deep stage of the same round — CI reported it after the fast stage was
### green at `18579106`)

* the fuzz targets copied in a scratch that every `-fork` worker shared, so their per-input
  reset did not bound a unit. G9 failed with `libFuzzer: timeout after 6 seconds` for
  `fuzz_args` seed `timeout-4eb3f85c02874397753d2379c4decc591c1578a7`, which runs in 1 ms on
  its own. Two workers delete and rebuild one tree at once: `remove_dir_all` answers
  `ENOTEMPTY` for a directory the other worker is filling again, and what is left is the tree
  the next input of *either* worker walks and copies. Measured with one instrumented target,
  one corpus (CI's, 5 277 inputs), `-timeout=5 -fork=2`: with the shared directory a unit
  starts with up to 1 707 entries and takes 3 233 ms, and the run reports the timeout (CI at
  97 s of its budget, here at 160 s and again at 150 CPU-s); with one directory per process id
  a unit starts with at most 42 entries and takes 287 ms — the bound `-fork=0` measures — and
  the same corpus and budget report no findings. `fuzz_input` names its directory the same way,
  for the same reason.
* the shape those inputs reach is pinned: the golden `cp-R-dot-into-own-subdir` records what
  GNU answers for `cp -R . t` — `cannot copy a directory, '.', into itself, 't/.'`, exit 1,
  and the partial tree it leaves (`t/t/x`) — which is the case both sides already agree on, and
  `the_second_fuzz_timeout_input_does_bounded_work` runs the seed's own vector twice over one
  fixture and holds the copy inside the destination and under 500 entries (measured: 39 entries
  and 9 levels at most over 20 fresh fixtures). A unit that starts small and stays small is the
  invariant the per-input reset needs.

## 0.1.1 — unreleased

Review round 1 (`applets/cp/REVIEW.md`, reviewed tip `1b7a7be`): the six changes it asked
for, plus the Windows and macOS build break CI found while the round was running. Built
against `api-0.90` — `AuthFs::xattrs`/`set_xattr` (CONTRACT_REQUEST.md §2), on top of the
`api-0.87` `AuthFs::mknod` that the first item uses.

### Added

* `--preserve=xattr`, `--preserve=all` and `-a` copy the source's extended attributes
  through `AuthFs::xattrs`/`set_xattr` (api-0.90, the answer to CONTRACT_REQUEST.md §2),
  after the data and after ownership as copy.c:1660, 3279-3283 order them, `user.*` names
  only (NOTES.md, difference 1). The reference's two failure classes are its own:
  `ENOTSUP`/`ENODATA` names the destination once and only `--preserve=xattr` reports it
  (exit 1; `--preserve=all` and `-a` stay silent at 0); any other errno names each
  attribute that did not fit, with `--preserve=all` still exiting 0 and `-a` saying
  nothing. Five of upstream's xattr tests are ported (`test_cp_preserve_xattr`,
  `test_cp_p_does_not_preserve_xattr_by_default`, `test_cp_preserve_xattr_readonly_source`,
  `test_cp_xattr_enotsup_handling`, `test_cp_xattr_failure_keeps_dest_contents` — 232
  upstream names ported in all, 164 excluded), and the four measured cases are pinned in
  `src/run.rs`.

### Fixed (review round 1, `REVIEW.md`, every case measured against the reference)

* the attribute path did not build for the Windows and macOS checks (G1): it quoted an
  attribute name with `std::os::unix::ffi::OsStrExt`. A name is bytes, and the platform
  modules now quote them (`name_from_bytes`), which is the cfg-module shape every other
  Unix-only part of cp already uses; a non-UTF-8 name is quoted the reference's way.
* an existing destination's mode is left alone when the mode is not preserved: with
  `*new_dst` false the C zeroes `omitted_permissions` (copy.c:1497-1500), so
  `cp --preserve=ownership s/a t/a` with `s/a` `0640` and `t/a` `0644` keeps `0644`
  instead of rewriting it to the source's, and `set_owner`'s temporary restrictive
  mode is tried only when the mode is preserved and the owners differ.
* `--no-preserve=mode` no longer drops a new directory's sticky bit: the default
  permission mode carries no file type bits, and `set_acl` changes the special bits
  only when the mode it is given has them (qset-acl.c:29-36), so a `1777` source
  directory is copied to `1755` under any `umask`. The setuid/setgid halves were
  measured the same way: fifteen mode cases, identical.
* the `-n` non-portability warning is queued in `UsageError::earlier` (api-0.81)
  instead of being folded into the message with a hand-written `cp: ` prefix, so it
  reaches the user before a later usage error the way GNU prints it.
* a FIFO, socket, block or character device in the source is recreated as the same kind
  with `AuthFs::mknod` (api-0.87 answered CONTRACT_REQUEST.md §1) and no data, as
  copy.c:3110-3132 does — the mode the `mknodat` is given keeps the file type and the
  special bits and drops only `omitted_permissions`, a device carries its `st_rdev`, and
  the two messages (`cannot create fifo`, `cannot create special file`) carry the call's
  own errno, so `-R /dev/null` as an ordinary user is the reference's EPERM and rc 1.
  Fourteen special-file command lines measured tree-for-tree against the reference.
* a read-only source made `--preserve=xattr` fail (`setting attribute 'user.t' for
  'user.t': Permission denied`) where the reference succeeds: the kernel wants the
  destination writable before `setxattr` works, so the reference creates it with `u+w` for
  the length of the copy and takes that back with the mode (`extra_permissions`,
  copy.c:1444-1453, 1539-1545, 1686-1700 — now carried on the same tail as
  `omitted_permissions`). Upstream's `test_cp_preserve_xattr_readonly_source` found it. The
  same test showed that a refused attribute copy under `--preserve=xattr` must not skip the
  rest of the preservation tail: copy.c:1665-1667 only sets `return_val = false`, so a `444`
  source leaves a `444` destination even where its attributes could not be set. Both
  directions are pinned by `a_read_only_source_is_given_the_write_bit_only_while_it_is_filled`.
* the fuzz fixture's link cycle: `t/cyc -> t` let one input ask for a walk as deep as
  `PATH_MAX` (the copy re-enters the tree it is making at every level), which the
  core's per-directory canonicalization made a several-minute run. It is a self-loop
  now, which still gives the reference's `Too many levels of symbolic links` under
  `-L` (G9; see `fuzz/fuzz_targets/fuzz_args.rs`). Both targets then ran 150 s each
  with no findings.
* the cost of a deep tree is written down (review item 6): NOTES.md "Known differences" 5
  keeps the measurement, and the doc of
  `following_a_cyclic_link_terminates_with_a_name_too_long` says what it pins, what the
  walk pays to get there and why no differential row bounded only by `PATH_MAX` is added.

### Known differences (this entry)

* attributes outside the `user.*` namespace, and POSIX ACLs: nothing outside `user.*` can be
  written on the gate host by an ordinary user, and no file system it mounts holds an ACL, so
  the reference's treatment of those names cannot be measured here (NOTES.md difference 1 and
  its open question 1).
* a deep tree costs more than the reference and the gap grows with the depth; the result is
  the same (NOTES.md difference 5).
* the goldens this item needs cannot be recorded: neither fixture language
  (`xtask/src/golden.rs`, `xtask/src/corpus.rs`) can put an attribute on a fixture. Asked as
  CONTRACT_REQUEST.md §4; the four cases are pinned in `src/run.rs` and by the five ports
  meanwhile.

## 0.1.0

Effect applet: copy files and trees (spec card `docs/applets/cp.md`, GNU coreutils
9.4 as the reference). Built against `api-0.80`.

### Added

* the copy engine: chunked `open_read`/`open_write` (never a whole file in memory),
  preservation in the reference's order — times, then owner, then mode — through
  `AuthFs`/`WriteHandle` (`set_times`, `set_owner`, `set_mode`; no `filetime`),
  an iterative `DirHandle` walk in inode order that does not descend into a
  destination inside its source, and does not follow a link cycle.
* every flag of the card's §2: `-a`, `-r`/`-R`, `-f`, `-n`, `-u`/`--update[=older]`,
  `-l`, `-s`, `-L`/`-P`/`-H`/`-d`, `-p`/`--preserve[=ATTRS]`, `--no-preserve`,
  `--parents`, `--remove-destination`, `-t`, `-T`, `-v` — last-wins where the
  reference's own flags conflict (`-H`/`-L`/`-P`/`-d`/`-a`, `-n` vs `--update`,
  `--preserve` vs `--no-preserve`), and the option values checked in the order
  `cp.c` checks them (`OPTIONS_IN_ORDER`, api-0.80).
* the schema `coreutils.cp@1` (`src`, `dst`, `op`) with `-v` as the only field
  activator, `opaque` plan lowering, the card's five action rows
  (`cp.read`, `cp.write`, `cp.overwrite`, `cp.preserve_owner`, the recursive
  attribute) and the `-v` text formatter reproducing GNU's `quoteaf` lines,
  `removed 'dst'` and the unquoted pair for a directory `--parents` made.
* the six card §3 refusals kept visible in `--help` (`-i`, `-b`, `--sparse`,
  `--reflink`, `--attributes-only`, `-x`, `-Z`, `--context`, `--copy-contents`,
  `--strip-trailing-slashes`) plus `--debug`, which the card lists nowhere.
* 12 option-order goldens recorded from the reference (`cp-order-*`), the card's
  required cases, and the actions/auth/error cases the gates ask for.
* 231 upstream tests ported (`tests/uutils.rs`), the other 169 excluded one by one
  in `UPSTREAM.md`.

### Fixed (found by the ported upstream tests, both directions measured)

* `same_file_ok` under `-P`/`-d`/`-a`: the pair is the two `lstat`s, so a link and
  the file it points at are not one file — while GNU's one-level follow of a *source*
  link is kept (`cp -d l f` with `l -> f` is still the same-file error).
* `x->src_info` is hashed by inode and compared by `same_nameat`: `cp a ./a d/` now
  gets the reference's `warning: source file './a' specified more than once` (rc 0),
  and a hard-linked pair is still copied twice with its link preserved.
* the three non-test `.unwrap()`/`.expect()`/`unreachable!()` sites `lint-applet`
  flags (04 §7).
* `--update` values are validated even after `-n`, as the pinned reference does.
* fuzz targets build their fixture under `GVNIX_TEST_CWD` and bound every argument to
  it (G9); test scratch trees are removed by a `Drop` guard.

### Known differences (recorded in NOTES.md, asked for in CONTRACT_REQUEST.md)

* `--parents` with a source ending in `/..`: the reference creates the literal
  component and reports `File exists`; we stop at the parent.
* `POSIXLY_CORRECT` is not read; `-Z`/`--context` is refused as out of scope.
