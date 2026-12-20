# `install` notes

Scope is `docs/applets/install.md`; the API is `docs/04-linkage-contract.md`. Everything
below was checked against the pinned reference with `cargo xtask gnu-run install -- …`
(GNU coreutils 9.4 as built by the Ubuntu image) or read in the reference's own source
(`/tmp/coreutils-9.4/src/install.c`, `src/copy.c`, `lib/mkancesdirs.c`, `lib/backup-file.c`,
cited below). The upstream port, its exclusions and its measured adaptations are recorded
in `UPSTREAM.md`; this file records the design decisions the card does not fix.

## Schema

1. **The `action` field takes four values, the card's three plus `removed`.** The card's
   §4 row fields are `source`, `dest`, `action`; `action` is free-form text. GNU's `-v`
   prints three kinds of line — the copy pair `'a' -> 'b'`, the backup pair
   `'a' -> 'b' (backup: 'b~')`, and the unlink line `removed 'b'` — and `cp` already
   spells its unlink line `removed` (its schema carries the same extra value), so this
   applet's `action` is `copy`, `mkdir`, `backup` or `removed`. The `-v` copy row is
   emitted *before* the copy runs (measured: a failed strip still prints it twice, once
   per attempt); the backup row precedes the copy row that follows it.
2. **The `-b` rename itself is not an action.** Backing a destination up is a
   `backup` row, then the copy is a `copy` row; there is no separate `rename` action —
   GNU prints no line for the rename apart from the `(backup: …)` annotation, and the
   card's §5 table has no row for it.
3. **The manifest is the card's five rows, each aggregating its resources.** One
   `install.read` carries every source, one `install.write` every destination (with the
   `mode` attribute when `-m` is given), one `install.create_dir` the directories `-d`/`
   -D` create, one `install.set_owner` the destinations (with `uid`/`gid` attributes when
   `-o`/`-g` is given — the names as typed, never lossy-converted), and one
   `install.exec` the strip program. The plan is computed before the run, so a later
   failure does not retract it; the `removed` text row (item 1) is not a manifest action.

## Behaviour the card does not fix

4. **The default destination mode is 0755, not 0644 masked by umask.** Card §7 pitfall 1:
   a source at 0600 installed to a new destination yields 0755 (GNU's `install` default,
   `root_perm = 0755` unless `-m`; umask never touches it — measured: `-m a+w` gives 0222,
   `-m u+w` gives 0200, so GNU applies no umask to `-m` either). The copy opens at 0600
   and the mode is applied afterwards (`-m`'s value, else 0755), so a destination that
   already exists keeps neither its old mode nor the source's.
5. **`-d`/`-D` directories are created 0755 and then chmodded.** GNU's `mkdir-p.c`
   creates each component 0755 (`u_mod = 0755`) and chmods the final component to the
   `-m` value (or 0755) at the end; intermediate components keep 0755 even under `-m`.
   Ownership (`-o`/`-g`) is applied to the final component only, before the mode.
6. **`-C` compares mode, owner, size and content; the 0755 baseline.** `need_copy` leaves
   the destination alone only when nothing would change: same permission bits (special
   bits force a copy), same size, same contents, and the same owner where one was asked
   for. Because a fresh destination is created 0755 (item 4), a second `-C` run against a
   0755 destination with no `-m` is a no-op — that is the measured "nothing written,
   mtime unchanged" pair (card §7 pitfall 8). A symlink destination is always replaced.
7. **`-C` with a non-permission-bit mode warns and copies.** Measured: `-C -m 1644 a b`
   prints `warning: the --compare (-C) option is ignored when you specify a mode with
   non-permission bits` and copies anyway; the status stays 0. `-C` with `-p` or `-s` is
   refused by GNU 9.4 outright (`options --compare (-C) and … are mutually exclusive`,
   exit 1, with the Try line) — uucore had relaxed `-C`+`-p`; the reference wins.
8. **The destination-existence and destination-is-a-directory checks use the no-follow
   stat.** GNU's install sets `unlink_dest_before_opening = true` (`src/install.c:264`)
   and `copy.c`'s `use_lstat` then lstats the destination, because install unlinks
   whatever exists there before opening it. Three consequences, all measured:
   - a **dangling symlink at the destination is replaced** (`removed 'c'`, then the copy
     line, exit 0; `c` becomes a regular file);
   - a **symlink-to-directory at the destination is followed for the copy** (`install a
     dlink` writes `dlink/a`), while `-T` refuses only a *real* directory
     (`cannot overwrite directory 'dlink' with non-directory` is reserved for
     `FileKind::Dir` under lstat);
   - `install -T src dlink` where `dlink -> realdir` exits 0 and replaces the link.
   The follow-stat still drives the same-file (`dev+ino`) and `-C` checks.
9. **`cannot overwrite directory <dst> with non-directory`** is GNU's `src/copy.c`
   message, emitted when the destination (lstat) is a directory and the source is not,
   ahead of the backup logic — so `-b` never renames a directory out of the way.
10. **`make_dir` follows symlinks in path components.** `-D`/`-d` on `link/sub/x` where
    `link -> target` acts on `target/sub/x` (GNU `mkdir-p.c` `chdir`s through components,
    which follow links), and the error names come from `lib/mkancesdirs.c`'s raw-text
    scan: a `.` component is neither created nor announced on its own but stays in the
    announced text of the steps around it (measured: `-vd dir4/./cal` announces
    `'dir4'` and `'dir4/./cal'`), trailing slashes stay in the final component's text
    (`-vd tx/` announces `'tx/'`), and an all-dot operand acts on `.`.
11. **The EISDIR→ENOTDIR rewrite lives in `run.rs`, not the fs layer.** `mkdir` of a
    path whose parent is a file surfaces EISDIR from the kernel; GNU's mkancesdirs
    reports `Not a directory` (ENOTDIR) for the same situation. The rewrite is applied
    where the error is rendered, keeping the fs layer honest.
12. **`-D` creates the destination's parent, never the destination.** `install -D f d1/`
    with a trailing slash: GNU reports `cannot create regular file '…/d1/': Not a
    directory` when `d1` is a file, and creates nothing. The parent walk stops at the
    destination's parent; the destination itself is the copy's business.
13. **`-t`'s directory must exist; `-D -t` creates it.** Measured: `-t nodirX a b` fails
    with `failed to access '…': No such file or directory` (exit 1), while `-D -t nodirY
    src` creates `nodirY` and succeeds. `-d` with `-t` is refused (`target directory not
    allowed when installing a directory`, exit 1, no Try line).
14. **`--strip-program` without `-s` warns; the warning carries no Try line.** Measured:
    `WARNING: ignoring --strip-program option as -s option was not specified`, status
    stays 0, and the warning is printed even when a later step fails. A strip *spawn*
    failure prints the doubled `-v` pair (measured: with `-v -b -s` and no strip in
    PATH, the copy line appears twice, each with its `(backup: '…~')` annotation, and
    the simple backup is created) — reproduced via `StripOutcome::SpawnFailed`.
15. **`--debug` prints the offload line after the copy line.** Measured:
    `copy offload: yes, reflink: unsupported, sparse detection: no` for a non-empty
    source, `copy offload: unknown, …` for a 0-byte source (nothing was copied, so
    nothing was offloaded); with a failing strip both lines print twice. `--debug`
    implies `-v`.
16. **GNU keeps the last `-m`/`-o`/`-g` value.** `get_ids()` in `src/install.c:525`
    re-reads the options after getopt, so `--owner=invalid_owner --owner UID` succeeds
    (last wins) — uucore's clap-based parse rejects the first. Single-argv forms like
    `"-m 999"` (a leading space in one argv) are uucore/clap artifacts: GNU's getopt
    keeps the space and refuses with `invalid mode ‘ 999’`.
17. **`-m` is syntax-checked at parse time.** `install -m 999 a b` fails before any
    operand is touched (`invalid mode ‘999’`, exit 1, no Try line); the check runs the
    same grammar from both bases (`parse_gnu_mode(spec, 0, 0)` and the `S_IFDIR` base
    for `-d`/`-D`), so `0755` and `999` behave as measured. A mode that is not valid
    UTF-8 is rejected: mode specifications are ASCII.
18. **`-o root` fails per destination after the copy.** Measured: the copy line prints
    (under `-v`), then `install: cannot change ownership of '…': Operation not permitted`,
    exit 1 — the file stays installed. `-o`/`-g` names are resolved against the
    databases on `RunCtx`; an unknown name is `invalid user '…'` / `invalid group '…'`
    (no colon, straight quotes — GNU's wording, not uucore's).
19. **Backup method resolution follows GNU's `backup-file.c`.** `--backup=CONTROL` wins,
    then `$VERSION_CONTROL`, then the default `existing`; `-b` alone also reads
    `$VERSION_CONTROL`. An unknown or ambiguous CONTROL is an error with GNU's
    `Valid arguments are:` block and the Try line. `-S` alone does **not** select a
    method (uucore differs; `UPSTREAM.md` records it). The suffix is `--suffix`, else
    `$SIMPLE_BACKUP_SUFFIX`, else `~`; an empty value or one holding `/` falls back to
    `~`. `BackupMethod::Existing` numbers (`dst.~1~`) when `dst.~1~` exists, else
    backs up simply (`dst~`). The suffix and the strip program are kept as `OsString`
    (04 §6: file-name and program-path data is never lossy-converted).
20. **`would_destroy_source` compares the source against the *backup* path by inode**,
    and only for the simple/existing methods (a numbered backup never reuses an
    existing name). GNU gates on the file names first (the source's final component must
    be the destination's final component plus the suffix — a hard link under an
    unrelated name is not refused), then compares inodes, so `a~`, `./a~` and an absolute
    spelling are all recognized. The refusal is
    `backing up 'a' might destroy source;  'a~' not copied` — two spaces after the
    semicolon, GNU's wording.
21. **The same-file check (`dev+ino`) runs with or without `-b`.** uucore runs it only
    under backup; GNU's `install -t tgt a a` refuses with
    `will not overwrite just-created '…/tgt/a' with '…/a'` (exit 1) with no backup in
    sight, and `install -t dir a a` (same file twice) prints
    `'…/a' and '…/a' are the same file` twice. `just_created` records (path, dev, ino)
    and is exempt for numbered backups.

## Benchmarks (card §10)

22. **The two card rows are approximated; see `benches/bench.yaml` for the detail.**
    The corpus has no 256 MiB item, so the big-file row uses `1g-lines` (1 GiB — the
    established single-big-file item; `cp`'s card row for 1 GiB uses the same one). The
    card's second row, `install -D` of 1000 small files, has no corpus counterpart
    (install has no recursive mode), so that row measures what `-D` itself adds: the
    mkdir -p walk of a 10-deep destination plus the copy of one 1 MiB file. Both rows
    passed locally (`cargo xtask bench install`: install-1 wall x0.98, install-2 wall
    raw x1.03; RSS 7416 KiB against a 12584 KiB limit).

## Known differences from GNU

Every divergence found while porting the upstream tests was fixed in the implementation
(see `UPSTREAM.md`); the reference's output won each time. One remains, from the argument
parser shared by every applet (G12 review round 3, a core item):

1. **`-X=VALUE` for a short option loses the `=`.** getopt takes the rest of the word as
   the value, `=` included; clap drops one leading `=`. Measured: `install -t=e a` fails in
   GNU (`failed to access '=e'`, exit 1), gvnix installs into `e`; `-vt=e a` the same;
   `-o=x`/`-g=x` name `x`, not `=x`, in the error; `-S=x -b a b` leaves `bx`, not `b=x`.
   `-m=755` agrees (GNU's mode parser takes `=755` too). cp on main has the same gap; ls,
   cut and head scan their own arguments for it. The fix belongs in the core's option
   parsing, not in a per-applet argv scan (round 2 removed install's).

## Deliberate deviations (approved by Claude)

1. **SELinux is out of scope** (card §3): `-Z`, `--context`, `--preserve-context` are
   refused with `SELinux is not supported`, exit 1. The three upstream SELinux tests are
   excluded in `UPSTREAM.md`.
2. **`-U` is not a GNU flag** (uucore-only): GNU refuses it (`invalid option -- 'U'`);
   the upstream `-U` test is excluded.
3. **No plan pushdown**: the mask is present only under `-v`/`--debug` (card §5's five
   action rows are the whole manifest; there is no `install.backup` action — item 2
   above).

## Open questions for review

None.
