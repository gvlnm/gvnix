# `split` notes

Everything here was measured against the reference the card pins — GNU coreutils 9.4, either
through `cargo xtask gnu-run split -- …` or in the reference image
(`gvnix-gnu-ref:ae834803d379`, `split (GNU coreutils) 9.4`) — or against its source,
`src-ref/gnu94/coreutils-9.4/src/split.c`. `tests/gnu-diff.yaml` is 1120 cases and G5 reports
them identical; what is left different is below.

## Known differences from GNU

1. **The wording of one diagnostic.** When truncating an existing output fails, GNU says
   `<name>: error truncating` with the errno (`split.c:496`, `quotef`); the core's error
   record for the same file, status and exit code says `<name>: <errno text>`
   (`run::open_out`, which is why it calls `io.soft_error` rather than formatting a line).
   No case in the suite reaches it: it needs a regular, non-empty output whose `ftruncate`
   is refused (a read-only or immutable file), which the golden materializer does not make.
   Text, not behaviour: exit 1 and the same file either way.
2. **`--filter=COMMAND` is refused, not implemented** (card §3, Exec: post-pilot):
   `split: option '--filter' is not supported by gvnix yet`, exit 1, with the `Try` line.
   The row is in the G8 usage cases. Related, and measured rather than assumed: GNU 9.4 has
   no `-p` and no `-s` — both answer `split: invalid option -- 'p'` / `-- 's'` — so the
   `-p`/`-s` spellings other implementations have are *not* options here, and upstream's are
   not in scope.
3. **The `--verbose` lines are rows as well as text.** In text mode they are GNU's
   `creating file 'xaa'` on stdout, in GNU's quoting (`quoteaf`, `split.c:477`). In a
   structured run they are rows with the `line` field, which is exactly the card's §4.1 mask
   — with no `--verbose` the mask is empty and the run produces no rows at all, because its
   data went to files. GNU has no rows; `skip_gnu` on those cases says so.
4. **Quoting is GNU's, per call site, not one style.** An input that cannot be opened or
   read quotes with `quotef` — shell-escape, quoting only where needed (`system.h:813-815`):
   `split: cannot open 'no file' for reading: No such file or directory`. A name the file
   system refused, a `failed to stat`, a `would overwrite input` and a `creating file` all
   quote always (`quoteaf`). Both styles appear in the goldens and in the G3 unit tests;
   getting them mixed up was this round's fix.

## Deliberate deviations (approved by Claude)

1. **A suffix longer than any name can be is named only up to `NAME_CAP` (4096) in the
   diagnostic (`run.rs`).** `next_file_name` materializes the suffix the user asked for and
   then lets `open` refuse it, so `split --suffix-length=2147483647` spends 2.1 GiB and
   30 s on a name, and the same again on the message; the edge gate's bounded-memory
   property (05 §G9) will not run that. The applet asks the generator for a suffix no
   longer than `NAME_CAP` in that range: same first characters, same `File name too long`,
   same exit 1 — the name in the diagnostic is the prefix and the first 4096 characters
   instead of all 2 147 483 647 of them. Below the cap it is byte-exact (measured at
   `--suffix-length=300`); above `SPELL_MAX` (2³¹) the length reaches the core untouched,
   so GNU's own allocation failure — `memory exhausted`, the `-a 66542562175252` rows —
   stays reachable.
2. **An inherited standard input is sized by reading it, not by `stat` (`run::input_size`,
   `run::stat_size`).** The reference sizes its input as `size + (end - cur)`, where `cur` is
   where its own descriptor has got to (`split.c:337-345`), and copies to a temporary file
   only what it cannot size that way. A file named by an operand is opened by the core at 0,
   so its `st_size` *is* the size of the input and the applet uses it. A standard input the
   process inherited may have been read from already — `{ read -r x; split -n 3; } < f` leaves
   the descriptor 3 bytes into a file 20 bytes long — and the core's input API gives an
   `Input` no position and no seek (04 §5), so there is no `cur` to ask for. What the applet
   does is what the reference does for an input it cannot size: `copy_to_tmpfile` reads what
   the descriptor will give, and the length of the copy is the size — 17 bytes cut, not 20,
   as the reference does. The cost, and the only difference from GNU here: a seekable
   standard input with `-n K`, `-n k/K`, `-n l/K` or `-n l/k/K` is copied once first, which
   GNU avoids when the input happens to be a regular file. Measured, not assumed: with the
   descriptor 1, 3 and 5 bytes into a 30-byte file, 13 of 36 argument sets (`-n 2`, `-n 3`,
   `-n 2/3`, `-n l/3`, `-n l/2/3`, `-n r/3`, `-b 4`, `-C 4`, `-l 2`) cut the pieces
   differently before this; all 36 agree after. No golden case covers it — no golden case can
   put its standard input past 0 (see Open questions 4). Every G10 row names an input file, so
   none of them runs this path.
3. **`--hex-suffixes=FROM` counts in hex; the reference does not count at all** (review round
   1, finding 6a). The reference reads the option's value as a decimal number
   (`split.c:184`, `xstrtoimax (…, 10, …)` — so `fe` is not a number and its "start value too
   large" check cannot fire) and builds the first suffix from the option's characters with
   `*--sufindex_end = numeric_suffix_start[i] - '0'` (`split.c:432`): for `a`–`f` that is
   49…54, outside the 0…15 the carry step then works in, so every name after the first is
   something other than the hex successor. Measured on 9.4 against a 5-line input with `-l 1`:
   `-a 2 --hex-suffixes=fe` is `pfe pf2 pf3 pf4 pf5`, exit 0; `-a 2 --hex-suffixes=0a` is
   `p0a p0e p10 p11 p12`; `-a 1 --hex-suffixes=f` is `pf p3 p4 p5 p6`. This applet goes
   through the core's sequence, which validates the start value against the alphabet and counts
   it in that alphabet: `fe` is 254, a two-character hex sequence holds `fe` and `ff` and then
   says `output file suffixes exhausted` (exit 1) — which is the same message the same
   exhaustion produces with `-d` and is what the reference's *decimal* sequence does too. A
   start value that is not hex is refused by both word for word (`ag`, in the G4 cases) and
   `-x` without a start value is byte-identical (`p00 p01 …`). Pinned by
   `run::tests::a_hex_start_value_counts_in_hex_and_not_in_gnu_s_broken_arithmetic`; no golden
   row, because a text case may not be `skip_gnu` (06 §4) and there is nothing to record from
   the reference.
4. **`-n l/N` with more chunks than the input has bytes writes exactly N files, exit 0**
   (review round 1, finding 6b). The reference's chunk is `file_size / n_chunks` bytes, which
   is zero here, and past `rem_bytes` its step is zero too, so the loop that "creates empty
   files in that case" (`split.c:967-988`) turns for ever, calling `cwrite (true, nullptr, 0)`
   each turn until the suffix sequence runs out. Measured on 9.4 with a 5-line, 15-byte input:
   `-n l/15` is 15 files, exit 0 (the boundary is the input's *byte size*, not its line
   count); `-n l/16` is 676 files — every two-character name the run fixed its width to — then
   `output file suffixes exhausted`, exit 1; `-n l/1000` the same at three characters;
   `-e -n l/16` never reaches an exit at all (still running at a 60 s timeout, still holding
   only the five files that got a line). This applet keeps the boundary arithmetic, which is
   what places the lines where the reference puts them (`-n l/15` and `-n l/16`'s first files
   agree byte for byte), and stops at N: 20 files for `-n l/20`, five densely-named ones for
   `-e -n l/20`, exit 0 both. Pinned by
   `run::tests::more_line_chunks_than_the_input_has_bytes_still_makes_exactly_that_many_files`
   — again no golden row, since the reference has no answer to record.

## Checked against GNU, no difference

Things a reviewer might expect this port to get wrong, measured in the reference container
and pinned by tests. They are listed so the absence of a difference is on the record:

* **`-t`'s separator rules, message for message.** One byte, after backslash-escape
  interpretation: `-t '\0'` is NUL and cuts on NUL with exit 0 (both in GNU and here). An
  empty argument is `empty record separator`; a longer one is `split: multi-character
  separator ‘xy’`, with the locale's quotes (U+2018/U+2019) exactly as GNU prints them; a
  second, *different* `-t` is `multiple separator characters specified`; repeating the same
  separator is fine. All are one line, exit 1, and no `Try` line — GNU's
  `error (EXIT_FAILURE, …)` inside its option loop (`split.c:1466-1483`).
* **`-a` a length no allocation can hold.** Upstream rejects it while parsing
  (`invalid suffix length: '66542562175252'`); GNU does not: with no input it exits 0
  without ever naming a file, with input it is `split: memory exhausted`, exit 1, at the
  first name. The applet follows GNU, at the point GNU reaches it (`next_file_name`), and
  the difference from upstream is recorded in `UPSTREAM.md`.
* **Empty pieces.** `-n l/K` and `-n r/K` on an input too short to fill every chunk create
  the empty files (`split.c`'s "Ensure NUMBER files are created": 715-719, 997-1002,
  1270-1287) and `-e` elides them, in either spelling and in both `-n N` and `-n r/N`.
* **An unterminated last line.** `-l` leaves it whole and counts it; `-C` counts it as
  though it were terminated, so a 3-byte tail does not fit what is left of a 10-byte
  window. Both measured, both in the text suite.
* **The elided tail of "Ensure NUMBER files are created" is not walked.** With `-e`, the
  chunks the input did not reach produce no file and no output, so the loop over them does
  nothing; `run.rs` stops it instead of running it `NUMBER` times. Measured on a 4-byte
  input at 4·10⁹ chunks: GNU answers in 5.8 s with `xaaaaaaa`=`a`, `xaaaaaab`=`\n`,
  `xaaaaaac`=`b`, `xaaaaaad`=`\n`; `-e -n l/4000000000` and `-e -n r/4000000000` do not
  reach an exit in 60 s and 70 s (the latter at 61 GiB resident) having created exactly the
  two files the applet creates; and at `-n 1000000`, which GNU does reach, the files and
  the 6-character suffix widths agree. Pinned by
  `an_elided_run_past_a_huge_number_of_chunks_stops_when_the_input_ends`. Without `-e` the
  loop still creates the empty files, as before.
* **The round robin's names are asked for before its first write, and not kept.**
  `lines_rr` generates all N of them before it reads a byte (`split.c:1170-1180`) and opens
  a file only for a line it has (`ofile_open`, `split.c:1076-1147`), so a suffix sequence
  that runs out is answered *inside that loop*: `split -e -n r/3 -a 1
  --numeric-suffixes=8 in` on a two-line input is `output file suffixes exhausted`, exit 1,
  with **no file at all** — not even the two names that exist. Naming a file when it is
  first written leaves `x8` and `x9` behind, and with `-e` reaches no missing name: exit 0.
  Measured side by side with 9.4 over 39 round-robin shapes (files by name and content, plus
  stdout, stderr and exit status; inputs of 0, 2, 5 and 40 lines, `-e`, `--verbose`, a prefix
  operand, `-a`, `-d`, `-x`, `--numeric-suffixes=`/`--hex-suffixes=` start values,
  `-n r/K/N`, a missing input, huge `-a`): 38 agree exactly; the one that does not is the
  `-a 100000` row, whose shortened name in the diagnostic is the documented `NAME_CAP`
  behaviour below, not the naming order. An unwritable output directory was measured apart
  from that set (`-n r/3` into a `chmod 555` directory): both name the *first* file, answer
  `Permission denied` and create nothing, so which file is opened first is unchanged. Pinned by
  `run::tests::the_round_robin_asks_for_its_names_before_it_writes` (which asserts the empty
  directory: a golden case cannot, because the text suite checks the files it lists and not
  the ones that must be absent) and by three `split-rr-names-*` text cases — the `-e` one on
  a two-line input fails without this rule — plus four rows in `tests/gnu-diff.yaml`.
  Keeping the names, as the reference does, is the wall of the bullet above: it allocates one
  per chunk. So the count is asked instead of walked: a sequence with no fixed length widens
  and cannot run out (`make_name`), and a fixed length `L` over a `B`-character alphabet
  holds `B^L − start` names — which is the count the core's own `required_length` turns into
  a width, the helper `args::suffix_spec` already uses for `the suffix length needs to be at
  least`. Walking the names instead measured 4 min 20 s for `-e -a 9 -d -n r/1000000000` on a
  two-line input; asking answers the same run in 0.007 s. The *first* name is still generated
  there, because that is where an unallocatable suffix dies: `-a 66542562175252 -n r/3` is
  `memory exhausted` even with an empty input, which a purely lazy naming gets wrong (exit 0).
* **A name the file system cannot hold, an output that is the input, an output that cannot
  be created or opened.** Same message, same quoting style, same exit status, one
  diagnostic per run (`create`, `cwrite`).
* **The obsolete digit options are read at glibc's argv index, not at ours**
  (`split.c:1376`, `1500-1502`). Ten digits in the optstring make `-12` an option, and
  `digits_optind` is what separates one number from the next — but `this_optind` is the
  argument glibc's getopt had to *search from*, because its optstring has no `+` and argv is
  permuted. So an operand before the digits changes the answer, and an option does not:
  `split in -12` is `-l 2`, `split in -123` is `-l 23` (the rest of one argument is still
  one number), `split in -1 -2` is `-l 2`, `split in -3 -12` is `-l 12`, `-d in -12` is
  `-l 2` while `in -d -12` is `-l 12`, and `split -12 in` is `-l 12` as it always was. A
  group that reads as zero reaches the reference's own check after its loop
  (`split.c:1576-1579`): `split in -10` is `invalid number of lines: ‘0’` with the `Try`
  line, exit 1. The scan replays the index arithmetic — the first character of a permuted
  argument carries the index the search started at, the rest of it the argument's own — and
  all of the above is pinned by `args::tests::digits_after_an_operand_are_restarted_by_glibcs_index`
  and by seven `split-digits-*` cases in the text suite, recorded from the reference's files
  (three of the seven fail if the index rule is dropped; the other four pin the shapes that
  already agreed, so a later change cannot silently move them). Measured side by side (host,
  GNU 9.4 against this tip, a 30-line input, comparing the pieces by content plus stdout,
  stderr and exit status): 46 argument vectors placing digits around operands, long options,
  short clusters, `-d`, `-a`, `-l`, `-t`, `-n`, `--verbose` and `--` — 13 of them differ
  from the reference before this rule and none after.

## Open questions for review

1. **The `split.c:N` numbers in the code comments.** The header of `run.rs` cites the
   functions with their ranges in the pinned 9.4 source, and the strategy citations this
   round re-derives (`lines_chunk_split` 882-1005, `lines_rr` 1156-1299, `bytes_split`
   649-723) are checked against it. The per-statement numbers written earlier were taken
   from another reading of `split.c` and several point at the wrong place (for instance
   `create` is 472-559, not 301-336). No behaviour depends on them; they mislead a
   reviewer. A docs-only commit that re-derives all ~150 of them is worth scheduling
   before the next functional change.
2. **How an allocation failure should reach the user.** The `-a 66542562175252` shapes
   work as GNU does — `split -a 66542562175252 < /dev/null` exits 0 with no output, and
   `echo hi | split -a 66542562175252` is `split: memory exhausted` at once — because the
   suffix is allocated at the first name, as `next_file_name` does. That is the core's
   `SuffixGen` reporting `MemoryExhausted` (api-0.89) and the applet printing it as gnulib's
   `xalloc_die` would. Pinned by `split-huge-a-no-input`, `split-huge-a-input`, G7's
   `split-huge-a-bounded-mem` and a G3 unit test. If the core ever signals an allocation
   failure differently, those are the rows that will say so.
3. **Which value errors the reference prints before a later getopt error.** This applet does
   not set `OPTIONS_IN_ORDER` (api-0.80, `crates/gvnix-applet-api/src/applet.rs:103`), so
   where GNU reports a value error inside its option loop and a bad option follows it, our
   core's getopt error comes first. Measured here against coreutils 9.4: of nine such pairs
   six agree and three do not — `-b x -Q`, `-C x -Q`, `-a x -Q`, `--lines=x -Q`,
   `-l x --no-such` and `-Q -l x` agree; `-l x -Q` (GNU `invalid number of lines: ‘x’`),
   `-n x -Q` (GNU `invalid number of chunks: ‘x’`) and `-t xy -Q` (GNU
   `multi-character separator ‘xy’`) get our `invalid option -- 'Q'` and a `Try` line
   instead. Same exit status, and the applet's own messages are the reference's word for
   word (`-t`'s three already go through `UsageError::fatal`, which prints no `Try` line);
   what is wrong is the order. No golden and no gnu-diff row puts two bad options in one
   command line, which is why G5 is green. `OPTIONS_IN_ORDER` plus an `options_cut` path in
   `args.rs` is the mechanism (04, "Value errors before a later getopt error"); which of
   split's checks GNU makes inside the loop and which after it still has to be derived from
   the pinned `split.c`, so that is a change of its own and not part of a fuzz round.
4. **Where an inherited input stands, and how a case could say so.** The reference asks its
   own descriptor where it has got to (`split.c:330`); the core's `Input` gives no position
   and no seek (04 §5), so this applet cannot ask, and sizes an inherited input by reading it
   (Deliberate deviations 2) — a copy GNU avoids for a regular file. Three ways out, none of
   them the applet's to take: (a) the core reports an input's position, or declines to call
   an input a regular file when it cannot say where it stands; (b) the applet asks the
   platform — `std::io::stdin` and `std::fs::File` are the calls, both forbidden to an applet
   by `lint-applet`, whose `// lint: allow(<rule>) <reason>` tag is read for the lossy rule
   only, so honouring it for `forbidden-api` is a change in `xtask/src/lint.rs`, and applet
   branches are kept inside `applets/split/` by the hub's pre-receive hook; (c) leave it as
   it is. Either way, pinning the behaviour needs a golden case whose standard input is a
   regular file positioned past 0: the runner writes the case's stdin and rewinds it
   (`xtask/src/exec.rs`), so no such case exists today. A `stdin_offset` field on a case,
   seeked on the host side and truncated on the container side — the two states answer alike
   to a tool that sizes an input as `stat` less where its descriptor stands — is the whole
   change, about 15 lines, and it belongs on main.
5. **A case cannot say that a file must *not* exist.** The golden runner compares the files a
   case lists — one comparison per entry, and "file … was not created" when one of them is
   missing (`xtask/src/golden.rs:644-658`) — and never the other direction, so a run whose
   whole answer is that it created nothing is indistinguishable from one that created two
   files. That is why the round robin's name exhaustion (Deliberate deviations) is pinned by
   a unit test asserting an empty directory, and why one of its three golden rows is the only
   one with teeth. A `no_files: [x8, x9]` field, or `files_exact: true` comparing the
   directory listing, is a few lines in `golden.rs` and belongs on main: applet branches are
   kept inside `applets/split/` by the hub's pre-receive hook.
