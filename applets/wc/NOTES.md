# `wc` notes

What is worth knowing about this implementation, and where it is not GNU's machine code.
Scope is the spec card's (§2 in, §3: every GNU option of this command is in scope). The
reuse record is `UPSTREAM.md`, the API asks are `CONTRACT_REQUEST.md`. Every claim below was
measured against the pinned reference (`tests/gnu-ref/Dockerfile`: Ubuntu 24.04, coreutils
9.4-3ubuntu6.3, `LC_ALL=C.UTF-8`, `TZ=UTC`, `COLUMNS=80`) — either as a probe recorded here
or as a golden case recorded by `cargo xtask golden wc --record-from-gnu`.

## The counting rules are the reference's, and they are not "Unicode"

`wc -m`, `-w` and `-L` are locale functions in GNU: bytes are decoded by `mbrtowc`, a decoded
character counts for `-m`, adds `wcwidth()` to the line column, can start or end a word only
if `iswprint` says it is printable, and ends a word when `iswspace` — or, since coreutils
9.x, `iswnbspace` — says it is a separator. The pinned image fixes what those answer, so
`src/charclass.rs` reproduces that libc rather than a general Unicode property: glibc's
tables come from Unicode 12.1, Rust's `char` methods from a much newer Unicode, and the two
differ exactly on the unassigned, reserved and noncharacter code points that a corpus of
random bytes hits. The parts that are easy to get wrong, each with the case that pins it:

| Rule | The reference's behaviour | Where it is pinned |
|---|---|---|
| An undecodable byte is "a byte but not a character" | counts for `-c` and `-m`, adds nothing to `-L`, neither starts nor ends a word, and the scan continues **one byte** in (`wc.c`'s `p++`) | `wc-invalid-utf8`; the ported `test_invalid_byte_sequence_word_count` (upstream counts 3 words for `a \xff b`, the reference 2) |
| A `F5`–`F7` lead starts a four-byte character | `mbrtowc` in `C.UTF-8` accepts it; it is one character and is *not printable*, so it is inert for `-w` and `-L` | `wc-f5-lead` |
| The old **five- and six-byte** forms are still read | `F8` with a first continuation of at least `0x88`, `F9`–`FB`, `FC` with at least `0x84`, `FD` — so `\xf8\x88\x80\x80\x80` is U+200000 and `\xfd\xbf\xbf\xbf\xbf\xbf` is U+7FFFFFFF, one character each, above U+10FFFF and therefore in the same inert class as the row above. `F8 87 …` and `FC 83 …` would be overlong for their length and are rejected; a sequence cut short by the end of the input counts as bytes only. | `wc-old-5byte`, `wc-old-6byte`, `wc-old-overlong`, `wc-old-truncated`, `wc-old-in-word`; unit tests in `upstream/utf8.rs` and `count.rs` (a five- and a six-byte form split across chunks at **every** offset); 4307 byte-space cases in `tests/classcheck.sh` |
| A UTF-8-encoded surrogate is not a character | each of its three bytes is invalid, one at a time | `wc-surrogate` |
| A word has to contain a printable character | ASCII controls are not printable: `printf '\001\n' \| wc -w` → 0 | ported `test_ascii_control` (upstream expects 1); `wc-vc-separates` for `\034`/`\037` |
| The non-breaking spaces U+00A0, U+2007, U+202F (and U+2060 in this libc) are word separators — **unless** `POSIXLY_CORRECT` is set, when they are ordinary word characters | `printf 'a\302\240b\n' \| wc -w` → 2; with `POSIXLY_CORRECT` set, to anything *including the empty string*, → 1 | `wc-nbsp-separates`, `wc-posixly-nbsp`, `test_posixly_correct_whitespace`, `tests/classcheck.sh` |
| Something can be space to the locale and still not be printable, and then it is neither a separator nor a word character | U+2028 (LINE SEPARATOR) does not break a word and adds no column | `wc-unprintable-not-space` |
| `-L` is display columns, not characters | a tab advances the column to the next multiple of 8 (`printf '  \t  abc def\n' \| wc -L` → 17), a combining mark or format character adds 0, a CJK or emoji character adds 2 | `wc-L-tabs`, `wc-zero-width`, `wc-wide-chars` |
| Only `\n` is counted by `-l`; `\r` and `\f` end the *line column* | and a last line with no terminator counts for `-l` as well | `wc-cr-ends-a-line`, `wc-no-trailing-newline` |
| NUL is a byte, a character, no column, and not a separator | `printf 'a\0b\n' \| wc -w` → 1 | `wc-nul-bytes` |

`applets/wc/tests/classcheck.sh` checks all of it exhaustively instead of by example. It
writes one file per 256-code-point block with every code point of the block on one line, so a
wrong class changes that block's word count and its display width, and compares `wc -Lw`,
`wc -m`, `wc -lwmcL` block by block and for the whole corpus — as a file operand and through
a pipe, with and without `POSIXLY_CORRECT`, comparing exit statuses too. Then it sweeps the
`F5`..`FF` byte space directly (every lead × every first continuation × three tail lengths,
plus each one byte shorter and each with a stray continuation), because the old five- and
six-byte forms encode code points above U+10FFFF that no code-point sweep can reach. At this
tip: no differences — 4344 blocks / 1114112 code points, and 4307 old-form byte cases.


## The column width comes from `stat`, before anything is read

The alignment is not "wide enough for the numbers", it is wide enough for the *sizes of the
inputs*: GNU stats everything first (`get_input_fstatus`, then `compute_number_width`) and
only then reads anything. Consequences, all recorded as goldens:

- Two files totalling 12345 bytes print 5-wide columns whatever their counts are
  (`wc-width-from-sizes`, ported `test_file_bytes_dictate_width`).
- An input that is not a regular file — a pipe, `/dev/null`, a directory operand — sets the
  reference's 7-column minimum (`wc-stdin-width`, `wc-dev-null`, ported
  `test_stdin_all_counts`).
- Exactly one count of exactly one input: GNU does not stat at all and prints the number
  unpadded (`wc-l`, `wc-c`, ported `test_single_only_bytes`). This is one of the two
  `// gvnix:` changes in `upstream::wc::compute_number_width`; upstream's own copy returns its
  minimum width for standard input whatever the flags are.
- `--total=only` never pads (`wc-total-only`).
- A name from `--files0-from` is stat'ed for the width too, and a zero-length name
  contributes nothing, because `stat("")` fails and a failed status is not regular
  (`wc-files0-from`, `wc-files0-from-zero-name`).
- A dangling symlink contributes nothing either, and produces one message, not two
  (`wc-err-operand-is-a-dangling-symlink`).

The `--files0-from` list decides its own case, and the reference's rule is a *size*: it
reads the list whole, and can therefore stat every name and pad the columns, only up to
10 MiB. Measured at the byte — a list of 10,485,756 bytes pads
(`         1         1     12001 f.txt`) and one of 10,485,762 bytes does not
(`1 1 12001 f.txt`) — and both sides of that line agree with us, which is why
`run.rs`'s `FILES0_PRELOAD_MAX` is `10 * 1024 * 1024` and the comparison is `<=`. Above the
limit the names are read one at a time (which is also what keeps memory bounded) and the
columns are unpadded, exactly as the reference does there.

Because the width must be known before the first row, `run.rs` builds the whole input list
first — operands, or the names in the `--files0-from` list — and stats it; only then does it
read. That is the reference's order, and it is also what makes the *streaming* case of
`--files0-from=-` interesting: the list is read lazily when it comes from a stream, and each
name is stat'ed as it arrives, so the width can only be as good as what is known then.
Measured against the reference and golden: `wc-files0-from-stdin`.

## Streaming: bounded memory, and a flush per input

- Bytes arrive as stage chunks and go into fixed counters. Nothing is buffered: 3M lines
  through all five counters stay at a constant peak (`wc-bounded-mem`, and the numbers
  under "Performance and memory").
- After each input's row is written, `run.rs` flushes the output. That is not cosmetic —
  with default buffering nothing reaches the reader until the end, which is visible to a
  human and breaks the reference's own behaviour: `wc --files0-from=-` over a FIFO answers
  each name as it arrives (measured with a FIFO in the reference, and by the ported
  `test_files0_progressive_stream`).
- Early close: `Flow::Stop` from `Output` ends the run without an error record, which is the
  reference's `SIGPIPE` behaviour in a pipeline (`wc-early-close`).
- A second `-` operand re-reads the stage input when it is seekable (the core gives back
  what it read ahead, 04 §5) and continues from where the first stopped when it is a pipe —
  the same difference GNU has between a file and a pipe (`wc-dash-operand`,
  `wc-stdin-explicit-dash-two`).

## The option loop: `args.rs` replays argv, it does not read `ArgMatches`

The core runs `command()` before `parse()` (04 §2), so clap sees the argv first and decides
the shapes. `args::scan` then walks the same argv in glibc's order, because GNU's messages,
its ordering, and its exit status are not clap's. Not one of the rows below is what clap
does; each is a golden case:

| Input | The reference | Why it is in the replay |
|---|---|---|
| `wc --help -c x` / `wc -c x --help` | help, exit 0 / error, exit 1 | `--help` acts *where it appears in the loop* (`wc-err-total-before-help`) |
| `wc --total a.txt` | `option '--total' requires an argument` | glibc's wording; clap's would name the option its own way and add the `Try` line (`wc-err-total-needs-value`) |
| `wc --total=` | `option '--total' requires an argument, but is not associated with one` | gnulib `argmatch` (`wc-err-total-empty-value` also pins `--total=''`, which is an ambiguous empty prefix) |
| `wc --total=z` | `invalid argument ‘z’ for ‘--total’` + the four values listed in the option's own order, and **no** `Try 'wc --help'` line | a value refused *inside* the loop is not a usage error; it is carried as an error record (`wc-err-total-invalid`) |
| `wc --t a.txt` | `--t` stands for `--total` and takes the next word | the pinned 9.4 has **no** `--trim-led`, so the abbreviation is unambiguous; the candidate list glibc would print for a real ambiguity is in `long_options` order, which is why the options are declared in that order (`wc-err-total-ambiguous`, `wc-err-trim-led-is-not-in-9.4`) |
| `wc -h`, `wc -v`, `wc -lx` | `invalid option -- 'h'`, `… 'v'`, `… 'x'` | GNU's optstring has no `h`/`v` and help/version are long-only (`wc-err-h-is-not-help`, `wc-err-v-is-not-version`, `wc-err-invalid-short-in-cluster`) |
| `wc a.txt -l` | counts **with** `-l` | getopt permutes: a flag after an operand is still a flag (`wc-option-after-operand`) |
| `wc --files0-from=l a.txt` | `extra operand 'a.txt'` | `wc.c` makes the two mutually exclusive and names the first extra operand (`wc-err-operands-with-files0`) |
| repeated options (`wc -ll -l`, `wc --total=always --total=never`) | the last one wins | `args_override_self(true)`; clap's default error ("cannot be used multiple times") is not glibc's (ported `test_args_override`) |
| `wc --print0`, `wc --trim-led` | `unrecognized option` | version pin: both are coreutils 9.5+, the pinned 9.4 has neither (`wc-err-print0-is-not-in-9.4`, `wc-err-trim-led-is-not-in-9.4`) |
| `wc --debug -l f` | counts, and says `wc: using avx2 hardware support` on stderr | `--debug` is in 9.4's `long_options` though not in its `--help`; see "`--debug`, and the flags 9.4 does not have" |

`command()` stays the source of the help text (G11: every in-scope option with its short and
long form) and of the shape checks, so `--bytes=` with no value is clap's error, which is
glibc's wording for the long form; the short form's missing value comes from the replay.

## Soft errors, quoting, and the order of things

- A bad operand does not stop the run: `wc missing.txt ok.txt` prints the row for `ok.txt`,
  the total, and exits 1 (`wc-err-then-counted-input`, `wc-err-all-operands-bad`).
- A directory operand is both an error (`Is a directory`) and a row of zeros, because
  `wc.c`'s read loop sets the failure flag and prints what it has; the error comes *first*
  even when both streams are merged (`wc-err-directory-operand`, and the ported
  `test_read_error_order_with_stderr_to_stdout`, whose upstream expectation is the reverse).
- Quoting differs by destination. A name in the *count column* is quoted shell-meta style: a
  tab and a non-UTF-8 byte are left as they are, and only a newline forces
  `'some-dir1/1'$'\300\n''.txt'`. The same name in a *diagnostic* is fully escaped, with
  `$'\t'`. Two styles, one program (`text.rs`; `wc-name-needs-quotes`,
  `wc-err-files0-name-needs-quotes`, ported `test_non_unicode_names`,
  `test_gnu_compatible_quotation`, `test_files0_errors_quoting`).
- Names from a stream are one name, not a list: a `--files0-from=-` stream that happens to
  contain no NUL is one name, quoted as one (`wc-err-files0-name-needs-quotes`).
- Exit status: 1 for any input or read error, 2 for a usage error (`wc-err-usage`).
- `<prog>` is the core's prefix for a diagnostic; the applet writes error *records*
  (`wc-err-missing-file` and the rest).

## Actions, authorization, and the plan (G8/G6)

- `wc.read` is the only action, and its resources are the operand paths (a `-` is the stage
  input, not a path) **plus** the `--files0-from` list path. The names inside that list are
  not known at plan time, so they are not resources; they are opened at run time through the
  authorized filesystem, which is why `wc-auth-denied` denies everything and gets no rows
  (`wc-actions-1`, `wc-actions-files0`, `wc-actions-stdin-only`).
- `describe()` publishes `coreutils.wc@1` with the §4.1 mask — `file`, `is_total` and the
  counts the flags select — narrowed by §4.3's projection when a caller asks for one
  (`wc-describe`, `wc-describe-counts`, `wc-unknown-field`, `wc-jsonl`, and the
  `wc-sql-select-*` cases; the next section is the whole story). With no projection it is the
  mask M2 published, field for field, and `run()` emits those rows.
- Lowering is §4.2's: `PlanFragment::aggregate_count()` for the one argument vector that *is*
  a count of the stage input, `opaque()` for every other (`CONTRACT_REQUEST.md` §1). G6 runs
  the `--sql` cases at this tip; `--emit` and routing are still `SKIP (core not ready)`
  (M4), and `wc-jsonl`/`wc-select`/`wc-route`/`wc-structured-input` are written for them.

## M3: the plan fragment, and the projection that reaches `run()`

Two lines of the spec card (§4.2, §4.3) that M2 could only describe in a comment. Both are
implemented; what is worth recording is what each one does *not* do.

**§4.2: the lowering is a description, not a switch.** `plan.rs::lowering` returns
`aggregate_count()` when lines is the only count selected, the stage input is the only input
(no operand, no `--files0-from`), no total row is added (`--total=always`/`only` add one
whatever was read), and `ctx.input_rows` says the edge carries rows. Everything else is
`opaque()`, and the test table covers each of those four conditions both ways. No output
depends on the answer, and api-0.25 is why that is a rule rather than luck:
`reads_fields()` is false for an aggregate with no group and no arguments
(`crates/gvnix-plan/src/fragment.rs:117-131`), so the runner does not put rows on this
stage's edge for it — it probes `describe` with `input_rows = true` and keeps text unless the
lowering reads fields (`crates/gvnix-runner/src/exec.rs:259-269`). So `seq 3 | wc -l` counts
3 lines of text and `ls -R d | wc -l` counts the directory headers and the blank lines,
which is GNU's answer and the reason the spec card's "structured upstream" condition must not
be read as "read its rows". A consequence to know before it is called a bug: in today's
runner the branch is reachable only from a caller that asks for the description with rows
handed over — a real pipeline re-describes the stage with `input_rows = false` after that
probe, and gets `opaque`. Nothing in the applet depends on which it gets.

**§4.3: three masks, and which decides what.**

| The mask | Where it comes from | What it decides |
|---|---|---|
| the flags' (`a.show`) | the arguments (§4.1) | the columns of our text and their width (`number_width`, `text::WcText`) |
| the published mask | `describe()`: `file`/`is_total` plus the flags' counts that are in `req.fields` | the schema of the rows, and what `RowBuilder::set` accepts |
| the computed mask | `run()`: `schema::compute(&show, io.out().schema())` | which counters run, and which fields the row sets |

The first two coincide whenever our text is rendered: `Need::All` (no query, or a consumer
that reads text) and `Need::AllPlus` (a query that *keeps* the producer's schema — `WHERE`,
`ORDER BY`, `LIMIT`) both ask for the stage's own presence, so the intersection drops
nothing; that is why G4/G5/G7 are byte-identical and why `wc-sql-1`/`wc-sql-2` still print
padded columns with `total` after them. Only `Need::Fields` — a `SELECT`/`--select` list,
which the core renders itself — narrows anything.

What the narrowing buys is the *path*, not the arithmetic. A computed mask with none of
`words`, `chars`, `max_line_length` has `Show::decodes()` false, which is GNU's
`wc_lines`/`wc_bytes` loop instead of the multibyte one; a mask left with only `bytes` gets
the `skip_sized` size shortcut M2 gave `wc -c FILE` (GNU's `usable_st_size` + `lseek`),
because the condition is now "bytes is the only count *left*", not "`-c` is the only flag".
Both are asserted at the function level rather than timed:
`count::tests::a_mask_that_wants_no_count_of_the_bytes_never_runs_the_decoder` reads
`Counter::decoded()`, the number of bytes that reached the multibyte loop (0 for the
bytes/lines masks, the full length for any mask that wants a count of what the bytes mean);
`run::tests::a_projected_output_schema_narrows_the_counting_and_the_row` starts from a
projected schema on the output port and checks the counts, the row, and that an
unprojected port narrows nothing. Setting a field the mask dropped is a `debug_assert` in
`RowBuilder::set` (`crates/gvnix-applet-api/src/output.rs:518-529`), which is the failure the
mask-aware `emit` replaces — it shows up as an `internal error: field 2 of coreutils.wc@1 is
not present` and status 70, which is how the first version of this change was caught.

Two decisions in §4.3 are guesses about what the core wants, listed here for review rather
than presented as settled:

1. **`file` and `is_total` stay present whatever the projection asked for.** `SELECT lines`
   names one field; the row still carries which input it is and whether it is the total,
   because §4.1 puts both on every row and a count without them is not attributable. The
   core does not object — nothing checks an applet against the list it sent
   (`CONTRACT_REQUEST.md`, M3 outcome) — and the query drops both again on the way out.
2. **A count the flags did not select is not presented because a query asks for it.** The
   other reading of the card — `SELECT words` on `wc -l` makes `words` present and counted —
   contradicts §4.1 ("with a count flag, only the counts that flag asks for") and would make
   a text consumer see a column GNU never prints for those flags. The refusal is the core's,
   and its wording names the field, so it is pinned verbatim (`wc-sql-select-unselected`).

## Structured mode: which inputs a query makes `wc` open (api-0.28)

04 §2.2 (`docs/04-linkage-contract.md:153-155`) states this rule and names `wc` as its
example — `file`, before opening it — so what follows is the contract being implemented, not
a deviation awaiting approval. The three places where it left a choice to the applet are
listed as choices.

**What arrives.** `describe` declares `FilterSupport::Fields(&["file"])`. The core splits the
first `--sql` fragment's `WHERE` at top-level `AND` and keeps the terms whose every field is
an early one (`crates/gvnix-plan/src/early.rs:21-39` splits the `AND`s, `:45-60` keeps the
terms whose fields are all early), hands their text to `describe` as `req.filters`, compiles
them against the stage's own output schema, and gives them to `run()` through
`StageIo::early_filter()` (`crates/gvnix-runner/src/exec.rs:301-322`,
`crates/gvnix-applet-api/src/stage.rs:178-186`).
A term on `lines`, an `OR` reaching a late field, a term naming no field, and anything in a
later fragment are never pushed. `describe` answers the same with or without them —
`plan::tests::a_pushed_term_does_not_change_what_describe_answers` keeps that a rule.

**A rejected input is not opened, not read, not complained about.** `wc a.txt missing.txt
--sql "WHERE file = 'a.txt'"` prints `1 2 8 a.txt`, nothing on stderr, status 0; the same
operands without the query report `missing.txt` and exit 1 (`wc-err-missing-file`). That
belongs here and not under "Known differences from GNU": GNU has no `--sql`, so there is no
GNU answer to differ from — the row the skip removes is one the query stage after `wc` would
have dropped anyway, and the error it removes is an error about a file that is never opened
(the owner's decision of 2026-11-13, quoted at 04 §2.2, `docs/04-linkage-contract.md:153`).

**Where the value comes from.** The row is built with the same function `emit` uses
(`run.rs::file_value`): the name as given, `-` as the literal name it is in a list, NULL for
the input no operand named and for the total. If the two ever differed, `run()` would skip a
row the query would have kept — which is the one thing pushdown may never do.

**Three things are deliberately not skipped.**

1. `n_args`. The reference decides a total row by the number of arguments its iterator has
   *yielded*, not by the number it managed to open: `if (total_mode != total_never &&
   (total_mode != total_auto || 1 < argv_iter_n_args (ai)))` (`src/wc.c:992-993`), and
   `argv_iter_n_args` counts the items yielded (`lib/argv-iter.c:99-103`). So the name is
   counted before the filter is consulted, and `wc a.txt missing.txt --sql "WHERE file =
   'a.txt'"` still gets a `total` row written (the query then drops it, as it does today).
2. The width pass. `fstatus = get_input_fstatus (nfiles, files)` then
   `compute_number_width (nfiles, fstatus)` run before the read loop at all
   (`src/wc.c:914-917`), so the columns of a run are those of all its operands. 04 §2.2 says
   a skipped row need not be `stat`-ed; for `wc` that `stat` is not the work *behind* the
   skipped row, it is the width of every row that survives, and a query that keeps this schema
   is rendered by our own formatter (04 §2.2:158). Measured both ways: `strace -f -e
   trace=openat gvnix wc a.txt b.txt --sql "WHERE file = 'b.txt'" | grep -c 'a\.txt'` → 1
   before the change, 0 after, with stdout byte-identical (` 1  1  2 b.txt`).
3. The `-` refusal of a `--files0-from=-` list. That message is not an error about an open —
   the reference refuses such an entry without touching a file — so the test sits *below* it:
   skipping may remove work, never an answer (`wc-sql-file-filter-list-refusal-remains`).

**The total row is the limit, and it is decided once per run.** 04 §2.2's first rule
(`:154`) is about rows computed from other rows, which here is exactly the total. Before
skipping anything, `run()` asks the terms about the total's own early value — `file_value(None)`,
NULL — and if they could keep it, this run skips nothing:

| The pushed term | Keeps a NULL name? | A total row possible? | The run |
|---|---|---|---|
| `file = 'a.txt'` | no (unknown) | yes or no | skips what it rejects |
| `file = 'a.txt' OR file IS NULL` | **yes** | yes | **skips nothing at all** |
| the same OR | yes | no (`--total=never`, or `auto` with one named input) | skips |

Whether a total row is possible is the reference's rule applied to the number of names the
walk will yield (`run.rs::total_row_possible`, `named_inputs`): known for operands and for a
list read whole, **not** known for a list that is still streaming (`--files0-from` over a
pipe, or from the stage input). There the answer is "possibly" — the conservative side, which
costs work and never an answer. That is a choice: guessing "no total row" would skip more
and be wrong for the third of the two rules above. The table is unit-tested
(`run::tests::the_total_row_decides_whether_anything_is_skipped`) over `--total`'s four
values × one, two and no operands × a preloaded list and a streaming one.

**`is_total` is not an early field**, although a row's total-ness is known as early as its
name. A term reading only `it` (`WHERE is_total`, `… OR is_total`) would then be pushed, and
the rows it rejects are precisely the ones a total is computed from, so the rule above would
answer "skip nothing" every time it is used. Leaving it out keeps such a term with the query
stage, where it changes nothing — which is what 04 §2.2:154 assumes when it says `… OR
is_total` is never pushed.

**Skipping is optional, and it is only ever work.** The query stage applies the whole `WHERE`
regardless, so an applet that ignored `early_filter()` prints the same rows; that is what
makes the whole thing safe to add without a version bump in the output, and it is why the
change is verified by *comparing runs* (the 25-command probe of `CHANGELOG.md`, 0.1.1 vs
0.1.2, three intended differences) rather than by new expectations.

## Performance and memory

`cargo xtask bench wc` (release build; the first two rows are spec card §10, the last three
were added for review point 2 — the same three modes at 100× the size, where "read the
bytes" and "ask the file for its size" stop looking the same):

| Row | ours | GNU 9.4 | ratio (limit 1.5×) | RSS (limit 2× + 8 MiB) |
|---|---|---|---|---|
| `wc -l {corpus:numbers-1e6}` | 1.00 ms | 1.10 ms | **0.90×** | 4352 KiB vs 1792 KiB |
| `wc {corpus:random-1mib}` (all five counts) | 2.70 ms | 3.50 ms | **0.77×** | 4352 KiB vs 1792 KiB |
| `wc -c {corpus:random-1mib-x100}` (100 MiB) | 0.54 ms | 0.63 ms | **0.86×** | 4096 KiB vs 1792 KiB |
| `wc -l {corpus:random-1mib-x100}` | 16.17 ms | 15.97 ms | **1.01×** | 4096 KiB vs 1792 KiB |
| `wc {corpus:random-1mib-x100}` | 213.90 ms | 295.97 ms | **0.72×** | 4352 KiB vs 1792 KiB |

That is the run `GATES.md` records at this tip (the code of `e40af7e`; the gate stamps the
commit it ran on, and these files were uncommitted then, as it says). The record at the M2
tip `b862c28` was 1.15× / 0.85× / 1.45× / 0.98× / 0.78× for the same five rows, and five
further runs of that build gave 1.09×/1.11×/1.13×/1.24× for `-l` over the small corpus,
0.78×/0.81×/0.85×/0.86× for all counts over 1 MiB and 1.39×/1.43×/1.50× for `-c` over
100 MiB — the spread between runs of the *same* build is that wide, which is also why the
0.90× and 1.01× here say nothing about the M3 change. Nothing in that change touches what
these rows measure: for a flag-only run the published mask is the flags', so `compute` is
`show` and the counters, the paths and the `skip_sized` call are exactly the ones described
below; the only new work is five `is_present` lookups once per run, before the first input is
opened. What a projection saves is not on this table — no row of `benches/bench.yaml` uses
one — and is asserted at the function level instead (see "M3: the plan fragment…").

The `wc-c-big` row is the one to read with care whatever ratio it prints: `strace -c` on it
is 5 reads and 2 lseeks for a 104863300-byte file, against GNU's 1 read and 1 lseek —
neither tool reads a payload byte — so its 0.54 ms is process startup and the difference from
GNU is the CLI's, not the applet's. The two rows that do read the same bytes (`-l` and all
counts at 100 MiB) are 1.01× and 0.72× in this run, 0.98× and 0.78× in the M2 one.

What that took, in the order it was measured (the first version was 1.38× / 2.16× and failed
G10, and `wc -c` of a 20 GB sparse file took 4.6 s where GNU takes nothing):

- **`-c` alone asks the file for its size instead of reading it** (api-0.17's
  `ChunkIter::skip_sized`, which is `wc.c`'s `usable_st_size` + `lseek`). `count_input` calls
  it once, before the first chunk, when bytes is the only count left — the flags' or, since
  M3, the projected mask's (`wc -lw … --sql "SELECT bytes"` is that run too); what it returns
  is added to the byte count and whatever is left is read as usual. The two cases are the
  reference's:
  a size that is not a multiple of the page is trusted to the end, and a size that *is* a
  page multiple (`/proc`, `/sys`) is trusted only up to `size - size % (st_blksize + 1)`, so
  `wc -c /sys/kernel/mm/transparent_hugepage/enabled` is still exactly 23. A pipe, a
  terminal or an in-process edge returns 0 and nothing changes. Checked against the reference
  for `wc -c f`, `wc -c < f`, `{ head -c 3 >/dev/null; wc -c; } < f`, `{ wc -c; cat; } < f`
  (both leave the descriptor at the end, so `cat` prints nothing), a 4096-byte file, a 20 GB
  sparse file, a `/sys` file, `/dev/null`, `/proc/self/status`, and `wc -c f f`: 19 of 20
  rows byte-identical, the 20th being `/proc/self/status`, whose size differs between the
  two processes rather than between the two tools. The `-c` path is also what the gnu-diff
  matrix runs against a real file operand, so the trusted and untrusted sizes are compared
  with the reference on every input the corpus has.
- `Counter::feed` decides one byte at a time and only builds a sequence window for a byte at
  or above 0x80. `mbrtowc` for an ASCII byte *is* that byte, so the reference's switch is
  the whole rule there and the window is dead weight on the hot path. Upstream's chunk driver
  is kept as the reference implementation of the carry across chunks, and
  `count::tests::the_fast_path_and_the_scanner_agree` asserts the two agree over 400 random
  inputs fed in chunks of 1..9 bytes.
- The word, line and column state is kept whether or not another flag asked for it, which
  removes a branch per character from a loop that only runs when *some* flag needs the
  decoder. What a row prints is decided by `Show`, never by those internal numbers —
  `each_flag_computes_only_its_own_count` keeps the character count at zero when nothing
  asked for the decoder, which is the only observable part.
- GNU's three-way split is kept, and since M3 the *mask* decides which of the three it is,
  not only the flags: `-c` alone never looks at what the bytes mean (and now never reads them
  either), `-l` alone is `memchr` over the buffer (its `wc_lines`), and the full loop runs
  only for a mask that wants `chars`, `words` or `max_line_length` — which a projection can
  remove. That is the saving §4.3 exists for; it is asserted by counting the bytes that reach
  the decoder (`Counter::decoded`), not by timing a run, because the rows of the bench table
  above are all flag-selected counts and no projection reaches them.

Bounded memory (`bounded_memory: true`, golden `wc-bounded-mem`: 3M lines through all five
counters against a 64 MiB growth budget): measured peak RSS with `/usr/bin/time -v` outside
the gate is 4.0 MiB for 19 MB of input — the reference is 2.0 MiB — and nothing in
`count.rs` grows with the input: the counters are integers and the only per-input state is a
6-byte sequence window. The 100 MiB rows above are the same 4 MiB. `GATES.md` records what
the gate itself measured.

## Known differences from GNU

1. ~~**The locale is the pinned one, always.**~~ **Closed at 0.1.3** (release sweep 325,
   job 329): the core now exposes the stage's codeset (`Codeset::current`, api-0.71, read
   from `LC_ALL`/`LC_CTYPE`/`LANG` like grep, sort, ls, pr, paste do), and under
   `Codeset::SingleByte` wc follows C/POSIX: every byte is one character (`-m` counts
   bytes), a byte is printable only in 0x20..=0x7E (`charclass::class_byte`), the
   separators are the C locale's six, and `-w`/`-L` follow. Measured against GNU 9.4 with
   a 7294-case differential (every byte 0x00–0xFF alone and between letters, the sweep's
   inputs, CRLF, NUL, DEL, a 5000-column line; `-l -w -m -c -L -lwmcL` and the default,
   file and stdin) under `LC_ALL=C`: identical, and `LC_ALL=POSIX` and `LANG=C` agree
   (in the pinned reference `POSIX` and `LANG=C` are the C codeset — the other
   single-byte locales are not installed there, so they are treated as C here as there).
   The UTF-8 path is unchanged; the table below was the difference, and both rows now
   match:

   | Command | reference | us |
   |---|---|---|
   | `LC_ALL=C.UTF-8 wc -lwmcL` | `1  3 13 16 12` | `1  3 13 16 12` |
   | `LC_ALL=C wc -lwmcL` | `1  2 16 16  9` | `1  2 16 16  9` |
2. **`--debug` says nothing.** The reference prints `wc: using avx2 hardware support` on
   stderr — but only on its newline-only path: measured in the pinned container, `wc --debug
   -l f` prints it, and `wc --debug`, `--debug -c`, `-m`, `-w`, `-L`, `-lwmcL` and
   `--debug --total=only` print nothing. The line names the SIMD path coreutils chose, which
   is a fact about the machine; there is no hardware path here. The flag is accepted,
   recorded in the model, and changes no count, no status, and no output. **Approved in
   review round 1.** Because of the `-l` case, `--debug` is in the gnu-diff matrix for every
   flag *except* `-l`; the accepted-nothing behaviour of those rows is compared with the
   reference byte for byte.
3. **A closed standard descriptor.** `wc a.txt >&-` says `wc: write error: Bad file
   descriptor` and exits 1 in the reference; we write to the `/dev/null` that Rust's runtime
   puts on a closed descriptor 1 and exit 0. That is the core-wide deviation approved in
   head's review (its `NOTES.md` "Known differences from GNU" 1, api-0.14), recorded here so
   it is not lost from this applet's file. A *failed* write is not this: `wc a.txt
   > /dev/full` gives `wc: write error` and exit 1 here exactly as there — see 04 §4 and
   `CONTRACT_REQUEST.md` §4, and golden `wc-err-stdout-full`.
4. **`--help` and `--version` text is gvnix's**, not GNU's bytes (clap renders the layout;
   the version line and "Written to match…" are the project's), which is the convention the
   other applets record and was approved for `head`. What is the reference's is *where* a
   help or version request wins in the argument order (`wc-err-total-before-help`) and what a
   failed write of that text says (`wc --help > /dev/full` → `wc: write error`).
5. **No SIMD, and no second pass over the buffer.** A difference of machine code only: G10
   measures us faster than the reference for all five counts over 100 MiB (0.72×) and at
   1.01× for `-l` alone at that size (0.90× on the small corpus), and the values themselves
   are checked code point by code point, and byte-range by byte-range, by
   `tests/classcheck.sh`.
6. ~~**The plan says less than the spec card asks** (§4.2 lowering, §4.3 projection).~~
   **Closed at M3.** `plan.rs` answers §4.2 for the one argument vector it describes and
   §4.3 for every projection; `projection_pushdown` is true and `run()` follows the mask that
   reaches its output port. Text and row output are unaffected in both directions — the cases
   that prove it are in "M3: the plan fragment, and the projection that reaches `run()`".
   The row itself keeps two fields a projection did not ask for (`file`, `is_total`), which is
   decision 1 of that section and is listed here so it is not lost from this file.
7. **Two things the differential cannot see, so they are golden instead.** The old five- and
   six-byte forms are in no corpus item and an applet may not extend `xtask`'s corpus, so
   they are pinned by unit tests, five goldens and `classcheck.sh`'s byte-space sweep. A
   `--files0-from` list of names that *exist* cannot be a matrix input either (the harness
   writes one file, `input`); the matrix reads the corpus bytes as a list, which compares the
   reader, the position numbering and the quoting, while counts of listed files are golden
   (`wc-files0-from`, `wc-files0-from-stdin`, `wc-files0-from-zero-name`, `wc-err-files0-*`).

Nothing else in the in-scope behaviour differs: the 640-case `cargo xtask gnu-diff wc` matrix
that G5 runs against the pinned container, the 43 text, 32 errors, 8 pipeline and 86 generated
edge golden cases recorded from that same container, the 12 structured cases (8 run at this
tip; the 4 that need `--emit` or routing wait for M4), 59 ported upstream tests, and
`tests/classcheck.sh` compare stdout, stderr and exit status — including the quoting, the
column widths, `--total` in all four modes and their abbreviations, `--files0-from` from a
file and from a stream, and the option-loop wording.

## Deliberate deviations (approved in review round 1)

- Difference 1 (pinned locale only) and 2 (`--debug` silent): **approved**, the locale one for
  every applet.
- Difference 3 is the core's closed-descriptor behaviour, approved for every applet in head's
  review; the applet does not work around it.
- Difference 6 was what the contract allowed in M2 and is **closed at M3**: the plan now says
  what the card asks. The two judgement calls it needed (always present `file`/`is_total`;
  a query cannot ask for a count the flags did not select) are listed in "M3: …" for review,
  not claimed as approved. `plan.rs`'s tests assert the whole table either way, so an API
  change shows up as a failing test rather than a silent gap.

## Review round 1: what the four points changed

1. **The old five- and six-byte forms were missing.** `upstream::utf8::decode` now reads
   `F8`–`FD` leads and `SEQ_MAX` is 6; `charclass` already put anything above U+10FFFF in the
   inert class, so `-w` and `-L` needed no change. The bug came from the differential the
   review ran (`wc-review/fuzz.py`), which `tests/classcheck.sh` could not have found: it
   sweeps code points, and those forms encode code points past U+10FFFF. Hence the
   byte-space sweep now in the same script, plus five goldens and the unit tests listed above.
2. **`wc -c FILE` read the file.** It now uses api-0.17's `ChunkIter::skip_sized` when bytes
   is the only count, which is GNU's `fstat` + `lseek`; see "Performance and memory".
3. **A failed write now speaks the reference's words** — `CONTRACT_REQUEST.md` §4,
   `run.rs::output_stopped`, golden `wc-err-stdout-full`, and upstream's
   `test_files0_stops_after_stdout_write_error` ported instead of excluded.
4. **`tests/gnu-diff.yaml` was the scaffold draft.** It is now 40 real argument vectors —
   every flag alone and in long form, the spec card's combinations plus `-cm`, `-wL`,
   `-lwmcL`, every `--total=WHEN` and the abbreviations `--total=a`/`--total=n`, three
   `--files0-from` rows, and `--debug` without `-l` — run against eight corpus inputs as
   stdin and as a file operand: **640 cases, all identical**. The header of that file records
   what the matrix deliberately does not cover and which golden covers it instead.

## Open questions for review

Round 1's four questions were all answered (see `CONTRACT_REQUEST.md` and the two sections
above). M3 adds three of its own, all in "M3: the plan fragment, and the projection that
reaches `run()`":

1. `file` and `is_total` stay present through a projection. Is that what the core wants from
   an applet that declares `projection_pushdown` — the caller's list *plus* what identifies a
   row — or should a stage present exactly the list it was sent?
2. `wc -l --sql "SELECT words"` is refused by the core against our narrowed mask. Should the
   core instead check a stage that declares pushdown against the list it sent, so a stage
   that ignored `req.fields` fails there rather than showing up as a query error?
3. The `aggregate_count()` branch of §4.2 is unreachable from a real pipeline, because the
   runner re-describes an `Either` consumer with `input_rows = false` after probing it
   (`crates/gvnix-runner/src/exec.rs:259-269`). That is correct behaviour (a `count(*)` reads
   text, as GNU does) but it means the fragment is only ever seen by something that asks for
   a description. If `gvnix explain` is meant to show it, the explain path has to describe
   with the same probe the runner used, not with the settled one.

api-0.28 (predicate pushdown) adds three of its own, all in "Structured mode: which inputs a
query makes `wc` open":

4. A `--files0-from=-` entry named `-` is refused by the reference without opening anything, so
   the pushdown test sits *below* that refusal: `wc --files0-from=- --sql "WHERE file = 'x'"`
   still prints `no file name of '-' allowed`. Is that the right side of "skipping may remove
   work, never an answer", or is a rejected entry supposed to vanish completely, message and
   all?
5. For a list that is still *streaming* (`--files0-from` from a pipe or from the stage input)
   the number of names — and so whether `--total=auto` will write a total row — is not known
   before the run, and the conservative answer ("possibly", so: skip nothing if the terms could
   keep a NULL name) costs the whole optimization in that case. Would the core rather tell a
   stage the count up front, or say which rows are "computed from others" so the applet does
   not have to guess?
6. `is_total` is deliberately *not* declared as an early field (a term reading only it would
   make the total-row rule answer "skip nothing" every time). If a consumer is expected to be
   able to keep only the total row cheaply, that field has to become early *and* the rule have
   to be decided by the core, not by each stage.

One older observation stands, for whoever reads a *stream* of file names: the `-c` shortcut
and the width pre-pass both need `fstat`, and `--files0-from` over a stream is the one case
where the reference decides its column width from what it has seen so far — if the core ever
hands an applet the list of names before the run, that pre-stat belongs there, and
`wc-files0-from-stdin` plus the matrix's `--files0-from` rows would still pin it.
