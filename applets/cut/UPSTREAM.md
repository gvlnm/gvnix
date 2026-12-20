# `cut` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/cut` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/cut`)

Every item below was read from that tree (`cargo xtask upstream cut --tests` lists the
files, the `uu_app()` and the 83 test functions). No `uucore`/`uu_*` dependency was added
(04 §1): the pure code is copied into `src/upstream/` and the I/O of the rest is rewritten
against the stage. `src/stream.rs` is the one file that is *not* under `src/upstream/` and
not a copy: it is our port of upstream's byte and field loops to a chunk at a time, and
G2's `lint-applet` requires every file in `src/upstream/` to carry upstream's MIT header and
an `// upstream: <path>@<commit>` marker, which a file of our own must not claim. What it
copies are upstream's decisions, and its header names them. The tests come from
`tests/by-util/test_cut.rs` and the fixtures from `tests/fixtures/cut/` — the 13 fixture
files are copies of upstream's, verified against the reference below ("The fixtures are the
reference's").

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `Range`, `Range::merge`, `complement`, `RangeError`, `RangeErrorKind` | `src/uucore/src/lib/features/ranges.rs` | verbatim → `upstream/ranges.rs` | pure. `Clone` added to `Range` because `args::CutArgs` holds a list of them. Left out: `Range::from_str`/`parse`/`from_list` (a `cut` list is parsed per mode, so the messages can say *field* or *byte/character*), `RangeError::render_option_value` and `Invalid` (uutils' `feat_diagnostics` caret output, which the reference does not have), `contain`/`any_overlaps`/`intersect` (no in-scope flag uses them) |
| `Matcher`, `ExactMatcher` | `src/uu/cut/src/matcher.rs` | verbatim | pure byte matcher; `memchr` comes from the API's prelude rather than the `memchr` crate (04 §1) |
| `MbExactMatcher`, `WhitespaceMatcher` | `src/uu/cut/src/matcher.rs` | not needed | the first matches a delimiter that is a whole multi-byte character; the pinned reference matches delimiters byte for byte (measured: `-d <0xA9>` splits `x\xc3\xa9y` inside the é, and rejects a delimiter of more than one byte, so an `ExactMatcher` over that byte is all any argument can ask for). The second is `-w`, which GNU 9.4 does not have |
| `Searcher` | `src/uu/cut/src/searcher.rs` | verbatim → `upstream/searcher.rs` | pure; its `exact_searcher_tests` module came with it, `whitespace_searcher_tests` went with `-w` |
| `split_digits`, `parse_endpoint`, `parse_range`, `parse_range_list`, `list_to_ranges`, `RangeErrors`, `FIELD_ERRORS`, `POSITION_ERRORS`, `ItemError` | `src/uu/cut/src/cut.rs` | adapted → `upstream/cut.rs` | three changes, each marked in the file. (1) **Messages**: the Fluent keys (`cut-error-field-number-too-large`) become the reference's texts, measured with `cargo xtask gnu-run cut -- …`; quoting is `‘…'` via the API's `quote_name(.., Locale)`, not uucore's `'…'`. (2) **Bytes, not `&str`**: a list argument may be any bytes, and the reference quotes a non-UTF-8 one C-style (`cut -b <0xFF>` → `invalid byte/character position ‘\377'`), which a `&str` parameter cannot express. (3) **What a message quotes**: the reference names the rest of the *list* from the byte it stopped at, where upstream names one *item* — see "Differences from the reference" §1 |
| `write_line_bytes` | `src/uu/cut/src/cut.rs` (`cut_bytes`'s per-line part) | adapted → `upstream/cut.rs`, then `#[cfg(test)]` | same range walk (merging runs, the `out_delimiter` only between separate ranges); writes into the buffer `run.rs` emits instead of a `BufWriter`, and does not write the line terminator, which the stage's `Output` owns (04 §4). Kept compiling for the tests only: it is the per-line reference the streaming machine is checked against ("Streaming", below) |
| `write_fields_line` (`cut_fields_with_matcher`), `write_fields_line_implicit` (`cut_fields_implicit_out_delim`) | `src/uu/cut/src/cut.rs` | adapted → `upstream/cut.rs`, then `#[cfg(test)]` | the same two paths, including upstream's reason for keeping them apart: without `--output-delimiter` the line is copied through with its own delimiters, which must not be doubled; with one, the fields are joined by it. The `-s` decision (`has_data`/`suppressed`/`first_field_printed`) is unchanged. One fix, see "Differences from the reference" §4. Kept `#[cfg(test)]` as the equivalence reference |
| `ByteStream`, `FieldStream` | — | fresh → `src/stream.rs` | the two loops above, fed one chunk at a time and carrying their state between chunks (position, field count, delimiter seen, buffered first field, last byte). `FieldStream` also carries what `cut.c`'s `cut_fields()` carries and the per-line port could not see: `buffer_first_field`, `prev`, and the record's `terminated` flag. Every decision is upstream's or the reference's; only the boundary moves. The two ports are run against each other in `src/stream.rs`'s test module: 14 inputs × 12 lists × complement × 3 output delimiters × 2 separators × 8 chunk boundaries for the byte path, and 14 × 12 × complement × 3 delimiters × 3 output-delimiter settings × `-s` × 8 chunk boundaries for the field path — 40,320 comparisons, all equal |
| `cut_fields_newline_char_delim` | `src/uu/cut/src/cut.rs` | adapted | the same special case for a delimiter equal to the record separator (then the whole input is one record whose fields are its lines). It takes the stage's `LineIter` and reports whether a line was produced, so `run.rs` can decide about the terminator; upstream read a `BufReader` and knew EOF |
| `cut_chars`, `CharCut`, `ascii_run`, `printable_range` | `src/uu/cut/src/cut.rs` | not needed | upstream's character-oriented `-c` and its "never split a character" `-b -n` run. The pinned reference treats `-c` as a byte list — `case 'b': case 'c': byte_mode = true;`, `src/cut.c:507-511`, and one `cut_bytes` for both at 586 — in every locale its image has (C, C.UTF-8, POSIX — measured), and ignores `-n` (`case 'n': break;`, `cut.c:536-537`); the spec card pins that (§2). See "Differences from the reference" §2 and the excluded locale tests |
| `cut_bytes`, `cut_fields`, `cut_files`, `uumain`, `get_delimiters`, `delimiter_from_options` | `src/uu/cut/src/cut.rs` | adapted → `run::run`, `run::cut_bytes`, `run::cut_fields` | the loop shape is upstream's (per operand: pick the mode, drive the machine over the input). What changes is the I/O: operands come from `StageIo::open_operands` (authorized, lazy), lines come from `Input::chunks(term)`, output goes to `Output::bytes` (`Flow::Stop` ends the run), errors are reported per operand as the reference does (soft error, next operand, status 1), cancellation is checked per line (04 §9), and `-d` validation happens in `args::parse`, where the reference reports it |
| `options` module, `uu_app()` | `src/uu/cut/src/cut.rs` | adapted → `args::command` | starts from upstream's definitions; the long options are declared in GNU 9.4 `cut.c`'s `longopts` order (line 109) (an ambiguous abbreviation must list its candidates in the reference's order), `-w`/`-F`/`-O`/`--no-partial` are dropped (the reference has none of them), `--help`/`--version` are long-only (`cut -h` is an invalid option), `-n` is kept as GNU's ignored option with no long name, and the help text is GNU's layout with the in-scope option list G11 checks |
| `uumain`'s option handling (`get_mode_arg`, the `-s`/`-d` validity checks, the delimiter building) | `src/uu/cut/src/cut.rs` | adapted → `args::scan` | the values are read from `ctx.args` in argv order, because glibc hands an option the rest of its own token (`-d=` is the delimiter `=`, `-d=,` is a two-character delimiter that GNU refuses, `-f -1` is the list `-1`) and because the order decides *which* error is printed. Upstream fixes only the `-d=` spelling by rewriting argv before clap; the replay gets every spelling at once. The structure (unknown, ambiguous, missing value) is already the core's glibc model (04 §2), which the reference's wording is checked against in `tests/golden/errors.yaml` |
| `-f` field **names** (the gvnix extension, spec card §1) | — | fresh (`args::NameList`, `plan::describe`, `run::cut_projection`) | no upstream equivalent: uutils has no structured input. A list whose items all look like names is kept as a name list and resolved against the input schema at plan time, so that a numeric list still gets GNU's parse and a text input still gets GNU's error |
| `src/schema.rs` | — | fresh | `gvnix.text@1` through `Schema::text()` (spec card §4); no custom fields |
| `src/actions.rs` | — | fresh (small) | one action, `cut.read`, with a `Path` resource per operand (spec card §5). `head`/`cat` do the same |
| `src/platform/*.rs` | — | `os_from_bytes` only | the platform shim the applet needs to build an `OsString` from raw bytes in tests and to quote a non-UTF-8 argument; no platform-specific behaviour beyond that (spec card §6) |
| unit tests in `ranges.rs`, `matcher.rs`, `searcher.rs`, `cut.rs` | the four `src/uu/cut` files | adapted | the same tables, with the reference's quoting; rows that the reference contradicts are listed in "Differences from the reference" |
| `tests/by-util/test_cut.rs` (83 tests) | `tests/by-util/test_cut.rs` | ported (56) | see the two lists below |
| `tests/fixtures/cut/*` | same | verbatim | 13 files: `lists.txt`, `sequences/{byte,field}_*.expected`, `delimiter_specified.expected`, `8bit-delim.txt`. `whitespace_delimited.expected` was not copied: `-w` is not in scope |

## The option loop

`args::parse` does not read the option *values* out of clap's matches; it replays
`ctx.args` in argv order (`args::scan`). Two reasons, both visible in the reference:

- glibc's `-d=`/`-d=,`/`-f=1`/`-b -1` spellings, which clap rewrites away;
- the order of the checks, which decides which error the reference prints
  (`cut -d ab -f 1 -f 2` complains about the delimiter, `cut -f 1 -f 2 -d ab` about the
  lists; `cut --help --definitely-invalid` prints the help and exits 0).

`head`'s record has the same note; the pinned cases are in `tests/golden/errors.yaml`
(`cut-err-order-delimiter-first`, `cut-err-order-list-first`, `cut-err-help-ends-options`).

## The fixtures are the reference's

Upstream's `.expected` files are used unmodified, because they are what the reference
produces. Measured in the pinned container over `lists.txt` with `-b`, `-c`, `-f` and
`-d:` for all six example sequences (`singular`, `prefix`, `suffix`, `range`,
`aggregate`, `subsumed`) and for `delimiter_specified.expected`: byte-for-byte identical.
`-c 2` on `lists.txt` gives `byte_singular.expected` — the direct confirmation that the
reference's `-c` is a byte list.

## Streaming (review follow-up 1, §3)

The card asked for the byte and field paths to run without holding a whole line. They do.
The numbers are peak RSS of the `cut` process (`/usr/bin/time`), taken with the review's
own commands — `head -c 314572800 /dev/zero | tr '\0' a` piped in — so the "before" and
"GNU" columns are the ones in the follow-up note; both builds are release, built the way
`cargo xtask bench` builds them:

| case | before (per line, `c0c40f4`) | after (`src/stream.rs`) | GNU 9.4 |
|---|---|---|---|
| `-c1` | 618,752 KiB | **4,096 KiB** | 1,792 KiB |
| `-d: -f1` | 925,184 KiB | **4,608 KiB** | 1,792 KiB |
| `-d: -f2` | 925,696 KiB | **311,040 KiB** | 308,224 KiB |
| `-d: -f2`, line = `:` + 300 MiB (file) | 925,184 KiB | **4,096 KiB** | 1,792 KiB |

The last row is not a leftover: `cut_fields` keeps the first field in a buffer in exactly
that shape — `buffer_first_field = (suppress_non_delimited ^ !print_kth (1));`,
`src/cut.c:299` — because a field can only be answered once the record says whether it has
a delimiter at all. Our machine makes the same buffer, so it holds the same bytes — per
*field*, not per line. Rows 2 and 4 are the two ways a record escapes the buffer: `-f1`
selects the first field, so it is printed as it arrives rather than held (`print_kth (1)`
is true, so `buffer_first_field` is false), and a record that starts with the delimiter has
an empty first field to hold. Both cost a few MiB on a 300 MiB record where the per-line
code cost 900 MiB. "Never buffers a whole line" is true of the line and cannot be true of a
field whose answer is not yet known; the reference agrees, row for row.

Bounded memory is pinned by pipeline goldens that say it in the expectation:
`cut-bounded-mem` and `cut-bounded-mem-fields` (1 GiB through a pipe, both paths, ≤ 64 MiB
of RSS growth), `cut-bounded-mem-bytes` and `cut-bounded-mem-one-field` (a 300 MiB record
with no terminator, `-c1` and `-d: -f1`, ≤ 64 MiB), and `cut-buffers-field-one-only` (the
same record with `-d: -f2`, ceiling 384 MiB — that one exists to pin what we *are* allowed
to hold, so it fails if the machine ever holds more than a field; the first ceiling of 640
would have passed round 1's 608, which is what the case is for). The harness measures each
stage's peak RSS growth and puts the number in the failure, so a memory regression shows up
as a measurement, not a hang.

G10 stays green: across four runs `cut-1` measured ×1.04–×1.07 and `cut-2` ×0.56–×0.58,
where the per-line code measured ×0.72 and ×0.93. So the field walk gives up about half of
its wall time and the byte path gains about 35%; what is bought is the table above. The gate
table in `PR.md` quotes the run that stands.

Three bugs the review's differential turned up live in this same corner, and the streaming
path is where they are fixed: see the "Differences from the reference" table, rows 3
(upstream prints an unterminated last record's tail twice), 4 (the reference does not always
print a terminator for an unterminated `-z` record — `cut.c:418-419` says when, and a
per-line port cannot see the condition at all), and 5 (`-s` on the
`-d '\n'`/`-z -d ''` path dropped a delimited record that had nothing selected in it, which
upstream's condition does too).

## Excluded upstream tests

All 27 are excluded because they test behaviour the spec card does not put in scope, or
locale semantics the pinned reference does not have. Each row says which, and the
measurement that shows it (`cargo xtask gnu-run cut -- …`, or the container with
`LC_ALL=C.UTF-8`, which is the image's default).

| Test | Reason |
|---|---|
| `test_delimiter_and_whitespace_are_exclusive` | `-w` (`--whitespace-delimited`) is not a GNU 9.4 option: `cut -w -f1` answers `invalid option -- 'w'`, exit 1. |
| `test_whitespace_delimited` | same |
| `test_whitespace_with_explicit_delimiter` | same |
| `test_whitespace_with_byte` | same |
| `test_whitespace_with_char` | same |
| `test_whitespace_delimited_long_and_trimmed` | same |
| `test_whitespace_delimited_trimmed_zero_terminated` | same |
| `test_whitespace_delimiter_unicode_blank` | same, and it also depends on a Unicode blank being a delimiter — locale-dependent |
| `test_fields_merged` | `-F` (merge delimiter runs) is not a GNU 9.4 option: `cut -F 1,2` answers `invalid option -- 'F'`. `-F` and `-w` are upstream's own options (its source describes `--whitespace-delimited=trimmed`, which GNU has no word for) |
| `test_fields_merged_conflicts_with_fields` | same |
| `test_byte_no_split_partially_selected_char` | `-n` ("do not split characters") has no effect in the reference: `cut -n -b 2` on `aéb` prints `\xc3` (the first byte of é) where the test expects nothing. GNU 9.4 documents `-n` as "ignored" |
| `test_byte_no_split_with_output_delimiter` | same |
| `test_field_delimiter_not_split_inside_multibyte_char` | upstream splits fields on characters in a multi-byte locale, so `-d <0xAD>` is refused and a multi-byte delimiter is allowed. The reference rejects a delimiter of more than one byte (`the delimiter must be a single character`, measured in C and in C.UTF-8) and matches it byte for byte |
| `test_emoji_delim` | same: a 4-byte delimiter is accepted by upstream, refused by the reference |
| `test_cut_fields_gb18030_delimiter` | GB18030/UTF-8 locale behaviour: the reference's field splitting is byte-wise in every locale of the image, and `-c` is byte-oriented |
| `test_cut_fields_gb18030_complement_and_gaps` | same |
| `test_cut_fields_single_byte_delimiter_in_mb_locale` | same |
| `test_cut_chars_gb18030` | same; the spec card fixes `-c` as a byte list (§2) |
| `test_cut_chars_gb18030_ranges_and_complement` | same |
| `test_cut_bytes_no_split_gb18030` | same, plus the ignored `-n` |
| `test_cut_chars_utf8` | same |
| `test_cut_chars_utf8_mixed_ascii_lines` | same |
| `test_snippet_points_at_the_inverted_range` | Upstream-only diagnostic: a code snippet with a caret under the offending part of the argument, behind uutils' `feat_diagnostics` feature. The reference prints one plain line plus the usage hint, which the ported `test_plain_message_when_stderr_is_a_pipe` and the `cut-err-*` goldens pin |
| `test_snippet_finds_fields_merged_value` | same, and it is about `-F`, which is not in scope |
| `test_snippet_points_at_the_zero_bound` | same as the first |
| `test_snippet_points_at_the_bound_that_is_not_a_number` | same |
| `test_snippet_ignores_a_file_named_like_the_list` | same |

`test_char_sequence`, `test_unset_locale_is_byte_oriented` and
`test_delimiter_multibyte_rejected_in_c_locale` are **not** on that list: they assert the
byte-oriented behaviour the reference has, and they pass as upstream wrote them (the last
one because a multi-byte delimiter is refused whatever the locale).

## Adapted assertions in the ported tests

Five ported tests assert something the pinned upstream does, which the reference does not.
They are marked `// gvnix:` in `tests/uutils.rs`; the reference's answer is what we assert.
Measured with `cargo xtask gnu-run cut -- <args>`.

| Test | What the reference does |
|---|---|
| `test_range_error_messages` | GNU quotes the argument as `‘…'`, not `'…'` (its `quote()` in a UTF-8 locale). A new row pins the other half of that message: `cut -f 1,x,2` names `‘x,2'` |
| `test_output_delimiter` | `-O@` is dropped from the parameter list: the reference has no short form of `--output-delimiter` (`cut -O : -f1` → `invalid option -- 'O'`). The `--output-del=`, `--output-d=` abbreviations stay — they are glibc's, and the reference accepts them. An added `// gvnix:` block asserts that `--o` is `option '--o' is ambiguous; possibilities: '--only-delimited' '--output-delimiter'`, in the reference's words and order |
| `test_delimiter_with_byte_and_char` | the message is one line, `an input delimiter may be specified only when operating on fields`; upstream wraps it (`…makes sense\n\tonly when…`) |
| `test_read_error` | the reference names the operand that failed to read: `cut: /proc/self/mem: Input/output error`; upstream prints the errno alone |
| `test_byte_sequence`, `test_char_sequence`, `test_field_sequence`, `test_delimiter`, `test_cut_non_utf8_paths`, `test_no_args`, `test_is_a_directory`, `test_no_such_file`, `test_failed_write_is_reported`, `test_too_large` | unchanged assertions; the only edit is mechanical — upstream's `u.code()` is not in the gvnix harness, so the status is read from the result (`.code_is(2)`). `test_cut_non_utf8_paths` and `test_8bit_non_utf8_delimiter` needed `std::os::unix::ffi::OsStrExt` (upstream's `std::os::ffi` alias is gone) and no `wasi_runner` attribute, since gvnix has no WASI target |

Three checks in `tests/uutils.rs` are not upstream's: the `cut -f 1,x,2` row and the `--o`
ambiguity block described above, and the raw-byte quoting case. The `is too large` rows of
`test_range_error_messages` are upstream's own and unchanged apart from the quoting; the
reference refuses those values too (`cut -f
18446744073709551615` → `field number ‘…' is too large`, measured).

## Differences from the reference (fixed in our copy)

Rows 1 and 2 are in the pinned 0.12.0 tree; in our copy they are marked `// gvnix:` in
`src/upstream/cut.rs`. Rows 3 and 5 are upstream's bugs too. Row 4 is a rule upstream never
implements and a per-line port cannot. Each is pinned by unit tests, goldens and the
differential matrix.

What "the reference" means below: GNU coreutils 9.4, read from the release tarball
(`src/cut.c`, 601 lines, and `src/set-fields.c` for the list parser — 9.4 moved `set_fields`
out of `cut.c`). Every line number and every quote in this table was taken from those two
files; every behaviour was then confirmed against the pinned container.

| # | Upstream | The reference, and our copy |
|---|---|---|
| 1 | A bad list item is quoted on its own: `parse_range_list` splits the list into items and the error carries the item's text, so `cut -f 1,x,2` would say `invalid field value ‘x'` | The reference says `invalid field value ‘x,2'` — everything from the byte it stopped at to the end of the argument (measured for `-f x,2`, `-f 1,x,2`, `-f 1,-x,2`, `-f 1,2-1x,3`, `-f q 4`, `-c 1,q,3`; `-f 8,-,2` still prints the bare `-` for "invalid range with no endpoint"). Our parser walks the list by suffix so a message can name the rest of it. Added to `tests/gnu-diff.yaml` (11 rows) and to the ported `test_range_error_messages` |
| 2 | The whole parser takes `&str`: a list argument is any bytes at all, and a `&str` cannot carry one that is not UTF-8, so its quoting can never produce the reference's `‘\377'` | Ours takes `&[u8]` and quotes through the API's `quote_name(.., Locale)`, which is the reference's rule: bytes that are not UTF-8 are C-escaped, text is printed as itself (measured: `cut -b "$(printf '\377')"` → `invalid byte/character position ‘\377'`; `cut -b <c3 bf>` → `‘ÿ'`; the second is the `cut-err-list-non-utf8` golden case). The number rule is unchanged — an overflowing value and `usize::MAX` itself are both "too large", as upstream's `Ok(n @ ..usize::MAX)` arm and the reference agree on; it is only written as an accumulator so that it can run on bytes |

| 3 | An unterminated last record prints its tail **twice**. `write_fields_line` ends its range loop with `if line[line.len()-1] == newline_char { return Ok(()); } break;` — the early return only fires when the record *was* terminated, so otherwise the `break` falls through to the next range and the same tail is printed again | The reference prints it once. Measured by compiling the pinned function as it stands (its own `Searcher`, `ExactMatcher`, `Range` copied out of the vendored tree) and calling it: `write_fields_line(b"f:g:h")` with `-f-7,8 --output-delimiter=X` gives `"fXgXhXh\n"`, while `write_fields_line(b"f:g:\n")` gives the correct `"fXgX\n"`. So upstream answers `fXgXhXh` for `printf 'f:g:h' | cut -d: -f-7,8 --output-delimiter=X`, where GNU answers `fXgXh`. Upstream's tests do not cover an unterminated last record with a list whose ranges only touch. `FieldStream` ends the record at the last range that touched; `write_fields_line` carries the same fix under `#[cfg(test)]` so the equivalence tests compare two correct ports. Pinned by `run::tests::the_last_line_without_its_terminator_prints_the_tail_once`, five `cut-unterminated-*` text goldens, and nine field and byte matrix rows (`-f -7,8`, with and without `--output-delimiter=X`, `-d, -f -7,8 -X`, `-d, -f 3,8,-7 --output-delimiter=,`, `-d' ' -f -2,4- -X`, `-f 1,2 -X`, `-f 1,2 --output-delimiter=`, and the two byte lists `-b 1-2,3 -X`, `-b -1,2 -X`), which also run against the `no-trailing-nl` corpus item |
| 4 | The terminator of an unterminated record. Upstream's field path prints the separator unconditionally after the last record (and `write_fields_line`'s early return is its only view of the question) | `src/cut.c:412-424`, `cut_fields` at the end of a record: `if (c == line_delim \|\| c == EOF) { if (found_any_selected_field \|\| !(suppress_non_delimited && field_idx == 1)) { /* Make sure the output line is newline terminated. */ if (c == line_delim \|\| prev_c != line_delim \|\| delim == line_delim) { if (putchar (line_delim) < 0) write_error (); } … }`. `prev_c` is the byte last read (set at 374, advanced at 391 and 397), and resolving a buffered first field sets `c = 0` at **322** — so with `-z`, where the terminator *is* 0, `prev_c == line_delim` and no terminator is printed. Measured against the reference: `printf 'x:' | cut -z -d: -f2` prints nothing at all (an empty field 2, and no NUL); `printf 'x:' | cut -z -d: -f1 -s` prints `x` with no NUL; `printf 'x:' | cut -z -d: -f1,2` prints `x:` **with** a NUL, because with field 1 selected nothing is buffered and `prev_c` ends as the copied `:`; and `printf ':' | cut -z -d, -f1,2` prints `:` with a NUL, since the record has no delimiter and `prev_c` is its last byte. A per-line port cannot see this: `prev_c` is gone before the line is emitted. `FieldStream` keeps it (its `prev`) and the record's `terminated` flag and applies the rule; `ByteStream` takes the simpler half of it — a byte run always ends at EOF under `-z`, which is what GNU does there, because the last byte read is never the NUL. Pinned by `run::tests::a_last_record_ending_at_its_delimiter_loses_its_nul`, seven text goldens (`cut-z-unterminated-after-delim`, its `-s` variant, `-second-record`, `-not-buffered`, `-field-after`, `-s-two-delims`, and `cut-newline-unterminated-after-delim` for when NUL is *not* the separator), and eleven `-z` matrix rows including `-d '\n'` and `-d ' '` |
| 5 | `-s` on the path where the delimiter **is** the separator (`-d '\n'`, or `-d ''` with `-z`) drops any record with no selected field: `cut_fields_newline_char_delim` ends with `if has_data && !suppressed && (first_field_printed \|\| !only_delimited)` (vendored `src/uu/cut/src/cut.rs:764`) | The reference's test at that point is the first `if` of row 4 — `found_any_selected_field \|\| !(suppress_non_delimited && field_idx == 1)` — and `field_idx == 1` means *no delimiter was consumed*: a record of exactly one field. A record that had a delimiter and holds no selected field is still emitted, empty, with its terminator (and here the second `if` is always true, because `delim == line_delim`). Measured: `printf 'a\nb' | cut -d '\n' -f3 -s` → `\n`; `printf 'a\nb\n' | cut -d '\n' -f3 -s` → `\n`; `printf '\na' | cut -d '\n' -f4- -s` → `\n`; `printf 'a\0b' | cut -z -d '' -f3 -s` → `\0`; and *not* emitted for `printf 'a\n' | cut -d '\n' -f2 -s`, because `src/cut.c:400-408` deliberately does not treat the last separator as a delimiter, so that record has one field. `run::tests::s_drops_only_a_record_of_one_field_when_the_delimiter_is_the_separator`, five `cut-d-newline-s-*`/`cut-z-d-empty-s-*` goldens recorded from GNU, and eight matrix rows. `exh_nl.py` (every input over `{a, T}` up to 6 bytes × 8 lists × `-s`/`--complement`/`--output-delimiter`, for both `-d '\n'` and `-z -d ''`) goes from 400 differing of 8128 to 0 |

The `-c`/`-n`/multi-byte-delimiter/locale rows above are **not** listed here: upstream is
not wrong about those, it implements the behaviour of a later GNU or of a different locale,
which the spec card does not put in scope. Nothing else in `src/uu/cut` was found to
differ: the byte-for-byte comparison of 2466 argument/input combinations in
`cargo xtask gnu-diff cut` (see `tests/gnu-diff.yaml`) is green, as are the 146 generated
edge cases and the 56 ported upstream tests.
