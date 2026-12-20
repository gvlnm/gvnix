# `tsort` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/tsort` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag `0.12.0`; `vendor/uutils-coreutils/src/uu/tsort`). Behaviour reference: GNU coreutils 9.4

Two of upstream's three source files are in `src/upstream/` (`graph.rs` = upstream's
`tsort.rs` graph plus its `interner.rs`; `parser.rs` = upstream's `parser.rs`), each with the
MIT header, an `// upstream:` marker and a Kept/Changed block at the top. Everything below is
that list per item, with what a reviewer cannot see from the file headers.

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `graph::Graph` (fields: byte arena, per-node predecessor count, successor list, `pred`/`succ`/`top`/`next`/`qlink` arrays) | `src/uu/tsort/src/tsort.rs:205-240` (`struct Node`, `struct Graph`) | adapted | Same job (interned names, one count and one successor list per node). The fields are GNU's algorithm-T arrays (`tsort.c`'s `pred`, `succ`, `top`, `qforw`, `qback`, `NIL`), because the order of the output and the order a loop is broken in come from those arrays, not from the container choice. |
| `graph::Sym`, the byte interner, `Graph::name`, `Graph::finish_interning` | `src/uu/tsort/src/interner.rs` (`ByteInterner`, `Sym`) | adapted | Kept raw-byte names (no UTF-8 assumption — see difference 5), `Sym = usize`, and the drop-the-lookup-table step after the last token. Upstream's table is `hashbrown`/`rustc_hash`; spec card §11 allows no dependency beyond `gvnix-applet-api`, so this file has its own open-addressed table hashed with FNV-1a (`fnv`, `next_sym`). |
| `graph::Graph::new`, `Graph::add_token`, `Graph::nodes`, `Graph::odd_tokens` | `tsort.rs:222-251` (`Graph::new`, `add_edge`) and `uumain`'s pair loop; GNU `tsort.c`'s `insert_value`/`add_edge` | adapted | Upstream's `add_edge` and GNU's `add_edge` do the same thing (a self-pair makes a node and no edge, which is why `a a` is not a loop). The pairing and the odd-token flag live here rather than in the caller, so the caller is just `Tokens → add_token` and GNU's "odd number of tokens" check has one home. |
| `graph::Graph::toposort` | `tsort.rs:269-369` (`run_tsort`, `find_next_node`, `find_and_break_cycle`) | adapted | This is where GNU wins (card §7.2). Upstream refills the zero-predecessor queue only from the node freed by breaking a loop; GNU's T4 rescans every node each round. Upstream breaks a cycle with a DFS from the queued node; GNU's `detect_loop` walks the `qlink` chain and retraces it. Upstream appends successors, GNU's `record_relation` prepends them, which is also the order a loop is broken in. All three change printed order and loop membership on some inputs, so the walk is GNU's, not upstream's. |
| `graph::Sink` (`node`, `loop_reported`, `loop_member`) and `graph::Stopped` | — (upstream prints inside `run_tsort` with `uucore::show!` and returns `UResult<()>`) | fresh | 04 §9: a stage writes through `StageIo` and must stop when the downstream goes away or the run is cancelled. Printing from inside the algorithm would also lose GNU's split (nodes to stdout, loop members to stderr) and its `Stopped` signal, so the algorithm reports to a sink. |
| `parser::Tokens::feed`, `parser::Tokens::finish`, `parser::is_delimiter` | `src/uu/tsort/src/parser.rs:9-70` (`for_each_token`, `is_delimiter`) | adapted | Delimiter set (`' '`, `'\t'`, `'\n'` — card §7.1), the `memchr3` search, the `pending` buffer across chunk boundaries and the inner walk are upstream's, names included. Upstream owns its reader (`R: BufRead` with `fill_buf`/`consume`); a stage gets chunks from `StageIo`, so the one loop is cut into `feed` (per chunk) and `finish` (the tail), which is also what separates a read error from end of input. |
| `args::command`, `args::options` | `tsort.rs:112-136` (`uu_app`), `mod options` | adapted | Ids, long names and `infer_long_args(true)` kept (glibc matches `--he`). Dropped: `-w` (difference 2), clap's `-h`/`-V` (difference 1), `uucore::translate!` texts (08 §2: the texts are ours), `default_value("-")` and `num_args(1..)` — the operand list is left empty so `StageIo::open_operands` decides what "no operand" reads (04 §9). |
| `args::parse` (the extra-operand refusal) | `tsort.rs:34-52` (`uumain`: take the first operand, a second is an error) | adapted | Same rule, GNU's text: `extra operand %s` with `quote()` on the *second* operand (difference 3), exit 1 plus the core's `Try 'tsort --help'` line. |
| `args::first_display` | — | fresh | Upstream leaves `--help`/`--version` to clap, which cannot answer glibc's order (`--help --version` is the help, `--version --help` the version; an option after an operand still wins). `ParseCtx::args` (api-0.4) is the argv the core walked, so the applet can reproduce the loop GNU ran. |
| `args::help_text`, `args::version_text` | `uu_app`'s `about`/`help_template`/`version` | adapted | clap renders the help from the same command definition (so G11's "every in-scope option is named" holds); the texts are gvnix's, not GNU's nor uucore's (08 §2). |
| `run.rs` (operand loop, chunk read, `read error`/`No such file` texts, `quotef` style, exit codes) | `uumain`'s open/`process_input` and `Graph::run_tsort`'s printing | fresh | `StageIo::open_operands`, `soft_error` and the `out()`/`err()` writers are the core's vocabulary (04 §9); upstream's are `uucore`'s `map_err_context`/`show!`. |
| `plan.rs`, `schema.rs`, `actions.rs`, `lib.rs`, `platform/*` | — | fresh | Linkage (04 §2-§9): card §4 (opaque lowering, `gvnix.text@1`), §5 (`tsort.read`), §6. |
| `LoopNode`, `Error` (`impl UError`), `process_input`, `remove<T>` | `tsort.rs:142-203`, `error.rs` | not ported | Diagnostics and exit status are the core's job (04 §9), and `LoopNode`'s `Display` prints node names lossily (difference 5): ours keeps the bytes. |

## Excluded upstream tests

| Test | Reason |
|---|---|

None: all 25 test functions of `tests/by-util/test_tsort.rs` are ported into
`tests/uutils.rs` under their upstream names and all 25 run
(`cargo xtask uutils-tests tsort`: *25 upstream tests, 25 ported, 0 excluded, 0 unaccounted*).
Four are ported against the reference's expectation rather than upstream's, each marked
`// gvnix:` (or `// Adapted:`) at the assertion:

- `test_version_flag`, `test_help_flag` — differences 1: GNU 9.4's `tsort` has no option with
  a letter at all, so upstream's "short and long print the same thing" cannot hold. What the
  reference does answer is asserted instead (both letters refused with `invalid option -- 'h'`
  / `-- 'V'`, exit 1; `--help`/`--version` print and exit 0). The same refusals are pinned by
  the goldens `tsort-err-invalid-option-h` and `tsort-err-invalid-option-V`.
- `test_multiple_arguments`, `test_only_one_input_file` (through
  `TSORT_EXTRA_OPERAND_ERROR`) — difference 3: GNU puts the operand through `quote()`, so the
  quotes are ‘these’, not `'these'`.
- `test_long_loop_no_stack_overflow` — same expectation (a loop over every node is reported on
  stderr, exit 1, no crash), at 3 000 nodes instead of upstream's 100 000. A pure cycle is
  quadratic in GNU too: the reference takes 85 s at 100 000 (NOTES.md "the slope of a pure
  cycle"), which no unit-test gate can wait for.

## Upstream differences found

Measured at the pinned reference (`cargo xtask gnu-run tsort -- …`, GNU coreutils 9.4) and at
the vendored upstream source at the pinned commit. Where they differ, GNU's answer is what
`src/` produces; G5's `gnu-diff` compares the two implementations row by row.

1. **`-h` and `-V`.** Upstream: clap's automatic help/version flags, both exit 0. GNU 9.4:
   `tsort: invalid option -- 'h'` / `-- 'V'`, `Try 'tsort --help' for more information.`, exit
   1 (measured). Card §2/§3: only `--help`/`--version` are in scope.
2. **`-w`.** Upstream declares a hidden `-w` no-op "needed for POSIX compatibility"
   (`tsort.rs:119-124`). GNU 9.4 has no `-w`: `tsort: invalid option -- 'w'`, exit 1
   (measured; card §3). Not implemented.
3. **The extra operand's quotes.** Upstream formats `operand` with `OsStr::quote()`; GNU 9.4
   uses `quote()`, which in the container's C locale prints ‘curly’ quotes. Its own
   `TSORT_EXTRA_OPERAND_ERROR` expects the straight form.
4. **The order of the output and of a loop's members.** Upstream's `run_tsort` is not
   `tsort.c`'s Algorithm T: its queue is refilled only from the node freed by a loop break
   (`tsort.rs:307-316`), its successors are appended (`tsort.rs:241-250`), and a cycle is
   found by a DFS (`find_and_break_cycle`, `tsort.rs:343-369`). GNU's T4 rescans all nodes each
   round, `record_relation` prepends, and `detect_loop` walks the `qlink` chain. Upstream's 25
   tests do not separate the two (every ported cycle test passes with upstream's own expected
   text), but they are different orders where they do. `graph.rs` is GNU's algorithm on
   upstream's data structures for that reason.
5. **Lossy node and operand names.** `uumain` builds its graph key with
   `input.to_string_lossy()` (`tsort.rs:54`) and prints loop members through
   `LoopNode`'s `Display`, which lossily decodes them (`tsort.rs:138-150`). Upstream's own
   `test_tsort_non_utf8_paths` covers the operand, not the printed name. Ours keeps `OsString`
   operands and `&[u8]` names end to end; the ported `test_invalid_utf8_input` and
   `test_tsort_non_utf8_paths` pass, and G2's lint enforces the no-lossy rule.
6. **A directory operand.** Upstream special-cases it on Windows only (`uumain`'s
   `#[cfg(windows)]` block) and otherwise lets `open` succeed and the first `read` fail; the
   message is uucore's `map_err_context` text. GNU 9.4 reports
   `tsort: DIR: read error: Is a directory`, exit 1, on every platform, which is what
   `run.rs` does (ported `test_error_on_dir`, golden `tsort-err-dir`).

## Upstream bugs found

None. (Difference 4 is a design difference, not a bug: upstream's output is a valid
topological order, just not the one GNU prints.)
