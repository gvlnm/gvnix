# `expr` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/expr` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/expr`, vendored 2026-12-06)

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| BRE→ERE transpiler, `is_end_of_expression`, `verify_range_quantifier`, `check_posix_regex_errors`, `transpile_bre_to_ere` | `src/uu/expr/src/syntax_tree.rs` | adapted, in `src/upstream/bre.rs` | Verbatim apart from a local `BreError` enum so the diagnostic texts are GNU's; used only on the back-reference fallback (spec card §11) because the core's `PosixRegex` rejects `\1`. |
| `Parser`, `AstNode`/`AstNodeInner`, `NumOrStr`, precedence climbing | `src/uu/expr/src/syntax_tree.rs` | adapted, in `src/engine.rs` | The iterative `Node`/`NodeInner` + iterative eval and `Drop` are upstream's stack-overflow guard (GHSA-gr9g-xjfw-pqfw); the evaluator itself evaluates as it parses, like GNU, so `(` `1` `/` `0` reports division by zero rather than the missing parenthesis. |
| `is_truthy`, `|`/`&` semantics | `src/uu/expr/src/syntax_tree.rs` | adapted, in `src/engine.rs` | GNU: `'' | ''` prints `0`, not the empty string (spec card §7.6); upstream prints the empty string. |
| Integer parsing | `src/uu/expr/src/syntax_tree.rs` | adapted, in `src/engine.rs` | GNU's rule: an optional `-` then digits (`+1` is not an integer); upstream accepts a leading `+`. |
| Locale-aware string ops (length, substr, comparison collation) | `src/uu/expr/src/locale_aware.rs` | adapted, in `src/engine.rs` | Counts one per valid UTF-8 sequence and one per invalid byte, like GNU in a UTF-8 locale; collation via the core's `Collation`. |
| Arithmetic | — | fresh, `num-bigint` | Upstream parses numbers into `BigInt` too, but GNU 9.4's error texts and exit codes are the contract; the engine is written against the spec card §7. |
| `match_expr` (`:` operator) | `src/uu/expr/src/syntax_tree.rs` | adapted, in `src/engine.rs` | The core's `gnu::posix_regex` (Dialect::Basic) replaces glibc, with upstream's transpiler only for back-references; `glibc_pattern` folds in the lenient `\{…\}` rules measured against GNU 9.4, and a match must start at offset 0. |
| Error diagnostics, usage text | `src/uu/expr/src/diagnostics.rs` | fresh, in `src/engine.rs` and `src/run.rs` | GNU's texts and exit codes (2 for usage and errors, 1 for a null or 0 result, 3 for a write error); upstream's snippet machinery has no GNU counterpart. |
| Argument handling | `src/uu/expr/src/expr.rs` | fresh, in `src/args.rs` | `VERBATIM_ARGS`: a lone `--help`/`--version` is handled, one leading `--` is dropped, every other leading `-` is an operand (GNU's `expr -1` arithmetic). |

## Excluded upstream tests

| Test | Reason |
|---|---|
| `test_snippet_points_at_the_unexpected_argument` | Tests uucore's `diagnostics` module helpers (terminal-simulated snippets), an internal module with no GNU counterpart; the GNU-visible behaviour is covered by the ported `test_se*` tests and the golden `expr-syntax-errors*` cases. |
| `test_snippet_points_at_the_dangling_operator` | Same as above. |
| `test_snippet_points_at_the_non_integer_operand` | Same as above. |
| `test_unclosed_parenthesis_points_at_the_last_operand` | Same as above. |
| `test_errors_without_a_position_stay_plain` | Same as above. |
| `test_snippet_points_at_the_operand_that_failed_not_its_twin` | Same as above. |
| `test_computed_operand_stays_plain` | Same as above. |
| `test_plain_message_is_the_default` | Same as above. |
| `test_exit_with_3_write_error` | Needs uutils' `set_stdout` (redirect a file handle into the child), which `gvnix-test` has no equivalent of; the same behaviour is covered by the golden `expr-write-error` case (`expr 1 > /dev/full`, exit 3, `expr: write error: No space left on device`). |

## Upstream expectations that are not GNU's

| Test | Upstream expects | GNU 9.4 (kept by the port) |
|---|---|---|
| `test_parenthesis`, `test_length`, `test_substr`, `test_se0`–`test_se6` | syntax-error operands quoted as `'x'` | quoted as ‘x’ (the reference container's UTF-8 locale) |
| `test_missing_closing_parenthesis_reports_syntax_error` | `expecting ')' after '0'` | `division by zero`: GNU evaluates as it parses and reaches the division first |

## Upstream bugs found

None.