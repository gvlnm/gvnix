# `rm` changelog

## 0.1.5 — one separator in a path on Windows

- On Windows, a path that is written with `\` goes on with `\` (`C:\a\b`); it was a mix (`C:\a/b`). The other way too: `rm -rv C:/a`
  shows `C:/a/b`.
- No change on Linux and macOS.

## 0.1.4 — Windows (experimental)

- On Windows, `-f` is silent about a path whose directory is missing, and `rm DIR` says "Is a directory".
- No change on Linux and macOS.

## 0.1.3 — regression tests for the uutils CVEs (job 382, for 0.1.1)

- Golden cases for the docs/etc/cve1.md rows, recorded from the pinned GNU reference;
  no code change: gvnix 0.1.2 already behaved like GNU.
  - CVE-2026-35363 (`./` and `.///` not refused): `cve-2026-35363-dot-slash`,
    `cve-2026-35363-dot-slashes` — both operands refused with GNU's
    "refusing to remove '.' or '..' directory" line (GNU collapses `.///` to `'./'`
    in the message), and the case directory's `keep/f` is recorded so a regression
    to a walk fails on the bytes left behind.
  - GHSA (advisory without a CVE; `--no`/`--no-p…` taken as `--no-preserve-root`):
    `ghsa-rm-no-not-preserve-root`, `ghsa-rm-no-p-not-preserve-root` — refused with
    GNU's "you may not abbreviate the --no-preserve-root option", and the case's `f`
    is recorded as still there. The operands are files inside the case directory,
    never `/`.

## 0.1.2 — the swap-race test's verdict is observed, not inferred (job 340; cause traced in job 341)

- The unit test
  `run::tests::a_directory_swapped_for_a_link_mid_walk_stays_in_the_tree` failed on CI
  once (staging 2a9d284c, 2026-12-10): `left: 1455 / right: 0`, "the directory the walk
  entered is the one it emptied". This entry first blamed the swap's *gap* — the window
  between `rename(t/a, held)` and `symlink(victim, t/a)`. A reproduced run rules that out:
  in the gap the walk still drains `held` through its open descriptor, leaving it empty.
  `1455` left — 2 545 files gone, none of them reported missing — is the directory-descriptor
  budget (`dirfd`, `limit = open_files_limit()/4`) closing the walk's descriptor for `a`
  mid-walk under descriptor pressure, and the next removal reopening `a` by name from its
  parent's descriptor:

      rename("…/t/a", "…/held")    = 0
      symlink("…/victim", "…/t/a") = 0
      openat(7, "a", O_RDONLY|O_NOFOLLOW|O_CLOEXEC|O_DIRECTORY) = -1 ENOTDIR

  `openat` with `O_NOFOLLOW|O_DIRECTORY` on a symbolic link answers `ENOTDIR`, which is in
  GNU's list of errnos that prove a name missing (`nonexistent_file_errno`), so `-f`
  swallows it: the walk treated each of the remaining 1 455 files as already gone and
  skipped it without a word. The emptying ended on that name-based reopen — not on a
  `getdents` batch boundary and not on an `ENOENT`. `held` is left at
  `4000 − (removals before the descriptor was closed)`; planting the close at the 2 545th
  removal reproduces `1455` exactly, and moving the close moves the remainder with it.
- GNU does not strand them. Against GNU rm 9.4 under the same race, 25 runs out of 25:
  `held` emptied, `victim` complete, `cannot remove 't': Directory not empty`, status 1.
  GNU's `fts` keeps working on the directory it entered, so a rename under it strands
  nothing. This walk is by handle too and empties `held` exactly so — 50 runs out of 50
  under the test's own two descriptors — but the budget can close that descriptor, and the
  name-based reopen is what the swap defeats. That is a resource-limit artifact of running
  under descriptor pressure, not a property of the walk: `rm -rf t` owes nothing to `held`
  once `held` is no longer under `t`.
- The swap is now *observed*: the thread reports the rename and the symlink separately
  and names the link's inode, and the test checks that the link is still standing where
  `t/a` was after the walk. A run in which the gap swallowed the operand is recorded as
  neither landed nor missed and nothing is asserted about it. The landed verdict is
  unchanged and still hard: `held` emptied, `victim` complete, status 1 with GNU's
  `cannot remove 't': Directory not empty`. A new test, `swap_race_is_decided`, runs the
  race 20 times and fails when the verdict never comes, so the test cannot pass vacuously
  if a change stops the swap from landing. No walk code changed.

## 0.1.1 — a deep tree in O(depth) memory (api-0.68)

- Each frame of the walk kept its full display path (`fts_path`), and every removal built
  the full policy path to authorize it. Both are O(depth²) in a deep tree. Measured with
  upstream's own 32 Ki-level shape (`test_rm_recursive_very_deep_hierarchy`): `rm -rf`
  took 2.3 GB and 5.1 s. The display path is now a chain, one name per level (`Disp`), and
  is built only where a message, a prompt or a `-v` row needs it. The policy path is built
  only when the policy can refuse (`RunCtx::checks_paths`, api-0.68). Same tree: 36 MB,
  1.5 s. Every message and `-v` row is spelled as before (`PathBuf::push` of the same
  names), and `Disp` releases its chain in a loop.

## 0.1.0 — unreleased

- Initial implementation, on the round-1 review of the same version: `-f/--force`,
  `-r`/`-R`/`--recursive`, `-d/--dir`, `-v/--verbose`, `--preserve-root[=all]`,
  `--no-preserve-root`, `--one-file-system`, and the prompting family `-i`, `-I`,
  `--interactive[=never|no|none|once|always|yes]` (spec card §2; the owner's decision of
  2026-11-16 is that rm follows GNU's conventions). `-g/--progress` and the hidden
  `---presume-input-tty` are not offered: neither is an option of the reference.
- Two actions, exactly as spec card §5 maps them: `rm.delete` (Delete) with every operand
  as a `Path` resource and the `recursive`/`force` attributes, and `rm.delete_root`
  (Admin) on `/` for `--no-preserve-root`. Every path the recursive walk reaches is checked
  with `authorize_path(p, Delete)` before it is touched (card §7 pitfall 5); for an entry
  the path asked about is the open directory's canonical path joined with the name, so a
  symbolic link in the operand cannot make a path scope pass.
- Two fields, `path` and `kind` (`coreutils.rm@1`), present with `-v` only; the text is
  GNU's `removed '…'` / `removed directory '…'` line, rendered from the row (04 §9) with
  GNU's `quoteaf` quoting and — unlike `mkdir`'s announce — with no program-name prefix,
  because `excise` prints it with `printf`.
- The traversal, the order of the checks and every diagnostic follow GNU's `src/remove.c`
  (`rm`, `rm_fts`, `excise`, `mark_ancestor_dirs`, `prompt`, `get_dir_status`) with
  `src/rm.c` for the options: the trailing-slash trim of `lib/fts.c:469-478`, the
  `EISDIR`/`ENOTEMPTY` answer before the `.`/`..` and `/` protection, `ROOT_DEV_INO_CHECK`
  from `lib/root-dev-ino.h`, the `FTS_XDEV` skip for `--one-file-system`, the
  `preserve_all_root` parent-device test, the listing-errno substitution for an unreadable
  directory, and "one error per subtree" through `mark_ancestor_dirs`, including the
  `EROFS` re-stat that turns a read-only file system's answer for a missing name into
  `ENOENT` (`src/remove.c:405-416`, a behaviour uutils does not have). The argument table
  is uutils' `uu_app()`; what is reused, adapted and fresh is in `UPSTREAM.md`, with the
  upstream/GNU differences recorded there.
- The walk is by directory handle (api-0.53, card §7 pitfall 6): one `DirHandle` per level,
  `entries()` for the listing, `metadata_at(name, false)` for an entry whose type the
  listing does not name, `open_dir_at(name)` for a subdirectory and `remove_at(name, dir)`
  for every entry, so no name below an operand is resolved by path a second time. A
  directory swapped for a symbolic link while the walk runs therefore cannot redirect a
  later removal (`race.sh`: 0 of 20 000 files of the link's target taken, as GNU; the path
  walk took 12 623), and the walk reaches entries past `PATH_MAX` — the ported upstream
  `test_rm_recursive_very_deep_hierarchy` takes 32 768 levels down in 2.9 s. The descent
  stays iterative (an explicit stack of the same state `fts` carries), so a deep tree does
  not run out of stack either.
- Prompting, as `src/remove.c:188-324` does it: the question goes to stderr with no newline
  and is flushed, the answer is one line of the stage's stdin (`AppletMeta.inputs = [in]`,
  `InputKind::Bytes`), yes is a leading `y`/`Y` and EOF is no (`lib/yesno.c`). The five
  question texts, the write-protected condition (`RMI_ALWAYS || stdin_tty`, with
  `AuthFs::access(p, Write)` for `faccessat(…, W_OK, AT_EACCESS)`), the "descend into
  directory", "remove … directory" and "attempt removal of inaccessible directory" cases,
  the `-I` one-question-for-the-whole-command-line rule of `src/rm.c:351-364`, and the
  `argmatch` handling of `--interactive=WHEN` (with its `invalid argument … for
  '--interactive'` and the list of valid values) are the reference's.
- A usage error for an option-looking word that is also a file name carries GNU's advice
  line (`diagnose_leading_hyphen`, `src/rm.c:101-122`) through api-0.53's
  `AppletImpl::usage_note`; golden case `rm-leading-hyphen`.
- Errors are `gvnix.err@1` records carrying `path`, `errno` and `code`, so `--err_…` can
  route them (golden `rm-err-route`).
- Golden suites: 56 text, 38 errors, 18 structured, 10 pipeline cases plus the generated
  edge rows; every expectation recorded from the reference except the gvnix-only ones —
  including card §8's `rm-i-yes`, `rm-i-no`, `rm-I-many`, `rm-ri-descend` and
  `rm-leading-hyphen`, with the answers on the case's `stdin:`. 67 upstream tests ported
  (63 run on Linux), 13 excluded with reasons.
- `cargo xtask gnu-diff rm`: 106 argument vectors over the `empty` and `tree` corpus
  inputs, 212 cases, all identical — including the `-i`/`-I`/`--interactive` rows, whose
  questions both sides print in the same order to an stdin at EOF — and including a
  read-only file system (`/sys` in the container), where `excise`'s `EROFS` re-stat is what
  makes `rm -f <missing>` silent.
- Known differences: `---presume-input-tty` is refused although the reference accepts it
  (the card asks for that), a directory that turned out to be another one is not descended
  into, and two `access` cases that need the errno rather than a yes/no answer. All in
  `NOTES.md`.
