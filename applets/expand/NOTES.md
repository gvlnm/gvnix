# `expand` — worker notes

Behaviour reference: **GNU coreutils 9.4**. The C cited below is `src/expand.c` and
`src/expand-common.c` of the upstream `coreutils-9.4.tar.xz`, read against that tarball on
2026-12-04 (the worktree keeps no copy of it, and the reference image installs only the Ubuntu
binary package `coreutils=9.4-3ubuntu6.3`, `tests/gnu-ref/Dockerfile`); every *behaviour* claim
was measured in the pinned container `gvnix-gnu-ref:02f2fcaa4b95` with `cargo xtask gnu-run`,
`gnu-diff` or `golden --record-from-gnu`. Implementation
base: `vendor/uutils-coreutils/src/uu/expand/` at `dc1efd89948a`, whose port and the places it
had to be re-pointed at GNU are in [UPSTREAM.md](UPSTREAM.md).

## Where the behaviour comes from

`expand` is byte-wise. The column is a `uintmax_t` (`expand.c:115`) and counts **bytes**, tab
stops are compared to that column (`get_next_tab_column`, `expand-common.c:274-307`), and nothing
about the line's encoding enters the decision — that is what the
reference's `next_file`/`expand` loop does and what every case here is pinned against.
uutils 0.12 instead decodes the line when it is valid UTF-8 and advances by display width,
which shifts every later tab of the line; `-U`/`--no-utf8` exists there to get the byte
behaviour back. GNU has no such option (its optstring is `"it:0::1::2::…9::"`), the card puts
`-U` out of scope (§3), and this applet therefore refuses it as an unknown option and keeps
the byte rule everywhere. `src/upstream/expand.rs` has no `convert_col`/`convert_byte` split
at all, so there is no dead branch left from that difference.

Three shapes of the reference are load-bearing here and easy to get subtly wrong:

- **One list for the whole invocation.** `parse_tab_stops` appends to a global list, so `-t`
  occurrences add (`-t 4 -t 8` indents to 4 and then to 8) rather than override, while
  `/N` and `+N` are plain assignments (last wins, with a complaint if one was already set,
  `expand-common.c:91-123`) and the ascending check compares the whole list built so far
  (`validate_tab_stops`, `expand-common.c:232-248`). `args::parse` replays the raw arguments in argv order to reproduce that
  (`upstream::expand::option_events`), which is also where `--help`/`--version` get their
  position.
- **The column, the tab-stop index and the `-i` state are per-run, not per-file.** GNU's
  `expand()` calls `next_file(fp)` from inside its line loop, so an operand that ends without
  a newline leaves its column and its "have we seen a non-blank yet" state to the next
  operand. That is why `run` builds **one** `Expander` for the whole stage
  (goldens `expand-two-files`, `expand-file-without-final-newline`,
  `expand-file-without-final-newline-initial`, `expand-backspace-between-operands`), and why
  the `\b` rule — backspace moves the column back, clamped at 0, and never emits anything —
  lives in the expander rather than in a per-line pass.
- **A line with no newline is still a line, and the next operand continues it.** The byte loop
  is `while ((c = getc (fp)) < 0 && (fp = next_file (fp)))` (`expand.c:125`) inside a
  `do … while (c != '\n')`, and `column`, `tab_index` and `convert` are re-initialised only at the
  top of the enclosing `while (true)`, i.e. once per newline and never per file
  (`expand.c:102-118`). So `expand a.txt b.txt` with `a.txt` = `ab` and `b.txt` = `\tx\n` fills
  the tab to column **8** of the joined line, not to a column of the second file
  (`expand-file-without-final-newline`), and with `-i` the non-blank `x` has already switched
  conversion off, so the second file's tab is copied verbatim
  (`expand-file-without-final-newline-initial`). On a single unterminated stream,
  `printf 'a\tb' | expand -i` gives `a       b`: that tab *is* expanded, because it is still the
  first character of the line (`convert` starts true for every line, `expand.c:108`), and
  `convert &= convert_entire_line || !! isblank (c);` (`expand.c:165`) is what turns it off behind
  a non-blank.

## Fields

`Schema::text()`, as the card's §4 says: the `line` / `lineno` text fields, no applet-specific
field. `lineno` counts **output** lines, which for `expand` is one per input line — including
an unterminated last line, which is a line of output too. Where the text and the rows path
meet that line is pinned by the structured golden `expand-jsonl-unterminated-tail`, the
pipeline goldens `expand-last-stage-no-newline` and `expand-pipe-one-long-line`, and the text
goldens `expand-no-trailing-newline` and `expand-tab-last-byte-no-newline`.

One wart, shared with `rev` and `fold` and pinned by `expand-jsonl-unterminated-tail`: when the
last line has no newline, `run` writes it with `Output::bytes` (04 §9 — we must not invent a
newline), while terminated lines go out with `Output::line_with`, which is what builds a
`{line, lineno}` row. A rows consumer therefore receives the tail as a *byte* stream and lowers
it with its own counter, which starts at 1: `--emit jsonl` on a three-line file whose last line
is unterminated numbers its rows `1, 2, 1`. `cat` and `nl`, which write every byte through
`Output::bytes` and never build rows themselves, number the same file `1, 2, 3, 4`. Open
question 3 below asks Claude which of the two the API intends.

## Bounded memory

The card says one line at a time. What that costs here, measured with `/usr/bin/time` on the
release binary the gates build (`target/x86_64-unknown-linux-gnu/release/gvnix-dev`), whole
pipeline, peak RSS in KiB, `{corpus:long-line-64mib}` = one 67 108 864-byte line, `{corpus:1g-lines}`
= 31 969 578 short tab-rich lines (the line count is `wc -l` on `target/ubox-corpus/1g-lines`,
re-checked 2026-12-04), `rows` = the same command under `GVNIX_TEST_FORCE_ROWS=1`. The KiB figures
are the previous worker's measurements on this tip (the uncommitted NOTES.md that job 174 found
in the worktree, dated 2026-12-03), kept as the context for the ceilings; the
three shapes below are what G7 actually enforces, and this job did not re-take the table:

| pipeline | text | rows |
|---|---|---|
| `cat {corpus:long-line-64mib} \| cat` (the floor of the shape) | 3 328 | 3 584 |
| `cat {corpus:long-line-64mib} \| expand` | 5 376 | 70 912 |
| `cat {corpus:long-line-64mib} \| expand \| cat` | 5 632 | 71 168 |
| `cat {corpus:long-line-64mib} \| rev \| cat` (another one-line transform) | 71 168 | 70 912 |
| `cat {corpus:long-line-64mib} \| nl \| cat` (a transform that owns its rows) | 136 704 | 137 216 |
| `cat {corpus:1g-lines} \| expand \| cat` | 5 632 | 5 632 |
| `printf 'a\tb\n' \| expand -t 1000000 \| cat \| wc -c` | 5 632 | 6 656 |
| `printf 'a\tb\n' \| expand -t 1234567890 \| cat` | 5 632 | 1 211 136 |

Two things follow. **Nothing accumulates across lines**: a GiB of tab-rich text is 5.5 MiB on
either path. And **one line, or one tab's fill, is bounded only by itself**:

- A line too big to hold at once is streamed by the text path — `Sink::part` gets the head of
  the line at `Expander::PART_LIMIT` rather than the whole line — which is the 5.4 MiB vs 69 MiB
  in rows mode above. The rows path cannot stream: a row **is** a whole line, and
  `RowBatch::push_text` takes `&str`, so a 64 MiB row exists in memory before we see it. `rev`
  pays the same 69 MiB and `nl` 134 MiB (it copies each line into an owned row), so this is
  gvnix's row model, not an expand buffer.
- The fill behind one tab is `putchar`'d one space at a time in the reference (`expand.c:145-147`,
  and `expand.c:171` for the bytes themselves), so GNU's own peak stays at 1.5–1.8 MiB on the
  G10 shapes (the previous worker's `cargo xtask bench expand`: GNU 1536/1792/1792 KiB against our 6144 KiB
  on all three). We match that on the text path, and pay the row on the rows path: `-t 1234567890`
  asks for 1.23 × 10⁹ spaces, which is a 1.2 GiB *row*.

`tests/golden/pipeline.yaml` therefore pins three shapes rather than one, because G7 runs every
case on both paths and one ceiling cannot describe both:

| id | what it must catch | ceiling |
|---|---|---|
| `expand-bounded-mem` | anything that accumulates across lines (`cat {corpus:1g-lines} \| expand \| cat`) | 64 MiB, both paths |
| `expand-bounded-mem-one-line` | the rows-path floor of holding a line as a row, and a text path that stops streaming a partial line | 96 MiB, both paths |
| `expand-bounded-mem-far-stop` | building an expansion in memory before flushing it (`expand -t 1000000 \| cat \| wc -c`) | 64 MiB, both paths |

G7 runs each of the three twice, on the release binary above, so the ceilings are checked
against both shapes: 64 MiB leaves ~59 MiB of headroom over the 5 632 KiB the GiB case measures,
and 96 MiB leaves ~22 MiB over the 73 984 KiB rows peak that `expand-bounded-mem-one-line`'s own
comment records — a regression of that order on either path fails.

G10 is CI's deep stage (05 §CI stages) and job 174 was told not to run it, so the numbers here
are the previous worker's local run on this tip (NOTES.md as job 174 found it), kept for the
record and re-measured by that deep stage:
`expand-1` (100 × `{corpus:random-1mib}`, the card's `{corpus:random-1mib}x100`) wall ×1.00 /
RSS 6 144 KiB vs GNU 1 536 KiB, `expand-2` (eight-stop list) ×1.01 / 6 144 vs 1 792, `expand-3`
(`-i`) ×1.24 / 6 144 vs 1 792 — inside the 1.5× wall and 2×+8 MiB RSS limits. `benches/bench.yaml`
spells the card's `x100` out as the same corpus file a hundred times, because the runner has no
repeat syntax.

## In-loop and post-loop checks (api-0.80, `OPTIONS_IN_ORDER`)

`expand.c` refuses a tab list **inside** its option loop — `case 't':` and the ten digit cases
hand `optarg` to `parse_tab_stops`, which prints each complaint with `error (0, 0, …)` and then
`exit (EXIT_FAILURE)`s itself (`expand-common.c:225-226`) — and makes its other tab checks only
**after** the loop (`finalize_tab_stops` and `validate_tab_stops`, called from `expand.c:226`,
before `set_file_list` and before `return exit_status`). So:

| argv | reference | `parse` |
|---|---|---|
| `-t x -Q` | `expand: tab size contains invalid character(s): ‘x’`, exit 1, no `Try` line | `UsageError::fatal(msg, 1)` on the cut (`ctx.options_cut`) — the whole message list, in order, through `UsageError::chain` (`chain` is called through an `if let`, never `unwrap`/`expect`: 04 §7 no panics, and `applets/nl/src/args.rs::chain_with` is the model) |
| `-t 0 -Q` | `expand: invalid option -- 'Q'` + `Try` line — the loop survives `-t 0`, so getopt's error is the only one | `Ok` on the cut: `validate()` is a post-loop check and must not answer for arguments behind the fault (golden `expand-order-getopt-wins`) |
| `-t 5 nope -Q` | `invalid option -- 'Q'` only; `nope` is never opened | the list before the cut is still recorded, only `validate()` is skipped (golden `expand-order-post-loop-operand`) |
| `-5x -Q` | `tab size contains invalid character(s): ‘x’` | same fatal path; the obsolete form is a tab list, not an option error |
| `-t 5/6/7 --bogus` | `‘/6/7’` and `‘/7’`, exit 1, and **no** `unrecognized option` line and no `Try` line: `parse_tab_stops` reaches `exit (EXIT_FAILURE)` inside `case 't':`, so getopt never looks at `--bogus` (measured 2026-12-03) | the two messages, chained through `UsageError::chain`, `Try` suppressed — golden `expand-order-slash-list-then-unknown-long`, recorded from the reference; the single-message shape is `expand-order-bad-list-then-unknown-long`; `tab_values_reach_the_user_in_gnus_order` in `src/lib.rs` runs the same argvs through the registry |
| `-t x` (nothing cut) | its message, exit 1, no `Try` line | carried in `ExpandArgs::tab_error` and printed by `run` as error records, which is what keeps the no-`Try` shape a `UsageError` cannot have |

`-h` and `-V` are **not** declared (GNU's expand has only the long `--help`/`--version`), so
clap's automatic shorts are disabled and `-h`/`-V`/`-U` all come back as glibc's
`invalid option -- 'h'` with the `Try` line (unit test `options_gnu_does_not_have_are_refused`).

## Known differences from GNU

What a run does differently, as opposed to the approved deviations below. Every one is either the
linkage contract answering where GNU's C has no choice, or the same bytes by another mechanism.

- **A downstream that stops reading is not our error.** `Step::Stop` from the sink ends the stage
  with `io.status()` (`src/run.rs`), which the API reports as 141 for the process's own stdout
  ("as SIGPIPE would", `crates/gvnix-applet-api/src/output.rs:37`) and as *no* error inside a gvnix
  pipeline (04 §9). GNU's `expand` cannot choose: it dies of the signal. The timed golden
  `expand-early-close` (`seq 1 1000000 | expand | head -n 1`) pins that we stop instead of
  spinning on a write that will never be read; the shell reports `head`'s status either way.
- **A separator between stop numbers is an ASCII blank or a comma.** GNU's `parse_tab_stops`
  skips `isblank`, which follows the locale; `parse_list` matches `b' '` and `b'\t'`. In the
  locales the harness runs (the container's, and the host's) the two sets agree, which is what
  the gnu-diff row `["-t", "2 5"]` and golden `expand-blank-separated-list` measure; a difference
  would need a locale whose `isblank` accepts a multi-byte space.
- **A tab list that makes the reference loop forever does not loop here.** `-5//999…9-` — a digit
  in the obsolete `-N` form, then two `/` specifiers, then a digit run long enough to overflow
  `uintmax_t` — makes `parse_tab_stops` resume at `num_start + len` (`expand-common.c:203`) *behind*
  the byte it is reading, because `/` reports and goes on without clearing `have_tabval`, so
  `num_start` still points at the `5` the scan passed and `len` is 1. GNU 9.4 re-reads the same span
  for ever: `cargo xtask gnu-run expand -- -5//9999999999999999999999999-` prints the same three
  messages until the 10 s wall kills it, with no exit status. CI's G9 found it from the other side
  (`fuzz_args` timeout artifact
  `fuzz/artifacts/fuzz_args/timeout-2b489270ab532deaa9d34d937fc5cc79b2bde97a`, deep stage
  2026-12-04). This port resumes forward and reports each overflowing run once, so the argument
  ends with the four diagnostics GNU's own first pass printed and exit 1:
  `‘//99…-’`, `‘/99…-’`, `tab stop is too large ‘5’`, `tab size contains invalid character(s):
  ‘-’`. Nothing can be recorded from the reference here, so the golden
  `expand-obsolete-digit-two-specifiers-huge-run` is hand-written (`skip_gnu`, edge suite) and the
  same four messages are pinned at unit level, where the fast gate sees them.
- **A tab-list argument that is not valid UTF-8 is quoted lossily.** `quoted()` in
  `src/upstream/expand.rs` puts the offending substring through `String::from_utf8_lossy` before
  `quote_arg`, where GNU's `quote()` escapes raw bytes. xtask refuses non-UTF-8 argv outright
  (`xtask/src/main.rs`, "xtask cases are UTF-8 text"), so no golden can hold the case; operand
  names with the same problem are pinned by the ported `test_expand_non_utf8_paths`.
- **`input line is too long` is unreachable here.** GNU prints it from `expand.c:143`; no input
  this harness can build gets a column that wide, so our copy of the branch is defended by the
  two unit tests on a hand-written `TabStops` rather than by a recorded run (see "Unreproducible
  branches"). For every input that *can* be recorded, our output is GNU's: 688 gnu-diff cases and
  155 of the 156 goldens (the exception is the hand-written one above, whose reference does not
  finish).
- **The fill of an absurd stop is written in pieces.** GNU `putchar`s it a byte at a time
  (`expand.c:145-147`); `Expander::spaces` emits `PART_LIMIT` (1 MiB) pieces through the sink, so
  a `-t 1000000000` line stays inside G7's 64 MiB (`expand-bounded-mem-far-stop`). Same bytes —
  see the `-t 4294967296` measurement above — different number of writes.

## Deliberate deviations (approved by Claude)

1. **`--help` and `--version` text** are gvnix's own (08 §2), like every other applet; the
   option *rows* follow GNU's, the tab-list grammar is spelled out below them, and G11 checks
   that every in-scope option — including the obsolete `-4` spelling — appears.
   `expand --version` says `expand (gvnix 0.1.0)`, not GNU's package line; the version is
   checked against `Cargo.toml` and `CHANGELOG.md` by G11.
2. **A tab list is split on commas *and* blanks** (`parse_tab_stops` skips `isblank`), which
   makes `expand -t 5 3` ambiguous: the reference reads the list `5` and then takes `3` as an
   **operand** — it prints `expand: 3: No such file or directory` — and so do we: the unit test
   `the_checks_after_the_loop_are_the_references_too` in `src/args.rs` asserts the list is `5`,
   that `3` is an operand and that no tab message is produced. `expand -t "5 3"` is the two-stop
   list on both sides (golden `expand-blank-separated-list`, gnu-diff row `["-t", "2 5"]`).
3. **A repeated `-t` appends** instead of overriding, which is where this applet departs from
   uutils' `args_override_self(true)` in `uu_app()` (see "Where the behaviour comes from").
   clap's own override is disabled and the append happens on the raw arguments.
4. **Columns count bytes**, never display width (§ above). The three uutils tests that encode
   its UTF-8 rule are ported with GNU's assertions instead — `test_wide_multibyte_char_width`,
   `test_tabs_with_invalid_chars`, `test_tabs_with_too_large_size` — and `UPSTREAM.md` says
   what each one asserts now.
5. **An empty tab list is not an error**: `-t ""`, `--tabs=` and `-t ","` leave the default of
   8, as they do in the reference (unit test in `the_checks_after_the_loop_are_the_references_too`,
   goldens `expand-empty-list`, `expand-comma-only-list`, `expand-blank-only-list`,
   `expand-err-tabs-empty-equals`). The obsolete form has no empty value to test: a bare `-`
   is standard input (`expand-operand-named-dash`), not a list.

## Unreproducible branches

`expand.c`'s `error (EXIT_FAILURE, 0, "input line is too long")` is reached only when a column
passes `UINTMAX_MAX`, or when `get_next_tab_column`'s `+N` arithmetic wraps so that a tab stop
lands *before* the current column. No input the harness can hold reaches either — the column has
to be ~2⁶⁴ wide first, i.e. 2⁶⁴ bytes of one line — so `Step::TooLong` (and `run.rs::too_long`)
cannot be pinned by a golden. It is pinned at unit level, by a `TabStops` written by hand rather
than parsed: `a_stop_behind_the_column_is_input_line_is_too_long` and
`a_column_past_the_counter_is_input_line_is_too_long` in `src/upstream/expand.rs`. The path is
defensive but not dead code — the alternative is a wrapping column and wrong output.

The nearest argument, `-t 18446744073709551615` (`UINTMAX_MAX`, which is *accepted*: only a number
that overflows `uintmax_t` as it accumulates is `tab stop is too large`), does not reach it
either: it chases the first tab
towards column 2⁶⁴−1 and the reference `putchar`s spaces until the run limit kills it (1.9 GB in
the 10 s `cargo xtask gnu-run` allows, 2026-12-03). That is why no golden names it; the note in
`tests/golden/errors.yaml` above `expand-err-stdout-full` records the measurement, and
`expand-tab-stop-too-large`, `expand-tab-stop-too-large-then-invalid` and
`expand-too-large-in-a-list` pin the refusal that a *larger* value gets.

## Errors, exit codes, ports, actions

- Missing/unreadable operand: `expand: <name>: <strerror>`, continue with the next operand,
  exit 1 (GNU's `next_file` loop sets `exit_status` and keeps going) — goldens
  `expand-err-missing-file`, `expand-err-two-missing-files`, `expand-err-missing-then-ok` (the
  operands behind the failure are still written), `expand-err-permission` and
  `expand-err-permission-and-missing` (an unreadable file), `expand-err-dev-null`.
- A directory name is opened and read, so the reference's *read* error is what appears
  (`Is a directory`), with the name **quoted** because `next_file` reports both a failed open and
  a failed close-with-error through `quotef` (`expand-common.c:366` and `:346`) — goldens
  `expand-operand-is-a-directory` and `expand-operand-is-a-directory-needs-quoting`;
  `expand-err-stdout-full` covers the write side (`> /dev/full`) and is recorded from GNU.
- `-` is stdin (`next_file` special-cases it): goldens `expand-operand-named-dash`,
  `expand-operand-dash-twice` (the same stage input twice: the second read is at EOF),
  `expand-tab-value-is-a-flag` (`-t -4`, whose `-4` is a tab list, not an operand), and after
  `--` a name that looks like a flag is only a name
  (`expand-operand-named-dashdash-number`, `expand-operand-named-like-a-flag`).
- Our reader going away ends the stage with the reference's 0 (04 §9) — the pipeline golden
  `expand-early-close` (`seq 1 1000000 | expand | head -n 1`, which must stop rather than spin
  and is timed) and the unit test `a_stopped_writer_ends_the_feed`, where `Got::stop_at` makes
  the sink answer `Flow::Stop` in the middle of a feed.
- A cancelled run (`expand-cancel`: `cat /dev/zero | expand | cat`, cancelled after 300 ms)
  ends with 130, and a panic injected into the stage (`expand-panic-isolation`) takes the
  pipeline down with 70 — both are the core's behaviour, `run` only checks `ctx.cancelled()`
  between chunks and operands.
- `expand.read` (class `Read`, paths = operands) is the whole manifest; `explain` shows one
  stage, and `--dry-run` is auth-gated like every `Read` action.
- Two size rules exist and only one of them can fire here. A **number** is refused when it
  overflows `uintmax_t` as it is accumulated — `tab stop is too large ‘…’`, quoting just the
  digit run (`parse_tab_stops`, `expand-common.c:195-204`) — which is what `tab stop is too large
  ‘99999999999999999999’` pins (goldens `expand-tab-stop-too-large`,
  `expand-tab-stop-too-large-then-invalid`, `expand-too-large-in-a-list`). A **gap between two
  consecutive stops** wider than `SIZE_MAX` would be refused with `tabs are too far apart`
  (`add_tab_stop`, `expand-common.c:83-88`); on this 64-bit host `SIZE_MAX == UINTMAX_MAX`, so no
  pair of accepted numbers can trigger it and no golden can hold that message. Everything
  accepted is honoured literally, and the fill really is
  emitted: `cargo xtask gnu-run expand -- -t 4294967296` on `a\tb` measured **4 294 967 298
  bytes, exit 0, 25 s** through a pipe to `wc -c` in the container (2026-12-03), which is the
  reference's `putchar` loop (`expand.c:145-147`) and what our `Expander::spaces` does in
  `PART_LIMIT` pieces — `expand -t 4294967296,4` then correctly reports
  `tab sizes must be ascending`, so the value is stored, not truncated.

## Open questions for review

1. G7 holds one case to **one** RSS ceiling on **both** output paths, so a memory shape whose
   text-path and rows-path costs differ by a factor of thirteen has to be split. That is why
   `tests/golden/pipeline.yaml` carries three ids (`expand-bounded-mem`,
   `expand-bounded-mem-one-line`, `expand-bounded-mem-far-stop`) where `cat` and `tail` manage
   with one per path. The 96 MiB of `-one-line` is a **rows-path** cost with nothing applet-specific
   about it — the floor of holding a 64 MiB line as a row, which `rev` pays identically (measured
   above: 70 912 KiB) — and no `expand` change lowers it. A per-path ceiling field
   (`max_rss_growth_mib_rows_path`?) would let these three collapse into one case with 64 MiB on
   the text path and the row floor on the rows path; the field belongs to the harness, which qwen
   does not own.
2. The `-t N` fill is `N` spaces per tab with `N` from the command line, and on the rows path
   that fill is a row (1.2 GiB for `-t 1234567890`, measured above). GNU's RSS never grows for
   it — it `putchar`s the fill — so `bounded_memory: true` in `AppletMeta` is read here as "what
   the *input* can make us hold", which the text path honours and the rows path cannot by
   construction. If the card means something stronger, it needs saying: no ceiling in
   `applets/*/tests/golden` currently holds an applet to GNU's `putchar`-sized RSS on the rows
   path.
3. **Should the unterminated tail keep counting?** `expand`, `rev` and `fold` emit a line that
   had no terminator as bytes and a line that had one as a row, so the tail of a structured
   consumer's stream restarts at `lineno: 1` (`expand-jsonl-unterminated-tail`, and `--emit
   jsonl` on `applets/rev`'s own fixtures shows the same). Either `Output` should take the tail
   as a row of its own (`line_with(tail, b'')`-style, without inventing a byte), or every
   line-oriented applet should write its whole output as bytes and let the lowering number it,
   as `cat` and `nl` do. This applet follows `rev`; the fix belongs in
   `crates/gvnix-applet-api/src/output.rs:287-315` next to `input.rs:636-686`, which qwen does
   not own.
4. The tab-stop rules were pinned with 688 `gnu-diff` comparisons and the 156 cases of the five
   golden suites (44 text, 52 errors, 29 edge, 21 pipeline, 10 structured; G4 and G7 run the text
   and pipeline suites on both output paths, which is why their case counts are double), but the
   reference's `isblank` separator is locale-dependent (C locale: space and tab). CI runs the
   goldens in the container's C locale; a host run with a UTF-8 locale takes the same branch
   for these inputs, and no case here depends on the difference. Worth knowing before anyone
   adds a `--tabs='5<TAB>3'` case.
