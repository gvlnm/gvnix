# `printenv` changelog

## 0.1.0 — unreleased

- First implementation (M5.8). Prints the values of the named variables, or `NAME=value` for
  every variable of the stage's environment, matching GNU coreutils 9.4: a repeated name repeats
  its value, a set-but-empty variable prints the empty line, an operand containing `=` is looked
  up as a name and therefore never matches, an option written after the first operand is an
  operand, `--` ends option processing, and names are case-sensitive. A name that is not set
  prints nothing (after everything it did find) and exits **1**, silently; a usage error is
  glibc's wording with the Try line and exits **2** (`USAGE_EXIT = 2`, unlike every other
  applet here).
- `-0, --null` ends each entry with NUL instead of a newline. Long options take glibc's
  unambiguous abbreviations (`--n` → `--null`, `--he` → `--help`); there is no `-h` and no `-V`,
  as in GNU 9.4. `--help`/`--version` are answered inside the option loop, before any operand or
  any look at the environment, as `printenv.c` does — with gvnix's own text (NOTES.md).
- Rows, not just bytes: kind `Source`, `InputKind::None`, schema `coreutils.printenv@1` with
  `name` and `value` (both `Str|Bytes`, both `Free`, both present for every argument vector),
  lowering `opaque`, projection pushdown. The environment comes from `ParseCtx`/`RunCtx` — never
  `std::env` — and a name or value that is not valid UTF-8 is carried as bytes. A listing follows
  the session environment's order, which in gvnix is name order where GNU keeps `environ`'s
  (NOTES.md, "Known differences from GNU").
- Actions: one action, `printenv.read` (class `Read`, no resources, no attributes), unchanged by
  any operand or flag; denied, the run prints nothing and exits 126.
- Reuses upstream uutils coreutils `src/uu/printenv@dc1efd89`: its whole decision (which entries,
  in which order, whether the run fails) is kept as `src/upstream/printenv.rs::collect`, and
  `command()` starts from `uu_app()`'s table; the name lookup moved to `src/platform/` because
  Windows compares names case-insensitively. One place renders an entry's bytes for both the row
  path and the text path (04 §9.1), so `-0` cannot apply to one and not the other. See
  UPSTREAM.md.
- Tests: 15 golden text cases and 20 errors cases, 24 structured cases (`--emit`, `--select`,
  `--sql`, routing, `describe`), 12 pipeline cases, 13 edge cases, a 42-row GNU differential
  matrix (42/42 identical over a pinned environment), 58 unit tests, and all 9 upstream uutils
  printenv tests ported (0 excluded).
