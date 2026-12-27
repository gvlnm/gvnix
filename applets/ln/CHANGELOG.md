# `ln` changelog

## 0.1.2 — paths with `\` on Windows

- On Windows, `ln C:\a\f.txt C:\b` puts the link in the directory `C:\b`; it took `\` for a part of
  the name.
- There, a path that is written with `\` goes on with `\` (`C:\a\b`); it was a mix (`C:\a/b`).
- No change on Linux and macOS.

## 0.1.1 — regression tests for the uutils CVEs (job 382, for 0.1.1)

- Golden case for the CVE-2026-35372 row of docs/etc/cve1.md (`ln -n` honoured only
  with `-f`): `text.yaml:cve-2026-35372-ln-n-without-f-dir-symlink` — `ln -sn a l` with
  `l` a symbolic link to a directory refuses with GNU's "failed to create symbolic
  link 'l': File exists" (recorded from the pinned GNU reference); the companions
  `ln-s-n-dir-symlink` and `ln-s-f-n-dir-symlink` already pinned the message and the
  `-f` idiom. No code change: gvnix 0.1.0 already behaved like GNU.
- CVE-2026-35373 (a non-UTF-8 source name keeps its bytes) gets no golden case: `ln`
  keeps the bytes (verified with raw argv) and
  `tests/uutils.rs:test_symlink_target_dir_non_utf8_source_name` asserts it; a golden
  cannot carry the byte, and `gvnix sh` cannot build one yet (command substitution
  rejects non-UTF-8 stdout; `$'a\377b'` decodes to U+FFFD) — reported with job 382,
  note kept in `tests/golden/pipeline.yaml`.

## 0.1.0 — unreleased

- M5 (round 2, api-0.80): option values are checked in GNU's order. `ln.c` inspects
  the only valued option it has *inside* the option loop — `case 't':` (`ln.c:529-543`)
  of the `while ((c = getopt_long (…)) != -1)` at `ln.c:491-560` — so `src/lib.rs`
  sets `const OPTIONS_IN_ORDER: bool = true;` and `args::parse` splits its checks
  where the reference does (04 §2, "Value errors before a later getopt error"; the
  table is NOTES.md → "In-loop and post-loop checks"). A second `-t`
  (`ln.c:530-531`) is now reported before a getopt error at a later argument
  (`ln -t d -t d2 -Q` says `multiple target directories specified`, exit 1), while
  the checks the reference makes after its loop — the operand rules (`ln.c:565-569`),
  `-r` without `-s` (`571-572`), the `-T` block (`580-596`) — and this applet's
  refusal of a spec card §3 flag are never reached under a cut (`ctx.options_cut`)
  and leave the core's getopt message, as GNU does. `--help`/`--version`
  (`case_GETOPT_HELP_CHAR`, `ln.c:554-555`) outrank a §3 refusal. Nine goldens
  recorded from GNU, four unit tests, seven gnu-diff rows. The half of `case 't'`
  that is a `stat` (`ln.c:534-541`) cannot be answered from `parse()`: that one
  line differs only when a getopt error follows the `-t`
  (`CONTRACT_REQUEST.md` §4, `ln-order-t-not-a-directory-under-cut`).
- First implementation (M5). Makes links between files, matching GNU coreutils 9.4's `ln`:
  the four operand forms of its usage message (`TARGET LINK_NAME`, `TARGET` in the current
  directory, `TARGET… DIRECTORY`, `-t DIRECTORY TARGET…`), hard links by default and
  symbolic links with `-s`, a link name built from the destination directory and the
  operand's *last component* with its trailing slashes stripped (`file_name_concat` +
  `last_component`, `ln.c:669-672`), and the destination of an existing name is refused
  with the system's own errno (`EEXIST`, `ENOTDIR`, `ENOENT`, `EACCES`, `EMLINK`, `EDQUOT`,
  `ENOSPC`, `EROFS`, `ENAMETOOLONG`). A directory cannot be hard-linked, and the message is
  GNU's (`x: hard link not allowed for directory`, `ln.c:203-208`).
- Options: `-s/--symbolic`, `-f/--force`, `-n/--no-dereference`, `-r/--relative`,
  `-t DIR/--target-directory`, `-T/--no-target-directory`, `-v/--verbose`, `-L/--logical`,
  `-P/--physical` — all of spec card §2. `-f` is GNU's atomic replace, not `unlink` +
  `link`: a temporary name (`Cu` + six random characters, in the destination's directory) is
  linked and then `rename`d over the destination (`src/force-link.c:94-126`), so a failed
  forced link leaves the destination alone and the destination name is never free. `-r`
  builds the target relative to the *link's* directory (`ln.c:123-151`); the `CAN_MISSING`
  walk that needs is asked of the kernel first, because GNU's own walk has no bound for a
  name that re-embeds itself (`NOTES.md`). `-L` and `-P`
  decide whether a symbolic-link source is followed, last one wins, `-s` ignores both.
  Options are read after operands as GNU's optstring allows; `--` ends them; a unique long
  abbreviation is accepted. Out of scope per spec card §3 — `-i/--interactive`, `-b`,
  `--backup[=CTRL]`, `-S/--suffix`, `-d/-F/--directory` — stays visible in `--help` and is
  refused by `parse()` with `UsageError::unsupported`. Every usage error is GNU's text with
  GNU's exit code 1 (`USAGE_EXIT = 1`), including the quoting of operand names (`'a b'`,
  `"it's"`, `'tab'$'\t''here'`) and `-T`'s `missing destination file operand after …` /
  `extra operand <file[2]>`.
- Reuses upstream uutils code where upstream has it: `make_path_relative_to` verbatim
  (`src/upstream/relpath.rs`), `dirname`'s byte manipulation verbatim
  (`src/upstream/dirname.rs`), `command()` from `uu_app()` with the options declared in
  GNU's `longopts` order as 04 §2 requires and the option ids kept. The link-making itself
  is a port of GNU's `main`/`do_link`/`make_safe_copy` structure, because uutils' `ln`
  differs from GNU 9.4 in nine measured ways (UPSTREAM.md lists each). Last-component,
  trailing-slash and concatenation helpers are fresh byte-level ports (`src/pathsplit.rs`):
  `std::path` cannot express them (it treats `a/` and `a` as the same object). No
  `uucore`/`uu_*` dependency was added; the crate depends only on `gvnix-applet-api` and
  `cfg-if` (spec card §11).
- Actions: `ln.create` (class `Write`) always and `ln.replace` (class `Delete`) with `-f`,
  with the destination names the run may write (spec card §5). For the two-operand forms
  `parse()` cannot know whether the last operand is a directory, so both candidate names are
  listed — the direct one and `DIRECTORY/<basename>`; the run creates one of them.
  Schema: `coreutils.ln@1` with `target`, `link`, `kind`; `-v` is the only flag that makes
  the fields present (spec card §4.1); plan lowering `opaque`, no pushdown (§4.2, §4.3).
  `-v` prints rows, and the text boundary renders GNU's `'link' -> 'target'` /
  `'link' => 'target'` lines from them (§4, 04 §9).
- Tests: 136 golden text cases (two of them a partial `-v` run, its `'d/ok' => 'ok'`
    line next to a failed operand's diagnostic) and 67 errors cases recorded from GNU, 15
    structured cases
  (rows, `describe`, `--sql`, `--select`, `--emit`, `--out_*`/`--err_*` routing, `explain`),
  20 pipeline cases, and the generated edge suite with one documented regression
  (`ln-sr-source-expands-to-itself`, the input GNU has no answer for). An 84-row GNU
  differential matrix (every
  in-scope option alone, in clusters, with long abbreviations, with `-`/empty/non-ASCII/
  quoting-hostile names, with `--`, and the option-loop order rows above) is identical to
  the pinned GNU. 43 of the 58 upstream
  uutils tests are ported under their own names and 15 are excluded because they exercise
  `-i`/`-b`/`--backup`/`-S` (UPSTREAM.md); six of the ported ones are adapted where
  upstream's expectation is not GNU's. 57 unit tests (94.9% line coverage). G9's fuzzer
  found two runs that never ended — `-L` and `-r` of a name that re-embeds itself — each
  pinned by a case of its own (`ln-err-L-source-expands-to-itself` recorded from GNU,
  `ln-sr-up-through-unresolvable-link` recorded from GNU, and the edge case above). Its
  `fuzz_args` target now builds a tree of links, a dangling link and a name that re-embeds
  itself under `GVNIX_TEST_CWD` and rewrites any argument naming a path outside it (05
  §G9), and every unit test removes what it made through a `Drop` guard, so the gate
  no longer reports `ln` among the families it had to clean out of TMPDIR.
- G10 is waived by the spec card §10; one bench row is kept because the gate tool has no
  "waived" state, and a timing is recorded in NOTES.md.
