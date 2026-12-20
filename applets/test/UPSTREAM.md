# `test` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/test` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/test`, vendored 2026-12-07).

## Provenance (two code sources, one test file)

- `src/parser.rs` — the expression grammar, **derived from GNU coreutils 9.4
  `src/test.c`, Copyright (C) Free Software Foundation, Inc., GPL-3.0-or-later**
  (08 §2: gvnix is GPL-3.0-or-later, so GNU code is reused under that licence with the
  file naming its source; the header does). It is *not* uutils code and does not live
  under `src/upstream/`.
- `src/upstream/test.rs` — uutils' `Integer` comparison, MIT, kept under its upstream
  header and `// upstream:` marker (08 §1.1).
- `tests/uutils.rs` — the ported upstream tests, MIT header kept.

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `Integer` (`negative`, `digits`, `cmp`, `parse`, `Ord`, `skip_leading_zeros`) | `src/uu/test/src/test.rs` | verbatim (one `// gvnix:` addition) | Arbitrary-precision compare; GNU hands `strintcmp` the digits with trailing blanks still on, so `parse` skips leading/trailing blanks (marked). Same result as GNU `lib/strnumcmp.c` on every input `find_int` admits. |
| `int_cmp` | — | fresh | One-line glue dispatching GNU `binop` operators onto `Integer::cmp` (GNU compares with `<`/`>` around `strintcmp`, not an `Ordering`). |
| `fd_value` | — (GNU `src/test.c`'s `-t` `strtol`/ERANGE check; uutils has no counterpart) | fresh | G12 round 1 removed a wrong "verbatim from uutils" claim on this row: there is nothing to copy from uutils here. A `-t` operand whose digits overflow `i64` is false, as GNU's `strtol(ERANGE)` makes it. Lives in `src/parser.rs` (GPL-3.0-or-later, 08 §2). |
| Grammar: `binop`, `is_bin_blank`, `Parser` (`find_int`, `term`, `binary_operator`, `unary_operator`, `and`, `or`, `expr`, `one_argument`, `two_arguments`, `three_arguments`, `posixtest`), `parse` | GNU `src/test.c` v9.4 (`src/parser.rs`, GPL-3.0-or-later header) | fresh port of the GNU source, GNU source is the authority | GNU v9.4 has no `<`/`>` operators, only space/tab are blanks in `find_int`, and the twelve `binop` words are the whole operator set (measured, see below). uutils' `parser.rs` differs on each of these; GNU wins (08 §1.1). G12 round 1 (S2) added what GNU's C parser does not need: a `MAX_NESTING` depth cap (exit 2, one line, where recursion would overflow) and an iterative `Drop` for `Expr`. |
| `Expr` (tree of operand indices) | — | fresh | GNU evaluates inline while parsing; a tree keeps the operands as indices so error messages quote `argv[argc-1]` byte-exact, and `Expr::file_paths` can enumerate the file operands for the action list (card §5) without re-parsing. Children are `ManuallyDrop` and `Drop` is iterative, so tearing a deep tree down never recurses (G12 round 1, S2). |
| `TestArgs`, `command`, `parse` | `applets/pathchk` template | fresh | gvnix argument shape (`ctx.args` read verbatim, `VERBATIM_ARGS`): clap would eat `-eq`/`-f`/`(`/`]`. The `bracket` flag and `bracket_then_display` are kept for the unregistered `[` name (NOTES.md). |
| `run`, `evaluate`, `file_test`, `file_cmp`, `mtime_cmp`, `stat_opt` | `src/uu/test/src/test.rs` (exit statuses and file branches) | I/O-adapted | `std::fs` → `ctx.fs().check_access` / `ctx.fs().metadata`; a real errno answers `false` (GNU `euidaccess`/`stat`), only a policy refusal (`RunError::Denied`, no raw errno) is a stage error (card §7 pitfall 5). `ProcessIds` for `-O`/`-G`. |
| `actions`, `MANIFEST` | — | fresh | card §5: one `test.read` `ActionClass::Read` per file operand in GNU order, nothing for string/integer tests. |
| `tests/uutils.rs` | `tests/by-util/test_test.rs` | adapted, every change marked `// gvnix:` | Each GNU-wins divergence below changes an assertion; the file keeps the upstream MIT header. |

## Divergences from uutils, measured against GNU 9.4

All measured with `cargo xtask gnu-run test -- …` under `LC_ALL=C.UTF-8` (coreutils 9.4), then encoded in the ported tests.

1. `<` and `>` are **not** binary operators: `test a < b` → `test: ‘<’: binary operator expected`, exit 2. A lone `<`/`>` is a true literal. uutils compares strings with them.
2. `find_int` skips only space and tab (GNU `isblank`): `test 42 -eq $'\n42'`, `$'\x0b42'`, `$'\x0c42'`, `$'\r42'` → `invalid integer`, exit 2. uutils strips all whitespace. `" 42 "`, `"42 "`, `$'\t42'`, `+42`, `007` parse.
3. `test ! -a !` → `test: ‘-a’: unary operator expected`, exit 2 (GNU `three_arguments` takes the `!` branch, `two_arguments` runs `-a` into `unary_operator`). uutils treats `-a` as a literal there.
4. `-nt`/`-ot` with one missing side: GNU is `le && (!re || lt > rt)` / `re && (!le || lt < rt)` (src/test.c) — `f -nt nope` and `nope -ot f` are **true** (measured against the reference with `/etc/hostname` and a missing path, exit 0); both missing is false. uutils treats a missing side the same way `-nt` goes but not `-ot`. The gvnix port follows GNU's exact expressions.
5. `test ( ( != ) )` → `missing argument after ‘)’`, exit 2 (the inner scan finds two words; `two_arguments` runs off the end). uutils succeeds.
6. Operands in messages are quoted `U+2018 … U+2019` (GNU `quote` under `LC_ALL=C.UTF-8`); uutils prints `'…'`. For a byte the locale cannot display, gvnix's `quote_name` escapes it (`\377`) — and GNU does the same: measured directly (`test 1 -eq $'\xff'` → `invalid integer ‘\377’`, exit 2; the full set of six non-UTF-8 operand cases is in `tests/g12_review.rs`, byte for byte against GNU 9.4). G12 round 1 put these cases back after `xtask gnu-run`'s non-UTF-8 argv refusal had left them out.
7. `-t 2` always answers false: the stage's stderr is not a public `is_terminal` hook (only fd 0 via `ParseCtx::stdin_tty` and fd 1 via `Output::is_terminal`). GNU answers `isatty(2)`. G12 round 1 (S3) recorded this as a LIMITATION in NOTES.md; `tests/g12_review.rs::t_fd_above_one_is_always_false` pins the answer.
8. `-t FD` takes a plain integer, not a descriptor name: `-t stdout` → `invalid integer ‘stdout’`, exit 2 (GNU parses the operand as an integer; uutils accepts names in its diagnostics era code). The ported test keeps the message assertion only.
9. Nesting depth: gvnix answers expressions nested more than `MAX_NESTING` (256) levels of `(` with `expression nested more than 256 levels deep`, exit 2 (G12 round 1, S2). GNU stays clean far deeper (measured to roughly 70,000 levels) and dies of its own stack overflow past that (SIGSEGV at 100,000); uutils has no cap at all. The cap keeps a hostile operand from turning into a core dump, in GNU's own failure mode.

## Excluded upstream tests

One name per row; the reason is the same for each group, given once per row.

| Test | Reason |
|---|---|
| `test_bracket_syntax_success` | Drives the `[` applet (`TestScenario::new("[")`), which gvnix does not register yet (`AppletMeta::name` is `test`). The `[` logic lives in `src/args.rs` with unit tests and the `bracket` flag; the tests come back when `[` is registered (NOTES.md). |
| `test_bracket_syntax_failure` | Same as `test_bracket_syntax_success`. |
| `test_bracket_syntax_missing_right_bracket` | Same as `test_bracket_syntax_success`. |
| `test_bracket_syntax_help` | Same as `test_bracket_syntax_success`. |
| `test_bracket_syntax_version` | Same as `test_bracket_syntax_success`. |
| `test_snippet_points_at_the_offending_argument` | Inside upstream's `mod diagnostics`, which prints snippet advice and quoting suggestions. gvnix prints GNU 9.4's one-line message and nothing else (card §7), so there is no advice surface. |
| `test_plain_message_is_the_default` | Same diagnostics reason. |
| `test_extra_argument_points_past_the_expression` | Same diagnostics reason. |
| `test_missing_operand_suggests_quoting_the_variable` | Same diagnostics reason. |
| `test_missing_operand_plain_message_is_unchanged` | Same diagnostics reason. |
| `test_extra_operand_suggests_quoting_the_variable` | Same diagnostics reason. |
| `test_dash_t_advises_about_descriptors_not_comparisons` | Same diagnostics reason. |
| `test_integer_comparison_keeps_its_own_advice` | Same diagnostics reason. |
| `test_bracket_form_reports_under_its_own_name` | Diagnostics reason, and it drives `[`, which is not registered. |

## Upstream bugs found

None — every divergence above is a deliberate GNU-vs-uutils semantic choice, recorded with measurements.