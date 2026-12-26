# `stat` changelog

## 0.1.2 — more fields on Windows

- `blocks`, `dev`, `inode`, `nlink` and `mode` (`%b %d %i %h %a`) are shown on Windows too, which has
  had their values since 0.1.2 of gvnix; they were 0.
- A note after the default text names the owner and group ids (api-0.158).

## 0.1.1 — the run's zone (`ctx.tz()`, api-0.92)

`TZ=America/New_York gvnix stat -c '%y'` printed a UTC time, and so did every machine whose
`/etc/localtime` is not UTC. `args::parse` read `TZ` through `Tz::parse` — the pilot's
fixed-offset subset, which answers `None` for a zone name — and fell back to `Tz::utc()`.
The core reads a zone as glibc 2.39 does since `api-0.92` (`docs/CHANGELOG.md`, 04
§Helpers' `Tz` row); this release uses it.

- **The zone** (`args::parse`, one expression) is `ctx.tz()`
  (`crates/gvnix-applet-api/src/ctx.rs:65`): `TZ` as a zone file under `TZDIR` or an
  absolute path, a POSIX string with DST rules (`EST5EDT,M3.2.0,M11.1.0`), glibc's
  fallbacks for an unusable name, and `/etc/localtime` when `TZ` is unset. `StatArgs::tz`
  is the same field as before, so `%x %y %z %w`, the two built-in formats and `-t` all show
  the offset and abbreviation in effect at each instant — `-0400` for a July mtime in New
  York and `-0500` for a January one, `+0530` in Kolkata, `+1030`/`+1100` on Lord Howe.
  No new dependency and no new field: the zone comes from the core.
- Tests: twenty golden cases with `env: { TZ: … }` for a July and a January mtime — `stat -c
  '%x|%y|%z'` and the plain format — for `America/New_York`, `Asia/Kolkata`,
  `Australia/Lord_Howe`, `Europe/Dublin` and the POSIX string `EST5EDT,M3.2.0,M11.1.0`
  (`stat-tz-*`), recorded from the pinned GNU with `TZDIR` = `vendor/tzdata/2026f`, the same
  files the reference container mounts; `tests/gnu-diff.yaml` runs its whole matrix under
  five environments (`envs:`: the base `TZ=UTC`, `America/New_York`, `Asia/Kolkata`,
  `Australia/Lord_Howe` and `EST5EDT,M3.2.0,M11.1.0`) and gained the four `%y %Y` rows, so
  the zone-sensitive directives are compared on corpus files with real mtimes; and the unit
  test `the_run_zone_is_ctx_tz`, which asks for the offset at both instants in each of those
  zones, in the `/etc/localtime` form and in glibc's fallback for a name with no file. That
  takes the differential matrix from 819 to 4235 cases and the text goldens from 46 to 66.

## 0.1.0 — unreleased

- First implementation (M5), from uutils/coreutils `src/uu/stat` @ `dc1efd89` (the vendored
  tree, tag 0.12.0). `command()` starts from its `uu_app()` with GNU 9.4's `long_options`
  order; the format engine (`Stater`'s tokenizing, flags, padding and printing) is copied into
  `src/upstream/format.rs` and re-based on bytes, `display_permissions_unix`/`get_file_display`
  from `uucore` into `src/upstream/mode.rs`. Every choice, and the nine places where upstream
  and GNU 9.4 disagree, are recorded in UPSTREAM.md; 43 of upstream's 46 tests are ported with
  their names, 3 are excluded there with reasons.
- Every in-scope behaviour of spec card §2: the default multi-line format including its device
  variant, `Birth: -` where the file system has no birth time and `UNKNOWN` where an id has no
  name; `-t`; `-c`/`--format` (a newline after the format, escapes not interpreted) and
  `--printf` (escapes interpreted, no newline); `-L`; `-f`; `-` as the stage's input; all 33
  directives of §2 with printf's flags, widths and precisions; `-h`/`-V` refused as GNU
  refuses them. Out of scope per §3 and refused with `UsageError::unsupported`: `%C`,
  `--cached` (listed in `--help`, as GNU's is).
- Format directives are parsed into tokens once, in `args`/`plan`, and the *same* tokens drive
  field activation (`plan::activated`: no options → all fields; `-c`/`--printf` → exactly the
  fields their directives name; `-t` → the terse set) and the text (`text::StatText` renders
  those tokens from a row). A query and a format therefore cannot disagree, and the projection
  pushdown the card §4.3 asks for is exactly the set of directives.
- Two schemas. `coreutils.stat@1`: the card's §4 table, its 21 fields in its order —
  `rdev` (`%t %T %r %R`) and `mount` (`%m`) are rows 20-21 of the card now
  (CONTRACT_REQUEST.md §3/§6, accepted). `coreutils.stat.fs@1`, card §4.0, is what a row
  looks like with `-f`: the operand and the file system's id, name limit, type magic and
  GNU's name for it, its two block sizes and its counters — one `statfs` per operand
  (`FsStats`, `fs_type_name`, api-0.65). `-f` describes rows of that schema, not a text
  stage, so `--emit`, `--sql`, `--select` and routing read a file system like any other
  query, and its text is rendered from those rows by the same token engine the file mode
  uses. Both: lowering `opaque`, `projection_pushdown: true`, `filter_pushdown: None`.
- Values come from the core, not from `std::fs`: `ctx.fs().metadata(path, follow)` including
  `st_blksize` for `%o`/`io_block` — the file's own, not its file system's, which differs
  for a pseudo file system (`/dev/pts/ptmx`, `/proc/self/status`: 1024) and does not exist
  at all for `-`, where the earlier workaround printed 0; `ctx.fs().statfs` for `-f`;
  `dev_major`/`dev_minor` for `%d %D %Hd %Ld %t %T %r %R %Hr %Lr`; `ctx.mounts()` for `%m`,
  `ctx.passwd_by_uid`/`ctx.group_by_gid` for `%U %G` (GNU's `UNKNOWN` when an id has no
  name). A text warning (`QUOTING_STYLE`, an uninterpretable `--printf` escape) flushes the
  stage's output first, as GNU's `error (0, …)` and the core's `err_record` do. Every per-operand failure is an error record carrying the errno (`.io(&e)`) with
  GNU's `cannot statx ‘name’: …` text and `quoteaf` quoting, written in operand order, and
  the run continues; the exit code is GNU's 1.
- `%N` quotes like gnulib: the ten `QUOTING_STYLE` names with `ARGMATCH`'s exact-then-prefix
  matching, the `$'\n'` splitting and clumping of contiguous escapes, the warning for an
  invalid style value (once per run, before any output), and the marks of the `locale` and
  `clocale` styles taken from the run's locale — the typographic pair where its codeset has
  one, `'` and `"` otherwise (measured in `LC_ALL=C` and `LC_ALL=C.UTF-8`). `--cached`,
  `%C`, `-h` and `-V` are refused as GNU's option table does, with glibc's messages
  (`unrecognized option`, `invalid option`, `option '--help' doesn't allow an argument`), all
  exit 1, and `missing operand` when there is no operand.
- GNU's parsing details that are easy to get wrong and are pinned by name: an option given
  again is parsed again and the last wins (`-c %n -c %s`, `-L -L`); `--help`/`--version` are
  answered inside option parsing, before the operand check; `-` is not a file system in `-f`
  mode; a format that begins with `-` is an option's value; the text written before an invalid
  directive stays written; an empty `-c ''` prints the newline and `--printf ''` nothing.
- `-f` writes GNU's text itself (one block per operand, streamed to the stage's output),
  because the card's field list is about files and has no file-system fields
  (CONTRACT_REQUEST.md §6); `describe()` reports a text stage for it.
- Tests: the four golden suites as written in `tests/golden/` — 43 text cases and 22 errors
  cases (recorded from the pinned GNU: every
  directive, the two built-in formats and their device variant, `-t`, both format dialects,
  the escape table, flags/widths/precisions, the quoting styles in a UTF-8 and a single-byte
  locale, `Birth: -`, `UNKNOWN`, and every usage error with GNU's text and exit code), 20
  structured cases (`--emit jsonl/csv/fmt:`, `describe`'s field activation for the default,
  `-t`, `-c`, `-f` and `%m`, `--select`/`--sql` pushdown and renames, routing of rows and of
  error records by errno), 11 pipeline cases (source and middle stage, early close, a 1 GiB
  input to a stage that reads nothing, pipefail, SIGINT, panic isolation), 784 differential
  cases — **798/798 identical** — and 600 s of fuzzing on two targets. 53 unit tests: the
  argument table, the format engine (escapes, the printf number rules, the `INT_MAX` limit,
  byte offsets of a bad directive), the quoting port, field activation, the text of the
  built-in formats, and `--help`/`--version`; line coverage 91.0% (the minimum is 85%). The
  gate adds its own generated cases to the text, pipeline and edge suites (G4 86, G7 22,
  G9 86, `xtask/src/edge.rs`), all of which pass.
- Known differences and the API they wait on: `%o` as the file system's block size
  (CONTRACT_REQUEST.md §1), `-f`'s `ID:`/`Namelen:`/`Type:` (§2), `-f` as a text stage (§6).
  NOTES.md states each with its measurement and the test that pins the boundary.
- G10: the card's `stat {corpus:tree-10k}/*`, written out as the 100 directories the glob
  names (`cargo xtask bench` times with `hyperfine -N`, where no shell expands a glob):
  wall ×1.35 of GNU (×1.30-1.31 in two earlier runs), RSS 5632 KiB against a 12800 KiB
  limit; line coverage 91.0% against the gate's 85%.
