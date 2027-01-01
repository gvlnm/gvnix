# `ls` changelog

## 0.3.0 — icons

- `--icons[=WHEN]` (`always`, `auto`, `never`; gvnix's own option): a character before each name for the kind of file, in the
  name's colour. From a Nerd Font, or emoji with `GVNIX_ICONS=emoji`. What an entry is (directory, link, device, pipe) goes before its
  name's ending, and that before the executable bit; the file is not opened. `auto`: only on a terminal, not when `TERM` is
  `dumb` or `linux`, nor without UTF-8.
- As with colours, only the text has them: JSON, CSV, `--port`s and snapshots do not.

## 0.2.0 — colours

- `--color=always` and `--color=auto` colour the names as GNU 9.4 does, from `LS_COLORS` (`gvnix dircolors` prints one) or
  with GNU's own colours on a terminal that `dircolors` knows. Until now both were refused.
- Only the text is coloured: JSON, CSV, `--port`s and snapshots are the same with and without it.
- New fields `color_key` and `target_color_key`: the `LS_COLORS` key of an entry (`di`, `ln`, `ex`, …).
- `ls -L` on a broken link of the current directory names it as GNU does: `'x'`, not `'./x'`.
- `--time-style=+` prints an empty time, not `?`; `-s` prints `?` for an entry that cannot be read, not `0`; `-lF` puts no
  `@` after a link that cannot be read; `-lp` with `--group-directories-first` puts `/` after a link's target directory.

## 0.1.14 — one separator in a path on Windows

- On Windows, a path that is written with `\` goes on with `\` (`C:\a\b`); it was a mix (`C:\a/b`).
- No change on Linux and macOS.

## 0.1.13 — more columns on Windows

- `blocks`, `mode`, `nlink` and `inode` are shown on Windows too, which has had their values since
  0.1.2 of gvnix. Owner and group stay `?` there.
- `owner` is `platforms = UNIX`; a note after `ls -l` names owner and group (api-0.158).

## 0.1.12 (jobs 355, 360): the `listings` test no longer depends on the filesystem's atime policy

- `tests/listing.rs` pinned every atime to a fixed past date (2025-12-25). A relatime
  filesystem refreshes an inode's atime on read unless the atime is newer than both the
  mtime and the ctime and less than a day old, so a read of the tree between `pin_all`
  and the `-u` listing moved that file to the front of the `-u` order: `cargo test -p
  applet-ls --test listing` went red with `TMPDIR=/tmp` (root ext4 `rw,relatime`) and
  passed with TMPDIR on a second disk. `pin_all` now pins the atimes to one `now + 5 s` (newer
  than the ctime `utimensat` itself sets, equal across the tied group), so no read can
  reorder a `-u` case on any filesystem; ls itself only lstats/opens the directory (no
  regular file is read, strace-checked).
- The `-u` golden alone cannot catch a wrong sort key: it pins atime and mtime to the
  same pattern, so an mtime sort prints the same order (shown with a plant). A two-file
  check inside `listings` pins them apart (p: old mtime, new atime; q the reverse) and
  asserts `-u` prints `p` first while `-t` prints `q` first. That check now also `read`s
  `p` between the pin and the `-u` listing, pinning the relatime property itself.
- Review round 1 (job 360): the review found the code did not do what its comment said:
  `pin_all` and the key test pinned the atimes to plain `now` (0 ns) while `utimensat`
  sets the ctime to the current time *with nanoseconds*, so atime < ctime, relatime still
  refreshed the atime on any read, and the `-u` order could change - the original flake.
  Both now pin to `now + 5 s` as the comment says; shown with a plant that a read between
  pin and `-u` listing reorders plain `now` but not `now + 5 s`.

## 0.1.11 (job 322): `-R` child headers with trailing-slash operands

- Review (Claude, 2026-12-09): GNU ls does not walk with fts; it names a subdirectory with
  gnulib's `file_name_concat` (ls.c `extract_dirs_from_files`): trailing slashes after a
  name go (`d//` + `sub` = `d/sub`), a name of only slashes stays whole (`ls -R //` prints
  `//boot:`, `ls -R ///` `///boot:`; the job's fts rule gave `/boot:`). `attach` follows
  `file_name_concat`; the 14-operand differential (`d`, `d/`, `d//`, `d///`, `./d…`, `.`,
  `./`, `.//`, `l/`, `l//`, absolute `…/d/`, `…/d//`) is byte-identical to GNU 9.4.
- `ls -R d//` doubled the slashes in every subdirectory header (`d//sub:`). GNU's fts
  trims two or more trailing slashes of an operand to one, and appends a `/` to a child's
  path only when the parent does not already end in one (lib/fts.c, NAPPEND), so the
  children are `d/sub:`, while the operand's own header stays as typed (`d//:`).
  `run.rs:attach` now trims as fts does; `ls -R d/`, `./d/` and `d` are unchanged.
- 7 new edge goldens recorded from GNU 9.4 (`-R d/`, `./d/`, `d//`, `./d//`, `d///`, and
  a symlink `l -> d` as `l//` with and without `-L`); unit tests for `attach`.

## Unreleased (core change on main, Claude 2026-12-07): the terminal's width

- `-C` takes its width from the terminal before `COLUMNS`, as GNU 9.4 (`ParseCtx::term_size`, api-0.129; measured on a 200x24 pty with `COLUMNS=100`: 200 wide; 0 columns falls back to `COLUMNS`, then 80). Before, every terminal without `COLUMNS` was 80 wide. Compared with GNU on ptys (six size/`COLUMNS` setups): identical. The version stays until the next ls job.

## 0.1.10 — the run's real zone (api-0.92)

- `TZ` names a zone now. `args.rs` built the zone with `Tz::parse(env_str("TZ"))`, the
  pilot's fixed-offset subset, which answers `None` for a zone *name* — so
  `TZ=America/New_York`, and any machine whose `/etc/localtime` is not UTC, listed UTC
  times. `LsArgs.tz` now comes from `ParseCtx::tz()` (api-0.92): `TZ` as glibc 2.39 reads
  it (zone files under `TZDIR`, else `/usr/share/zoneinfo`; a leading `:` dropped; an
  unset or empty `TZ` is UTC; a name with no file is UTC under the abbreviation of its
  last path component; POSIX strings with their DST rules; `/etc/localtime` when `TZ` is
  unset), and `format_gnu_time` takes the offset and abbreviation in effect at each
  instant. `Env` no longer carries the raw `TZ` string, and `parse_env` takes the
  `ParseCtx` that `parse()` already had instead of only its `options_cut`.
- 15 new text goldens with `env: { TZ: … }` (`America/New_York`, `Asia/Kolkata`,
  `Australia/Lord_Howe`, `Europe/Dublin`, and a POSIX `TZ` string), recorded from GNU 9.4
  in the reference container; all 15 fail on the previous commit. G4 now 138 text cases;
  the matrix gains three zone-format rows, G5 280/280 identical. Known difference 4 ("a
  zoneinfo name is UTC") is gone from NOTES.md.
- `docs/applets/ls.md` §8 still names `applet version 0.1.9`; that line is the owner's
  (08 §10).

## 0.1.9 — option values checked in GNU's order (api-0.80)

- `AppletImpl::OPTIONS_IN_ORDER` is set and `args::parse_env` splits its checks where
  `decode_switches` does: glibc reports a getopt error when its loop *reaches* the option,
  while `ls.c` refuses option values *inside* that same loop — `-w` (ls.c:2023-2027),
  `-T` (ls.c:2102-2104), and the `XARGMATCH` calls for `--classify` (ls.c:2055), `--sort`
  (ls.c:2135), `--time` (ls.c:2143), `--color` (ls.c:2160), `--quoting-style` (ls.c:2193).
  So when the core calls `parse()` on the arguments before the failing one (`ctx.options_cut`,
  04 §2 "Value errors before a later getopt error"), the replay already answers GNU's error,
  with GNU's status and `Try` line: `ls -w x -T` now says `invalid line width: ‘x’`, not
  `option requires an argument -- 'T'`.
- What `ls.c` checks after its loop is answered `Ok` there, so the core prints its getopt
  error: the `--time-style` decode (`case TIME_STYLE_OPTION:` only stores the value at
  ls.c:2198-2199; it is validated at ls.c:2393-2448, inside `if (format == long_format)`) —
  `ls -l --time-style=x -I` reports `option requires an argument -- 'I'`, as the reference
  does — and the pilot's refusal of an out-of-scope option, which is not one of `ls.c`'s
  loop checks (for `ls -x -T` the reference prints glibc's message). Nothing changes when
  `options_cut` is false: the same arguments without a getopt error give the same answers as
  before, refusals included.
- Goldens: 33 cases recorded from GNU (`ls-order-*` in `tests/golden/errors.yaml`, 18 → 51)
  — for each of the seven loop options a bad value followed by a value-taking option with
  no value, by an unknown short option, by an unknown long option, the same pair behind an
  operand, and the same with the getopt error *first*; the two post-loop `--time-style`
  checks and the two refusals, where getopt's error wins.
- Differential: `tests/tools/order-diff.sh` — 464 argv vectors: every spelling of a loop
  option (`-w x`, `--width x`, `--width=x`, `-T` likewise, `--sort x`/`--sort=x`, …) x a
  value GNU refuses (not a number, trailing junk, a sign, empty) x the three getopt tails
  (`-T`/`-w`, `-y`, `--bogus`), placed in front of, behind and around an operand, plus the
  tails first; host GNU 9.4, stdout, stderr and exit code compared (`order runs=464
  differ=0`). Unit tests cover `parse()` with the cut on and off for the loop value checks
  and the post-loop `--time-style` check, and `tests/…option_values_reach_the_user_in_gnus_order`
  runs it through the core; both halves of the split are shown to be load-bearing in PR.md.
- `NOTES.md`, "In-loop and post-loop checks (api-0.80)": the list with `ls.c` line numbers.

### Review round 2 (the same 0.1.9)

- **G9's argument fuzz target is bounded** (`fuzz/fuzz_targets/fuzz_args.rs`): `ls` walks
  whatever an operand names, and the harness passed absolute paths, so `-R /` walked the
  whole file system and libFuzzer reported a timeout whose finding was the file system.
  The tree is now built once where the stage looks (`GVNIX_TEST_CWD`, falling back to
  `temp_dir()/gvnix-fuzz-ls`, never removed) and every argument that starts with `/` or
  names `..` is rewritten before the run, as `applets/du` and `applets/find` do. The
  16-argument cap and the empty stdin are unchanged; `cargo xtask fuzz ls` finds nothing.
- **A command-line directory operand widens the file group's columns** (`args::Gobbled`,
  filled by `run_inner`, read by `text::gobbling`): gnu's `gobble_file` (ls.c:3615-3685)
  widens every column it pads for each command-line operand, and `extract_dirs_from_files`
  (ls.c:3741) does not undo it for the operands it moves out to be listed later, because
  only `clear_files` (ls.c:3255-3269) does and it runs per directory listing (ls.c:3026).
  `ls -l d/f d` therefore pads the size column to the width of `4096` while `d`'s own
  listing keeps its own widths. Done for the inode, block, link-count, owner/group and
  size columns; no row is added for such an operand (`ls-emit-widen`).
- Tests: `ls-widen-file-dir`, `ls-widen-quoting-c` and the control `ls-widen-dir-only`
  (text, recorded from gnu), the live `ls-widen-live` (pipeline),
  `ls-emit-widen` (structured), and `the_file_operand_group_is_wide_for_the_directory_operands`
  in `tests/listing.rs`, which reads the fixture's own `stat` numbers.

## 0.1.8 — less work per row

- Sorting by name prepares each name once for the collator (`Collation::prepare`), not
  at each of its `log n` comparisons.
- The small strings a row repeats (kinds, indicators, mode strings, owner and group
  names) are one shared value each; a row clones an `Arc` instead of allocating them.
- `-l` columns are written directly and padded from a run of spaces (no `write!` with
  widths, no `" ".repeat`). Output unchanged (274 goldens, 268 gnu-diff cases).
- User instructions, `ls -lR tree-200k`: C.UTF-8 4.42 G → 3.71 G, en_US.UTF-8 8.21 G →
  5.78 G (GNU 1.79 G and 3.48 G).

## 0.1.7 — listings by directory handle (api-0.73)

- A directory is opened once (by path for an operand, through its parent's handle under
  `-R`) and its entries are stat'ed, read as links and entered through it by name. `-a`
  keeps `.` and `..` where readdir puts them (`DirHandle::entries_with_dots`; `-f` order).
  The `-R` loop check uses the open directory's own `fstat`, after the open, as GNU does.
- `ls -lR tree-200k` 0.83 → 0.71 s (GNU 0.96 s); `ls -lR --sql "SELECT name, size ORDER BY
  size"` within G10 (x1.21 of `find -printf | sort`).
- A tree deeper than `PATH_MAX` is listed to the bottom (GNU ls says "File name too long"
  there), and a directory swapped for a link while `ls -R` runs is not entered (tests
  `a_tree_deeper_than_path_max_is_listed`, `a_directory_swapped_for_a_link_is_not_entered`).

## 0.1.6 — a reordered listing in bounded memory (api-0.72)

- After a query sorts rows across directories (`ls -lR --sql "SELECT * ORDER BY mtime"`)
  every remaining row arrives in one group; the formatter held them all to align the
  columns (507 MiB for /usr, 253 k entries). It now renders them in chunks of 8 MiB of rows,
  each aligned on its own, with no `total` line (30 MiB on tree-200k, 2.5x faster than GNU's
  `find -printf … | sort -n`). Listings that fit in one chunk print as before.

## 0.1.5 — quoting by the run's character set (api-0.71)

- The gnulib `quotearg` port moved to the core (`gvnix_applet_api::gnu::quotearg`);
  `src/quote.rs` maps `ls`'s styles onto it, in the codeset `parse` reads from the
  stage's environment. In the C locale (or any non-UTF-8 one) a byte above 0x7f is
  escaped (`ls -b` → `\303\251`, `-q` → `??`) and `locale`/`clocale` use `'…'`/`"…"`, as
  GNU 9.4 does; UTF-8 locales are unchanged.
- A name with a `'` that ends inside a `$'…'` escape (`it's` + newline) now gets GNU's
  leading `''` (gnulib's second pass keeps `pending_shell_escape_end`).

## 0.1.4 — reordered recursive listings

- `ls -R --sql "… ORDER BY …"` sorts across directories: a row of another directory than
  the group it arrives in is shown by its path, and the groups left empty get no header
  (before, the rows were printed under the wrong directory). Golden
  `ls-sql-recursive-order-by`.

## 0.1.3 — error records carry errno (api-0.32)

- "cannot access", "cannot open directory" and the other diagnostics built in `fail()`
  now carry the symbolic `errno` and numeric `code` (`ErrRecord::…io(&e)`); they had
  `errno = None`. So `ls d nope --err_Missing="errno = 'ENOENT'" --port Missing=m.txt` routes
  the error (02 §6). Text output is unchanged.

## 0.1.2 — locale collation (api-0.29)

- Names sort in the run's locale (02 §11.1), as GNU's `strcoll`: `-1`/`-l` default, and the
  name tie-breaks of `-S`, `-t`, `-X` (whose extension key collates too, ls.c
  `cmp_extension`). `-v` keeps `strcmp` for its tie-break (ls.c `cmp_version`). Byte order
  under C/POSIX/`C.UTF-8`, so every C.UTF-8 golden is unchanged. Edge goldens
  `ls-locale-en-us-name`, `-extension`, `-reverse`, `ls-locale-c-utf8-is-bytes`,
  `ls-locale-lc-all-wins` (recorded from GNU ls on the reference host).

## 0.1.1 — predicate pushdown (api-0.28)

- `describe` declares `FilterSupport::Fields(&["name", "path"])` (not with `-R`), and
  `read_entries` tests the pushed `WHERE` terms after readdir, before the `stat`: an entry
  they reject is not stat'ed and not reported (`ls -lL d --sql "WHERE name LIKE '%.log'"`
  says nothing about a dangling link `d/zz`). Output is unchanged: the query stage still
  applies the whole `WHERE`, and the `total` line was already computed from the rows the
  formatter is given. Goldens `ls-sql-name-filter-skips-stat`, `-and-late-term`,
  `-or-is-not-pushed`; plan test `filter_pushdown_is_name_and_path_except_recursive`.
- `AppletMeta.version` is `env!("CARGO_PKG_VERSION")`: Cargo.toml is the one place the
  version lives (`gvnix ls --version` → 0.1.1).

## 0.1.0 — merged 2026-11-12

- Initial implementation (M3, C3.7): every in-scope flag of the spec card, rows of
  `coreutils.ls@1` with side rows for the listing's groups, a GNU 9.4 text formatter,
  projection pushdown, `sort_within` lowering.
