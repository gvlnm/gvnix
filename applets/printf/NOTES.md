# `printf` notes

Everything below was measured against the reference (`cargo xtask gnu-run printf -- …`) in
the `coreutils-reference-9.4` container, unless a line says otherwise. The C that decides
behaviour is coreutils 9.4 `src/printf.c` plus whatever glibc's `printf` does behind
`print_direc` — the applet reproduces the *behaviour*, not the C.

## How the applet is put together

| File | What it owns |
|---|---|
| [`src/args.rs`](src/args.rs) | the front end: `VERBATIM_ARGS`, `--help`/`--version` only where GNU looks for them, `--`, and the format plus operands as data |
| [`src/run.rs`](src/run.rs) | bytes to `io.out()`, GNU's messages to `io.err()`, the exit status, the locale/`POSIXLY_CORRECT` facts the engine needs |
| [`src/engine.rs`](src/engine.rs) | the format loop: `%%`, `%b`, `%q`, directives, `*` arguments, argument reuse, the excess-argument warning, and `Event` (the diagnostics) |
| [`src/spec.rs`](src/spec.rs) | reading one directive: flags, width, precision, length modifiers, the conversion character, and the table of which combinations are valid |
| [`src/numfmt.rs`](src/numfmt.rs) | a resolved directive (`Spec`) and a field as a list of pieces (`Field`/`Piece`): integers, strings, padding |
| [`src/flt.rs`](src/flt.rs) | `%a %e %f %g %A %E %F %G` over the exact digits of a binary value |
| [`src/value.rs`](src/value.rs) | what an argument *is* to GNU: `'c`/`"c` constants, `strtoimax`/`strtoumax` base 0, `strtold` as an x87 long double, the exact decimal digits of the result |
| [`src/big.rs`](src/big.rs) | the base-2³² unsigned bignum that makes those exact digits possible |
| [`src/quoting.rs`](src/quoting.rs) | `%q`, in the reference's segment style |
| [`src/plan.rs`](src/plan.rs), [`src/schema.rs`](src/schema.rs) | `describe`: one synthetic output text, `line` present, `lineno` absent, lowering `opaque` |
| [`src/platform/`](src/platform) | `ERANGE` for the message text, the locale codeset question, `OsStr` → bytes |

There is no input side (`AppletKind::Source`, `InputKind::None`) and no action beyond
`printf.print`: the operands are data, not paths, so nothing here can be authorised,
opened, or pushed down (spec card §4, §5).

## The value model is x87 long double, and it shows

`printf.c` reads numeric arguments with `strtold` and formats them with `%Lf`. On x86-64
that is an 80-bit extended: 64 bits of significand, exponent bias 16383, smallest normal
exponent −16382, smallest subnormal 2⁻¹⁶⁴⁴⁵ (`SIG_BITS`, `SUB_EXP` in `value.rs`). Two
consequences that a `f64` or an exact-decimal model gets wrong:

- `printf '%.30f' 0.1` → `0.100000000000000000001355252716`. The digits past the 19th are
  the binary value, not zeros. Upstream's own test comment names this as the GNU answer.
- `printf 'one is %f' 0.9999995` → `one is 0.999999`, because the nearest long double is
  *below* the decimal input. A decimal model, or a `double`, rounds to `1.000000`.

So `value.rs` parses to `Ld` (sign, 64-bit significand, exponent, or zero/inf/nan), and
`digits_of` expands a value into its **exact** decimal digits using `big.rs` — an x87 value
needs at most 4933 integral and 16450 fractional digits, which is bounded and finite.
`flt.rs` then rounds that digit string half-to-even at whatever position the directive
asks for. That is how `%a` can be exact (`0x1.8p+1`) without a second floating-point
implementation, and why `%g`'s "print the shortest representation that reads back" rule is
`digits_of` + trim rather than a search.

The exponent limit is measurable: `printf '%Lf' 1e20000` in the reference is `inf` with
`ERANGE`, and `1e-20000` is `0` with `ERANGE`; `value.rs`'s `parse_float` follows the same
thresholds and `Diag::Range` produces the message.

## Reading a directive, and what "invalid" means

GNU echoes the directive **as far as it parsed it** (`src/printf.c:636-639`,
`error (0, 0, "%.*s: invalid conversion specification", (int) (f + 1 - direc_start), …)`),
then skips the whole thing. That is why the messages look odd but are exactly reproducible:

| input | message |
|---|---|
| `%ll1` | `printf: %ll1: invalid conversion specification` |
| `%hh%` | `printf: %hh%: invalid conversion specification` |
| `%*5d` | `printf: %*5: invalid conversion specification` |
| `%.5*d` | `printf: %.5*: invalid conversion specification` |
| `%#d` | `printf: %#d: invalid conversion specification` |
| `%n` | `printf: %n: invalid conversion specification` |

`spec::scan` therefore keeps the raw text of the directive, and the conversion character is
appended to it for the message. The validity table (`ok_table`/`allowed`) is the reference's
`ok[]`: everything in `aAcdefFgGiosuxX` starts valid; `'` or `I` invalidates `aAcEeXxos`;
`#` invalidates `cdisu`; `0` invalidates `cs`; a precision invalidates `c`. `%b` and `%q` are
handled before any flag is read, so `%+b` and `%-q` are invalid directives (`printf: %+b: …`).

Length modifiers (`hh`, `h`, `ll`, `l`, `L`, `j`, `z`, `t`) are consumed — they belong to the
message text — and otherwise ignored, since the reference substitutes `PRIdMAX` and `L` for
them (`print_direc`): `printf '%hhd' 300` prints `300`, not `44`. Positional `%1$` is not in
the grammar: GNU rejects it, and it is the one upstream test that is excluded (UPSTREAM.md).

## Width and precision are `int`, not `usize`

glibc reads both with `%*d`/`%.*d` taking an `int`. Three behaviours fall out of that, all
in the differential corpus:

- a negative width means `-`: `printf '%*d|' -5 7` → `7     |` (left-justified).
- a negative precision means *no* precision: `printf '%.*f|' -1 1.5` → `1.5|`, but
  `printf '%.*f|' 0 1.5` → `2|`.
- `*` consumes an argument **before** the conversion's own, and an out-of-range `*` argument
  is a hard error (`printf: %*: invalid conversion specification` is not GNU's wording — the
  reference gives the value's own diagnostic, then the missing-conversion behaviour).

`spec::RawSpec` keeps width/precision as `FieldKind` (fixed or star) with the `*` in place;
`numfmt::Spec::resolve` turns it into the signed values glibc would see, after the engine has
read the `*` arguments. Keeping the two apart is what lets an invalid directive print its
original text.

## A field's maximum size, and why nothing materializes one

glibc refuses to build a field longer than an internal maximum. Measured boundary:

```
cargo xtask gnu-run printf -- '%2147483645d'   # 2 147 483 645 bytes, exit 0
cargo xtask gnu-run printf -- '%2147483646d'   # nothing, printf: write error, exit 1
```

so `numfmt::MAX_FIELD = 2_147_483_645` and the two cases are in the corpus (they must fail
the same way, not merely "not panic"). Both runs *describe* the field as pieces:
`Piece::Repeat(pad_char, n)` plus the value, so `%2000000000d` costs a dozen bytes, not two
gigabytes (`printf-wide-field` in `benches/bench.yaml` writes 200 KB of padding in the same
way). `engine::emit` writes the pieces one at a time and stops at the first failed write,
which is what produces `printf: write error` with a partial output — the reference's
behaviour under `head -c` and against a closed pipe (`printf-early-close`,
`printf-bounded-mem` in the pipeline suite).

`%*d` with a huge width is the same path: the width comes from an argument, so it is checked
at emit time, not at parse time.

The refusal is **per directive**, not per run (the review's point 9c): glibc marks the
stream's error flag, produces nothing for that one field, and goes on with the rest of the
format — including reusing it for the arguments that are left. `close_stdout`, registered at
`src/printf.c:672`, reports it once at exit, so:

```
cargo xtask gnu-run printf -- 'a%2147483646db\n' 1 2   # stdout "ab\nab\n", then
                                                        # `printf: write error`, exit 1
```

The engine keeps the two apart: `emit` returns `Emitted::TooWide` (set the flag, drop the
field, carry on) as opposed to `Emitted::WriteFailed` (a broken output ends the run, as
before). One `write error` is reported whichever it is, and it comes last, which is also why
it survives a `\c`: `printf '%2147483646d\c' 1` exits 1.

What counts as "over the limit" is glibc's **`int` arithmetic**, and that is a rule the
review's own harness found at 2000 cases (it is not one of its nine points). glibc negates a
negative width for the left-justify and subtracts the bytes it has already produced, in an
`int`:

```
cargo xtask gnu-run printf -- '%*.*d|' -2147483648 0 0  # nothing, exit 0
     # padding = -2147483648, which as an int stays negative when negated: no padding,
     # and a negative padding is not a refusal
cargo xtask gnu-run printf -- '%*d|' -2147483648 7      # nothing, `write error`, exit 1
     # INT_MIN - 1 wraps to INT_MAX: a field of 1 + INT_MAX bytes is over the limit
cargo xtask gnu-run printf -- '%2147483648d|' 1         # nothing, `write error`, exit 1
     # a literal width the reference's own scan cannot hold in an int
```

`Spec::pad` does the same arithmetic, and `numfmt::tests::padding_is_int_arithmetic` plus
the matrix rows keep it.

## Escapes, and where they are shared

The format string and `%b` go through the core's `EscapeDecoder` (`printf()` /
`printf_b()`), which is the same table as coreutils `src/escape.c`: `\a\b\e\f\n\r\t\v`,
`\NNN` (octal, up to three digits, 9-bit wrap), `\xHH`, `\uHHHH`/`\UHHHHHHHH` universal
character names, `\<newline>`, and `\c` which ends all further output — including the rest
of the format. Two details that only the reference has:

- `\c` stops the *whole* run, not the directive: `printf 'a\cb' 'd\ce'` prints `a`.
- `\c` also leaves the exit status at 0 whatever was reported before it, because
  `print_esc_char`'s `'c'` case is `exit (EXIT_SUCCESS)` (`src/printf.c:220-222`):
  `printf '%d\c' x` prints `0`, prints its report, and exits 0. Only a failed write can
  set a status after that, since `close_stdout` runs at exit (`src/printf.c:672`);
  `printf 'hello\c' > /dev/full` exits 1.
- an invalid universal name is reported with the code point in **lower case** (`%0*x`,
  `src/printf.c:304-306`), whatever the case of the argument: `printf '\U0000D8F9'` →
  `printf: invalid universal character name \U0000d8f9`.
- an escape error in a `%b` **argument** is as fatal as one in the format. There is no
  separate rule for arguments in the C: `%b` hands the argument to `print_esc_string`
  (`src/printf.c:518`, its body at 322-328), which calls the same `print_esc` the format goes
  through (649), and `print_esc` reports through `error (EXIT_FAILURE, 0, …)` — :268 for a
  `\x` with no hex digits, :295 for a `\u`/`\U` that is too short, :302 for a surrogate. So
  `printf '%b|\n' '\x'` prints nothing, reports, and exits 1; `printf '%b|\n' '\x41\x'` prints
  `A` and stops there, without the `|\n` that follows in the format; and `printf 'A%bB' '\x'
  ok'` prints `A` and never reaches `B`. My first pass read only the decoder's `stop` (the
  `\c` flag) and dropped its `error`, so those arguments printed the rest of the format,
  said nothing, and exited 0.

All of these are pinned in `tests/golden/text.yaml` (`printf-esc-stop`, `printf-universal`)
and, for the status, in `tests/golden/errors.yaml` (`printf-err-c-stop-*`, and the sixteen
`printf-err-b-argument-*` cases for the `%b` rule above).

## Numeric arguments, character constants, and the locale

`verify_numeric` has three failures, in this order: the conversion's own `errno` range, "not
a number", and trailing text. The applet mirrors it with `Diag::{Range, ExpectedNumeric,
NotConverted}` and the same wording:

```
printf '%d' 99999999999999999999  → printf: 99999999999999999999: numerical result out of range   (then 9223372036854775807)
printf '%d' xyz                   → printf: xyz: expected a numeric value                          (then 0)
printf '%d' 12abc                 → printf: warning: 12abc: value not completely converted          (then 12)
```

Integers are `strtoimax`/`strtoumax` with base 0 — so `0x`, `0`, `0o`, `0b`, `0d` prefixes
and underscores between digits (`printf '%d' 1_000` → `1000`) — and they saturate at the
type's bounds while still reporting `ERANGE`. `u128` covers `uintmax_t` and `i128` covers
the intermediate that GNU's `intmax_t` needs for `-(-9223372036854775808)`.

`'c` and `"c` are handled before any of that, and they mean a whole character:
`printf "%d" "'é"` is `233`, and no warning follows. coreutils 9.4 asks `MB_CUR_MAX > 1`
first (`src/printf.c:173`) and takes one byte under a single-byte locale —
`LC_ALL=C printf '%d' "'é"` gives `195` plus
`printf: warning: …: character(s) following character constant have been ignored` — but gvnix
reads no locale, project-wide: an applet behaves as the pinned C.UTF-8 whatever
`LC_ALL`/`LC_CTYPE`/`LANG` say. That is approved deviation 3 below, the same ruling recorded
for `wc` (`applets/wc/NOTES.md:240-245`, `applets/wc/REVIEW.md:59`) and applied in `cut` and
`tr`; printf was the last applet still asking the question, and `platform::utf8` and the
`locale.rs` name lookup are gone with it.

What is *not* a locale stays: `POSIXLY_CORRECT` still suppresses the
"character(s) following character constant" warning (`src/printf.c:191`), and
`lib.rs::a_character_constant_ignores_the_locale` pins both halves — 233 under `LC_ALL=C`,
`LANG=C` and `LC_CTYPE=POSIX`, and no warning under `POSIXLY_CORRECT` when the constant is
followed by text.

Two ported upstream tests pin `LC_ALL=C.UTF-8` in their own environment; they pass either way
now, which is the point of the ruling.

## Where `%q` and GNU part company

`%q` is `quotearg`'s shell-escape style, and the reference builds it out of segments: it
opens a `'…'` segment first, switches to `$'…'` for anything not printable, closes and
reopens around each `'`, and escapes nothing else inside `'…'` — a backslash is literal
there. That model reproduces every measured case:

```
printf %q "'"        → "'"            (the double-quote form, used when a `'` is the only problem)
printf %q $'\001'    → ''$'\001'      (the empty leading segment is not a quirk, it is the model)
printf %q $'a\nb'    → 'a'$'\n''b'
printf %q $'\001'    → ''$'\001'\'''  (ends outside quotes → an empty segment is opened)
printf %q "'#"       → ''\''#'        (not "#'": see below)
```

Two rules that are only visible by measurement, and are implemented as measured
(`quoting.rs`):

1. a `#`, `~`, `{` or `}` in any but the first position — or `{`/`}` anywhere — rules out the
   double-quote form: `%q "#a'"` → `"#a'"` but `%q "'#"` → `''\''#'`;
2. inside `'…'` everything, including `\`, is literal, and only `$'…'` carries escapes
   (`\a\b\f\n\r\t\v`, `\\`, otherwise three octal digits, byte by byte for non-ASCII).

The model misses one class: an argument in which a **non-printable is followed by a single
quote**. Measured against the reference (`%q` of the bytes shown, `od -An -c` style):

| argument | GNU | gvnix | round-trips? |
|---|---|---|---|
| `001 ' 001` | `'\001'\'''$'\001'` (17 B) | `''$'\001'\'''$'\001'` (20 B) | GNU no, us yes |
| `001 ' 002` | `'\001'\'''$'\002'` | `''$'\001'\'''$'\002'` | GNU no, us yes |
| `002 ' 001` | `'\002'\'''$'\001'` | `''$'\002'\'''$'\001'` | GNU no, us yes |
| `001 a ' 002` | `'\001''a'\'''$'\002'` | `''$'\001''a'\'''$'\002'` | GNU no, us yes |
| `a ' 002` | `'''a'\'''$'\002'` | `'a'\'''$'\002'` | both yes |
| `a 001 ' 002` | `'''a'$'\001'\'''$'\002'` | `'a'$'\001'\'''$'\002'` | both yes |

What the reference does in that class is keep the first `'…'` segment open across the
quote-escape, so the non-printable that opened it is written as the *characters* of its
escape (rows 1-4) or an empty `''` segment is emitted before the text (rows 5-6). Rows 1-4
are not reusable shell — `eval` gives a literal backslash and digits instead of the byte —
and that is approved deviation 1 above: we keep the `$'…'` segment, which is what upstream
emits and what round-trips. Rows 5-6 differ only by an empty segment and both answers give
the argument back, so Claude's third round ruled them: **match the reference**, which is what
G5's byte-exactness asks where nothing is broken. `quoting::leading_empty_segment` states the
shape as a measured predicate — the first character is one a quoted segment carries as itself
(a printable or a shell-special, not a control, which is the deviation-1 class, and not the
`'` itself), a `'` follows it, and the argument ends in a `$'…'` segment. Those two rows are
ordinary matrix rows now, not deviations.

Checked exhaustively: every argument of one to three bytes from {`a`, space, `'`, `\002`, `$`,
`\n`, an invalid byte, `é`} plus every four-byte argument of {`a`, `'`, `\002`} — 665
arguments — and the only differences left are the deviation-1 class. The corpus has 147 `%q`
matrix rows and one golden, covering every combination of `'`, `\`, a control character, a
space, `$`, `"`, `#`, `~`, newline and a letter up to two characters long, and the `{`/`}`/`~`
name rules; a quote at the *end* of an argument (`001 '` → `''$'\001'\'''`) and a printable
after one (`a ' A` → `"a'A"`) are identical on both sides.
`quoting::tests::the_row_the_matrix_leaves_out_round_trips` pins deviation 1 with both
answers, `the_ruled_rows_match_the_reference` and `the_empty_leading_segment` the matched
shape, and `tests/gnu-diff.yaml` says where the deviation-1 row would sit.

The core's shared `quote::shell_escape` (used for diagnostics by every applet) follows
upstream's rules instead, and differs from the reference in the same places. `%q` is written
here rather than changing that helper, because the helper's output feeds gvnix's own
diagnostics, not GNU's.

## Errors, statuses, and writing

`Event::fails()` decides the status: any diagnostic that GNU emits through `error (0, 0, …)`
leaves the exit status at 1 (missing operand → 2, usage error → 2, write error → 1), matching
`main`'s fall-through — except after a `\c`, which leaves `main` through
`exit (EXIT_SUCCESS)` and so reports nothing (see "Escapes"). `engine::Ended` carries that
difference, and `Outcome::failed` applies it.

### A message follows the output that came before it

Every message is reported at the moment it happens, not collected and written at the end. The
reason is the one pipe: glibc's `error()` flushes stdout and then writes to stderr, so
`printf '%d\n' 1 x 2 2>&1` — or the same on a terminal — gives

```
1
printf: ‘x’: expected a numeric value
0
2
```

Collecting the messages put all of them at the head of that stream instead, which is what
this applet did until the second review round. The core does the same two steps in
`StageIo::err_record` (`stage.rs:275`): flush, then the message.

`err_record` itself cannot be used here, and that is not cosmetic: it sets the stage status to
1, and the runner combines the stage status with ours (`registry.rs:264`), which would undo
two rules pinned above — a `\c` exiting 0 after a report (`printf '%d\c' x`), and a warning
leaving 0 ("character(s) following character constant have been ignored", "ignoring excess
arguments"). So `engine::run` takes a single sink callback carrying both kinds of thing it
asks for (`Sink::Bytes` / `Sink::Message`) and `run.rs` replays that sequence onto the two
ports with the flush in between. One callback rather than two because `StageIo` cannot hand
out `out()` and `err()` next to a write closure — both borrow it mutably. The messages are
still kept in `Outcome`, since the status is what the whole run decided.

Neither harness can see an order: `golden` and `gnu-diff` compare stdout and stderr separately
(and both must match, which they do — the 25 `r2.txt` vectors are in the matrix). The order is
pinned on the callback sequence instead, in `engine::tests::the_order_a_merged_stream_would_show`,whose expectations are the reference's merged bytes. A failed write ends the run and reports
`printf: write error: …` (`strerror` of the actual `errno`), which the pipeline suite covers
with `head -c`, a closed pipe, and `SIGPIPE`-free exit codes (`printf-pipefail`,
`printf-no-pipefail`).

## Deliberate deviations (approved by Claude)

Approved by Claude across the three review rounds of 2026-11-10 — 1 from the first round's
point 10, 2 and 3 from the third round's rulings. Nothing else here is approved: what is left
under "Known differences from GNU" are constants that belong to the platform rather than to
the applet.

1. **`%q` of a control-character/quote/control-character argument keeps our form.** For the
   three bytes `001 ' 001` the reference emits `'\001'\'''$'\001'` (17 bytes), whose first
   segment holds the *characters* `\`, `0`, `0`, `1` inside `'…'` — not the byte `\001`.
   Ours is `''$'\001'\'''$'\001'` (20 bytes). The proof is the shell reading both answers
   back, run against the pinned reference (GNU 9.4 on this host) and this build:

   ```console
   $ a=$'\001\047\001'; printf %s "$a" | od -An -c
    001 ' 001
   $ g=$(LC_ALL=C.UTF-8 /usr/bin/printf %q "$a")   # '\001'\'''$'\001'
   $ u=$(LC_ALL=C.UTF-8 gvnix-dev printf %q "$a")   # ''$'\001'\'''$'\001'
   $ eval "x=$g"; printf %s "$x" | od -An -c
    \ 0 0 1 ' 001
   $ eval "y=$u"; printf %s "$y" | od -An -c
    001 ' 001
   ```

   The reference's answer does not round-trip: `eval` hands back a literal backslash and
   then `001` — seven bytes for a three-byte argument. Ours gives the argument back, which
   is what `%q` is for: "ARGUMENT is printed in a format that can be reused as shell
   input" (`src/printf.c:131-132`). The review approved keeping ours on that evidence.
   The core's shared `quote::shell_escape`, which is used for gvnix's own diagnostics,
   follows upstream's rules and has the same difference; see "Where `%q` and GNU part
   company". Pinned by `quoting::tests::the_row_the_matrix_leaves_out_round_trips`, which
   names both answers; the same row, with both answers and this approval, is written out as
   a comment in `tests/gnu-diff.yaml` where the row would otherwise sit.

2. **`#` with `g`/`G` keeps the significant digits when the rounding carries into the
   exponent** (approved 2026-11-10, third round). C11 7.21.6.1: for `g`/`G` with `#`,
   the precision is the number of significant digits and "trailing zeros are not removed".
   glibc drops them when the value rounds up into a new exponent:

   | conversion | glibc | gvnix |
   |---|---|---|
   | `%#.2g` of `99.95` | `1.e+02` | `1.0e+02` |
   | `%#.3g` of `999.95` | `1.e+03` | `1.00e+03` |
   | `%#.4g` of `9999.5` | `1.e+04` | `1.000e+04` |
   | `%#g` of `999999.5` | `1.e+06` | `1.00000e+06` |
   | `%#.2G` of `99.95` | `1.E+02` | `1.0E+02` |

   It is the C library, not coreutils — the same output comes from `snprintf` directly:

   ```console
   $ python3 -c "import ctypes; libc=ctypes.CDLL('libc.so.6'); b=ctypes.create_string_buffer(64); \
     libc.snprintf(b,64,b'%#.2g',ctypes.c_double(99.95)); print(b.value.decode())"
   1.e+02
   ```

   The rows *without* a carry match the reference (`%#.2g` of `9.96` → `10.`, of `99.4` →
   `99.`, `%#.3g` of `9.995` → `9.99`), and without `#` both answer `1e+02`. Kept as the
   standard's answer, the way `nl` keeps its answer against glibc's regex. Pinned by
   `flt::tests::a_carry_into_the_exponent_keeps_the_significant_digits`; the five rows are
   written out as a comment in `tests/gnu-diff.yaml` where they would otherwise sit.

3. **gvnix reads no locale** (approved 2026-11-10, third round, project-wide). What
   `LC_ALL`/`LC_CTYPE`/`LANG` say does not change any applet's behaviour: every one of them
   behaves as the pinned `C.UTF-8`. Same ruling recorded for `wc` at `applets/wc/NOTES.md:240-245`
   (`applets/wc/REVIEW.md:59`), applied in `cut` and `tr`; printf was the last one that still
   asked. The one case with a visible difference is a `'c` character constant, where coreutils
   9.4 tests `MB_CUR_MAX > 1` (`src/printf.c:173`) and takes a single byte in a single-byte
   locale:

   ```console
   $ LC_ALL=C /usr/bin/printf '%d
' "'é"       # the reference, in C
   printf: warning: ’: character(s) following character constant have been ignored
   195
   $ LC_ALL=C ./target/debug/gvnix-dev printf '%d
' "'é"
   233                                            # as under the pinned C.UTF-8
   ```

   `POSIXLY_CORRECT` is not a locale and still suppresses that warning (`src/printf.c:191`).
   Pinned by `lib::tests::a_character_constant_ignores_the_locale` for `LC_ALL=C`, `LANG=C`
   and `LC_CTYPE=POSIX`.

## A subnormal long double: glibc's two roundings, and the raw field

`%La` of a subnormal exposed three things, all of them real — `printf '%La'
'0x0.0000000000001p-16382'` also **aborted the process** (last bullet).

**glibc converts a tiny value in two steps, and both are observable.** First the digits are
*cut* at the 64-bit significand — truncated, keeping only a sticky of what fell below the
guard bit — and only then is that rounded onto the 2⁻¹⁶⁴⁴⁵ subnormal grid, half-to-even. One
correct rounding to the grid gives different answers: `0x1.0000000000000003p-16383` sits 0.75
of a grid step above `0x1p-16383` and the reference answers `0x1p-16383`, and
`0x1.0000000000000001p-16446` is `0x0p+0`. The sticky is what breaks the next tie:
`0x1.00000000000000001p-16446`, one bit further down, is the smallest subnormal. So
`round_exact` cuts and then rounds; it does not round once.

**ERANGE follows that second step, and only a sticky counts as inexact.** `printf.c:277`
(`print_to_command`) prints `‘%s’: Numerical result out of range` for the errno the conversion
left. A bare tie in the first step is not reported — `0x1.0000000000000001p-16383`, one bit
past the cut, is quiet — while `0x1.00000000000000001p-16383`, two bits past it, is not; and
a tie *at* the grid reports (`0x1.8p-16445` → `0x2p-16385` with a report). Exactly
representable subnormals say nothing: `0x1p-16445`, `0x1.4p-16445` (five grid steps),
`0x1.1p-16390`. `0x7fffffffffffffff.8p-16445` follows the same rule: the field the grid
rounding gives is 2⁶³, which is the canonical form of the smallest normal, so it prints
`0x8p-16385` *with* the report.

**An underflow to zero keeps its sign and always reports** (`0x1p-16446` → `0x0p+0` with
ERANGE), but an argument that *is* zero does not: `0.0p-16446` → `0x0p+0`, quiet, because the
exact-zero case leaves before any rounding.

**A subnormal prints as its raw field, not renormalized.** x87 numbers carry an explicit
integer bit, so glibc emits the 64-bit mantissa field verbatim at the pinned exponent 2⁻¹⁶³⁸⁵
and only then strips zeros: `0x0.0000000000000c777ep-16385`, never `0xc.777ep-16429`. My
first pass normalized it, because that is what `%a` does everywhere else; the condition is
`exp == SUB_EXP && mant < 1 << (SIG_BITS-1)` in `hex_field`.

**The crash was a shift direction.** `round_exact` turned the difference between the subnormal
grid and the value's own exponent into a *right*-shift count of type `usize`; for that argument
it is negative, and `Big::low_bits` asked for a `Vec` of 2⁶¹ limbs, which aborted. Every
subnormal *hex* operand is in that situation — the grid sits above their bits — so
`round_to_grid` moves them left instead and rounds only where it must.

Pinned by the five `printf-edge-la-*` goldens (the fields, both ends of the exponent range,
underflow to zero, an inexact denormal through `%La`/`%Lf`/`%Lg`), a matrix row per case, and
the unit tests `every_subnormal_hex_exponent_converts` (every exponent from 2⁻¹⁶³⁸⁰ to
2⁻¹⁶⁴⁵⁰), `a_subnormal_is_cut_before_it_is_rounded`, `subnormal_hex_operands`.

## What the review's probes found

`probes.py`/`probes.sh` (a fixed corpus of 360 + 44 cases), `all.out` (947 recorded
differential lines from `fuzz.py` at 120 × 4 profiles × 4 seeds), `sl.out` (111), `num.out`
(45), `str.out` (61), `mix.out` (156), plus a `--write-only` write-error check; Claude's first
review round added `r1.txt` (48 rows, all of them differing at first) and `strtold.py`
(hostile long-double arguments); its second added `r2.txt` (25 rows), `m.sh` (stdout and
stderr through one pipe, which is how the message-order bug was seen) and `MERGED=1` in
`fuzz.py`. After the fixes described above: `r1.txt` 48/48 and `r2.txt` 25/25 identical, with
`T=m.sh` as well; `fuzz.py` at 2000 cases × 3 seeds × 3 profiles identical, with and without
`MERGED=1`; `strtold.py` at 4000 cases × 2 seeds identical; a 352-argument subnormal probe
identical in value and in report. The matrix is now 1085 rows. Two readings those harnesses
report are not differences:
`fuzz.py <n> str` seeds 2 and 3 each flag only the approved `%q` row (`\001'\001`), because
the fuzzer compares raw bytes; and `fuzz.py 2000 2 num` reports a *timeout* on
`%0f%I.*f -inf 0o17 1. 5e-324 2147483647` — the reference takes 14 s there, materializing a
2 GB field, while we refuse it in 3 ms. Run by hand, that vector is identical in stdout, stderr
and status (`write error`, exit 1): the field limit is glibc's, the willingness to allocate it
is not ours.

## Known differences from GNU

1. `ERANGE` in the "numerical result out of range" message is the target's `errno` value
   (`platform/*/ERANGE`), not a lookup. Linux and the unix/macos value (34) and Windows'
   (34) are the ones the reference prints there; no other errno appears in a GNU printf
   message.
2. The glibc field limit is a constant (`MAX_FIELD = 2_147_483_645`), measured on x86-64
   glibc 2.39. It belongs to the C library, not to coreutils; a different libc could refuse
   a different size. The two boundary vectors are in the corpus so the number cannot drift
   silently.
3. Long-double behaviour is x87. On a target where `long double` is not 80-bit (aarch64
   Linux, where it is `__float128`, or MSVC, where it is `double`), the reference itself
   would differ; the applet models x87 because that is what the reference container and the
   spec card's GNU 9.4 target use. The constants are named (`SIG_BITS`, `SUB_EXP`,
   `MAX_EXP`) so a port is a matter of re-measuring them.

## Open questions for review

None open. The two this file carried were ruled in Claude's third round (2026-11-10):

1. **The locale** — ruled: read no locale, project-wide. It is approved deviation 3, and
   `platform::utf8`, its five platform copies and `src/locale.rs` are gone with the question.
2. **`%q` rows 5 and 6 of the table in "Where `%q` and GNU part company"** — ruled: match the
   reference, because both answers round-trip and G5's byte-exactness applies where nothing is
   broken. Implemented as `quoting::leading_empty_segment`; both rows are ordinary matrix rows
   (`a'\x02`, `a\x01'\x02`) and the deviation-1 test no longer carries them.

## Benchmark timings (G10, waived by spec card §10; recorded for information)

`cargo xtask bench printf`, release build (LTO fat, codegen-units=1, stripped), reference
container on the same host:

| bench | gvnix | GNU | ratio | RSS |
|---|---|---|---|---|
| `printf-mixed` (every conversion once) | 0.70 ms | 0.55 ms | ×1.26 | 4352 KiB vs 1536 KiB |
| `printf-wide-field` (`%200000d`, 200 KB of padding) | 0.85 ms | 0.61 ms | ×1.40 | 4096 KiB vs 1792 KiB |

The ratios move by ±0.15 between runs, which is what a start-up-dominated measurement
does: the format work itself is under 300 µs in either case, and the difference is the
~0.3 ms a Rust process costs over a static C binary. Memory is flat in the argument count,
which is what the spec card asks for (bounded memory, §6): `printf-wide-field` holds a
dozen bytes to describe its 200 KB field.

### Did the second review round make it slower? Measured: no

The review of the first follow-up noted `printf-mixed` at ×1.49 against the ×1.5 limit where
the tip before that round had measured ×1.32, and suggested the long-decimal rounding in
`value.rs`. Both figures are inside the noise of this measurement, and the round added none:

- The gate's own command, run five times at `a9ef70d` (the tip that had measured ×1.32): ×1.26,
  ×1.36, ×1.38, ×1.43, ×1.52. Run three times at the round's tip: ×1.36, ×1.41, ×1.46. The
  same binary therefore spans the whole claimed difference; 10 hyperfine runs of a 0.7 ms
  command is not enough samples to see 10%.
- A paired A/B with more samples, on the host, with both binaries built by the same command
  (`cargo build --release` of the `gvnix-dev` crate), 300 alternating invocations, medians:
  `a9ef70d` 1.048 ms, the round's tip 1.053 ms. Intermediate points of the round — `f2976cb`
  (subnormals), `e895066` (statuses, over-wide fields), `71debb3` (padding arithmetic),
  `b8abbbd` (the subnormal rounding order) — each measured within 1% of its parent. The
  long-decimal rounding costs nothing on this vector: three of its nine conversions are
  decimals, and the whole format work is under 0.04 ms.
- What the 1.0 ms actually is: `printf x` (no conversion at all) measures 1.01 ms, and the
  nine-conversion mixed vector 1.04 ms. Start-up and the core's argv path are ~97% of the
  number, which is why spec card §10 waives G10 for this applet.

One provenance note, because it looked like a regression at first: a binary built inside the
reference container (stripped, 3.9 MB) and one built on the host (6.4 MB, symbols kept) differ
by ~12% on this measurement — more than any code change in the round. Compare like with like.

Where the ~0.3 ms over the reference actually is, with both sides measured the same way (300
alternating invocations, medians, CI build flags, output to a pipe): `printf ''` costs 0.67 ms
for us and 0.36 ms for the reference — that is process start, nothing else. Passing one unused
argument, or printing one byte, costs us +0.24 ms and the reference +0.15 ms — the core's argv
and output paths. The nine conversions of `printf-mixed` together cost ~0.02 ms, of which the
floats were more than half until the u128 fraction path described under "The two workloads"
below. The gate's threshold is therefore being crossed by start-up and by the harness's own
spread, not by this applet's work: five runs of the *unchanged* pre-round binary gave ×1.22 to
×1.52, and the CI run of this branch's docs-only commit read ×1.51 with the code measured at
×1.36–×1.46 locally. If the gate is to stay at ×1.5, the measurement needs more than 10 runs;
that is a change to `xtask/src/tools.rs`, outside what this round may edit.

So there is nothing to take back here. What the margin depends on is start-up, not the applet:
if a future round's numbers land over 1.5 with the same code, re-run the paired A/B above
before changing anything.

### The two workloads that are *not* in `benches/bench.yaml`, and their numbers

Asked for by an earlier review round, measured here so the record is complete (release
build of `gvnix-dev`, against the same reference in the container):

| shape | what it measures | gvnix | GNU |
|---|---|---|---|
| 5000 `%d` in one format, one argument | the conversion loop | 1.42 ms | 0.84 ms |
| 5000 arguments, one `%d` (the reuse loop) | argv + the loop | 4.96 ms | 1.63 ms |
| 5000 arguments, a format that uses none of them | argv alone | 4.07 ms | — |
| `gvnix-dev echo` with 5000 arguments | argv in another applet | 4.40 ms | — |

Per conversion, measured the same way (50 conversions in one format, output to `/dev/null`,
release build with the gate's flags; start-up of this binary is 0.66 ms of every number):

| conversion | before | after the u128 fraction path |
|---|---|---|
| `%d` ×50 | 0.04 µs each | 0.04 µs each (untouched) |
| `%s` ×50 | 0.22 µs each | 0.22 µs each |
| `%f` ×50 | 4.5 µs each | 1.8 µs each |
| `%g` ×50 | 4.4 µs each | 1.5 µs each |

The float cost was `digits_of`: generating the exact decimal expansion of the binary value
ran its long division one digit at a time through `Big` — `mul_small`, `shr_sticky`, `sub`,
each on a `Vec` of limbs. A fraction of at most 120 bits fits a `u128`, which is every
ordinary value (a long double's `k` sits near 65–80 for anything around 1), so only the
far-down exponents keep the bignum path; the two paths are compared digit for digit at
`k = 1..600` in `the_two_decimal_expansion_paths_agree_across_the_boundary`.

What is left of the difference against glibc is not the conversions: `render_int`/
`render_bytes` build a `Field` (a `Vec` of pieces) per conversion and copy a `%s` argument
into it where glibc writes into its own buffer, and ~0.7 µs per *argument* plus the ~0.24 ms
of writing to a pipe are the core's argv and output paths, shared by every applet — `echo`,
which does none of this work, pays the same. Putting either shape in `bench.yaml` would make
G10 measure the core and glibc's `printf`, not this applet; the honest fix for the first
(emit pieces without materialising a field, borrow a `%s` argument instead of copying it) is a
change to `numfmt::Field`, not a threshold to edit.
