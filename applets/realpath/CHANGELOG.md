# `realpath` changelog

## 0.1.1 — unreleased

- The resolver is the core's (api-0.47, `AuthFs::canonicalize_links`): the port of gnulib
  `canonicalize_filename_mode_stk` this applet carried in 0.1.0 moved into `gvnix-sys` after
  the review, so `readlink` and the core give the same answers. No change in behaviour:
  15,000 random runs against GNU 9.4 identical before and after. A link met while
  resolving is no longer authorized one by one; the operand is (as every `AuthFs` call).

## 0.1.0 — unreleased

- First implementation (M5). Prints the resolved absolute file name of each FILE operand,
  matching GNU coreutils 9.4: symbolic links are followed, `.` and `..` are removed,
  repeated separators collapse, `//` and `///` are the root, and relative operands are
  resolved against the stage's `ctx.cwd()`, never the process directory (spec card §7.1).
  The default requires every component but the last to exist; the errno reported for a
  failing operand is the OS's own (`ENOENT`, `ENOTDIR`, `EACCES`, `ENAMETOOLONG`) or
  `ELOOP` for a symlink cycle.
- Options: `-e/--canonicalize-existing`, `-m/--canonicalize-missing`,
  `-s/--strip/--no-symlinks` (lexical), `-L/--logical` (`..` before links) and
  `-P/--physical` (default), `-q/--quiet`, `-z/--zero`, `--relative-to=DIR`,
  `--relative-base=DIR`. All of the spec card's §2 list, and none out of scope: the flags
  are applied in command-line order exactly as glibc's option loop does
  (`realpath.c:192-219`), so `-L -s`, `-s -L`, `-e -m`, `-me`, clusters and repeated
  options land where GNU's do. A failing `--relative-to`/`--relative-base` is fatal before
  any operand is printed, `-q` does not silence it, and with `-e` the value must be a
  directory. Every usage error is GNU's text with GNU's exit code 1 (`USAGE_EXIT = 1`).
  `-E`/`--canonicalize`, which uutils has, is refused as glibc does: it is not in 9.4.
- Reuses upstream uutils code where upstream has it: `make_path_relative_to` verbatim
  (`src/upstream/relpath.rs`), `command()` from `uu_app()` with GNU's `longopts` order, and
  the option ids. The resolver itself is a port of GNU's `canonicalize_filename_mode_stk`
  (`src/canonicalize.rs`), because neither uutils' `canonicalize` nor the core's
  `AuthFs::canonicalize` can express `-s`/`-L` or answer with GNU's errno — measurements in
  the file header, `NOTES.md` and `CONTRACT_REQUEST.md`. See UPSTREAM.md for the approach
  per function.
- Actions: one action, `realpath.read` (class `Read`), with every FILE operand as a `Path`
  resource plus the `--relative-to`/`--relative-base` directories the run reads first
  (spec card §5). Schema: `gvnix.text@1` with only `line` present; plan lowering `opaque`,
  no pushdown (spec card §4).
- Tests: 86 golden text cases and 37 errors cases recorded from GNU, 14 structured cases
  (rows, `describe`, `--sql`, `--select`, `--emit`, `--out_*`/`--err_*` routing, `explain`),
  11 pipeline cases, the generated edge suite plus 8 applet-specific ones, a 71-row GNU
  differential matrix (140 comparisons against the `tree` fixture), and 29 of the 31
  upstream uutils tests ported with their names (the two using `-E` are excluded: not a
  GNU 9.4 option; the differential matrix has 70 argument vectors, each compared against the
  `tree` fixture and a plain file = 140 cases). Golden rows whose answer contains the case directory state that prefix
  with `stdout_regex`; every row of the differential matrix is taken `--relative-to=.`, for
  the same reason — see NOTES.md.
- G10 is waived by the spec card; five measured runs (wall and peak RSS against GNU, with
  the host load for each) are recorded in NOTES.md, and `benches/bench.yaml` keeps the one
  row that is stable enough to report.
