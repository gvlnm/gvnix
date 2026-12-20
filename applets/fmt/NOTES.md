# `fmt` notes — behaviour decisions and their evidence

Behaviour reference: GNU coreutils 9.4 `fmt`, in the pinned container
(`gvnix-gnu-ref`, `fmt (GNU coreutils) 9.4`, glibc 2.39, `LC_ALL=C.UTF-8`). Every "the
reference does X" below was measured with `cargo xtask gnu-run fmt -- …`.

## What this applet is

`fmt` reflows each paragraph of the stage input or of each FILE operand: it joins a
paragraph's lines and breaks them again at the spots GNU's cost model likes best, so the
output is evenly filled. There is no data model beyond the text: `describe` is the
`text_transform()` default (`gvnix.text@1`), and every output byte comes from the input —
we never invent one (04 §9).

## Why the engine is fresh, not upstream's

Upstream (`src/uu/fmt`) is a Knuth–Plass line breaker: cubic ratios around a `BAD_MULT =
200` penalty, its own sentence model, no chunking. GNU's is a different algorithm —
quadratic costs (`SHORT_COST = 25`, `LONG_COST = 10` around the goal), widow/orphan
bonuses, sentence-end bonuses, and hard `MAXWORDS = 1000` / `MAXCHARS = 5000` chunks
(`fmt.c:44-52`, `base_cost`/`line_cost` at `fmt.c:625-706`). The two disagree on ordinary
prose (measured: `fmt -w 20` on the card's pitfall-3 line), and no adaptation of upstream's
engine converges on GNU's, so everything under `src/upstream/fmt.rs` is a `[fresh]`
transcription of `src/fmt.c@9.4` with each item carrying its `fmt.c` line range (card
§1.1: GNU wins; UPSTREAM.md records the choice).

## Bytes, not columns

GNU counts bytes (`fmt.c` works on `unsigned char` throughout); widths are `char_width(c)
= c.len_utf8()` in the same spirit as the vendored `parasplit` rule. Measured: `fmt -w 6`
on `éé éé\n` gives `éé` / `éé` (six bytes), and `-w 4` on `漢字漢字 💐 日本語の文字\n`
puts each token on its own line. `\r`, `\f` and `\v` are word separators (`c_isspace`,
`lib/c-ctype.h:300`); only `\n` and EOF end a line, so `a b\r\nc d\r\n` becomes `a b\r c
d\r` (golden `fmt-odd-bytes`). NUL is an ordinary byte: `a\0b c` passes through unchanged.

## The width and goal values: `xdectoint`, and a value error is not a usage error

`fmt.c:395-399` calls `xdectoumax (max_width_option, 0, MAXCHARS / 2, "", "invalid
width", 0)`; the goal goes through the same call limited to `max_width` (`fmt.c:401-406`).
Reproduced in `args::check_width`, with the accept/reject set and the three message forms
measured (`lib/xdectoint.c`):

- above `MAX_WIDTH = 2500` and below 2³⁰: `fmt: invalid width: ‘2501’: Numerical result
  out of range` (ERANGE; the value is quoted with the locale's quotes, `quote()`),
- 2³⁰ and above: `…: Value too large for defined data type` (EOVERFLOW),
- not a number after optional space/`+`: `fmt: invalid width: ‘x’` with no errno text.

The value error is a run-time `ErrRecord`, not a `UsageError`: GNU reports it *after* the
option loop has finished (the loop only records the strings; `fmt.c:378-395`), so a later
`-w` overwrites an earlier bad one and getopt errors (`-Q`) still win. `OPTIONS_IN_ORDER`
is set because the reference's loop ends at the first `--help`/`--version` *and* at these
value errors alike.

`-g` without `-w` resolves the width to `goal + 10` (`fmt.c:405`); `-g` alone is therefore
`max_width = N + 10` measured (`fmt -g 20` reflows at 30), and `-g 76` with the default
width of 75 is refused naming the goal.

## The obsolete `-WIDTH`

`-30` is `-w 30` only while it is the first option; after anything else it is
`fmt: invalid option -- 1; -WIDTH is recognized only when it is the first\noption; use -w
N instead` plus the Try line, exit 1 (measured; golden `fmt-width-not-first`, ported
`test_fmt_positional_width_not_first`). The ten digit shorts are declared valueless hidden
flags with no `require_equals` and no `INLINE_SHORT_VALUES`, so the core's glibc-style walk
breaks the cluster at the first digit exactly as `getopt` does with fold's optstring.

## `-` is stdin, and the operand messages

`fmt.c:452-465` treats `-` and the absence of operands as stdin. An operand that cannot be
opened is `fmt: cannot open %s for reading: %s` with `quoteaf` — shell-escape-always, so
ASCII `'…'` in every locale (golden `fmt-missing`). A directory passes `fopen` and fails on
the first read, which GNU reports as a bare `fmt: read error` with no name and no errno
text (`fmt.c:493-498`; golden `fmt-dir`). Open failures are skipped and the other operands
still format; the exit status is 1 if any operand failed.

## Cancellation

The C transcription's only yield points are the writes: `PortSink::bytes`/`line` return
`false` when `ctx.cancelled()`, `format()` comes back `Stopped`, and `run()` maps that to
`Status::cancelled()` (exit 130) — checked between operands as well (`run.rs`). The
pipeline golden `fmt-cancel` pins it (`yes | fmt | cat`, SIGINT after 300 ms).

## Bounded memory

One input chunk at a time (`ByteSource` over `Input::chunks()`, 128 KiB pieces), an output
buffer of `OUT_CAP = 8192` bytes, and the paragraph buffer itself bounded by GNU's own
`MAXWORDS`/`MAXCHARS` chunking — a paragraph can never hold more than 5000 characters plus
one over-long word, which is emitted as it is read. `max_rss_growth_mib` on the pipeline
corpus rows pins the ceiling.

## Speed: runs, not per-byte calls (G10 round 1)

CI's deep stage measured the engine at x1.34–x1.52 of GNU's wall time on the 100 MiB
corpus (limit x1.5; `-s` failed at x1.52). Profiling in-process split the time three ways:
the word scan (`getc` per byte), the paragraph DP (left alone — it is the cost model), and
the output (one `Sink` call per line). The fix keeps every emitted byte identical and only
batches the paths:

- `ByteSource::take_nonspace` copies whole non-blank runs into the paragraph buffer, across
  chunk boundaries; `get_line`'s `wptr == MAX_CHARS` flush check becomes the copy bound, so
  a flush point is never passed and the chunking behaviour is unchanged.
- The output buffer is a raw byte run: `put_word`/`put_space`/`put_prefix` copy in bulk and
  the buffer drains at `OUT_CAP` instead of a line ending calling the sink. `Sink::line`
  went away with the per-line emit; `Sink::bytes` is the only method.
- `getc`'s hot path checks only `pos`/`buf`; the sticky read-error check moved into
  `refill`. `c_isspace` is a 256-entry table.

Measured after (local `--only G10`, same host as the failed round): x1.08–x1.11 on all
four rows, RSS unchanged under its limit. gnu-diff stayed 576/576 identical — the bytes on
the wire never changed, only how they are produced.

## Text and rows agree

The rows the text schema reports (`line`, `lineno`) are the output lines; `GVNIX_TEST_FORCE_ROWS
= 1` re-runs the whole text and pipeline suites through the rows path and they agree.

## Known differences from GNU

None. `cargo xtask gnu-diff fmt`: 576 cases, 576 identical (widths 20/40/60/75/100 ×
no flag, `-u`, `-s`, `-c`, `-t`, `-p '// '`, `-p '# '`, `-p '> '`, the `-WIDTH` form, and
the width edges 0 and 2500, over the eight corpus inputs, each as stdin and as a FILE
operand). The card's prose corpora (`docs/*.md`, `tests/fixtures/fmt/`) could not be rows
of the matrix — `xtask/src/diff.rs`'s schema has no such section and `xtask/` is out of
scope this round — so the prose coverage rides on the golden text/edge suites and the
`random-1mib` input, which is prose-like lines.

## Deliberate deviations (approved by Claude)

None.

## Contract requests

None.