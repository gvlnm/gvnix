# `pr` notes

## Known differences from GNU

None.

## Page widths that do not fit an int

Two numbers from the command line — the column count (`-COLUMN`, `--columns=`, the digit
run) and the page width (`-w`, `-W`) — decide how much memory `pr` sets aside, and GNU
checks both before it allocates. gvnix does the same, in GNU's order (measured in the
reference container, GNU coreutils 9.4, on 2026-12-08):

1. **`page width too narrow`, exit 1.** With `columns` columns on a `chars_per_line`-wide
   page there must be at least one character per column. `pr -v888898889` and
   `pr -888898889` print this and allocate nothing; `-2147483648` does not even reach the
   check (`invalid number of columns: ‘2147483648’: Value too large for defined data type`
   — the count is an `int`). The column records are built only after this check, so no
   allocation grows with a number from the command line (job 270: the deep-stage fuzzer
   found `-v888898889` growing 1086 MB of them).
2. **`integer overflow`, exit 1.** A page of `lines_per_body` lines cannot hold
   `chars_per_line` characters per line in an `int`: the largest width GNU accepts is
   `INT_MAX / lines_per_body`, and the limit moves with `-l` (`-l66` → 38347922 =
   `INT_MAX/56` accepted, 38347923 refused; `-l10` → 214748364 accepted, 214748365
   refused). One column is never columnated, so a wide `-w` alone is fine
   (`pr -w888898889` prints its 888 MB page). The narrow check comes first:
   `pr -w40000000 -v40000000` says `page width too narrow`, not `integer overflow`.

The measured rule is `chars_per_line > INT_MAX / lines_per_body` with more than one
column. GNU's own boundary sits a few characters lower for some `-l` values (at `-l67` it
refuses 37675151, where the formula allows it); gvnix accepts that one character more and
allocates nothing extra for it. A page that wide is refused, never allocated.

## Performance of the byte loop (G10, job 270)

The first deep run failed G10: `pr -3` and `pr -m` on the 100 MiB corpus ran 2.2–2.4x
GNU's wall (limit 1.5x). The cause was not the algorithm but the shape: `char_to_clump`
allocated a fresh `Vec` per input byte (GNU builds the clump on the stack) and
`print_clump` cloned it again. Two allocations per byte over ~10⁸ bytes. Fixed by
reusing the one `Engine::clump` buffer (`mem::take` instead of clone in
`print_clump`), plus a fast path for the common case — a printable ASCII byte (not
`input_tab_char`, which `-e t` can redefine) is exactly a one-character, width-1 clump —
in `read_line`'s loop. Wall ratio after the fix: ~1.1x GNU locally (gate run: pr-1 x1.36,
pr-2 x1.43 before the fast path; direct timing 1.26 s → 0.99 s on `pr -3`). Behaviour is
byte-identical: the unit and uutils suites and all golden cases pass unchanged.

## Deliberate deviations (approved by Claude)

1. **Margins within a page width of INT_MAX (`-o`).** GNU keeps output positions in an
   `int`; when the margin plus a column's offset passes INT_MAX the position wraps (signed
   overflow), and GNU drops the padding before the next column. gvnix keeps counting.
   Measured on two 7-line files (G12 round 2, Claude 2026-12-09): `pr -m -t -o 2147483600`
   and `pr -2 -t -o 2147483600` are byte-identical (~1.9 GB / ~1 GB of padding);
   from about `-o 2147483640` on GNU's second column comes without its padding
   (`-2 -t -o 2147483640`: 21 bytes fewer; `-m -t -o 2147483640`: 28 tabs fewer).
   One column (`pr -t -o 2147483640`) has no second column and agrees. No one indents
   by two thousand million characters; matching GNU here would mean emulating undefined
   behaviour.

## Open questions for review

None.