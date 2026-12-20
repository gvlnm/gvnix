# `unexpand` — worker notes

Behaviour reference: GNU coreutils 9.4 (`unexpand.c`, `expand-common.c` from the tarball,
read 2026-12-04; the pinned container carries only the *binary* package, so every claim
here was measured with `cargo xtask gnu-run` in it). Upstream model:
`vendor/uutils-coreutils` @ `dc1efd89` — see UPSTREAM.md for the file-by-file table.

## Where the behaviour comes from

Everything the applet does is a transcription of two files of `unexpand.c` plus the tab-stop
half of `expand-common.c` (the other half, tab→space expansion, belongs to `expand`):

- **The option loop** (`unexpand.c:250-315`): glibc `getopt_long` over the optstring
  `",0123456789at:"`. `a` sets `convert_entire_line`; `t:` takes its value into `tabval` +
  `have_tabval`; every digit and `,` is a *valueless* option character and `main` accumulates
  the digit run itself (`DECIMAL_DIGIT_ACCUMULATE`, `unexpand.c:296-306`), handing
  `parse_tab_stops` the remainder at each `,`. `case '?': usage (EXIT_FAILURE)` (277-278);
  digit overflow dies with the *unquoted* `tab stop value is too large` (303). After the
  loop: `if (convert_first_only) convert_entire_line = false;` (308-309),
  `if (have_tabval) add_tab_stop (tabval);` (311-312), `validate_tab_stops ()` and
  `finalize_tab_stops ()` (313-314).
  Because the refusals happen **inside** the loop, a bad tab list before a later getopt
  error prints only its own message — that is `OPTIONS_IN_ORDER` in `lib.rs`, and
  golden `unexpand-order-list-then-option` pins it. `--help`/`--version` are answered from
  inside the same replay in argv order (`unexpand --help -t x` prints the help).
- **The tab list** (`expand-common.c`): `parse_tab_stops` (128-230) is a byte machine —
  separators are `,`, space and tab; a leading `/` or `+` sets extend/increment and clears
  `have_tabval` (so `4,+/` sets nothing); a digit run that overflows `uintmax_t` prints the
  *quoted* `tab stop is too large ‘…’` (200) and keeps scanning (so `99999999999999999999x`
  prints two messages); an invalid character prints `tab size contains invalid character(s): ‘…’`
  (208) quoted *from the offending byte to the end of the argument* (`-t 1,5x,9` names `‘x,9’`).
  `validate_tab_stops` (232) then refuses `tab size cannot be 0` (240), non-ascending stops
  (242), both qualifiers (247) and `'/' specifier only allowed with the last value` — all
  after the option loop, one message per run, exit 1, no `Try` line.
  `finalize_tab_stops` (259): no stops at all → extend or increment, else the default 8
  (263-266); exactly one unqualified stop → that value; otherwise column 0 (walk the list).
- **The stop walk** (`get_next_tab_column`, `expand-common.c:275-303`): one stop →
  `column + (tab_size - column % tab_size)`; a list → walk from the saved `tab_index` for
  the first stop greater than `column`, then extend (+1 past the last stop's column) or
  increment (last + increment each time); past the end with neither → `last_tab = true`,
  column 0, and the caller (`unexpand.c:172-173`) turns `convert` off **for the rest of
  the run** — after a long enough indent, every later blank is copied verbatim.
- **The byte loop** (`unexpand.c:158-250`), per line, state `column`, `tab_index`,
  `prev_blank` (starts **true** — a line behaves as if preceded by a blank), `pending`
  (the run buffer, one blank wide: `pending_blank[0]`, `unexpand.c:119`),
  `one_blank_before_tab_stop`, `convert`:
  - SP and HT (`isblank`) only; every other byte — including CR, `\b`, NUL, bytes that are
    not UTF-8 — is copied and simply *moves the column* (or, for `\b`, back one).
  - A blank computes `next_tab_column` from the current column; if the blank landed exactly
    on a stop (`prev_blank && column == next_tab_column`, 191) the pending run becomes one
    tab; otherwise it is buffered. A run that reaches a stop emits a tab there and continues
    from the new column; a run that never reaches one is emitted verbatim.
  - `column == next_tab_column` with a *non*-blank pending decision is where `one_blank_
    before_tab_stop` decides: the lone blank before a stop is swallowed if the previous
    character was also a blank (`  \t` → one tab) and emitted as itself otherwise (`\t ` etc.).
  - `\b` decrements `column` (never below 0) and `tab_index`, and emits nothing.
  - At EOF the reader `while ((c = getc (fp)) < 0 && (fp = next_file (fp))) continue;`
    (158) switches operands from *inside* the line loop, so an operand ending without a
    newline carries its column and pending blanks to the next one, and the loop's final
    `getc` past the last file's end is replayed once before the last line goes out
    (`finish()`); a line with nothing but a stop-reached run still emits.
  - `convert &= convert_entire_line || blank;` (234) is where "leading only" lives: the
    first non-blank clears `convert`, so every later byte is copied and moves the column.
- **Defaults**: no operands and no `-` → the stage input (GNU's
  `set_file_list (optind < argc ? … : nullptr)`, `expand-common.c:309-320`; `-` is opened
  as stdin by the same function). Default mode converts only the line's *leading* blanks
  (`convert_entire_line = false`, `unexpand.c:127` — card §7 pitfall 1). `-a`/`--all` convert
  every run; `-t` sets
  `convert_entire_line = true` as a side effect of `case 't'`; `--first-only` cancels both
  after the loop, in either order (measured: `-a --first-only` and `--first-only -a`
  agree, golden `unexpand-first-only-overrides-all`).

**The spec card's §2 line "-t … (and `-N` likewise) turn on `-a`" is not what GNU does.**
The obsolete digits go through the `default:` case of the optstring loop and never touch
`convert_entire_line`; only `case 't':` does. Measured: `unexpand -3` on `   a   b`
converts the leading run only (`\ta   b`), while `-a -3` converts both (`a\tb`); golden
`unexpand-tabs-shortcut-all` pins it. GNU wins (card §1.1); the card's wording should be
corrected at review.

## Fields

One line at a time, as the card requires (`bounded_memory: true`): the only per-line state
is `column`, `tab_index`, the one-blank `pending`, three booleans, and the stop list.
Nothing is decoded: a byte is a column (card §7 pitfall 6 — é's two bytes are two columns,
U+3000's three bytes are three columns and are *not* blanks to GNU).

## Bounded memory

GNU preallocates `max_column_width` bytes for the pending-blank buffer
(`unexpand.c:119,141-143`), so `-t 18446744073709551615` *succeeds to parse* and then dies
with `memory exhausted` (measured; the boundary moves with host RAM — stops up to 2^37
succeed on this 187 GB host). This port keeps the decision it needs and nothing else, so
the same value parses and the input converts with no allocation at all. The reference's
`memory exhausted` therefore has **no counterpart** here; that is a difference the card's
§2 ("as GNU does") cannot mean literally, and G5 does not test that value (see
"Known differences from GNU").

A line that is nothing but blanks flows out as it is read (the pending run is decided
column by column), so `unexpand < a-line-of-blanks | head` does not block; the text port's
rows see whole lines, `unexpand-early-close` in the pipeline suite pins the stop-after-
one-line behaviour.

## In-loop and post-loop checks (api-0.80, `OPTIONS_IN_ORDER`)

`lib.rs` sets `const OPTIONS_IN_ORDER: bool = true` because GNU refuses a bad tab value
from *inside* its option loop: `unexpand -t x -Q` prints only
`tab size contains invalid character(s): ‘x’` (the later getopt error never happens — the
program has already exited), and `unexpand -99999999999999999999 -Q` prints the unquoted
`tab stop value is too large`. Tab-list refusals arrive from `parse` as
`ErrRecord`s (`io.set_failed(1)`, no `Try` line); getopt errors come from the core with
`Try 'unexpand --help' for more information.` — golden `unexpand-order-list-then-option`,
`unexpand-obsolete-value-too-large`, `unexpand-err-first-only-short`.

The same order decides `--help`: glibc answers `--help` where it meets it, so
`unexpand --help -t x` prints the help and `unexpand -t x --help` only reports `‘x’`.
`parse` replays `option_events` in argv order to make that call (golden rows in
`errors.yaml`/`edge.yaml` do not cover the help; `run.rs` does).

Two "too large" messages coexist and are distinct: the **unquoted**
`tab stop value is too large` is `main`'s digit accumulation overflowing (`unexpand.c:303`),
e.g. `-99999999999999999999`; the **quoted** `tab stop is too large ‘…’` is
`parse_tab_stops`' scan (`expand-common.c:200`), e.g. `-t 99999999999999999999`.
Goldens `unexpand-obsolete-value-too-large` and `unexpand-tab-stop-too-large` pin both.

## Known differences from GNU

1. **No `memory exhausted`.** See "Bounded memory": the reference's preallocation dies
   where we simply run. `-t 18446744073709551615` parses and converts here; on the pinned
   host GNU dies with it. G5's matrix deliberately does not include such a value, and
   `unexpand-tab-stop-too-large` pins the largest value the *parser* itself refuses.
2. **The overflow rewind.** GNU's `parse_tab_stops` scan restarts the current number after
   an overflow (`expand-common.c:186-198`): the reference does not terminate on
   `-t 5//9999…`-class arguments (expand found this by fuzzing: its NOTES.md, "Known
   differences"). This port resumes forward once per overflowing run and prints the same
   messages, so the same class of input terminates here. The same choice is documented in
   expand's NOTES.md; if G9's fuzz finds a counterexample against GNU's *behaviour* rather
   than its non-termination, revisit.
3. **`tabs are too far apart` has no counterpart**: that message belongs to 32-bit
   `size_t` builds' overflow guard; on 64-bit `uintmax_t` builds GNU cannot reach it.
4. **`memory exhausted` boundaries are host-dependent** and are not pinned by any test
   (see 1).

## Unreproducible branches

- **`input line is too long`** (`unexpand.c:178,223`, the wrap and column guards): reached
  only when a column passes `UINTMAX_MAX` or wrapping arithmetic puts a stop before the
  current column — no real input does either (`u64` columns here, one line at a time, no
  wrapping path in the port). `Step::TooLong` and `run::too_long` exist because 04 §7 asks
  for the message and exit 1 if it ever fires; no golden can record it from GNU.
- **`memory exhausted`** (`unexpand.c:141-143`): host-RAM-dependent (see "Known
  differences from GNU" 1); not reproducible as a golden.
- **The non-terminating scan** (`expand-common.c:186-198`): GNU hangs, so nothing can be
  recorded; the port's forward-resume is documented under "Known differences from GNU" 2.

## Errors, exit codes, ports, actions

- Exit 0 on success, including a missing final newline (never invented, 04 §9) and a
  stop list so large it fits (above).
- Exit 1 for: a refused tab list (one or more messages), any getopt error (glibc wording +
  `Try` line), a directory or unreadable operand (`unexpand: <path>: <strerror>`, one
  message per bad operand, reading continues with the next — GNU's `next_file` loop), and
  `input line is too long` if ever reached.
- Signals: the run cooperates with `ctx.cancelled()` between chunks and operands, so
  `unexpand-cancel` (SIGINT mid-stream) exits 130; a panic in the native stage is isolated
  by the core (exit 70, `unexpand-panic-isolation`).
- Ports: one `Action::unexpand.read` over the operands (`actions.rs`); no operands means
  the stage input, `-` means stdin, and both may appear. Output goes to `out` as lines
  (text) or rows (structured, schema `line`+`lineno`), errors to `err` as records.
- `--emit jsonl`/`--sql`/`--select`/routing: the text rows are built by the same
  conversion, so a rows consumer sees converted lines (`structured.yaml`), and an
  operand's unterminated last line arrives as a bytes row whose own counter restarts
  (see "Open questions for review").

## Open questions for review

1. **The card's §2 wording** on `-N` implying `-a`: GNU does not do it (measured; golden
   `unexpand-tabs-shortcut-all` follows GNU). Suggest correcting the card, not the applet.
2. **The unterminated tail row's `lineno`** restarts at 1 (`unexpand-jsonl-unterminated-
   tail`), matching expand's pinned behaviour for the same shape; if the row-path contract
   wants the *input* line's number there instead, both applets change together.
3. **`unexpand-list-exhausted`'s silence**: after the list runs out, `convert` is off for
   the rest of the run — every later blank stays blank, even on later lines. The card says
   nothing about it; GNU wins and the golden pins it. Flag if that surprises anyone.
4. **Bench corpus shape**: the card's single row (`unexpand -a {corpus:random-1mib}x100`)
   is spelled out as 100 operands because the runner has no repeat syntax; a second row
   (`unexpand-2`) walks a long stop list over 10 operands. G10 ratios are compared to GNU
   reading the same operands, so the shape affects both sides equally.