# `tr` changelog

## 0.1.1 — regression tests for the uutils CVEs

- **CVE-2026-35379** (`[:graph:]`/`[:print:]` and the space): goldens
  `cve-2026-35379-graph-deletes-not-space` and `cve-2026-35379-print-complement-keeps-space`
  (text): on a line with a space and a tab, `tr -d [:graph:]` keeps the space and tab and
  deletes the graphic characters, and `tr -dc [:print:]` keeps the printable characters
  including the space. Expectations recorded from GNU; no code change: gvnix 0.1.0 already
  behaved like GNU (docs/etc/cve1.md probe).

## 0.1.0 — unreleased

- First implementation (M2). A byte transducer over the stage input: translate SET1→SET2,
  delete SET1, squeeze runs, or any combination, in the order GNU puts them — squeezing
  happens after translation or deletion, and with `-ds` and two sets the squeeze set is
  SET2, the "last specified SET" (`tr -ds 'a' '[:upper:]'`). There are no file operands:
  every non-option argument is a SET, so `actions()` is one row with no resources.
- Sets and stream are **bytes**, as the spec card §7.2 says and as the pinned reference
  behaves in its own UTF-8 locale: `printf 'ab' | tr 'ab' 'é'` gives `Ã©` (SET2's two bytes
  pair one-for-one), `tr '\303\251' x` maps both bytes of `é`, and `tr -s '\303\251'`
  squeezes nothing because the bytes alternate. NUL bytes and `invalid-utf8` are ordinary
  data; `tr '[á*2]' y` is not a repeat construct in the reference or in uutils.
- The set grammar is upstream's, written out without nom (not an allowed dependency):
  alternatives tried in upstream's order, which is what makes `[.foo.]`, `a-z[]0` and
  `a-z[-]0` literal bytes rather than an error — where upstream's parser sees an empty set
  and reports `range-endpoints of '\013-\0' …`. `[=c=]` equivalence classes, their `!` and
  `^` negations, the twelve character classes with upstream's byte tables, escapes, ranges
  whose endpoints are escapes, and the reference's rendering of an endpoint pair
  (`tr '\1-\0' x` → `range-endpoints of '\001-\000' …`).
- A set is never materialized: it stays a list of constructs and is walked the way the
  reference walks it (`get_next`/`skip_construct`, tr.c:1011/990), so **a count is never an
  allocation and never a loop**: `tr 'ab' '[x*18446744073709551614]'` answers at once, and
  so does `tr '[a*9223372036854775807]' xy` — where the reference, which walks a
  9·10¹⁸-character list one character at a time, is still running after `xtask gnu-run`'s
  30 s timeout (2 MiB RSS, not more). The pairing the rules depend on (last position wins,
  `[c*]` padding, `-t`, complement) is byte-identical to the reference at every size the
  reference reaches, including `[a*100000000] xy` → `ybc` and `[a*13]b pq` → `qq`.
- `[c*n]` counts are read as glibc reads them (`xstrtoumax`, tr.c:799): leading blanks and
  `+` accepted (`tr a '[b* 3]'` pads by 3, where upstream reports `invalid repeat count
  ' 3'`), the base picked by the first byte of the text (`[b*010]` is 8, `[b* 010]` is 10),
  and the bound is `REPEAT_COUNT_MAXIMUM` = 2⁶⁴−2 (tr.c:46, 64, 802) — not `INTMAX_MAX`, so
  `[b*9223372036854775808]` is a count. A **set** is bounded at the same value as a sum
  checked while it is built (tr.c:1300-1305): `too many characters in set`.
- Escapes and the reference's two warnings come from the API's `EscapeDecoder::tr` (04 §4)
  in one pass per operand: the `warning: an unescaped backslash at end of string is not
  portable` for **each** operand that ends in an odd number of backslashes (upstream checks
  only the first), and the ambiguous-octal warning across two lines with a leading tab
  (`\400` → `\040` and a `0`).
- Argument handling starts from upstream's `uu_app()`: same option ids and long names, `-C`
  as a visible alias, `.infer_long_args(true)` kept because `getopt_long` matches a unique
  prefix, `trailing_var_arg(true)` (which is also how the core's `+cdst` option table is
  spelled), and marked adaptations — no uucore, `args_override_self` so `-ss`/`-scsc` behave
  as getopt's repeated flags do, an optional `Append` positional because the operand counts
  are GNU's messages with a `Try 'tr --help'` line, and `--help`/`--version` as long-only
  flags with the ids `help`/`version` and clap's automatic ones disabled, so `-h`/`-V` are
  refused exactly as GNU's tr refuses them.
- The message conditions are the reference's `validate` (tr.c:1438-1498) — upstream's are
  different in eleven places, listed in `UPSTREAM.md` — and the wording is the reference's
  too: `quoteaf`-style quotes in the operand errors, `misaligned [:upper:] and/or [:lower:]
  construct`, `Two strings must be given when both deleting and squeezing repeats.`, the
  two-line class-in-`string2` message, `[=c=] expressions may not appear in string2 when
  translating`, `the [c*] construct may appear in string2 only when translating`,
  `too many characters in set`, and equivalence-class operands quoted as bytes
  (`[=é=]` → `\303\251:`). Every rule runs in `validate`'s order, and the case-class rule is
  the reference's **walk** (tr.c:1162-1220), not a position comparison: `tr '[:alpha:]'
  '[:lower:]'` is `misaligned`, `tr 'b' '\200-\377\000-\037[:lower:]'` is a mapping, and
  `tr '[:upper:][:upper:]' '[:upper:]'` is the length rule the walk's length discount leads
  to.
- The two operands are parsed in the reference's phases and the reference's order
  (tr.c:1764-1776, tr.c:1346-1349): one operand's escape warnings, then its construct
  errors, then the next operand, and only then `validate`. So `tr '[x*]' '[:foo:]'` names
  the class rather than the `[c*]` in SET1, and `tr '[:foo:]' 'a\'` prints no
  trailing-backslash warning because SET2 was never reached — while `tr 'a\' '[:foo:]'`
  still prints the warning first.
- The class name, the equivalence operand and the repeat count inside a message are
  `make_printable_str` of the **unquoted** bytes (tr.c:582-635), the first and the last
  through `quote` and the equivalence operand not at all: `tr '[:\101[:space:]' x` says
  ‘A[:space’, `tr '[:a\nb\\c:]' x` says ‘a\\nb\\c’, `tr '[=\\\\=]' x` says `\\:`. The
  range message keeps the other function, `make_printable_char` (tr.c:558-572).
- `-A` is accepted: the reference's undocumented AIX compatibility option
  (tr.c:1695, tr.c:1699-1703), which only sets its locale to "C". It is accepted anywhere
  `-c`/`-d`/`-s`/`-t` are, in clusters, is not in `--help`, leaves `--A` unrecognized, and
  changes no byte of output; it keeps the ‘ ’ quotes, which is the project-wide locale
  deviation (NOTES.md, approved deviation 5).
- `-s` finds the next byte of the squeeze set and copies the run before it in one step, in
  the shape of the reference's own `squeeze_filter` skip-ahead (tr.c:1508-1560): on a 400 MiB
  base64 line `tr -s a` went from 0.29 s to 0.20 s, against the reference's 0.23-0.25 s.
- The translation table is tr.c:1836-1877 including its `skip_construct` pair after any
  class in SET2, so a same-case class pair maps only the class's first character and the
  rest keeps what an earlier construct gave it: `tr '[:alpha:][:lower:]'
  '[x*][:lower:]'` turns `abcdefghijklmnopqrstuvwxyzABC` into `axxxxxxxxxxxxxxxxxxxxxxxxxxxx`
  (POSIX leaves that undefined; the reference's choice is the specification here, spec card
  §7). A class is walked in ascending byte order (tr.c:1069-1071), which for `[:graph:]`
  and `[:print:]` is not the order uutils expands them in.
- A bad SET is a run error (`RunError::Other`), because the reference prints no `Try` line
  for it and exits 1; option and operand problems are `UsageError`s and also exit 1 with
  GNU's `Try` line — `tr`'s status, not the core's 2. A failed read is
  `tr: read error: Is a directory`; a downstream that stops reading is not an error at all
  (`Flow::Stop`, no message, the reference's 141).
- Streaming with no buffering of any line: the core's chunks into one reused output buffer,
  with only `SqueezeOperation`'s previous-byte flag carried across, so a 200 KB run of one
  character squeezes to one byte (`tr-edge-squeeze-state-across-chunks`) and a run that
  straddles two stages does too.
- Found while writing the differential matrix: upstream's `CharStar(0) => None` drops a
  `[c*]` star whose character is NUL, so `tr 'abc' '[\0*]'` becomes
  "string2 must be non-empty" where the reference maps `a`, `b`, `c` to NUL bytes. Kept
  correct here, and pinned by a unit test, a recorded case and a matrix row
  (`UPSTREAM.md`, "Upstream bugs found", with four more).
- Claude's review of the first tip (`fbd3a11`) compared every SET1/SET2 pair of one or two
  tokens from `{a, b-d, [:upper:], [:lower:], [:alpha:], [:digit:], [x*], [x*3], [=a=], \n,
  ''}` under eight flag sets: **99456 cases, 11954 wrong**, all of them in set validation.
  The five points of that review are now ports of the reference's functions with the tr.c
  lines cited in the source; two further differences the same kind of run found — the class
  walk order and the escaping of a printable range endpoint — are fixed too. The re-run
  gives **0 differ**, the 175 hand-written probes in the review's `cases.txt` give **0
  differ**, and `fuzz.py` (random sets, random bytes, input trickled across the chunk
  boundary) gives 0 differ with and without `NO_VALID=1`. `NOTES.md`, "How the SET language
  was exhaustively checked", keeps the table.
- Verification: 52 unit tests, 54 golden text cases recorded from GNU and run twice each
  (text and rows), 44 error cases, 56 edge cases, 9 pipeline cases, the G5 matrix at 141
  argument vectors × 8 input corpora = **1128/1128 identical**, 162 of upstream's 168 tests
  ported with their upstream names (the six excluded are its caret diagnostics, which GNU
  does not print), and 600 s of fuzzing across two targets with no findings. Benchmarks
  (`applets/tr/benches/bench.yaml`, numbers of the gating run in GATES.md): the card's
  translate and squeeze rows at 4 MiB peak RSS against the reference's 1.5-1.8 MiB; the
  `-cs` row is the one the review measured as slower than GNU (×1.2).
