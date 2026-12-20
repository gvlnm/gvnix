# `join` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/join` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/join`)

The bar is GNU coreutils 9.4's exact behaviour (card §7). The GNU source was read at
the unpacked GNU 9.4 tree (`src/join.c`, `lib/linebuffer.c`, `lib/memcasecmp.c`,
`src/system.h`); every `src/join.c:…` cite below is a line in that file.

Upstream's `join.rs` is 1170 lines. Its field splitters, its case-folded key comparison,
its empty-key rule and its option *names* are reusable; its reader, its merge loop and its
argument layer are not — the reader and the loop because they hold their own `BufReader`
over `std::io`/`std::fs` and write to the process's stdout (04 §7 forbids both here), the
argument layer because clap's matches lose the two order-dependent parts of join's own
`getopt_long` walk (04 §8, and §"Differences" 5 below). Four upstream answers differ from
the reference; they are listed at the end with the measurement that shows them.

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `enum Sep` / `Separator::field_ranges` (`OneByteSep`, `WhitespaceSep`, `LineSep`) | `join.rs:64-145` | adapted (`src/upstream/join.rs::field_ranges`, `Split`) | one function for the three separators instead of a trait: the reference has one `xfields` with two branches (`src/join.c:264-305`). Upstream's fourth separator, `MultiByteSep` (`:95-110`), has no counterpart: `-t` refuses a separator longer than one byte (`src/join.c:114-118`) — difference 1 |
| `WhitespaceSep::field_ranges` tail | `join.rs:100-101` | adapted (`upstream::join.rs:65-66` carries the `// gvnix:` marker) | the reference returns *before* the last `extract_field` for a line that is blank or all blanks (`src/join.c:286-288`), so such a line has no field at all; upstream pushes one empty field. It is visible through `-o auto`, whose field count comes from a line's field count — difference 2 |
| `CaseInsensitiveSlice::cmp` | `join.rs:274-305` | adapted (`upstream::join::cmp_folded`) | kept whole, but the fold is `toupper` as the reference's `memcasecmp` does (`lib/memcasecmp.c:44-46`, whose comment says it exists so `join -i` agrees with `sort -f`), and only `min(len1, len2)` bytes are compared before the lengths (`src/join.c:218-231`). Upstream folds to lower case, which orders `[` against `a` the other way — difference 3 |
| `Line::get_field` returning `None` past the end | `join.rs:404-412` | adapted (`run::field_bytes` + `upstream::join::key_edge`) | the reference's `key_field` maps "no such field" to a zero-length field and `keycmp` then puts an empty key below every other (`src/join.c:190-217`); a missing field and an empty one are the same value. Upstream's `get_field` answers `None` and `Input::compare` (`:335-342`) puts `None` below `Some("")` — difference 6 |
| the `-a`/`-v`/`-e`/`-1`/`-2`/`-j`/`-o`/`-t`/`-z` ids and help strings | `join.rs:892-1140` (`uu_app`) | adapted (`args::command`) | the ids and spellings are kept verbatim; the long options are declared in GNU's `long_options` order (`src/join.c:115-124`) because the core's ambiguity messages list candidates in declaration order (04 §2), and `--help`/`--version` are plain flags handled in the walk rather than clap actions (the same choice `comm` makes) |
| `uumain`'s option reading (`get_field_number`, the `-v`/`-a` cross-check, the separator parse) | `join.rs:744-890`, `:1140-1170` | fresh (`args::parse`, a `getopt_long` walk) | difference 5: join's optstring starts with `-` (`src/join.c:443`), so options and operands are handled in the order given, and `-j1`, `-j2`, `-o FORMAT` may take the *next operand* as their argument (`src/join.c:340-427`) — `join -o 1.1 2.2 a b` is a two-field format and two files. clap's matches cannot express either; `sort` faces the same and parses the same way |
| `State`/`Repr`'s merge loop, group buffering, unpairable handling | `join.rs:414-660` | fresh (`run::run`) | the algorithm is GNU's step for step (`src/join.c:630-719`), including the group-extension swap that reuses the line which broke the match (`:700-712`); upstream's loop is close in shape but reads one side to its end and holds its own readers, which the linkage contract forbids (04 §4, §7) |
| `Input::compare`, `check_order` gating | `join.rs:629-652` | fresh (`run::order_check`) | same gate as the reference (`src/join.c:398-403`: `check_input_order != DISABLED` and, in default mode, only once a line has been seen unpairable), but the reference's `seen_unpairable` is one flag for both inputs while `issued_disorder_warning` is per input (`:112`, `:417`) — modelled the same way (`run.rs:321-323`, `:588`) |
| `join-error-not-sorted` message construction | `join.rs:643` | adapted (`run::order_check`, `run.rs:394-410`) | the reference passes the line's bytes to `%.*s` (`src/join.c:238-250`): raw bytes, cut at an embedded NUL and at `INT_MAX`; upstream runs `String::from_utf8_lossy` — difference 4, visible in the `nul-bytes` and `invalid-utf8` corpus rows of `tests/gnu-diff.yaml` and pinned by `join-unsorted-nul-line` |
| `Repr::print_line`'s field/filler writing, `-o auto` field counts | `join.rs:225-266`, `:332-373` | fresh (`run::write_pair`, `run::printable_fields`) | same rules as `prfields`/`prfield`/`getprintablefields` (`src/join.c:1094-1183`, `:168-170`): `-e` stands for a *missing* field and for an empty one alike, an empty `-e` value is the same as none, `auto` takes the count from each file's first line, and an explicit field list out of range is clamped, not an error (`join_dec2num`'s `SIZE_MAX` clamp, `:660-663`) |
| `JoinError` (`NoMatchError` …) and `show_error!` | `join.rs:29-60` | fresh (`args::die`, `run::die`, `ErrRecord`) | the core's error port is a record (`ErrRecord`, 04 §5): `<prog>: <message>`, no `Try '… --help'` tail for value errors, `join: <name>: <strerror>` for I/O. The reference's messages are used verbatim, including its quoting (`quote` from `locale-strict.h`) |
| — → `schema.rs`, `plan.rs`, `actions.rs`, `text` rows | — | fresh | gvnix-only: the card's §4/§5 — the generic text row `{line, lineno}`, the `--emit`/`--sql`/`--select` path, the row producer fed by another applet |

`src/upstream/join.rs` carries the MIT header and an `// upstream:` marker with its source
line for each item; the one line that answers like the reference and not like upstream
carries `// gvnix:`.

## Excluded upstream tests

| Test | Reason |
|---|---|
| `test_snippet_points_at_the_failing_field_of_a_list` | upstream-only rendering: it is inside upstream's `#[cfg(feature = "feat_diagnostics")] mod diagnostics`, and it asserts a caret snippet of the command line (`terminal_sim_stderr`). The reference prints the bare message, and the core has no snippet renderer; the bare-message half of that behaviour is ported as `test_plain_message_when_stderr_is_a_pipe`, and the same argument vector is pinned in `tests/golden/errors.yaml` (`join-err-o-bad-field`) |
| `test_snippet_points_inside_a_glued_short_option` | same as above: the assertion is the snippet's column for `-o1.2,0.4`. The glued form itself is not ignored — it is ported through the matrix in `tests/gnu-diff.yaml` (`-j1`-style glued forms) and pinned by `join-j-bare`/`join-j1-deferred` in the text suite |

## Upstream differences from the reference (found, kept as the reference's)

Numbered as upstream's file order, not by severity. All measured with `cargo xtask gnu-run
join -- …` (the pinned coreutils 9.4) against upstream's own expectations in
`tests/by-util/test_join.rs`; the same commands run in the differential matrix and in the
golden suites of this branch.

| # | Difference | Evidence | What this applet does |
|---|---|---|---|
| 1 | `-t` accepts a separator of several *characters* and splits on that string | upstream `test_join.rs`'s `multibyte_sep` (`-t§` joins) and `join_emoji_delim_inner_key`, and `MultiByteSep` (`join.rs:95-110`) | refused, as the reference does (`src/join.c:114-118`): `join: multi-character tab '§'` with the value quoted by `quote`. Ported with the reference's answer, marked `// gvnix:` |
| 2 | an empty line has one empty field, whichever separator is in use | upstream pushes the tail range in `WhitespaceSep::field_ranges` and `OneByteSep::field_ranges` (`join.rs:100-101`, `:88-94`); the reference's `xfields` returns at `if (ptr == lim)` before either branch (`src/join.c:277-278`), so an empty line has **no** fields at all | the reference's count: a unit test of each `Split` asserts the empty line, and the text cases `join-t-empty-first`, `join-t-empty-middle`, `join-t-empty-pair`, `join-t-auto-empty-first-e`, `join-header-empty-header` and `join-z-empty-record` record what that count changes — the fields `prfields` walks, `-o auto`'s count of the first line, and the `-e` fillers |
| 3 | `-i` folds to lower case | upstream `CaseInsensitiveSlice::cmp` (`join.rs:279-305`) lowercases; the reference calls `toupper` (`lib/memcasecmp.c:44-46`) | upper-case fold, so `join -i` agrees with `sort -f`: a file ordered `a`, `[` is accepted (`--check-order`, exit 0) — the new text case `join-i-fold-up` shows the reference refusing the other order |
| 4 | the `is not sorted:` diagnostic carries the line through `String::from_utf8_lossy` | upstream `join.rs:643`; the reference passes the bytes to `%.*s` (`src/join.c:238-250`) | raw bytes to the error port, cut at an embedded NUL (what `%.*s` writes) and at `INT_MAX`: the `nul-bytes`/`invalid-utf8` rows of `tests/gnu-diff.yaml` are identical, and `join-unsorted-nul-line`, `join-z-unsorted` pin it |
| 5 | clap's parser loses join's order-sensitivity: `-j1`/`-j2`/`-o` taking the next *operand*, options after operands, and the operand list `add_file_name` keeps | upstream parses with clap (`join.rs:744-890`); the reference walks `getopt_long` with an optstring that begins with `-` (`src/join.c:990-1135`) and re-reads operands as option values (`:944-987`), including a `-o` list that continues across arguments | the same walk, over `ctx.args`: `join-o-format` (a blank-separated list in one argument), `join-j1-deferred`, `join-j-bare`, `join-options-after-operands`, and the list spread over operands — `join-o-list-across-operands`, `join-j1-after-operand`, `join-j2-after-operand`, `join-o-key-after-operand`, `join-o-operand-is-field-spec`, `join-o-list-then-flag` |
| 6 | a field the line does not have and a field that is present but empty are different keys | upstream's `Line::get_field` answers `None` past the end (`join.rs:404-412`) and `Input::compare` orders `None` below `Some("")` (`:335-342`); the reference's `key_field`/`keycmp` (`src/join.c:190-217`) make both a zero-length field, which compares equal to the other | two lines whose second field is missing and whose second field is empty join with each other under `-t, -j 2` — the text case `join-key-missing-vs-empty` records it: `,b,d`, `,c,d` |

## Upstream bugs found

None filed against upstream. Differences 1–4 are places where upstream deliberately
implements its own behaviour rather than the reference's, and this applet follows the
reference because that is the bar (card §7); each is marked `// gvnix:` at the line and
asserted by a ported test, so upstream can see what a fix would change.
