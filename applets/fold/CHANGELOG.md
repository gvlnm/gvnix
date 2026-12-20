# `fold` changelog

## 0.1.1 — option values checked in GNU's order (api-0.80)

- `AppletImpl::OPTIONS_IN_ORDER` is set and `parse()` answers glibc's option loop
  (04 §2, "Value errors before a later getopt error"): `fold.c` refuses a width
  *inside* that loop (fold.c:255 the `getopt_long` loop, fold.c:269-279 the digit
  cases falling through to fold.c:280-282 `case 'w':`, lib/xdectoint.c:67-72 the
  `error (EXIT_FAILURE, …)` that ends the program), so when the core's option check
  fails at a *later* argument it calls `parse()` on the ones before it with
  `ctx.options_cut` and prints an error returned there: `fold -w x -w` (measured in
  the task) now says `invalid number of columns: ‘x’`, not `option requires an
  argument -- 'w'` — as `UsageError::fatal(msg, 1)`, GNU's exit 1 and no
  `Try 'fold --help'` line. Everything `fold.c` checks after its loop — the operand
  decision at fold.c:294-300, which can only report a file-open failure at run
  time — is skipped there: `fold -w 5 nope -Q` reports `invalid option -- 'Q'` as
  the reference does. Nothing changes when `options_cut` is false: without a
  getopt error the refused width is still carried in `FoldArgs::bad_width` and
  printed by `run` (the `fold-err-width-*` goldens are untouched).
- The obsolete digit shorts are now declared the way the optstring spells them
  (`0::1::…9::`): optional value, rest of the word (`INLINE_SHORT_VALUES`, api-0.45),
  so the core's option check stops a cluster at the digit — `fold -5x` is the invalid
  width `5x` (GNU), not `invalid option -- 'x'` (what the flag declaration gave).
- Goldens: 11 cases recorded from GNU (`fold-order-*` in `tests/golden/errors.yaml`,
  19 → 30) — for `-w`/`--width` and for the obsolete `-N`, a bad value followed by
  `-w` with no value, by `-Q`, by `--bogus` and by an operand pair, the same with
  the bad value *behind* the getopt error, and the post-loop operand decision
  behind a getopt error.
- Differential: `tests/tools/order-diff.sh` — 300 argv vectors: every in-loop
  spelling (`-w x`, `--width x`, `--width=x`, the obsolete `-5x`/`-2b`/`-0`/huge
  tokens) x a refused value x each tail (`-w` with no value, `-Q`, `--bogus`) x
  four placements (before, behind and around an operand, tail first), against the
  host's GNU 9.4 (`exec -a fold`), comparing stdout, stderr and exit code:
  `order runs=300 differ=0`.
- Unit tests: `core_parse` reproduces the core (`OptTable.check_at`, then `parse` on
  the arguments before the failing one with `options_cut`); tests pin the in-loop
  error on a cut, the carry-to-`run()` without one, and the `Ok` for the post-loop
  operand decision; `lib.rs` runs the applet through the registry so dropping the
  constant fails. Both halves are shown load-bearing by mutation in PR.md. NOTES.md
  gets the in-loop/post-loop list with `fold.c` line numbers.

## 0.1.0 — unreleased

- First implementation (M2). Wraps each line of the operands, or of the stage input, to a
  width, **counting one column per byte** the way GNU coreutils 9.4 does — not display
  widths the way upstream uutils' default engine does. That single choice decides the
  behaviour of the default mode on every multibyte, NUL and `invalid-utf8` input
  (`fold -w 2` on `ééé` → its six bytes as three lines; `fold -w 5` on `▐▐▐` splits the
  second character mid-sequence; 8192 NULs wrap every 80 bytes). The only difference
  between the default mode and `-b` is what `\b`, `\r` and `\t` do to the column: backspace
  decrements but not below zero, CR resets to zero, tab advances to the next stop of 8 —
  `fold.c`'s `adjust_column`, transcribed. `-s` breaks after the last `isblank` (space or
  tab) in the pending line — not at VT or FF, where upstream breaks — and hard-wraps when
  there is none. A line that ends without a newline is written without one, and nothing is
  added at the end. Operands are processed in the order given; an operand that cannot be
  opened is reported and skipped, status 1.
- Argument handling starts from upstream's `uu_app()`: same option ids and long names, same
  `-b`/`-s`/`-w` spelling, `.infer_long_args(true)` kept because `getopt_long` matches a
  unique prefix (`fold --wid 5` works in the reference), plus marked adaptations — no uucore
  macros, `OsString` operands with `ArgAction::Append`, `args_override_self` so a repeated
  `-w` keeps the last value as getopt does, GNU's help/usage text instead of uutils'
  localized one, and the ten digit short options `0`–`9` declared as hidden valueless flags
  so the core's option check accepts the obsolete `-WIDTH` form. `-c/--characters` is **not**
  declared: coreutils 9.4 has no `-c` (`fold -c` → `invalid option -- 'c'`), so the nine
  upstream tests of it are excluded rather than ported.
- The obsolete `-WIDTH` is read from the raw arguments as glibc's optional digit arguments
  produce it: `-20` is width 20, `-b20` is `-b` plus width 20, `-s2` is `-s` plus 2, `-2b`
  is the invalid width `2b`, the last width on the command line wins (`-2 -3` → 3), a token
  taken as the value of `-w` is not an option (`fold -w -0` reports `‘-0’`), and after `--`
  a `-20` is a file name. Upstream's `handle_obsolete` gets the clustered, repeated and
  post-`--` cases wrong (`UPSTREAM.md`, "Upstream bugs found").
- Width values follow `xdectoumax (optarg, 1, SIZE_MAX - TAB_WIDTH - 1, …)`: `1` …
  `18446744073709551606` accepted, `0` refused with `(ERANGE)` text, anything larger with
  `(EOVERFLOW)` text, a sign or trailing garbage refused without an errno suffix, leading
  blanks and `+` accepted. A bad width is an `ErrRecord` and status 1 rather than a
  `UsageError`, because the reference prints no `Try 'fold --help'` line for it and exits 1.
- `-` means the stage input, as `fold.c`'s `fold_file ("-")` does (unlike `rev`, whose
  util-linux opens `-` with `fopen`): `StageIo::open_operands`, `Action::paths`, and
  `- -` reads the stage input twice.
- Memory is one pending line: at most `width` bytes plus the byte that overflowed it; the
  input line is never buffered. A 64 MiB single line and 1 GiB of lines at width 500 both
  stay inside the 64 MiB RSS growth limit, and a huge `-w` value allocates nothing
  (`edge-huge --width=…`).
- `--help`/`--version` are the applet's own long-only options (ids `help`/`version`,
  clap's automatic flags disabled, 04 §2), so `-h` and `-V` are refused with glibc's message
  and exit 1 exactly as GNU's fold refuses them. Because `xdectoumax` exits from inside the
  option loop, the width text and `--help` are read in argv order: `fold -w x --help` prints
  only the width error, `fold --help -w x` only the help, `fold -w x -w 5` reports `‘x’`.
- Verification: 25 unit tests (93.9% line coverage), 59 golden text cases recorded from
  GNU and run twice each (text and rows), 19 error cases, 86 edge cases, 30 pipeline
  cases, the G5 matrix at 21 argument vectors × 8 corpus inputs on stdin and as an operand
  = **336/336 identical**, all 87 in-scope upstream tests ported with their upstream names,
  and 600 s of fuzzing with no findings. Benchmarks: 1.04×/1.36×/1.06× GNU's wall time,
  peak RSS 3.5 MiB against GNU's 1.8 MiB (limit 11.8 MiB).
