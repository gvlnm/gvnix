# `fold` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/fold` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69`
(tag 0.12.0; `vendor/uutils-coreutils/src/uu/fold`, 739 lines in one source file).
Behaviour reference: GNU coreutils 9.4 `fold` (`docs/applets/fold.md` header), whose
`src/fold.c` is quoted below where it decides a case.

Upstream has **two** folding engines: `fold_file_bytewise` (used for `-b`) and `fold_file`
(the default and `-c`), which counts *display columns* with `unicode_width` and never
splits a character. The pinned GNU has one: `fold_file` counts bytes
(`adjust_column` in `src/fold.c` has no width function — `else column++;`), which is
measurable (`fold -w 2` on `ééé` gives its six bytes as three 2-byte lines; `fold` on
8192 NULs wraps every 80 bytes; `fold -w 5` on a line of three U+2550 splits the second
character in the middle). So the byte engine is the one that can be reused, and the column
engine cannot; everything else about the interface is upstream's.

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `mod options` (`BYTES`, `SPACES`, `WIDTH`, `FILE`) | `src/uu/fold/src/fold.rs` | verbatim | the ids and long names are what `--help`, glibc's abbreviation handling and our manifest hang off |
| `TAB_WIDTH`, `NL`, `CR`, `TAB` | same file | verbatim | constants |
| `next_tab_stop()` | same file | verbatim | GNU: `column += TAB_WIDTH - column % TAB_WIDTH;` — identical, and it is the only part of upstream's column engine that the reference shares |
| `handle_obsolete()` → `upstream::fold::option_events()` | same file | **adapted** | Upstream removes the first argument starting with `-` + a digit and uses `slice[1..]` as the width. `[adapted]` works on `&[OsString]` (arguments and paths are bytes, 04 §8); `[adapted]` follows what glibc's `getopt_long` does with fold's optstring `"bsw:0::1::…9::"`, where a digit takes the *rest of its own token* as an optional argument and GNU puts the digit back in front of it (`if (optarg) optarg--;`): `-b20` is `-b` plus the width `20`, `-s2` is `-s` plus `2`, `-2b` is the invalid width `2b`, and a token that is the value of `-w` (`fold -w -0`) or anything after `--` is not an option. The walk also carries `--help`/`--version`, because the reference's option loop ends at the first of those *and* at an invalid width (`xdectoumax` calls `exit (EXIT_FAILURE)`), which is why `fold -w x --help` prints only the width error and `fold --help -w x` prints only the help; clap's matches cannot express that order. Upstream's rule gives the same answer for the simple `-20` and differs for the clustered forms; both are pinned by `upstream::fold::tests::obsolete_width_follows_glibcs_optional_digit_arguments` and by the G5 rows `-20`, `-b3`, `-s5`, `--`, `-20` (336/336 identical). |
| `fold_file_bytewise()` → `upstream::fold::Folder::{feed,finish,push}` | same file | **adapted** | Same algorithm, expressed per byte instead of per `width+1`-byte window: hold the pending line, look for the natural end (an input newline), otherwise hard-wrap at the width, with `-s` breaking after the *last* blank in the pending line and keeping the rest. `[adapted]` the blank test is `is_blank` = space or tab, not `c.is_ascii_whitespace() && *c != CR`: GNU uses `isblank()`, so VT and FF are **not** break points (measured: `printf 'a\vb\n' \| fold -s -w 4` leaves the line alone; upstream breaks it at `\v`). `[adapted]` the loop runs over `Input::chunks()` and keeps its state between chunks (the stage hands out 128 KiB pieces and a line can span them), and the sink is a `FoldSink` so the caller decides how a line is written (`Output::line_with` / `Output::bytes`). `[added]` the pending line may exceed the width when one character alone does (a tab at width 4) — `fold.c`'s `if (offset_out == 0)`; impossible in upstream's byte mode, needed in ours. Memory is one pending line, as upstream's. |
| `fold_file()`, `FoldContext`, `compute_col_count()`, `char_column_width()`, `process_utf8_line/_chars`, `process_ascii_line`, `process_non_utf8_line`, `push_ascii_segment`, `emit_output`, `maybe_flush_unbroken_output`, `STREAMING_FLUSH_THRESHOLD` | same file | **not used** | The column engine counts display widths (`unicode_width`), keeps a character whole, and gives combining marks width 0. GNU 9.4 does none of that. `compute_col_count`'s CR/tab/backspace rules *are* GNU's and are kept as `adjust_column` (see the next row). The streaming flush is not needed: the stage flushes per chunk. |
| `adjust_column()` | (not in upstream's byte engine) | **fresh**, transcribed from GNU | `[fresh]` mirrors `fold.c`: `'\b'` → `column.saturating_sub(1)`, `'\r'` → `0`, `'\t'` → `next_tab_stop`, every other byte → `column + 1`; with `-b` every byte including those three → `column + 1`. Upstream has this rule only inside the *column* engine, where the other bytes are display widths. Pinned by `upstream::fold::tests::tab_backspace_and_carriage_return_move_the_column`, the golden text cases, and the `crlf`/`nul-bytes` rows of the G5 matrix. |
| `uumain()`, `fold()` | same file | **not copied**, re-expressed in `src/run.rs` | everything it does is I/O the stage owns: `File::open`/`stdin()` → `io.open_operands` (authorization, the stage input, `-`), `show!` → `io.soft_error`, the exit code → `io.set_failed`/`io.status` (04 §7), `BufWriter<stdout>` → `io.out()`. The *shape* is kept: operands in order, `-` and no operands mean stdin, a bad operand is reported and skipped, status 1, and one fold state per operand. |
| width parsing (`main`'s `xdectoumax`) | `src/fold.c`, not upstream | **fresh** (`args::check_width`) | Upstream validates the width with `parse::<usize>()` and its own messages; the reference's accept/reject set and its three message forms come from `xdectoumax (optarg, 1, SIZE_MAX - TAB_WIDTH - 1, "", "invalid number of columns", 0)`. See NOTES.md. Pinned by `args::tests::width_values_are_accepted_and_refused_as_xdectoumax_does` and the G5 width rows. |
| `uu_app()` → `args::command()` | `src/uu/fold/src/fold.rs` | **adapted** (structure and every in-scope argument kept; changes marked) | `[adapted]` `Command::new(uucore::util_name())` → `Command::new("fold")`: no uucore (04 §1). `[adapted]` `help_about!`/`help_usage` → literal `about`/`override_usage`/`help_template` (the macros need uucore; the text follows GNU's help: "Wrap input lines in each FILE, writing to standard output." and `Usage: fold [OPTION]... [FILE]...`). `[adapted]` the positional takes `value_parser!(OsString)` and `ArgAction::Append`: paths are bytes (04 §8) and every operand must survive an option between them. `[adapted]` `.args_override_self(true)`: getopt accepts a repeated option, so `fold -w 5 -w 3` is the width 3 (`cargo xtask gnu-run fold -- -w 5 -w 3`), which clap refuses without it; the `cat` applet makes the same allowance. `[added]` the ten digit short options `0`–`9` as valueless hidden flags, so the core's glibc-style option check and clap accept the obsolete `-N`; the width text itself comes from the raw arguments in `parse` (upstream removes the argument in `handle_obsolete` instead). `[adapted]` `Arg::new(options::CHARACTERS)` is **not** declared — see "Out of scope: `-c`" below. `[adapted]` `--help`/`--version` are declared as long-only `SetTrue` flags with the ids `help`/`version` and clap's automatic flags are disabled (`.disable_help_flag(true).disable_version_flag(true)`), because GNU's fold has no short help/version — `fold -h` is `invalid option -- 'h'`, exit 1 — and 04 §2 is explicit that the ids `help`/`version` are how an applet opts out of them; it is the pattern `basename`, `dirname`, `sleep`, `seq` and `uname` use. Upstream declares neither pair and relies on clap's defaults. The printed text remains ours (08 §2). |
| `tests/by-util/test_fold.rs` (96 tests) | `tests/by-util/` | **87 ported, 9 excluded** | `applets/fold/tests/uutils.rs`, same names. The bodies are upstream's except where upstream asserts what *uutils* does rather than what the pinned GNU does (display widths, zero-width bytes, keeping a character whole): those are ported with the expectation measured from the reference, each with a comment; the ten affected tests are listed below. |

## Deviations from upstream that the reference forced

Each of these is a case where upstream's own test asserts something the pinned GNU does
not do. The ported test keeps its upstream name and takes the reference's expectation;
`fold_bytes_reference` in `tests/uutils.rs` restates `fold.c`'s rule for inputs with no
tab, backspace or carriage return (checked against the reference binary for every input it
is used with).

| Ported test | Upstream expects | GNU 9.4 and we produce |
|---|---|---|
| `test_wide_characters_in_column_mode` | 2 of 3 full-width characters per line (display width) | 5 bytes per line, splitting a character |
| `test_multiple_wide_characters_in_column_mode` | 10 characters per line | 10 bytes per line |
| `test_zero_width_bytes_in_column_mode` | NUL has width 0, no wrapping at all | one column per byte, wraps at 80 |
| `test_zero_width_spaces_in_column_mode` | U+200B has width 0, no wrapping | three bytes each, wraps at 80 |
| `test_zero_width_bytes_from_file`, `test_zero_width_spaces_from_file` | same, plus a `--characters` half | byte counting only; the `--characters` half is dropped |
| `test_zero_width_data_line_counts` | no newlines in column mode | newlines every 80 bytes |
| `test_combining_characters_nfc`, `test_combining_characters_nfd` | a character (base + marks) is never split | its bytes are split like any other bytes |
| `test_fullwidth_characters` | a fullwidth character is 2 columns | 3 bytes = 3 columns |
| `test_width_zero`, `test_width_invalid`, `test_width_overflow` | uutils' wording, ASCII quotes, `Result too large` | `invalid number of columns: ‘0’: Numerical result out of range`, `Value too large for defined data type` |
| `test_bytewise_fold_at_read_buffer_boundary` | the boundary is a `BufReader` capacity (8 KiB) | the boundary is the stage's chunk (128 KiB, `READ_SIZE` in `crates/gvnix-applet-api/src/input.rs`) |

The fixtures those tests read (`lorem_ipsum.*`, `tab_stops.*`, `non_utf8*`,
`space_separated_words.txt`) are copied from `vendor/uutils-coreutils/tests/fixtures/fold/`
into `applets/fold/tests/fixtures/fold/`. Each `.expected` file was checked against the
pinned reference before being used (`fold`/`fold -w 40`/`fold -s -w 40` on `lorem_ipsum`,
`-w 8`/`-w 16` on `tab_stops.input`, `-b -s -w 40` on `non_utf8.input`, `-w 8`/`-w 16` on
`non_utf8_tab_stops.input`): all nine match GNU 9.4 byte for byte, so they are used as
they came. The one upstream fixture that does **not** match the reference is
`non_utf8.input` at the *default* width, which upstream's own suite never folds at default.

## Out of scope: `-c`/`--characters`

`-c/--characters` is a uutils extension: GNU coreutils 9.4 has no `-c` and no
`--characters`. Measured in the reference container: `fold -c` →
`fold: invalid option -- 'c'` (exit 1), `fold --characters` →
`fold: unrecognized option '--characters'`. That is exactly what the core prints for an
undeclared option, so the applet does not declare it — the same treatment as `seq`'s `-t`
and `uname`'s `-A`. Upstream's own test file calls `fold -c` "character mode"; the nine
tests below are therefore excluded rather than ported.

## Excluded upstream tests

| Test | Reason |
|---|---|
| `test_wide_characters_with_characters_option` | `-c/--characters` does not exist in GNU coreutils 9.4 (out of scope; see above) |
| `test_wide_characters_with_characters_short_option` | `-c/--characters`: out of scope |
| `test_multiple_wide_characters_in_character_mode` | `--characters`: out of scope |
| `test_unicode_on_reader_buffer_boundary_in_character_mode` | `--characters`: out of scope. The buffer-boundary behaviour it checks is covered for the byte engine by `test_bytewise_fold_at_read_buffer_boundary` (ported) and by the G5 rows over `random-1mib` |
| `test_zero_width_bytes_in_character_mode` | `--characters`: out of scope |
| `test_zero_width_spaces_in_character_mode` | `--characters`: out of scope |
| `test_fold_characters_tab_advances_to_next_tab_stop` | `-c`: out of scope |
| `test_fold_characters_tab_with_non_ascii` | `-c`: out of scope |
| `test_character_mode_special_chars` | every case in its table passes `-c` |

`cargo xtask uutils-tests fold`: 96 upstream tests, 87 ported, 9 excluded, 0 unaccounted.

## Upstream bugs found

1. **`-s` breaks at VT and FF.** `fold_file_bytewise` looks for
   `c.is_ascii_whitespace() && *c != CR`, which includes `\v` (0x0B) and `\f` (0x0C).
   GNU's `fold.c` uses `isblank()`: space and tab only. Measured in the reference:
   `printf 'a\vb\n' | fold -s -w 4` prints the line unchanged. We use `is_blank`; the
   difference is pinned by the golden case `fold-spaces-vt-is-not-blank` (recorded from
   GNU).
2. **The obsolete form is only read from the first matching argument.** `handle_obsolete`
   returns on the first argument that starts with `-` and a digit, and `uumain` uses that
   single value; with `fold -2 -3` the reference sets the width twice, in option order, and
   the last one wins (3). `parse` therefore compares the position of the last `-w`/`--width`
   token with the position of the last obsolete token. Pinned by the golden cases
   `fold-obsoleted-then-width`, `fold-width-then-obsoleted` and by
   `upstream::fold::tests::obsolete_width_follows_glibcs_optional_digit_arguments`.
3. **`handle_obsolete` treats an argument after `--` as an option.** `fold -- -20` reads a
   file named `-20` in the reference; removing the argument makes upstream fold at 20
   columns instead. Pinned by the G5 row `["--", "-20"]` and by the unit test above.
Both differences are in the reference's favour and are covered by the G5 matrix rows
`["-20"]`, `["-b3"]`, `["-s5"]` and `["--", "-20"]` (336/336 identical).
