# `comm` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/comm` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/comm`)

The bar is GNU coreutils 9.4's exact behaviour (card §7). Upstream's `comm.rs` is 420 lines:
its option table, its column indentation, its separator rules and its summary line are
reusable; its reader, its order checker and its merge loop are not — the first because it
holds its own `BufReader` over `std::fs`/`std::io` (04 §7 forbids that here), the other two
because they answer differently from the reference (proved below). The GNU source was read at
the reference GNU 9.4 tree (coreutils-9.4.tar.xz, `src/comm.c` and
`lib/linebuffer.c`; same file as `~/cache/gnu-src/coreutils-9.4`, sha256
`2c0cba38dd3b66…`), and every `src/comm.c:…` cite below is a line in that file.

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `mod options` | `comm.rs:25-38` | verbatim (`src/upstream/comm.rs`, `pub mod options`) | the option ids; only the two positional ids are replaced by one `operands` argument, so `parse` can give the reference's own operand messages |
| `uu_app()` → `args::command()` | `comm.rs:345-420` | adapted | kept the option ids, the short/long spellings, the help strings (identical to `locales/en-US.ftl`) and `infer_long_args`; long options **reordered to GNU's `long_options`** (`src/comm.c:90-98`) because the core's ambiguity messages list candidates in declaration order (04 §2); `--check-order`/`nocheck-order` are **not** `conflicts_with` (difference 3); no `default_value` for the separator — `column_separator` answers the empty case as the reference does; the two operands are one `num_args(..)` argument; `--help`/`--version` are declared as plain `SetTrue` flags rather than left to clap's `ArgAction::Help`/`Version`, which upstream does and which answers them before `parse` can order them against a value error (review round 1, REQUIRED 1) |
| `uumain`'s `all_delimiters` loop and `"" => "\0"` | `comm.rs:321-341` | adapted (`upstream::comm::column_separator`) | the reference compares the raw values with `STREQ` and turns an empty value into a NUL byte (`src/comm.c:474-479`); the message is the reference's, without upstream's word "conflicting" (difference 1) |
| `line_cmp` | `comm.rs:60-71` | adapted (`upstream::comm::line_cmp`) | upstream's comment is kept — the comparison must use the same order `sort` used. The collator is the core's (`Collation`, 02 §11.1) instead of uucore's process-global one, so there is no `use_locale` flag to thread |
| `comm()`'s `width_col_1`, `width_col_2`, `delim_col_2`, `delim_col_3` | `comm.rs:166-170` | adapted (`upstream::comm::Columns::new`) | same rule, expressed once for all three columns (`writeline`, `src/comm.c:171-197`) |
| `write_line_with_delimiter` | `comm.rs:148-156` | adapted (`Columns::write`) | writes to any `io::Write` — the stage's output, the text formatter's `TextWriter`, or the fast path's byte batch (04 §9.1). The terminator is written here because our reader strips it, while upstream keeps it in the line buffer |
| the `--total` line | `comm.rs:264-272` | adapted (`Columns::write_total`) | the format is upstream's and the reference's: `<n1><sep><n2><sep><n3><sep>total<line-ending>`, never indented, the summary ending with the line delimiter (`src/comm.c:393-415`) — spec card §7.2 |
| `Input`, `LineReader`, `open_file` | `comm.rs:73-146, 289-303` | fresh (`run::Side`) | reads through `StageIo::open_operands` and `Input` (04 §4); a reused chunk buffer and no per-line allocation (G10: with `Input::lines` the card's benchmark was 2.15× GNU, now 0.45–1.09×) |
| `OrderChecker::verify_order`, `should_check_order` | `comm.rs:54-63, 116-146, 191-199` | fresh (`run::Side::checked_pair` and the check in the loop) | difference 2 and 4: the reference gates the check on `seen_unpairable` (`src/comm.c:221-223`), never consults whether the two operands name the same file, warns at most once per input, and keeps going in default mode |
| `comm()`'s merge loop | `comm.rs:158-287` | fresh (`run::run`) | difference 2: upstream `break`s out of the loop at the first disorder, so it stops printing; the reference continues to the end of both inputs (`src/comm.c:303-387`) |
| `uumain`'s `try_init_collator` | `comm.rs:307-310` | fresh (`Collation::from_ctx`) | the core's one collator, read from the run context (04 §4) |
| `uumain`'s file opening and its error mapping | `comm.rs:313-319` | fresh (`run::sides`) | through `open_operands` (authorization, `-` = the stage input); the reference opens FILE1, reads its first line, only then opens FILE2 (`src/comm.c:282-301`), and reports the name with `quotef` and exits |
| — → `schema.rs`, `plan.rs`, `text.rs`, `actions.rs` | — | fresh | gvnix-only: the card's §4 schema, the `--total` side row, the row/text contract (04 §9), the §5 action |

`src/upstream/comm.rs` carries the MIT header and a `// upstream:` marker per item; each line
that answers like the reference and not like upstream carries `// gvnix:`.

## Upstream differences from the reference (found, kept as the reference's, listed for upstream)

All measured with `cargo xtask gnu-run comm -- …` (the pinned coreutils 9.4) and against
upstream's own expectations in `tests/by-util/test_comm.rs`.

| # | Difference | Evidence | What this applet does |
|---|---|---|---|
| 1 | The "multiple output delimiters" message. Upstream: `comm-error-multiple-conflicting-delimiters` ("multiple **conflicting** output delimiters specified"), its own comment says it "intentionally deviate[s] from the GNU error message". | `comm: multiple output delimiters specified` (`src/comm.c:476`), exit 1 | `column_separator` returns the reference's text; golden `comm-err-multiple-delimiters*`, ported test `output_delimiter_multiple_different` |
| 2 | The order check and the merge. Upstream stops the merge at the first disorder and — in default mode — checks whenever the two operands are not the same file; the reference checks only after an unpairable line has been seen (`src/comm.c:221-223`), warns at most once per input, never looks at the operand names, and keeps going. | `comm bad1 bad2` with `bad1`=`e d b a`, `bad2`=`e c b a`: the reference prints 7 lines and exits 1 with both warnings; upstream's loop stops after the first disorder. `comm defaultcheck_unintuitive_1 defaultcheck_unintuitive_2`: reference exit **0**, no stderr; upstream's test asserts `fails()`. | the merge and the checks are fresh code following `src/comm.c:303-387`; ported tests `check_order`, `unintuitive_default_behavior_1` carry the reference's expectations with `// gvnix:` marks |
| 3 | `--check-order` with `--nocheck-order`. Upstream declares them `conflicts_with`, so giving both is a clap error; the reference assigns `check_input_order` on every occurrence (`src/comm.c:465-472`), so the last one wins. | `comm --check-order --nocheck-order u y` → no check, exit 0; `comm --nocheck-order --check-order u y` → fatal, exit 1 | both flags are plain options; `args::check_order` takes the last occurrence from the arguments the core was given |
| 4 | Which input a disorder is blamed on. Upstream's `check_order` compares *current against previous* and checks its two checkers in an order that blames file 2; the reference compares *previous against current* for the input it just stepped (`src/comm.c:372-373`). | `comm --check-order bad1 bad2` → `comm: file 1 is not in sorted order` | the fresh order check takes the pair from the input being stepped; ported test `check_order` carries the reference's message |

No upstream *code* bug was found: the four items are behaviour differences between upstream
and the reference, all already visible in upstream's own test expectations (two of which had
to be changed to the reference's, and one of which upstream marks `#[ignore]`).

## Excluded upstream tests

None: all 46 test functions of `tests/by-util/test_comm.rs` are ported into
`tests/uutils.rs` under their upstream names, and all 46 run. `cargo xtask uutils-tests comm`
reports "46 upstream tests, 46 ported, 0 excluded, 0 unaccounted".

One test was ported with upstream's `#[ignore = "This is too weird; deviate intentionally."]`
kept: `output_delimiter_multiple_different_prevents_help`, which expects
`comm: multiple output delimiters specified` and exit 1 for
`--output-delimiter=word --output-delimiter=other --help a b` — upstream fails it for the same
reason we did, because its option loop reports the pair before it reaches `--help`
(`src/comm.c:474-479` inside the loop at `src/comm.c:447`). Review round 1 showed the applet can
order those two checks itself (CONTRACT_REQUEST.md §1), so the attribute is gone and the test passes
with upstream's own expectation.

Three ported tests carry the reference's expectation instead of upstream's, each marked
`// gvnix:` at the assertion: `check_order` (difference 4), `unintuitive_default_behavior_1`
(difference 2), `test_comm_arg_error` (the reference's operand messages, pinned by
`comm-err-usage-extra-operand` and `comm-err-usage-one-operand`).

## Reading of the upstream sources

`vendor/uutils-coreutils/src/uu/comm/src/comm.rs`,
`vendor/uutils-coreutils/src/uu/comm/locales/en-US.ftl` (the help and error strings), and
`vendor/uutils-coreutils/tests/by-util/test_comm.rs` — all at the pinned commit, which
`cargo xtask vendor-check` keeps equal to `vendor/CHECKSUMS.sha256`.
