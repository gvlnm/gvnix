# `ls` notes

`ls` is the reference structured applet (spec card §1): rows of `coreutils.ls@1`, a
`TextFormatter` that prints GNU 9.4's text from those rows alone, projection pushdown, and
a plan lowering. Written by Claude (spec card: Owner Claude), against GNU coreutils 9.4's
`src/ls.c` and gnulib's `quotearg.c`/`filemode.c` (coreutils-9.4.tar.xz); line references
below are to that tarball.

## How it is built

- **Arguments** (`args.rs`): clap accepts GNU's whole option set (in `long_options`
  order, for the core's ambiguity messages), and `parse()` replays the options in argv
  order, as `decode_switches` (ls.c:1902) does — several overwrite each other (`-1` after
  `-l` changes nothing; the last of `-l`/`-C`/`-1` wins; `-u`/`-c`/`--time`; `-f`). The
  environment (`QUOTING_STYLE`, `TIME_STYLE`, `COLUMNS`, `TABSIZE`) and whether the
  text ends on a terminal come from `ParseCtx` (api: `ParseCtx::env`, `stdout_tty`), and
  so does the run's zone from `ParseCtx::tz()` (api-0.92): `TZ`, `TZDIR` and
  `/etc/localtime`, read as glibc 2.39 reads them, held as `LsArgs.tz` and asked per
  instant by `gnu::format_gnu_time` (its offset and abbreviation are the ones in effect at
  that time, which is why one listing can show `EST` and `EDT`).
  argmatch's prefix rule and its "Valid arguments are" message are ported (status 1, as
  `usage (EXIT_FAILURE)`), and so are the `die()`s without a Try line (`invalid line
  width`, status 2).
- **Listing** (`run.rs`): `main`/`gobble_file`/`extract_dirs_from_files`/`print_dir`.
  Operands are stat'ed and split into files and directories (with GNU's command-line
  dereference rules), each group sorted (`cmp_*`: ties by name, `-r` reverses the whole
  comparison, `--group-directories-first` first; a stable sort of a permutation),
  directories listed depth first with `-R` and loop detection. Which entries are stat'ed
  is GNU's rule (`format_needs_stat`, `format_needs_type`, `check_symlink_mode`, ls.c
  1719-1727, 1685) plus what pushdown asks for: `ls d --select name` stats only `d`.
  Directory entries come from `AuthFs::read_dir_all` (readdir order with `.` and `..`, and
  `d_ino`, for `-f` and `-i`).
- **Rows and side rows**: one row per listed entry, with the fields `describe()` made
  present. Side rows (`coreutils.ls.group@1`, `Output::side_row`) mark where each group
  starts and ends, carry `header` (print the `dir:` line: several operands or `-R`,
  `print_dir_name`) and `more` (the blank line after the file operands when directories
  follow), and `now` (recent vs old dates). Without them the rows could not say that an
  empty directory was listed, or where a message about an entry falls.
- **Text** (`text.rs`): `print_long_format` (widths per group; numbers right-aligned,
  names left-aligned; `major, minor` for devices; `?` fields for an entry whose stat
  failed), `print_many_per_line` with `calculate_columns` and `indent` (tabs at `-T`, 8 by
  default), `print_file_name_and_frills`, and the `align_variable_outer_quotes` pad. A
  group's header is written when the group starts (GNU writes it before reading the
  directory, so a message about an entry follows it); the entries when it ends. A
  one-per-line listing without `-i`/`-s`/alignment streams.
- **The file group's column widths** (`args.rs: Gobbled`, filled by `run_inner`, read by
  `text::gobbling`): the maximum over **every command-line operand**, not only over the entries
  printed in that group. `gobble_file` (ls.c 9.4:3615-3685) widens the inode, block-count,
  link-count, owner/group and size columns for each operand; `extract_dirs_from_files`
  (ls.c:3741) then moves the operands that are directories out of the group, to list them
  later, and does not undo the widening — only `clear_files` (ls.c:3255-3269) does, and that
  runs per directory listing (ls.c:3026), never before the file group. So `ls -l d/f d` pads
  the file's size column to 4 (a directory occupies 4096) while `d`'s own listing pads to 1.
  Those operands contribute no rows of the group (`ls-emit-widen` pins that), so the widths
  belong to the invocation, as `wc`'s column width does (`applets/wc/src/args.rs:86`); the
  text of a counted column is produced by the same `blocks_text`/`who_text`/`human_or` the
  rows use, so it is measured exactly as a printed entry would be.
- **Quoting** (`quote.rs`): a port of `quotearg_buffer_restyled` for a UTF-8 locale and
  of `quote_name_buf`'s `-q` pass; widths from the reference libc's table
  (`gnu::wcwidth`, `mbswidth` counting control characters as 0, as gnulib's `mbsnwidth`).

### In-loop and post-loop checks (api-0.80, `OPTIONS_IN_ORDER`)

glibc reports a getopt error when its loop *reaches* the option, and `decode_switches`
refuses most option values *inside* that same loop (`ls.c:1915-2241`: `while (true)` at
ls.c:1915, `getopt_long` at ls.c:1918-1920 with the optstring `"abcdfghiklmnopqrstuvw:xABCDFGHI:LNQRST:UXZ1"`
at ls.c:1919 — `-w`, `-T`, `-I` take a value), so which error the user sees is decided
by where the check sits. The applet opts in (`src/lib.rs`: `const OPTIONS_IN_ORDER: bool
= true;`); the core then calls `parse()` on the arguments before the failing one with
`ctx.options_cut` set (`crates/gvnix-applet-api/src/registry.rs:217-234`; an `Err` from
there is printed, an `Ok` is dropped and the core's own message is used). `args::parse_env`
takes that flag (`src/args.rs:483`) and splits its checks where `ls.c` does
(`src-ref/gnu94/coreutils-9.4/src/ls.c`, cited as `ls.c:…` below; `cargo xtask golden ls
--suite errors --record-from-gnu <id>` measured every row).

| Where | Check | In `args::parse_env` |
|---|---|---|
| in the loop | ls.c:2023-2027 `case 'w': width_opt = decode_line_length (optarg); … error (LS_FAILURE, 0, "invalid line width", quote (optarg))` (`decode_line_length` = ls.c:1867-1884, `xstrtoumax` base 0) | the `"width"` case of the event replay: `UsageError::fatal("invalid line width: …", 2)`, no `Try` line — reached on a cut because the replay walks the arguments in command-line order (`ls-order-width-*`) |
| in the loop | ls.c:2102-2104 `case 'T': xnumtoumax (optarg, 0, 0, MIN (PTRDIFF_MAX, SIZE_MAX), "", "invalid tab size", LS_FAILURE)` | the `"tabsize"` case: `UsageError::fatal("invalid tab size: …", 2)` (`ls-order-tabsize-*`) |
| in the loop | ls.c:2051-2057 `case 'F': … XARGMATCH ("--classify", optarg, when_args, when_types)`; ls.c:2134-2135 `--sort`; ls.c:2142-2143 `--time`; ls.c:2156-2160 `--color`; ls.c:2192-2193 `--quoting-style` — `XARGMATCH` → `argmatch_die` → `usage (EXIT_FAILURE)`: status 1 *with* a `Try` line | the `xargmatch` calls in the same cases (`--classify=x`, `--color=x`, `--sort x`, `--time=x`, `--quoting-style=x`), `UsageError.with_code(1)`, `hint = true` (`ls-order-classify-*`, `ls-order-color-*`, `ls-order-sort-*`, `ls-order-time-*`, `ls-order-quoting-*`) |
| in the loop, no check | ls.c:2078-2079 `case 'I': add_ignore_pattern (optarg)` and ls.c:2125-2131 `case HIDE_OPTION:` — any string is accepted | nothing to order; both options are out of scope here anyway (spec card §3) |
| in the loop, of options the pilot refuses | ls.c:2146-2147 `--format`, ls.c:2171-2175 `--hyperlink`, ls.c:2186-2187 `--indicator-style`, ls.c:2206-2213 `--block-size` (`human_options` → `xstrtol_fatal`) | the refusal ("not supported by gvnix yet") is *not* one of `ls.c`'s loop checks, so a cut does not give one: `if !cut` around the `UNSUPPORTED` table (`src/args.rs:515`) and around the `--color` refusal in its case (`src/args.rs:610`) — measured: for `ls -x -T` the reference prints glibc's `option requires an argument -- 'T'`. Without a cut the refusal stands (Known difference 1: for those four, GNU's own *value* message is not reproduced) |
| in the loop, getopt's own | ls.c:1918 `getopt_long` (a bad option, a missing value) and ls.c:2240-2241 `default: usage (LS_FAILURE)` | the core's option table (`OptTable::check_at`): the applet never makes these (`ls-order-getopt-wins-*`, `the_getopt_error_wins_when_the_bad_option_comes_first`) |
| after the loop | ls.c:2198-2199 `case TIME_STYLE_OPTION: time_style_option = optarg;` stores the value; it is decoded only at ls.c:2393 `if (format == long_format)` — the `+FORMAT` form at ls.c:2417-2419 (`error (LS_FAILURE, … "invalid time style format")`) and the table at ls.c:2435 `argmatch_invalid ("time style", …)` → ls.c:2448 `usage (LS_FAILURE)` | guarded (`match time_style(…) { Err(_) if cut => … }` at `src/args.rs:770-773`): on a cut nothing is reported and the core prints its getopt error (`ls-order-time-style-argmatch`, `ls-order-time-style-format`); without a cut the check is GNU's, status 2, `Try` line for the table and none for `+FORMAT` |
| after the loop | ls.c:2262-2266 the `format` default, ls.c:2338 `qmark_funny_chars`, ls.c:2341-2353 the quoting default, ls.c:2387-2391 the `sort_type` default, ls.c:2479 `return optind` | no error is possible: computed after the replay, unchanged by a cut (the value `parse()` returns there is dropped by the core) |
| after the loop | ls.c:2294-2302 the `COLUMNS` read and ls.c:2322-2333 the `TABSIZE` read — `error (0, …)` "ignoring invalid width/tab size in environment variable …": a warning, printed at run time, not a usage error | the `warnings` list in `LsArgs`, filled after the replay; a cut never runs, so it is never printed |
| after the loop | ls.c:2374-2377 `dired &= (format == long_format) & !print_hyperlink; if (eolbyte < dired) error (LS_FAILURE, 0, "--dired and --zero are incompatible")` — the one pair of options `ls.c` says conflicts | not built here: `--dired` and `--zero` are out of scope (Known difference 1), so there is nothing to skip |
| after the loop | main ls.c:1671-1673 `parse_ls_color ()`, and ls.c:1751-1764 `n_files = argc - i` over the operands: "missing operand" is `.` for `ls`, extra operands are never an error | nothing to skip: colour is out of scope and `ls` has no operand-count error at all |

That is the whole division for this applet: the seven loop checks above are the values
`ls` refuses while reading them, and only the `--time-style` decode can report anything
after the loop. Both halves are load-bearing, which the two mutations in `PR.md` show
(with `OPTIONS_IN_ORDER` false the 22 in-loop goldens fail and `tests::option_values_reach_the_user_in_gnus_order`
with them; with `options_cut` ignored the 4 post-loop/refusal goldens fail, and `tests/tools/order-diff.sh` reports
`differ=34`).

## Known differences from GNU

1. Out of scope (spec card §3), refused with "not supported by gvnix yet", status 2:
   `-x`, `-m`, `--format`, `--hyperlink`, `-Z`, `-k`, `--block-size`, `-D`,
   `--indicator-style`, `--hide`, `-I`, `-B`, `--zero`, `--author`, `--sort=width`.
   The refusal replaces GNU's own answer for those options — including a value GNU itself
   rejects in its loop (`--format=x`, `--hyperlink=x`, `--indicator-style=x`,
   `--block-size=x`: ls.c:2146, ls.c:2171, ls.c:2186, ls.c:2206 print
   `invalid argument … for …` instead) — and it is *not* reordered by api-0.80: a cut
   never gives a refusal (see above), so `ls -x -T` reaches glibc's message.
2. No ACL or security-context marker after the mode string (GNU prints `+` or `.` and
   widens the column when any file in the listing has one). Files in the tests have none.
   `--icons` (0.3.0) is not GNU's; `src/icons.rs`. Like `--color` with `ex=`, it needs the mode of every file, so
   an entry that cannot be stat'ed gives a message that plain `ls` does not.
   Colours (0.2.0) follow ls.c 9.4 `parse_ls_color`, `get_color_indicator` and
   `print_name_with_quoting` (`src/colors.rs`, `src/text.rs`), its quirks included: `^?` in
   `LS_COLORS` also writes the `?`, and `-f` turns an earlier `--color` off. Not done: GNU
   puts the terminal's colour back when a signal stops it in the middle of a name. `ca=`
   works here; Debian's and Ubuntu's `ls` are built without it.
3. `-s` and `total` use 1K blocks rounded up per file; GNU rounds the sum of 512-byte
   blocks once. They differ only for a file with an odd `st_blocks`, which ext4, tmpfs and
   overlayfs never report (they allocate in 4K).
4. `ls -l /proc/self/fd` shows more descriptors than GNU's: the core keeps duplicates of
   stdout and stderr (and of stdin) open in the process. The listing itself is right.

## Deliberate deviations (approved by Claude)

- Project-wide: messages, dates and quoting use C.UTF-8 whatever the environment says,
  but names are *ordered* in the run's locale (`LC_ALL`/`LC_COLLATE`/`LANG`, 02 §11.1,
  api-0.29), close to glibc and identical in C/C.UTF-8; `--help` and
  `--version` text is gvnix's; 141 for a closed downstream; getopt order and closed standard
  descriptors as in `head`'s review.
- In a static build, user and group names come from `/etc/passwd` and `/etc/group` (api-0.23;
  a user known only to LDAP/SSSD shows as a number, as GNU shows any id it cannot look
  up).
- Project-wide (api-0.28, owner's decision 2026-11-13): with `--sql "WHERE …"`, a directory
  entry the pushed `name`/`path` terms reject is never stat'ed, so a stat error about it is
  not reported (GNU has no `--sql`; the same listing without the query reports it).

## Test coverage notes

- Long-format goldens use `-n` and pin every shown time (`mtime:`): owner and group names
  differ between the host (live run) and the reference container (recording).
- The `ls-tz-*` goldens set `env: { TZ: … }`. Every golden and differential run has
  `TZDIR` = `vendor/tzdata/2026f` (`xtask/src/exec.rs:136-137`), and the reference
  container mounts those same files as `/usr/share/zoneinfo` (`xtask/src/slots.rs:77-79`),
  so a zone name means the same zone on both sides. Each pins one mtime in July and one in
  January, so a case shows both sides of a DST year in one listing. `/etc/localtime` (no
  `TZ`) cannot be pinned by a case; it was checked by hand in the reference container with
  a zone file bind-mounted over `/etc/localtime` (PR.md, 0.1.10).
- Inode numbers differ between two materialisations of the same fixture, so `-i` is
  compared only by the review probe, which runs both tools in the container on one tree
  (a review script, not shipped), and by the unit tests.

- Upstream tests: 118 ported (115 run on Linux, 1 ignored upstream), 89 excluded with a
  reason (UPSTREAM.md); `cargo xtask uutils-tests ls` passes. The port found nine
  differences from GNU, all fixed: `-w=N` (getopt keeps the `=`), invalid `COLUMNS` and
  `TABSIZE` warnings, `-C -w 0` (two spaces, one line), `?` for the inode of an entry
  whose stat failed (`-Li` on a dangling link), the directory kept open while its
  entries are stat'ed (`/proc/self/fd`), `-T 0xff`, `--time-style=posix-` (an empty
  argmatch value is ambiguous), a write error is status 2 (`LS_FAILURE`), and the escape
  style's space in `-R` headers (only file names quote it). GNU also refreshes its clock
  for a file newer than the start (`print_long_format`); gvnix does the same at the end of
  a group.

## Open questions for review

None.
