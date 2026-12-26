# `df` changelog

## 0.1.2 — Windows (api-0.157)

- **`df` runs on Windows**: a line per drive letter (`C:` on `C:\`), or for the drive a path is on.
  A network drive's source is its share, and `-l` leaves it out without asking the server.
- A drive letter's colon does not make it a server's name there (`platform::remote`).
- Nothing changes on Linux and macOS.

## 0.1.1 — option values checked in GNU's order (api-0.80)

- `AppletImpl::OPTIONS_IN_ORDER` is set and `parse()` answers glibc's option loop
  (04 §2, "Value errors before a later getopt error"): `df.c` reads its option *values*
  inside that loop — the block size at `df.c:1626-1633` (`xstrtol_fatal` ends the run
  there), the `--output` field list at `df.c:1713-1715` (`decode_output_arg`, through
  `usage (EXIT_FAILURE)`), and the mutually exclusive pairs at `df.c:1634-1641`,
  `df.c:1661-1676`, `df.c:1697-1712` — so when the core's option check fails at a
  *later* argument it calls `parse()` on the ones before it with `ctx.options_cut`
  and prints an error returned there: `df -B x -Q` says `invalid -B argument 'x'`, not
  `invalid option -- 'Q'` (measured with `cargo xtask gnu-run df`, recorded as the
  `df-err-order-*` cases). Everything the reference checks *after* its loop — the
  type both selected and excluded at `df.c:1749-1770`, which `run` still reports
  without a cut (`df-err-type-both`) — is skipped under one, as is our own refusal
  of `--sync`/`--no-sync`, which `df.c:1677-1682` accepts: `df --sync -Q` is glibc's
  error, exactly as GNU prints it (`df-err-order-sync-then-getopt`). NOTES.md,
  "In-loop and post-loop checks", is the list with the source lines.
- `tests/gnu-diff.yaml` grows the matching argument pairs (156 → 170 vectors), and
  `src/lib.rs`'s `option_values_reach_the_user_in_gnus_order` runs the opt-in itself
  through the registry, so it fails if the constant is dropped.
- The GNU source citations in `src/args.rs` are corrected to coreutils-9.4's real
  line numbers (`src/df.c`, `lib/human.c`, `lib/xstrtol.c`, `lib/xstrtol-error.c`,
  `lib/human.h`), read from the pinned 9.4 tree; the option loop is `df.c:1613-1728`,
  not the range the first draft printed.
- A unit-test fixture that writes a mount table under `TMPDIR` now removes it with a
  `Drop` guard, and the fuzz target builds its tree under `GVNIX_TEST_CWD` and rewrites
  path arguments, so G9 leaves nothing behind and reads nothing outside its scratch
  tree (docs/05 G9, the hygiene note of the gate).

- A valued option takes the next argument as its value whatever that argument starts with
  (review round 1, item 1). glibc reads the value before it looks at the word: `df.c:1616`'s
  optstring is `"aB:iF:hHklmPTt:vx:"`, and the values of `B:`, `t:`, `x:` are used at
  `df.c:1626-1633`, `df.c:1684-1688`, `df.c:1693-1695`. `command()` did not let clap accept
  such a command line — only *validation* goes through clap here — so `df -B -1 /` ended as
  the core's `invalid option -- '1'` + Try line instead of reaching `xstrtol_fatal` with the
  value `-1`, and `df -t -x`, `df -x -t`, `df -F -x` failed the same way. Every valued
  option is now declared `allow_hyphen_values(true)`, as `du`'s `valued()` helper always was
  (`--block-size=-1` was already right: an inline `=` value never makes that decision);
  `--output` keeps its inline-only value, so a bare `--output` followed by `-h` is two
  options on both sides. The goldens are the four `df-err-value-*`/`df-err-order-value-b-hyphen`
  cases in errors.yaml (recorded from GNU) and the two whose run is a table in edge.yaml
  (`df-edge-value-x-hyphen`, `df-edge-value-output-hyphen`), plus 8 more gnu-diff vectors
  (170 → 179).
- `devtmpfs` and `squashfs` are dummy file systems (review round 1, item 2). The reference
  build is Ubuntu's `coreutils 9.4-3ubuntu6.3`, which carries
  `treat-devtmpfs-and-squashfs-as-dummy-filesystems.patch` — its changelog lines are quoted
  in `src/run.rs::is_dummy`, in NOTES.md and in UPSTREAM.md — so plain `df` prints no
  `udev /dev` row on a host whose `/dev` is devtmpfs and no snap rows at all, `df -a`
  prints them, `df -t devtmpfs` answers `no file systems processed` (`df.c:1849`, exit 1,
  no Try line), and a FILE operand on one still prints its row (`show_listed_fs`,
  `df.c:70`/`df.c:1022`). Pristine 9.4 has neither type in `ME_DUMMY_0`
  (`lib/mountlist.c:171-188`); we follow the binary every golden is recorded from. The
  fixture grows one row of each (`mountinfo` 18 and 19 with their `statfs` lines); the
  goldens are `df-edge-dummy-*` (hand-written, `skip_gnu`: GNU cannot read a fixture
  table), the `df-a` case in text.yaml gains both rows, `df-default` still shows neither,
  and `run.rs`'s test `the_two_dummy_types_of_the_reference_build_are_dummy` pins all
  three shapes. USAGE.md §1 says it in user words.
- `CONTRACT_REQUEST.md` "Outcomes" records the review's two answers (§1 not now, §2 agreed).

## 0.1.0 — unreleased

- The applet. One action (`df.read`, class `Read`, the FILE operands as resources), one
  schema (`coreutils.df@1`, twelve fields: the four GNU tables — blocks, inodes, types,
  the `--output` list — are the same rows with different columns present), and the table
  renderer of `df.c` (`print_table`, `get_header`, `replace_problematic_chars`, the
  `mbswidth` padding), so text mode is GNU 9.4's byte for byte.
- The mount table and the counters come from the core (`RunCtx::mounts`, `RunCtx::statfs`,
  04 §0 rows 0.44-0.46), which is what makes the fixture-driven golden suite possible: the
  hiding of pseudo, duplicate and over-mounted entries, the placeholder rows of a mount
  that cannot be measured, and the grand total are all tested against a table that does
  not move.
- The options are replayed in the order they were written, because GNU's behaviour depends
  on it: the last unit option wins, `-hH` and `-Hh` differ, and the environment's block
  size is read only when no unit option was given and not at all in POSIX output format.
- Structured mode: `describe` reports the field mask the arguments activate, projection
  pushdown answers with exactly what a consumer reads, `--sql`/`--select`/routing work on
  the fields. A single `-t` lowers to a plan filter; two `-t` or any `-x` stay this
  stage's own selection (`CONTRACT_REQUEST.md` §1).
- Refused, out of scope per spec card §3: `--sync`, `--no-sync`.
