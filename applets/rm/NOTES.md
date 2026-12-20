# `rm` notes

Reference: GNU coreutils 9.4 in `gvnix-gnu-ref:02f2fcaa4b95`, and the unpacked
`coreutils-9.4.tar.xz` sources cited by file and line (`src/rm.c`, `src/remove.c`,
`src/remove.h`, `src/system.h`, `lib/fts.c`, `lib/root-dev-ino.h`). Everything not cited
is **measured** with `cargo xtask gnu-run rm -- …` or recorded with
`cargo xtask golden rm --record-from-gnu <id>`. A few measurements need a second file
system or a deep tree, which `gnu-run` cannot set up; those were made in the same
container with an extra mount (`docker run … --tmpfs /work/d/mnt:<uid>,<gid>,mode=1777`)
or with a tree built by `mkdirat` through `openat`, and the command is given with them.

Round 1 re-read the sources for the prompting code: `coreutils-9.4.tar.xz` from
ftp.gnu.org (sha256 `ea613a4cf44612326e917201bbbcdfbd301de21ffc3b59b6e5c07e040b275e52`)
unpacked into a `mktemp -d` and deleted again, with `src/rm.c`, `src/remove.c`,
`src/remove.h`, `src/system.h`, `src/yesno.c` (it is `lib/yesno.c` in 9.4),
`lib/c-file-type.c`, `lib/argmatch.c`, `lib/argmatch.h` and `lib/fts.c` as the files
whose line numbers are cited below and in the code. Every prompt text and every question
order was then checked with `cargo xtask gnu-run rm -- …` and the answers piped in with
`printf` (`target/scratch/pq.sh` runs 65 such cases twice).

## Known differences from GNU

None, for the in-scope options (`-f`, `-r`/`-R`, `-d`, `-v`, `--preserve-root[=all]`,
`--no-preserve-root`, `--one-file-system`).

The one that was here — a tree deeper than a name can hold — is gone with api-0.53. The
walk keeps a `DirHandle` per level and reaches every entry through it
(`DirHandle::{entries, metadata_at, open_dir_at, remove_at}`, spec card §7 pitfall 6), so
its depth is not bounded by `PATH_MAX`: the ported `test_rm_recursive_very_deep_hierarchy`
(32 768 levels of `a/`, 65 536 metadata operations) passes in 2.9 s here, where the
reference takes the same tree down in 1.2 s. Before the change `rm -rf deep` answered
`rm: cannot remove 'deep/a/a/…/a': File name too long` with status 1 and left the tree.
CONTRACT_REQUEST §1 asked for that API; api-0.53 answers it.

Everything else matched, at the time of writing:
- `cargo xtask gnu-diff rm`: 106 argument vectors × the two inputs and both spellings,
  212
  identical (stdout, normalized stderr, exit code) — among them the read-only-sysfs rows
  below, which no other harness here can build.
- `cargo xtask golden rm --suite text` (56 cases) and `--suite errors` (38 cases): every
  expectation recorded from the reference, including the `--rows path` pass of G4
  (`cargo xtask golden rm --suite text --force-rows`).
- `cargo xtask uutils-tests rm`: 66 distinct upstream tests ported — the tool prints "67
  ported" because upstream declares `test_symlink_dir` twice, once per `cfg` (UPSTREAM.md);
  63 run on Linux, three are `#[cfg(windows)]` — 13 excluded with a reason, 0 unaccounted,
  63 pass — including
  `test_directory_rights_rm1`, which upstream marks `#[ignore = "issue #3722"]` and which
  passes here because the ancestor marking follows `src/remove.c:375-384`, and
  `test_rm_recursive_very_deep_hierarchy` (the depth case above).
- `--one-file-system` and `--preserve-root=all` across a device boundary, which no
  harness here can build, were measured in the reference container: with a `tmpfs` at
  `/work/d/mnt`, `rm -rv --one-file-system d` answers `rm: skipping 'd/mnt', since it's
  on a different device` and leaves the whole subtree; the ported upstream tests cover the
  same-device half, and the row is in `tests/gnu-diff.yaml` as a same-device case.
- The prompting family (`-i`, `-I`, `--interactive[=WHEN]`, and the write-protected
  question) was measured against the reference case by case with the answers piped in
  (`target/scratch/pq.sh`, 65 cases: fresh tree per case, merged stdout+stderr, the exit
  code and the tree left behind). Every case matches except two rows, both about
  `---presume-input-tty` (below), and the quoting of a bad `--interactive=WHEN`, which
  depends on the locale: the reference in the container runs with `LC_ALL=C.UTF-8`
  (`xtask/src/corpus`/`xtask/src/exec.rs:118`) and quotes with `locale_quoting_style`
  (`ARGMATCH_QUOTING_STYLE`, `lib/argmatch.c:43-45`) — ‘bogus’ with U+2018/U+2019 —
  while the same command with `LC_ALL=C` prints `'bogus'`. The gates run the container, so
  we print what the container's reference prints, and `QuoteStyle::Locale` is that form.
  The golden cases `rm-i-*`, `rm-I-many`, `rm-ri-descend`, `rm-id-inaccessible`,
  `rm-i-descend-write-protected`, `rm-err-interactive-when*` are recorded from the
  reference; the 19 rows of `-i`/`-I`/`--interactive*` in `tests/gnu-diff.yaml` compare
  every question, in order, against a real file and a real tree with the answers at EOF.
- A **read-only file system**, which no harness here can build either, was measured the
  same way (the corpus directory mounted `:ro` into the reference container, both commands
  run there). `unlinkat` answers `EROFS` for a name that is not there; `src/remove.c:405-416`
  re-stats the name and uses `ENOENT` when the name is really missing, and we do the same:
  `rm -f <missing>` is silent with exit 0, `rm <missing>` says `No such file or directory`
  rather than `Read-only file system`, and an *existing* file keeps `EROFS` and exit 1 in
  both. A recursive removal over such a tree prints the same lines in the same order
  (`one error per subtree`).

## Deliberate deviations (Claude to confirm in review)

1. **A directory that turned out to be another one is not descended into.** Before the walk
   enters a directory it compares what the open handle describes with the `lstat` that
   decided the entry was a directory; on a different answer it does not descend, and the
   directory is reported the way `fts` reports one it could not walk: `FTS_DNR` with an
   errno, and `src/remove.c:421-429` prefers that errno to the `rmdir` one, so the line is
   `cannot remove '<name>': No such file or directory`. `fts_safe_changedir` asks the same
   question (`lib/fts.c:2093-2104`) and answers `ENOENT` — its comment reads
   "disinformation" — but only for a logical walk, for `..`, or where `O_NOFOLLOW` is
   missing; for `rm` (`FTS_PHYSICAL`, opened with `O_NOFOLLOW`) the check is skipped, so
   GNU walks whatever the `openat` landed on. We ask it anyway: the case it catches is the
   one pitfall 6 is about — between the `lstat` and the `openat` the name may have become
   a different directory, and taking down entries nobody listed is the mistake the review
   was raised for. It cannot be reached by a deterministic test (it is a window between two
   calls in one process), so the property is pinned at the scale that matters by
   `run::tests::a_directory_swapped_for_a_link_mid_walk_stays_in_the_tree` and by
   `rm-review/race.sh` (PR.md, finding 1).

2. **`--help` / `--version` print gvnix's text.** The option list is clap's rendering of
   GNU's table in GNU's `long_options` order (`src/rm.c:63-79`), so glibc's ambiguity
   messages match (`--v` → "possibilities: '--verbose' '--version'", a golden case and a
   gnu-diff row). Both end option processing and exit 0, as GNU does.
3. **`---presume-input-tty` is refused, although the reference accepts it.** Card §3 asks
   for that ("GNU's hidden test hook, not an option"), and it is not in `rm --help`, so it
   is not in our option table and `parse()` answers `unrecognized option`. Measured:
   `printf 'y\n' | rm ---presume-input-tty ro` with `ro` at mode 444 prints
   `rm: remove write-protected regular file 'ro'? ` and removes the file — the hook sets
   `x.stdin_tty` (`src/rm.c:312-314`). Ours reaches the same code from
   `ParseCtx::stdin_tty` (api-0.53), which only a real terminal sets; `cargo xtask
   gnu-run`/the golden harness pipe stdin, so neither side prompts there, and the behaviour
   is pinned instead by `run::tests::a_write_protected_file_is_asked_about_only_on_a_terminal`
   (a `ParseCtx` built with `stdin_tty: true`). `gvnix-test` can give a stage a real pty
   (`terminal_simulation`), but the card asks us not to offer the hook, so the three
   upstream tests that use it stay excluded (UPSTREAM.md) and this is how their behaviour
   is reached instead.
4. **A capability or an unusual `access` failure is read as "write-protected".**
   `write_protected_non_symlink` (`src/remove.c:95-160`) answers 0 early for a user who can
   write any file (`can_write_any_file()`: root, or `CAP_DAC_OVERRIDE`), and turns a failed
   `faccessat` that is not `EACCES` into a `cannot remove …` with that errno. The contract's
   `AuthFs::access` (`crates/gvnix-applet-api/src/fs.rs:288`) answers only yes/no, so a
   non-root process holding `CAP_DAC_OVERRIDE` would be asked a question GNU would not ask,
   and a name on a read-only file system would be prompted for where GNU reports `EROFS`.
   Both need a setup the gates do not have (capabilities, a read-only mount **and** `-i`).
   `access` is also a path call, so a name past `PATH_MAX` answers "no" where GNU's
   `faccessat(fd_cwd, …)` still works. CONTRACT_REQUEST §4 asks for the errno.
5. **The stage stops when its output goes away.** After a `-v` emit returns `Flow::Stop`
   the walk stops (04 §6: "stop all work and return `Ok(Status::OK)` promptly"), so
   `rm -rv big | head -1` removes only what it reported. GNU keeps unlinking and dies of
   SIGPIPE at its next write; that is what upstream's
   `test_verbose_write_error_does_not_panic_dir` / `_reported_once` expect, and why those
   two are excluded (UPSTREAM.md). A *failed* write (a full device) is still reported once
   by the core with status 1 (04 §4), which is the reference's exit code: the ported
   `test_verbose_write_error_does_not_panic` pins that, and the entry it fails on has
   already been unlinked, as in GNU.
6. **`rm -f ""` is silent and `rm ""` is `ENOENT`.** The reference's `unlink("")` is
   `ENOENT` (measured, and golden `rm-empty-operand`); `AuthFs::remove_file` would resolve
   the empty name against the stage's cwd and answer `EISDIR` for *that* directory, so the
   empty operand is answered directly, as `applets/mkdir/src/run.rs:180-186` does for
   `mkdir ""`.
7. **`kind` is `file` for symbolic links** (spec card §4 documents only `file`/`dir`).
   A link is unlinked with `unlinkat(…, 0)` — `is_dir` in `excise` is false for it
   (`src/remove.c:570`) — so both the `-v` wording (`removed 'l'`) and the field say
   "not a directory", which is what the reference prints (golden `rm-symlink`, recorded).

## Answers from the review (round 1), recorded here

The five questions of round 0 were answered in the review of `9298472`. What follows is
each answer and what this branch did about it.

1. **The `Flow::Stop` rule versus GNU's "keep removing" — keep it.** "GNU is killed by
   SIGPIPE at its next write, so it stops too." Unchanged: deviation 5, the
   `rm-early-close` pipeline case, and the two `test_verbose_write_error_*` exclusions
   stand as they were.
2. **The cross-device cases — the hand measurement is accepted**, and the reviewer
   reproduced it: the review's mount script (not shipped) runs both commands in the
   reference image with a real tmpfs
   (`docker run --rm --network none --tmpfs /work/d/mnt -v $PWD/mnt.sh:/mnt.sh:ro
   gvnix-gnu-ref:02f2fcaa4b95 /mnt.sh`) and reports "identical lines" for
   `--one-file-system` and `--preserve-root=all`. Its output, one line per case, is in
   that file's `echo` format (`impl rm ARGS => rc=N | output | left: …`); the
   `-rv --one-file-system d` line shows `skipping 'd/mnt', since it's on a different
   device` from both, and the tree left behind is the same. A hub runner that can mount
   things is not planned, so these rows stay out of `tests/gnu-diff.yaml` (the
   same-device form of each is in it) and out of the golden suites.
3. **G10 — the card's threshold stands.** `benches/bench.yaml` is back to
   `max_ratio_wall: 1.5` (the gate measured x1.47 at that setting) and the paragraph that
   argued for 2.0 is gone; the hand-measured `tree-10k` numbers stay in the file's
   comment. A `xtask bench` that can hand a writable corpus copy and re-prepare it
   between runs is a core follow-up for the reviewer, so the card's own row stays out
   here.
4. **`test_directory_rights_rm1` without upstream's `#[ignore]` — fine**, with the reason
   marked `// gvnix:` at the test. Done: the port carries the comment, and the behaviour
   is also pinned by `run::tests::a_failed_child_stops_its_parents_but_not_the_walk` and
   the golden case `rm-unwritable-dir`.
5. **No gnu-diff row for `--no-preserve-root` with `/` — right**, and the unit test
   stays (`run::tests::no_preserve_root_asks_about_the_root`, plus the
   `rm.delete_root` action in the golden action cases). Nothing in the hub sandboxes a
   `/` removal today.
