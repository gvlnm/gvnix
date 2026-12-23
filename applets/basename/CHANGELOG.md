# `basename` changelog

## 0.1.1 — unreleased

- A name whose suffix occurs twice loses it only once: `basename a.txt.txt .txt` prints
  `a.txt`, as GNU does. One golden case covers it, recorded from GNU coreutils 9.4.
- The version reported for the command now comes from its `Cargo.toml`, so the two can no
  longer disagree.

## 0.1.0 — unreleased

- Initial implementation for M2: the single-name form `NAME [SUFFIX]`, `-a/--multiple`,
  `-s/--suffix=SUFFIX` (which implies `-a`), `-z/--zero`, `--help`/`--version` as
  long-only options (GNU 9.4 has no `-h`/`-V` here), and GNU's `+a s: z` argument
  splitting: option parsing stops at the first operand, so `basename x -q` takes `-q` as
  the SUFFIX operand and `basename -a x -- -y` prints `--` as a name.
- Name computation is upstream uutils' `basename()` verbatim (`src/upstream/basename.rs`):
  trailing separators removed first, `/` stays `/`, `foo/./` names `.`, a suffix equal to
  the whole name is kept, byte-level suffix strip, no file-system access.
- glibc's usage-error wording and exit code 1: `missing operand` and `extra operand ‘c’`
  from `parse()`; `invalid option -- 'q'`, `unrecognized option '--definitely-invalid'`,
  `option requires an argument -- 's'` and `option '--suffix' requires an argument` from the
  core's option check, which since `api-0.4` models GNU's `+a s: z` optstring and glibc's
  order — options up to the first operand, and a `--help`/`--version` ends them (04 §2).
  This branch merges the tag `api-0.4` and removes the applet-side workaround that existed
  because it did not (`args::missing_suffix_value`, `num_args(0..=1)` on `-s`); as a result
  `basename --help --definitely-invalid` prints the help and exits 0, as GNU does.
- Text schema output with only `line` present (spec card §4.1); one action,
  `basename.compute` (Read, no resources — no file is ever opened); `opaque` plan lowering.
- 31 text + 15 errors + 10 pipeline + 9 structured golden cases recorded from GNU 9.4, a
  105-row GNU differential matrix, 31/31 upstream uutils tests ported (five with a marked
  difference, all recorded in UPSTREAM.md), two fuzz targets.
