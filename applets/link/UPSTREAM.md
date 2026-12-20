# `link` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/link` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/link`, vendored 2026-12-05)
Tests: `vendor/uutils-coreutils/tests/by-util/test_link.rs` (8 test functions). There is no
`tests/fixtures/link` in the vendored tree — the tests create everything they need with
`at.touch`/`at.write` — so nothing is recorded here beyond the test file itself.

`link` is upstream's smallest utility: `uu_app()` plus a `uumain` that checks the operand
count and calls `std::fs::hard_link`. The approach per item below says which is which. The
overall decision: **the behaviour follows GNU `link.c`** — upstream's only errors are
clap's (`2 values required`) where GNU prints its own operand-count messages (spec card §7
pitfalls 1–2, measured), and the link call must go through the core (04 §7), not
`std::fs::hard_link`.

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `command()` (the option table) | `src/uu/link/src/link.rs:14-53` (`uu_app`) | **adapted** (08 §1.1 approach 3) | Kept: the `FILES` id, `infer_long_args(true)`, `args_override_self(true)`, the `ValueHint::AnyPath`, the `value_parser` for `OsString`. Changed: upstream's `FILES` is `hide(true).required(true).num_args(2)` so *clap* answers a wrong operand count with `2 values required`; GNU prints `missing operand [after ‘a’]` / `extra operand ‘c’` with the Try line (`link.c:132-145`, measured), so the count is left to `parse()` (as in `ln`). `--help`/`--version` are `SetTrue` flags with the ids the core recognises (04 §2) instead of clap's generated ones; the usage lines, the about line, the help strings and the `after_help` text are GNU's (measured). |
| `uumain` / the operand loop | `src/uu/link/src/link.rs:55-71` | **fresh** → `src/args.rs::parse`, `src/run.rs::run` | Upstream's `uumain` is clap's `num_args(2)` plus one `std::fs::hard_link` call and no error handling beyond `report!`. GNU's `main` (`src/link.c:120-157`) checks the counts itself with `quote`-d names and reports the link failure with `quoteaf`-d names, the new name first, and `errno`'s text — so the port keeps GNU's messages (`args.rs` for the counts, `run.rs` for the call), and the link goes through `AuthFs::hard_link` (Read on FILE1, Write on FILE2, the `link.create` class from the manifest) because `std::fs` is forbidden in applets (spec card §1, 04 §7). |
| `error()`, the report of a failing link | — | **fresh** → `src/run.rs` | GNU builds `cannot create link %s to %s` with `quoteaf` (`src/system.h`, `error (EXIT_FAILURE, errno, …)`); the port builds the same string with `quote_name(…, QuoteStyle::ShellEscapeAlways)` and attaches the errno with `ErrRecord::io` (api-0.32), so the record carries path FILE2 and the errno (04 §8). |
| `LinkActions` / manifest | — | **fresh** → `src/actions.rs` | Upstream has no action model; the card's §5 table is the spec: one row, `link.create`, Write, `Path(FILE2)` with the `target` attribute (FILE1). |
| Everything else (schema, plan) | — | **fresh** → `src/schema.rs`, `src/plan.rs` | `Schema::text()` with `line` always present, no rows, `opaque` lowering, no pushdown — the card's §4 verbatim. |

## Excluded upstream tests

None: every one of the 8 upstream tests is ported under its upstream name in
`tests/uutils.rs` (`cargo xtask uutils-tests link` reports 8 ported, 0 excluded, 0
unaccounted). Two are adapted where their expected wording is clap's rather than GNU's:

| Test | Adaptation |
|---|---|
| `test_link_one_argument` | expects clap's `2 values required`; GNU prints `missing operand after ‘…’` + the Try line, exit 1 (measured) — the port asserts GNU's wording. |
| `test_link_three_arguments` | expects `2 values required`; GNU prints `extra operand ‘…’` + the Try line, exit 1 (measured) — the port asserts GNU's wording. |

The other six port verbatim, including `test_link_no_circular`'s
`cannot create link 'x' to 'x': No such file or directory`, which GNU matches word for
word, and `test_link_existing_file`, which the port extends with the inode/link-count
assertions the spec card §7 pitfall 6 asks for.

## Upstream bugs found

None.