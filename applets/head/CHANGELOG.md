# `head` changelog

## 0.1.2 — option values checked in GNU's order (api-0.80)

- `AppletImpl::OPTIONS_IN_ORDER` is set and `parse()` splits its checks where `head.c`
  does: glibc reports a getopt error when its loop *reaches* the option, and `head.c`
  refuses a `-c`/`-n` value *inside* that loop (head.c:1034-1039, head.c:1042-1047 →
  lib/xdectoint.c:67-73, which ends the program with `error (EXIT_FAILURE, …)`). So when
  the core calls `parse()` with `ctx.options_cut` (04 §2, api-0.80) the refused count is
  returned as `UsageError::fatal(msg, 1)` — GNU's one line, exit 1, no `Try 'head --help'`
  line — instead of being carried to `run()`: `head -n x -c` now says
  `invalid number of lines: ‘x’`, not `option requires an argument -- 'c'`. Everything
  GNU checks after its loop is skipped there: the `off_t` limit of `-c -N` (head.c:1077-1081)
  answers `Ok`, so `head -c -9223372036854775808 -Q` reports `invalid option -- 'Q'` as
  the reference does. The obsolete first argument (head.c:956-1016) is before getopt, so
  its errors keep winning over a later one. Nothing changes when `options_cut` is false.
- Goldens: 11 cases recorded from GNU — for `-c` and for `-n`, a bad value followed by a
  value-taking option with no value, by an unknown short option, by an unknown long option
  and by an operand plus one of those, and the same with the bad value *after* the getopt
  error; plus the post-loop `off_t` case with a getopt error after it
  (`head-order-*` in `tests/golden/errors.yaml`, 31 → 42).
- Differential: `tests/tools/order-diff.sh` — 432 vectors: every in-loop spelling of a
  refused count (short, `--long value`, `--long=value`) x a bad value x the three
  getopt tails, placed in front of, behind and around an operand, and with the tail
  first; host GNU 9.4, stdout, stderr and exit code compared (`order runs=432
  differ=0`). Unit tests cover `parse()` with the cut on and off for one in-loop and
  one post-loop check; both halves of the split are shown to be load-bearing in PR.md.
- `NOTES.md`, "In-loop and post-loop checks (api-0.80)": the list with `head.c` line
  numbers.

## 0.1.1 — error records carry errno (api-0.32)

- `cannot open … for reading` and `error reading …` now carry the symbolic `errno` and the
  numeric `code` (`ErrRecord::new(…).path(p).io(&e)`, trait `ErrRecordExt`); they had
  `errno = None` and only the numeric code. So
  `head nope z d --err_Missing="errno = 'ENOENT'" --port Missing=m.txt` takes the missing
  file off stderr and leaves the permission and directory errors there (02 §6, 04 §8).
  Both records go through one helper, so both sites are covered: the open site
  (`OperandError`: ENOENT, EACCES, ENOTDIR, ELOOP, …) and the read site
  (`TakeError::Io`: EISDIR for a directory operand, as GNU opens it and fails on the read —
  head.c:811 in the line mode, 788 in the byte mode — plus EIO and friends). Text output is byte-identical, the exit code is
  unchanged, and a usage-like complaint (`invalid number of bytes: ‘x’`) still has no
  errno, so an `errno =` rule does not take it. Goldens `head-err-route-enoent`,
  `head-err-eisdir-errno`, `head-err-route-eacces`, `head-err-usage-has-no-errno`.
- `AppletMeta.version` is `env!("CARGO_PKG_VERSION")`: Cargo.toml is the one place the
  version lives (`gvnix head --version` → 0.1.1).

## 0.1.0 — unreleased

- First implementation (M2). Prints the first part of each FILE operand, or of the stage
  input, matching GNU coreutils 9.4: first N bytes (`-c`) and first N lines (`-n`,
  default 10), all-but-the-last-N forms (`-c -N`, `-n -N`), `-z` (NUL as the line
  delimiter), `-q`/`--quiet`/`--silent`, `-v`, the obsolete `-NUM` first argument with its
  old trailing letters (`c l b k m q v z`, and more digits), and multi-file headers
  `==> FILE <==` with the blank line between them. `-` is the stage input, named
  `standard input` in headers and in errors, and a later `-` operand continues where the
  previous one stopped: `head -n 1 - - < f` prints line 1 then line 2, and over a pipe
  line 1 then nothing, as GNU does (`head -c 1 - -` prints byte 1 then byte 2 either way,
  because the first copy never reads past its count).
- Counts are GNU's, not Rust's: `parse_gnu_count` with the `head` suffix set
  (`b 512, kB 1000, K 1024, MB, M, GB, G, T, P, E, Z, Y, R, Q`, binary prefixes, and the
  lowercase-only `k`/`m`/`b` rule), leading zeros kept as typed, an above-`uintmax_t`
  count refused with `Value too large for defined data type`, and `-c -N` beyond
  `OFF_T_MAX` refused the way `xdectoumax` refuses it. A count that does not fit a machine
  word in the all-but-last forms keeps nothing back, so nothing is printed.
- Option values are refused in `head.c`'s order and in its words —
  `invalid number of bytes: ‘x’`, `invalid trailing option -- n`,
  `option '--l' is ambiguous; possibilities: '--lines'` — with no `Try 'head --help'` line
  where the reference omits one, and `--help`/`--version` honoured at the point in the
  argument order where they appear. See `NOTES.md`, "The option loop".
- The four copy modes are uutils 0.12's algorithms (`src/upstream/take.rs`) over stage
  chunks: they stop reading as soon as the count is met (so an upstream stage sees
  `Closed`), hold back only the user's N bytes or lines in the all-but-last forms, and
  never buffer the input. Streaming only — the contract has no seek, which is also what
  GNU uses for pipes and for `---presume-input-pipe`. What a copy reads and gives back is
  the contract's since api-0.14: `next_chunk_max` bounds a read to the count left, and
  `unread` returns the bytes it took and did not print, so a seekable stdin is left where
  GNU leaves it and a pipe loses its read-ahead as GNU's does.
- Errors per operand, in the reference's order and wording: `cannot open ‘f’ for reading:`,
  `error reading ‘d’: Is a directory` (including through a symlink, and with the header
  printed only for operands that opened), continuing with the next operand, exit 1. A zero
  count reads nothing, so `head -c 0 d` succeeds.
- Plan lowering: plain `-n N` on a single input lowers to `PlanFragment::limit(N)`;
  everything else is opaque. Actions: one `head.read` (Read) with `Path` per operand,
  `-` not a path. Schema: `gvnix.text@1` (`line`, `lineno`), always both fields.
- Tests: 47 text, 31 error, 17 pipeline, 9 structured and 86 generated edge golden cases
  recorded from the pinned GNU container, a 928-vector `gnu-diff` matrix (the `- -` rows
  cover what a run leaves on the stage input), 68 of the 71 upstream tests from
  `tests/by-util/test_head.rs` ported under their own names (3 excluded with reasons in
  `UPSTREAM.md`), and unit tests for the parser, the modes, the stage-input offset, the
  plan and the actions.
- Fixed while porting: the upstream obsolete parser does not accept `l`, multipliers are
  not re-parsed through the size parser, counts above `uintmax_t` saturate instead of
  being refused, a bad obsolete argument gets uutils' wording, and GNU's
  `-presume-input-pipe` long option is not reproducible in clap. Details in
  `UPSTREAM.md`, "Upstream bugs found".
