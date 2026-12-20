# `nl` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/nl` @ `dc1efd8994a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/nl`)

Every item below was read from that tree (`cargo xtask upstream nl --tests`). Nothing in
`src/upstream/nl.rs` depends on uucore, `uu_*`, clap, or `helper.rs`; the option handling
is in `args.rs` (see the last rows). No new dependencies (04 §1).

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `Settings` (fields, `Default`) | `src/uu/nl/src/nl.rs` | adapted | the option values are bytes (`Vec<u8>`, not `String`/`OsString`) — 04 §2: an applet must be byte-safe; the values `helper.rs` validated are validated by `args.rs` in argv order instead, which is what makes GNU's messages and exit status reproducible |
| `Stats` (`new`, fields) | `src/uu/nl/src/nl.rs` | verbatim | pure state: the line counter and the blank-line count; kept per run, not per operand, as GNU's is |
| `NumberingStyle` | `src/uu/nl/src/nl.rs` | verbatim (types) | `All`/`NonEmpty`/`None`/`Regex` |
| `NumberingStyle::try_from(&str)` → `NumberingStyle::parse(&[u8])` | `src/uu/nl/src/nl.rs` | adapted | GNU reads only the **first character** of the style (`-b azzz` numbers everything; measured with `cargo xtask gnu-run nl`), so a whole-string match is wrong; the argument is bytes; `pBRE` compiles through `bre.rs`, not Rust regex (see "Upstream bugs found") |
| `NumberFormat::from(&str)` → `NumberFormat::from_name(&[u8])` | `src/uu/nl/src/nl.rs` | adapted | byte argument; an invalid name is an error GNU reports with its own wording at parse time, not by clap |
| `NumberFormat::format_to` | `src/uu/nl/src/nl.rs` | adapted | same three cases and the same `min_width` semantics, but it writes through `NlSink` instead of a `Write`, pads in bounded chunks rather than one `write_all(b" ")` per column, and does not build a padded `String` (08 §2: `-w` is user input, and `nl -w 1000000000` must not allocate a line). The digits still come from an integer-to-decimal routine, ours rather than `itoa` (a dependency this applet does not take, 04 §1). The `i64::MIN` case keeps its full magnitude (see "Upstream bugs found") |
| `SectionDelimiter::parse` | `src/uu/nl/src/nl.rs` | adapted | compares **bytes** (`pattern: &[u8]`, length in bytes): GNU's `nl.c` compares `strlen`-delimited strings, so `-dä` is a two-byte delimiter; upstream counted `char`s |
| `write_line` (line bytes + newline) | `src/uu/nl/src/nl.rs` | not needed | it is `NlSink::finish_line`: the line bytes are already handed over by `take`, and `nl` always terminates the line it wrote |
| `nl()` — the read loop (`read_until(b'\n')`, the `line` buffer, `pop_if`) | `src/uu/nl/src/nl.rs` | adapted → `NlState::feed` / `NlState::emit` / `NlState::end_input` | upstream wraps a `Read` in `BufReader` and copies every line into a `Vec` before looking at it. gvnix reads `Input::chunks()` (08 §1.1 approach 2: only the I/O changes): one `memchr_iter` scan per chunk, a line that ends inside a chunk handed to `render_line` without a copy, and only a line that crosses a chunk boundary collected in `NlState::pending`. Measured: taking one line at a time through `Input::lines` is what put us over the G10 limit (`../NOTES.md`, "Bounded memory and speed") |
| `blank_width` / `space_buf` (the capped fill) | `src/uu/nl/src/nl.rs` | adapted → `write_fill` / `write_repeated` | the same 4096-byte cap and the same loop, but the buffer is static (this runs once per line, and building 4 KiB of it each time costs more than the padding it writes) and it serves the number padding too |
| `nl()` — the per-line body (style choice, `-l` blank-line joining, section lines, padding, numbering) | `src/uu/nl/src/nl.rs` | verbatim → `NlState::render_line` | the logic, including the `is_multiple_of` join and the `checked_add` on the counter, is upstream's. Two lines are corrected to the reference: the pad of an unnumbered line, and the overflow error (below) |
| `uumain` | `src/uu/nl/src/nl.rs` | fresh (`run.rs`) | upstream writes to process stdout with `writeln!` and collects error strings to print at the end. gvnix writes through `StageIo` ports, reports each operand's error as it happens (`soft_error`, GNU's order), carries the line counter and section style across operands, honours cancellation and `Flow::Stop`, and chooses the row or bulk-text write path (04 §9.1) |
| `uu_app()` | `src/uu/nl/src/nl.rs` | adapted → `args::command` | starts from upstream's definitions; the order of the long options follows GNU's `long_options` so the ambiguity messages list the candidates in the reference's order; `--help`/`--version` are long-only because `-h` is header numbering and GNU `nl` has no `-V`; English only (no uucore localization) |
| `helper::parse_options` | `src/uu/nl/src/helper.rs` | fresh → `args::parse` + `args::validate` | the reason is in `../NOTES.md` ("The option loop"): upstream collects messages that clap then formats, which cannot reproduce what the reference prints — GNU's `nl.c` validates each value **as getopt reaches it**, exits 1 with its own wording, and does not print `Try 'nl --help'` for a bad value. `args.rs` replays that loop |
| `nl()` errors (`UError`/`UIoError`) | `src/uu/nl/src/nl.rs` | adapted → `NlError::LineNumberOverflow`, `ErrRecord` | the message and exit status are the reference's (`nl: line number overflow`, exit 1); the file errors upstream returns as `UIoError` come from the core's `OpenError`/`soft_error` |
| unit tests (`test_format`) | `src/uu/nl/src/nl.rs` | adapted | same table, with a `NlSink` instead of a `Vec<u8>` writer, plus the `i64::MIN` rows the upstream test cannot express |
| `tests/by-util/test_nl.rs` | `tests/by-util/test_nl.rs` | ported | see "Excluded upstream tests" |

## `bre.rs` — not upstream code

`NumberingStyle::Regex` in upstream compiles the `p` argument with **Rust** regex. The
spec card (§3, `-b/-h/-f pBRE`) asks for POSIX basic regular expressions, which differ in
both syntax and error text: `\(a\)` is a group in BRE and an escaped parenthesis in Rust,
`a{2}` is an interval in Rust and a literal in BRE, `\+`/`\?`/`` \` ``/`\'`/`\<`/`\>` are
BRE operators and are not Rust syntax, a back-reference has no Rust equivalent at all, and
`p)` must fail with `nl: Unmatched ) or \)` — the words glibc's `regerror` prints. So
`src/bre.rs` is fresh: a BRE parser that builds a node tree, and two engines over it — a
translation to the prelude's `regex::bytes` for the patterns it can express (linear, and
the fast path), and a backtracking matcher for the ones with a back-reference (exact: a
group is bound to the text it matched, not re-run as a pattern). Written reason, as 08
§1.1 requires for fresh code: there is no reusable uutils implementation of BRE here to
adapt, and the alternative — passing the pattern to `regex` as upstream does — fails the
`p` cases of the golden and differential suites.

The only deviations from the reference in that file are two resource bounds, both measured
against it and explained in `../NOTES.md`: a pattern nested deeper than 200 groups is
refused (glibc segfaults around 20 000, and a stack overflow would abort our process), and
one line's search is capped in steps and in recursion depth. A single-character `[.a.]` or
`[=a=]` is exact in the reference's `C.UTF-8`; a multi-character collating element is
`Invalid collation character` there and here.

## Excluded upstream tests

None. All 67 tests of `tests/by-util/test_nl.rs` are ported to `tests/uutils.rs` under
their upstream names, and all pass. Six of them assert behaviour that the pinned reference
does not have; those assertions are marked `// gvnix:` in the port and listed below, so
nothing is silently dropped (08 §4 step 9.2).

## Upstream bugs found

Measured against the pinned reference (GNU coreutils 9.4 in `gvnix-gnu-ref`, with
`cargo xtask gnu-run nl`), and reproduced by our code, not upstream's:

1. **The pad of an unnumbered line ignores `-s`.** Upstream pads with `number_width + 1`
   spaces; the reference pads `number_width` plus the whole separator. `nl -s ':-:'` on
   `a` with nothing numbered gives 9 spaces in the reference and 7 upstream.
2. **`format_to` loses the magnitude of `i64::MIN`.** The reference prints
   `-v -9223372036854775808 -nrz -w 6` as `-9223372036854775808`. Upstream's
   `RightZero if number < 0` case writes `-` and then `buffer.format(number.abs())`:
   `abs()` panics in a debug build, and in release it returns `i64::MIN` again, so the
   number comes out as `--9223372036854775808`.
3. **The style string is matched whole.** `-b azzz` numbers every line in the reference
   (only the first character is read); upstream rejects it as `invalid style: 'azzz'`.
   `-l`-style suffixes like `-ba` given as `-b a` also differ.
4. **`-d` decides the `:` suffix by characters, not bytes.** GNU's `set_section_delimiter`
   appends `:` when `strlen (optarg) == 1`; upstream's `helper.rs` appends it when
   `chars().count() == 1`. With `-dä` (two bytes, one character) upstream's pattern
   becomes `ä:`, so `ä:`, `ä:ä:` and `ä:ä:ä:` are read as section lines; the reference
   takes the pattern as the bare `ä` and prints those lines as numbered text (measured, and
   ported as `test_multi_byte_one_char_section_delimiter`).
5. **`p` patterns are Rust regexes, not BRE.** `nl -bp'a\{2\}'` matches `aa` in the
   reference (an interval) and the literal `a{2}` in upstream, where `\{` is an escaped
   brace; `nl -bp'\(a\)'` matches `a` in the reference and the literal `(a)` in upstream;
   `nl -bp'a\+'`, `p\<`, `` p\` `` and `p\1` have no upstream equivalent at all. A bad
   pattern is reported with glibc's `regerror` wording, not Rust's (`nl: Unmatched ) or
   \)` for `-bp'\)'`, which upstream would not even reach).
6. **Out-of-range and zero numeric values are accepted.** The reference refuses `-w 0`
   (`nl: invalid line number field width: ‘0’: Numerical result out of range`, exit 1),
   `-w 2147483648` (`…: Value too large for defined data type`) and `-l 0` (`nl: invalid
   line number of blank lines: ‘0’: Numerical result out of range`). Upstream declares
   those values in clap (`value_parser!(u64).range(1..=(i32::MAX as u64))`) so the message
   is clap's, and `helper::parse_options` falls back to the defaults with `unwrap_or` for
   anything clap rejected — the option is then silently ignored rather than an error.
   `../NOTES.md` reproduces the reference's messages, and the ported upstream tests carry
   that difference as `// gvnix:` marks.
