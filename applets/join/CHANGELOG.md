# `join` changelog

## 0.1.1 — option values checked in GNU's order (api-0.80)

- `AppletImpl::OPTIONS_IN_ORDER` is set and `args::walk` splits its checks where
  `src/join.c` does: glibc reports a getopt error when its loop *reaches* the option, and
  the reference checks every option value *inside* that same loop —
  `while ((optc = getopt_long (…)) != -1)` is `src/join.c:1016-1136`, with `-a`/`-v`
  refused at `:1031-1034`, `-e` at `:1043-1045`, `-1`/`-2`/`-j` through
  `string_to_join_field` (`:848-849`) and `set_join_field` (`:917-918`), `-o` through
  `decode_field_spec` (`:868`, `:877`, `:883-884`), `-t` at `:1097-1098` and `:1101`,
  and `extra operand` answered by `add_file_name` at `:957-958` while the loop reads
  `case 1:` (`:1118-1121`). So when the core calls `parse()` on the arguments before the
  failing one with `ctx.options_cut` (04 §2), the first error that walk meets is returned
  as it is — a value error as `UsageError::fatal(msg, 1)` (GNU's one line, exit 1, no
  `Try` line), the extra operand with the `usage (EXIT_FAILURE)` hint kept — and
  `join p -j x -a` now says `join: invalid field number: ‘x’`, not
  `option requires an argument -- 'a'`. Everything the reference reaches after its loop is
  skipped there: the operand count (`:1144-1151`) and the `-j1`/`-j2` fixup, whose
  `set_join_field` can report `incompatible join fields` (`:1155-1160` → `:917-918`),
  answer `Ok`, so `join -j 2 -Q` and `join -1 2 -j1 -Q` report `invalid option -- 'Q'`
  as the reference does. The `--help`/`--version` reached inside the loop and the in-loop
  `extra operand` keep winning over a later getopt error; nothing changes when
  `options_cut` is false.
- Goldens: 35 cases recorded from GNU with `--record-from-gnu` — for each of
  `-a`, `-v`, `-e`, `-1`, `-2`, `-j`, `-o`, `-t`: a bad value followed by a value-taking
  option with no value, by an unknown short option, by an unknown long one, and the same
  with the bad value *after* the getopt error; plus the two post-loop checks with a
  getopt error after them, and the in-loop `extra operand` (`join-order-*` in
  `tests/golden/errors.yaml`, 30 → 65).
- Differential: `tests/tools/order-diff.sh` — 192 vectors: every in-loop option with a
  value the reference refuses, in the separate and the glued spelling, x the three
  getopt tails, placed in front of, behind and around the two operands and with the
  tail first; host GNU 9.4, stdout, stderr and exit code compared
  (`order runs=192 differ=0`).
- Unit tests: 43 (40 → 43). `args::tests::core_parse` replicates what the core does for
  an applet that opts in (`registry.rs:217-234`: `OptTable::check_at`, then `parse()` on
  the arguments before the failing one) and `parse()` is tested with `options_cut` true
  and false for one in-loop check and for both post-loop checks. Both halves of the split
  are shown to be load-bearing by mutation, with the diffs in `PR.md`: with
  `OPTIONS_IN_ORDER` false 25 goldens fail; ignoring `options_cut` makes 15 fail, five
  of them error cases that predate this round.
- `NOTES.md`: "In-loop and post-loop checks (api-0.80)" — the two lists with
  `src/join.c` line numbers, read with `grep -n` at the time of writing; the first
  round's cites of `main`'s body, which named the same code in a differently-paginated
  copy, are corrected in `src/args.rs` and `tests/golden/errors.yaml`.

## 0.1.0 — M5: join two sorted inputs on a field

- GNU coreutils 9.4 `join`: every option of spec card §2 — `-1 FIELD`, `-2 FIELD`, `-j
  FIELD`, `-t CHAR`, `-a FILENUM`, `-v FILENUM`, `-e EMPTY`, `-o FORMAT` (with `auto`),
  `-i`, `--check-order`/`--nocheck-order`, `--header`, `-z`, `--help`/`--version` — with
  the reference's messages and exit codes: `multi-character tab ‘x’`, `invalid field
  number`, `incompatible join fields 1, 0`, `missing operand`, `missing operand after
  ‘x’` — quoted as `main` quotes it, `argv[argc - 1]` after `add_field_list` has written
  a NUL at the first `,`, ` ` or TAB of it (`src/join.c:901-903`), so `-o1.1,2.2` prints
  `-o1.1` and an argument the parser never ran on prints whole —, `extra operand ‘z’`,
  `both files cannot be standard input: No such file
  or directory` (with the errno `getopt` left in it, as measured), and the disorder
  diagnostics. Nothing is out of scope for this command (card §3).
- The argument walk is GNU's, over `ctx.args`, because the reference's optstring begins with
  `-` (`src/join.c:990-1135`): options and operands are handled in the order given and an
  option may take the *next operand* as its value — `join -o 1.1 2.2 a b` is a two-field
  format and two files, and `-j1`, `-j 2`, `-12`, `-o1.2,0.4` and a bare `-j1` at the end
  all mean what the reference says they mean. `add_file_name` is ported as it stands: with
  both operand slots taken it re-reads the argument of `names[op0]` where `op0` is
  `(operand_status[0] == MUST_BE_OPERAND)` (`src/join.c:952-973`); it replaces slot 0 only
  when `op0` is false
  (`:974-979`), and leaves `MIGHT_BE_O_ARG` for the next argument (`:985-986`), so a list of
  `-o` specifications may be spread over several arguments — `join -o 1.1 1.2 1.3 p q`,
  `join p -j1 1 q`, `join p -o 0 2.2 q` and `join -o 0 1.1 2.2 p q -a1` name two files, not
  extra operands, and the name that is displaced is what the field-spec error quotes. clap
  cannot express any of it; `sort` is parsed the same way. Long options are declared in
  GNU's `long_options` order because the core's ambiguity message lists candidates in
  declaration order (04 §2).
- Fields are split as `xfields` is, its first statement included: an empty line has **no
  fields at all**, whatever `-t` says (`src/join.c:277-278` returns before either branch).
  That count is what `prfields` walks, so it shows in every unpairable or paired empty line
  whose join field is past the first, in `-o auto` (the field count of an empty first line)
  and in the `-e` fillers; the shape is pinned by a unit test of each splitter and by
  goldens for `-t,` with an empty first, middle and paired line, `-a1` with `-1 2`,
  `-o auto -e X`, `--header` with an empty header and `-z` with an empty record.
- The merge is the reference's `main` step for step (`src/join.c:573-764`): group both
  sides on equal keys and print the cross product, advance the side whose key is smaller,
  swap the line that broke a match into the next group (`SWAPLINES`, `:700-712`), read
  the tail of an input for the order check alone or for its `-a`/`-v` lines, and end with
  `input is not in sorted order` and exit 1 if either side was warned about. Neither
  input is read to its end first: the side with the smaller key is advanced (02 §2.4
  rule 2), through `StageIo::open_operands` (`-` is the stage input) or, where the core
  wired both named ports, `input_named("right")`; `tests/diamond.rs` runs the case over
  spill **and** bounded edges.
- The order check runs exactly where the reference's gate reaches it (`src/join.c:398-403`:
  always with `--check-order`, in the default mode only once a line has been seen
  unpairable, never with `--nocheck-order`), one warning per input, and after the output
  already written — `--check-order` is fatal and prints no summary line. The run's
  collation is the core's (`Collation::from_ctx`, 02 §11.1), so input `sort` wrote in
  the run's locale joins; `-i` folds with `toupper` as `memcasecmp` does (`lib/memcasecmp.c`)
  so it agrees with `sort -f`.
- One row per line the run wrote, of `gvnix.text@1` = `{line, lineno}` (card §4): `lineno`
  counts the output, no flag changes the mask, and the plan lowers to `opaque` (the plan
  `Join` node is F5). `--sql`, `--select`, routing on `line`/`lineno`, `--emit` and error
  routing on `errno` are the core's on those fields. A row input is read as the text its
  own formatter writes; `-j name` and the §4.1 field-union schema are not built yet
  (`USAGE.md` §"Planned"), and a name is refused with GNU's own message.
- Actions: `join.read` (Read) on FILE1 and FILE2, the only row of card §5.
- Bounded memory, by the group: the buffers a run holds are its current group on each
  side plus the line that broke the match, one read buffer per side, and at most 64 KiB of
  pending output — never more than one line where the output is a terminal, because
  `Output::is_terminal()` (public since api-0.78) is read once next to `renders_text()` and
  the batch is handed over after every emitted line then: glibc's `stdio` line-buffers a
  terminal, so GNU shows each line as it makes it (04 §9.1). Off a terminal nothing
  changes. Per line there is no allocation: the entry freed last is the one the next line is
  read into, the field ranges are appended into the entry's own list, and the output
  separator is computed once. The card's benchmark runs at ×1.20–×1.34 of GNU worst case (it
  measured ×1.59, over the ×1.5 threshold, while those costs were per line — see NOTES.md, and
  note that the G10 row moves by some 7% from run to run on this host);
  both output paths (04 §9.1's text fast path and `Output::line_with`) call one writer,
  and the text suite passes on both (`golden join --suite text --force-rows`).
- Upstream: `vendor/uutils-coreutils/src/uu/join` @ `dc1efd89…` — its three field
  separators, its case-folded comparison, its empty-key rule and its option ids are adapted
  into `src/upstream/`; its reader, its merge loop and its clap argument layer are fresh,
  because they hold their own `BufReader`s and write to the process's stdout (04 §7) and
  because upstream answers differently from the reference in six places, each measured and
  recorded in `UPSTREAM.md`. 44 of its 46 test functions are ported under the same names;
  the two that are not are upstream's caret-snippet diagnostics, excluded with a reason.
- Verified by: 77 text, 30 error, 13 pipeline and 11 structured golden cases, recorded from
  the pinned container (the gate doubles the text and pipeline counts — 154 and 26 — because it
  runs them on both output paths), plus the 46 edge cases `xtask` generates for the
  card's §9 list; 486 `gnu-diff` cases identical (54 rows over the 9 corpus items); 40
  unit tests, each of the run tests keeping its scratch directory through a `Drop` guard so
  a run of the suite leaves nothing in `/tmp`, and the ported upstream suite at the line
  coverage the gate records;
  600 s of fuzzing over the argument and input targets, no findings. Gates G0–G11
  pass; G12 is Claude's review of the pushed branch: this applet writes no
  `REVIEW.md`, because its author is not the reviewer
  and an approval is only worth what the author of it gives; the checks made here are in
  `PR.md`, under their own author.
