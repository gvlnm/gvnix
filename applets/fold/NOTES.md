# `fold` notes — behaviour decisions and their evidence

Behaviour reference: GNU coreutils 9.4 `fold`, in the pinned container
(`gvnix-gnu-ref`, `fold (GNU coreutils) 9.4`, glibc 2.39, `LC_ALL=C.UTF-8`). Every "the
reference does X" below was measured with `cargo xtask gnu-run fold -- …` (or the same
`docker run`, which is how the host's `fold` is the same version — useful for quick
iteration, but the gates run in the container).

## What this applet is

`fold` wraps each line of the stage input or of each FILE operand to a width. There is no
data model beyond the text: `describe` is the `text_transform()` default (`gvnix.text@1`,
`opaque` lowering), and every output byte comes from the input — we never invent one
(04 §9).

## Column counting: bytes, not display widths

The single most important decision. Upstream's default engine counts display columns
(`unicode_width`), never splits a character, and gives NUL and U+200B width 0. The pinned
GNU has no width function at all; `src/fold.c`'s `adjust_column` is:

```c
if (!count_bytes) {
    if (c == '\b') { if (column > 0) column--; }
    else if (c == '\r') column = 0;
    else if (c == '\t') column += TAB_WIDTH - column % TAB_WIDTH;
    else /* if (isprint (c)) */ column++;
} else column++;
```

so a byte of a multibyte character is a column, `isprint` is commented out, and the only
difference between the default mode and `-b` is what tab/backspace/CR do. Measured here:

| input | `fold -w 2` | `fold -w 5` on `▐▐▐` | `fold` on 8192 NULs |
|---|---|---|---|
| reference | `é\né\né` (its six bytes as three lines) | `…\n…` — the second character is split mid-sequence | wraps every 80 bytes |

That is what `upstream::fold::adjust_column` implements, and it is why the byte engine (not
the column engine) is the reused one. Consequence worth stating: **our output for default
and `-b` differ only for `\b`, `\r` and `\t`**, and both are valid for any bytes at all —
`invalid-utf8` is an ordinary input, not an error.

## `-s`: the blank is `isblank`, and the break is after the last one

`fold.c` searches the pending line backwards for `isblank()`, which in the C locale is
space and tab only:

- `printf 'a\tbbb\n' | fold -s -w 8` → `a\t\nbbb\n` (a tab is a break point).
- `printf 'a\vb\n' | fold -s -w 4` → unchanged (VT is not; upstream's
  `is_ascii_whitespace()` would break there).
- If there is no blank in the pending line, the width break happens anyway
  (`-s -w 4` on `1234567890` hard-wraps).
- A blank *at the end* of the pending line means the next line starts empty, which is why
  `-s -w 5` on six spaces then `x` gives `     \n x` (measured, and pinned by
  `fold-spaces-break-then-hard-wrap` and `test_fold_at_word_boundary_only_whitespace`).

## The width value: `xdectoumax`, and a value error is not a usage error

`main` does `width = xdectoumax (optarg, 1, SIZE_MAX - TAB_WIDTH - 1, "", "invalid number
of columns", 0)`. Reproduced in `args::check_width`, with the accept/reject set measured
against the reference:

| argument | reference (byte-for-byte) |
|---|---|
| `-w 1`, `-w 18446744073709551606` | accepted (that is `SIZE_MAX - TAB_WIDTH - 1`) |
| `-w ' 5'`, `-w +5`, `-w 0005` | accepted: C `strtol` skips leading blanks and takes an explicit `+` |
| `-w 0`, `-w 00` | `fold: invalid number of columns: ‘0’: Numerical result out of range` (ERANGE) |
| `-w 18446744073709551607`, `-w 99999999999999999999999` | `…: Value too large for defined data type` (EOVERFLOW) |
| `-w x`, `-w ''`, `-w '5 '`, `-w -5`, `-w -0` | `fold: invalid number of columns: ‘…’` — no errno suffix, because a sign or trailing garbage is not a number at all |

An invalid width is **fatal where it is met** — `xdectoumax` prints and calls
`exit (EXIT_FAILURE)` — so `fold -w x -w 5` reports `‘x’` and never looks at the `-w 5`,
while `fold -w 5 -w x` also reports `‘x’` (the earlier valid assignment is simply
overwritten first). Same for the obsolete form: `fold -2b --help` reports `‘2b’` and prints
no help, while `fold --help -2b` prints the help. `parse` walks the assignments in argv
order, which is what makes both halves come out right.

Two consequences for the linkage:

1. The value is checked **after** option parsing, so `fold -2b` is a *width* error
   (`‘2b’`), not an option error, and `fold -w 0 x.txt` prints only the width message and
   reads nothing.
2. A width error has **no `Try 'fold --help'` line** and exits 1, while an option error
   (`-x`, `--bogus`) does print the `Try` line. The core adds that line to a
   `UsageError`, so `parse` keeps the message in `FoldArgs::bad_width` and `run` emits it
   as an `ErrRecord` with `io.set_failed(1)`. `ErrRecord`'s tag is the applet name, so the
   line reads `fold: …` exactly as GNU's does.

Pinned by `args::tests::width_values_are_accepted_and_refused_as_xdectoumax_does`, the
`fold-err-width-*` cases (recorded from GNU), and the G5 width rows.

## The obsolete `-WIDTH`

`fold`' optstring is `"bsw:0::1::2::3::4::5::6::7::8::9::"`: every digit is an option
character with an **optional attached argument**, and GNU puts the digit back in front of
that argument (`if (optarg) optarg--;`). So:

- `-20` → width 20; `-0` → the width text `0` → refused.
- `-b20` → `-b` **and** width 20; `-s2` → `-s` and width 2; `-2b` → the width text `2b` →
  refused (`‘2b’`).
- The last width assignment on the command line wins: `-2 -3` → 3, `-w 4 -30` → 30,
  `-30 -w 4` → 4 (all measured).
- A token that is the *value* of `-w` is not an option: `fold -w -0` reports `‘-0’`.
- After `--`, `-20` is a file name (`fold: -20: No such file or directory`).

The core hands us parsed `ArgMatches`, so the applet also gets `ParseCtx::args` (the raw
arguments) and replays that token walk in `upstream::fold::option_events`, which returns
the width assignments and any `--help`/`--version` in the order the option loop would meet
them (`parse` consumes that list: a valid assignment is overwritten, an invalid one stops
the loop, a display request stops it too). The digit short options are declared in
`command()` as hidden optional-value shorts (`num_args(0..=1)`, `require_equals`, and
`OBS_LETTERS` in `AppletImpl::INLINE_SHORT_VALUES`, api-0.45): glibc's `N::` takes the
rest of its own word, so the core's option check stops the cluster at the digit —
`-5x` is the invalid width `5x`, not `invalid option -- 'x'` (measured, and now pinned
by tests/tools/order-diff.sh) — and clap is handed `-N=rest`; their matches are not read. Upstream's `handle_obsolete` is a simpler rule (the first
argument starting with `-`+digit) and gets `-b20`, `-2 -3` and `--` wrong — see
UPSTREAM.md.

### In-loop and post-loop checks (api-0.80, `OPTIONS_IN_ORDER`)

glibc reports a getopt error when its loop *reaches* the option, and `fold.c` checks the
width value inside that same loop, so which of the two errors the user sees is decided
by where a check sits in `fold.c` (`src-ref/gnu94/coreutils-9.4/src/fold.c`, cited as
`fold.c:…`). The applet opts in (`src/lib.rs`: `const OPTIONS_IN_ORDER: true`); when
the core's option check fails at argument *k*, it calls `parse()` on the arguments before
*k* with `ctx.options_cut` set (`crates/gvnix-applet-api/src/registry.rs:217-234`,
`ctx.rs:56`) and prints an `Err` returned there; an `Ok` (and its value) is dropped.
`args::parse` splits its checks the same way `fold.c` does:

| Where | Check | In `args::parse` |
|---|---|---|
| in the loop, getopt's own | fold.c:255 `while ((optc = getopt_long (argc, argv, shortopts, longopts, nullptr)) != -1)`; fold.c:289-290 `default:` → `usage (EXIT_FAILURE)`, whose non-zero branch is fold.c:61 `emit_try_help ()` | the core's option table (`OptTable.check_at`) produces these; the applet never does — with nothing wrong in the cut arguments, `parse` answers `Ok` and the core's message is what GNU prints (`fold-order-getopt-wins-*`, `fold-order-post-loop-operand`) |
| **in the loop** | fold.c:269-279 `case '0'…'9':` (the digit's `optarg`, `if (optarg) optarg--;`) falling through to fold.c:280-282 `case 'w': width = xdectoumax (optarg, 1, SIZE_MAX - TAB_WIDTH - 1, …)`; lib/xdectoint.c:67-72 prints one line and ends the program (`error (err_exit ? err_exit : EXIT_FAILURE, …)`, `unreachable ()`) | the first refused width in the arguments is returned as `UsageError::fatal(message, 1)`: GNU's one line, exit 1, **no** `Try` line, nothing read (`-w x -w`, `-w x -Q`, `-w x --bogus`, and the `-2b` forms — goldens `fold-order-*`, differential `order-diff.sh`) |
| in the loop, print-and-exit | fold.c:285 `case_GETOPT_HELP_CHAR;`, fold.c:287 `case_GETOPT_VERSION_CHAR (PROGRAM_NAME, AUTHORS)` | nothing to answer on a cut: the core's option check *stops* at a `--help`/`--version` (getopt.rs `ends_long`) and reports no error after it, so `ctx.args` with `options_cut` never contains a display event |
| after the loop | fold.c:294-300 `if (argc == optind) ok = fold_file ("-", width); else … for (i = optind; i < argc; i++) ok &= fold_file (argv[i], width);` — the operand decision; "no operand" is stdin, extra operands are never an error, and the only report is opening a FILE (`fold_file`, fold.c:138 `error (0, errno, "%s", quotef (filename))`) at run time; fold has no conflicting options | nothing to guard: `parse` never reports anything about operands, so on a cut it answers `Ok` and a later getopt error wins over `nope: No such file or directory` (golden `fold-order-post-loop-operand`); without a cut the operand error stays where GNU puts it — `run.rs` (`fold-err-missing-file`) |
| after the loop | fold.c:303-304 `if (have_read_stdin && fclose (stdin) == EOF) error (EXIT_FAILURE, …)` — I/O, after all argument handling | untouched: `run`/`StageIo` territory, never a `parse` check |

So fold's division is smaller than head's: the only in-loop value check is the width
(both the `-w`/`--width` and the obsolete `-N` spellings, which fall through to the same
`case 'w':`), and **no check after the loop can report anything at parse time** —
for `fold.c` the post-loop phase only chooses the operands. Nothing changes when
`options_cut` is false: a refused width is still carried in `FoldArgs::bad_width` and
printed by `run.rs`, which is what keeps the no-`Try`-line shape and the errno texts
of the `fold-err-width-*` goldens.

## `-` is stdin here (unlike `rev`)

`fold.c`: `if (STREQ (filename, "-")) istream = stdin;`, and `if (optind == argc)` folds
stdin. So `-` means the stage input, `- -` reads it twice (the second read sees EOF, as
GNU's `have_read_stdin`/`clearerr` pair does), and no operands means the stage input. That
is `StageIo::open_operands` and `Action::paths` (which skips `-`, because it is not a path
resource) — the opposite of what `rev` needed, because util-linux' `rev` opens `-` with
plain `fopen`. Both are the reference's behaviour; the difference between the two applets
is the C tools' difference.

## Errors and status

- An operand that cannot be opened: `fold: nope: No such file or directory` (the core's
  operand reporting), continue with the next operand, status 1 — GNU's `fold_files` loop
  and its `ok` flag.
- A read error mid-operand, and a directory operand: `fopen` succeeds on a directory, so it
  is the **first read** that fails with `EISDIR`; either way the message is
  `fold: <path>: <strerror>`, exactly what `fold.c` prints —
  `error (0, saved_errno, "%s", quotef (filename))` — with the same file-name quoting
  (`fold 'd d'` → `fold: 'd d': Is a directory`, recorded as
  `fold-operand-is-a-directory-needs-quoting`). The run continues with the next operand and
  the status becomes 1. There is no `read error:` prefix in GNU's text; an earlier draft of
  these notes claimed there was one, and the recorded cases say otherwise.
- Exit codes: option errors and width errors exit **1**, not 2 — measured
  (`fold --definitely-invalid`, `fold -x`, `fold -w`, `fold --width`, `fold -h` all exit 1
  in the reference, unlike `cat -x`, which exits 2). The core's usage path matches.
- Cancel → 130, `GVNIX_TEST_POLICY=deny` → 126 (04 §10), a panic in the stage → 70
  (`fold-panic-isolation`): all the stage's own behaviour, covered by the pipeline suite.

## Bounded memory

The fold state is one pending line: at most `width` bytes plus the byte that overflowed it
(plus, for `-s`, the same line while searching backwards). Nothing about the input line is
buffered, which is what `bounded_memory: true` claims and what
`fold-bounded-mem` (a 64 MiB single line) and `fold-bounded-mem-wide` (1 GiB of lines at
width 500, spec card §10) measure: both keep RSS growth under the 64 MiB limit that G9
applies to huge arguments. A huge **width** is not an allocation risk either: the buffer
grows only with the bytes actually read (`edge-huge --width=…` cases pass).

## Text and rows agree

`run` writes a folded line with `Output::line_with(line, b'\n')` and an unterminated tail
with `Output::bytes`, which is the same call pattern `cat` uses: a text target gets the
bytes, a rows consumer gets `{line, lineno}` rows, and the two cannot disagree (04 §9).
No custom `TextFormatter` is needed — there is no option that changes the byte shape of the
output the way `rev -0` did. G4 therefore runs every text case twice (once with
`GVNIX_TEST_FORCE_ROWS=1`) against the same recorded expectation.

## Known differences from GNU

1. **`--help` and `--version` print gvnix's text, not GNU's.** The options themselves are
   GNU's — long-only, accepted by any unambiguous prefix (`--hel`, `--ver`), printing to
   stdout with exit 0, and ending option processing where they are met (so
   `fold --help -w x` prints the help and `fold -w x --help` only reports `‘x’`, because
   `xdectoumax` exits from inside the loop). The *text* is ours by design (08 §2): our help
   is clap's rendering of `command()` and our `--version` names gvnix, as every other
   applet's does. `--help` is therefore not a golden case; `args::tests` checks which
   options it lists, and G11 checks that every in-scope option is there — including the
   obsolete `-WIDTH`, which GNU's own help does not mention.
2. **Invalid UTF-8 is not special.** Upstream's `fold` has separate non-UTF-8 paths and the
   other byte tool in the pilot (`rev`) *hangs* on such input; GNU 9.4 and we treat every
   byte alike, so the G5 matrix includes `invalid-utf8` and no `skip_gnu` edge case is
   needed for it.

## Deliberate deviations (approved by Claude)

1. **`fold -b2x` reports the option error, not the width error.** The reference reads that
   token as `-b` plus the width text `2x` and says
   `invalid number of columns: ‘2x’`; we say `invalid option -- 'x'` first, because clap
   sees the unknown `x` in the token before `parse` can read the width text from it.
   Accepted in review with the reason recorded there: no clap configuration models
   getopt's *optional* digit argument without breaking something else — declaring the ten
   digits with `num_args(0..=1)` makes `fold -2 file` take `file` as the digit's value,
   and `require_equals(true)` makes clap refuse `-b2x` outright. The forms that matter —
   `-20`, `-b20`, `-b3`, `-s2`, `-s5`, `-2b`, `-0`, `-w -0`, `-- -20`, `-2 -3` — are all
   exact (matrix rows and the golden cases above).
2. **`-h`/`-V` are refused, as GNU's fold refuses them.** Not a deviation, recorded here
   because the first draft of these notes had it as an open question and the premise
   ("every applet answers them") was wrong: `basename`, `dirname`, `sleep`, `seq` and
   `uname` all refuse them. This applet now does too, through the 04 §2 mechanism —
   `.disable_help_flag(true).disable_version_flag(true)` plus long-only `SetTrue` flags with
   the ids `help`/`version`, which the core recognises as glibc's
   print-and-exit options. `cat` (the M1 reference) still answers `-h`; that is Claude's to
   fix, not this applet's.

## Structured output (M3)

`--emit`, `--sql`, `--select` and `--route` are not implemented in this build; G6 is
`SKIP (core not ready)`. `tests/golden/structured.yaml` carries the eight case ids the
spec card requires, with their arguments and no expectations, so they can be recorded when
the core grows SQL and routing. `gvnix describe fold` already answers `gvnix.text@1` with
`lowering: opaque` (spec card §4/§4.2).

## Answers recorded in review (follow-up 1)

| Question | Answer and what followed |
|---|---|
| Should `-h`/`-V` be refused? | Yes, as GNU's fold refuses them; the premise that every applet answers them was wrong (five do not). Implemented with the uname/seq pattern (04 §2); matrix rows `["-h"]`, `["-V"]`, golden cases `fold-err-short-h`/`fold-err-short-V` recorded from GNU, and the help test now asserts that `-h, --help`/`-V, --version` are *not* listed while `--help`/`--version` are. |
| Should the read-error wording change? | It needed no change: the reference itself prints `fold: <path>: <strerror>` (`error (0, saved_errno, "%s", quotef (filename))`). My note claiming a `read error:` prefix was wrong — `cargo xtask gnu-run fold -- /` gives `fold: /: Is a directory`. `fold-operand-is-a-directory` is now a recorded case (no `skip_gnu`), and a second case pins the quoting of a name that needs it. |
| Is `-b2x` acceptable as a deviation? | Yes, with the clap analysis above; moved out of open questions and into "Deliberate deviations". |

## Contract requests

None. Nothing of the above needed a core change. Everything the applet needed is in `gvnix-applet-api` 0.13: `StageIo::open_operands`
(`-` as stdin), `Action::paths`, `ErrRecord` + `io.set_failed` (a run-time error message
with GNU's wording and exit status, which a `UsageError` cannot produce because the core
adds its `Try` line), `ParseCtx::args` (the raw arguments, for the obsolete `-N` grammar),
and `error_text` (the C library's wording for ERANGE/EOVERFLOW).
