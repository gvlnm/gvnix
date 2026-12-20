# `paste` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/paste` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69`
(tag 0.12.0; `vendor/uutils-coreutils/src/uu/paste`). The reference for every
behaviour decision is GNU coreutils 9.4 `src/paste.c` — read from the local copy
(GNU 9.4's `src/paste.c`); line numbers below are from it.

## Approach per function

| Function / item | Upstream file | Approach | Reason |
|---|---|---|---|
| `mod options` (`DELIMITER`, `SERIAL`, `ZERO_TERMINATED`) | `src/uu/paste/src/paste.rs` | **verbatim** into `src/upstream/paste.rs` | pure constants; only `FILE` ("file") becomes one `operands` positional so `run` can walk the operands in the reference's order, and `HELP`/`VERSION` ids are added for the flags `parse` turns into `Display` (04 §2) |
| `parse_delimiters` | same | **adapted** (`upstream::paste::parse_delimiters`) | escape set and structure kept; stepping is BYTE-wise, not `uucore::i18n::charmap::mb_char_len` (see "Upstream bugs found"); no `uucore::os_str_as_bytes` (caller passes the operand's bytes) and the function returns GNU's `collapse_escapes` flag instead of a `USimpleError` — `args.rs` builds the message from the argument itself |
| `DelimiterState` (NoDelimiters/One/Multiple machine) | same | **fresh, and smaller** (`upstream::paste::delimiter_at`) | with BYTE delimiters whose cycle restarts at every row (`paste.c:221`) / every operand in serial mode (`paste.c:364`), the state is exactly `delims[i % len]`; a machine would only re-encode that |
| `uu_app()` | same | **argument definition** (08 §1.1 approach 3) | started from it: same short/long names, `infer_long_args`, `args_override_self`, `allow_hyphen_values` on `-d`; differences: the declaration order of GNU's `long_options` (`paste.c:71-77`, the core's ambiguity messages list candidates in declaration order), GNU's English help text (`paste.c:417-450`) instead of the localized template, `--help`/`--version` as flags (head's pattern), no `default_value` on `-d` (the reference's default is assigned in the loop, `paste.c:454`), no `default_value("-")` on the operands (the reference appends `-` after the loop, `paste.c:496`; `open_operands` answers it) |
| `paste()` (the parallel/serial merge), `InputSource`, `remove_trailing_line_ending_byte` | same | **fresh** (`src/run.rs`) | upstream owns `std::fs`/`stdin`/`stdout` and reads `read_until` per line into one output buffer; the stage needs `io.open_operands` (authorized, lazily opened like `paste.c:197-205`), per-column chunk readers (G10), `soft_error` per file like the reference's `error (0, …)` (G8), `Flow::Stop`/cancellation (G7), and the exact `delbuf` position semantics (`paste.c:279-300`) upstream doesn't model |
| `write_single_input_source` | same | **adapted**, kept as `run::paste_one` | the single-operand streaming answer (input through, final terminator added when missing) is the reference's shape too (`paste.c:217-321` with `nfiles == 1`); adapted to `Input.chunks` + the port, with `Flow::Stop` |
| `main`'s delimiter-list error, quoting | same | **adapted in `args.rs`** | same message text; quoting is GNU's `c-maybe` on the raw argument (`paste.c:505-506`: `quotearg_n_style_colon (0, c_maybe_quoting_style, …)`; the comment at `paste.c:502-503` says why not `quote()`) — `quote_delim_arg` implements that rule; upstream quotes via its own translate() strings |
| `text.rs` `ZeroRows` | — | **fresh** | a gvnix-core piece (04 §9: `-z`'s rows must render with NUL terminators, like `rev`'s `-0` formatter), not something upstream has |

## Excluded upstream tests

None: all 21 tests of `vendor/uutils-coreutils/tests/by-util/test_paste.rs` are
ported into `tests/uutils.rs` under their upstream names (`cargo xtask uutils-tests
paste`: 21 ported, 0 excluded, 0 unaccounted). Five of them carry the reference's
expectations instead of upstream's, marked `// gvnix:` in the file — see the bugs
below; none needed an exclusion.

## Upstream bugs found

Upstream treats a multibyte character in the `-d LIST` as ONE delimiter
(`parse_delimiters` steps with `uucore::i18n::charmap::mb_char_len`); the
reference collapses the list byte by byte (`paste.c:97-104 walks `char`s; the
`default:` branch `paste.c:141-143` copies one byte), so its bytes are separate
cycled delimiters. Measured (`cargo xtask gnu-run paste -- -d '💣' f1 f2`, then
`od -An -tx1`): every row is separated by the single byte `f0`, not by `f0 9f
92 a4`. Affected upstream tests, ported at the reference's bytes: the six
multibyte rows of `EXAMPLE_DATA` (`test_data`), `test_multi_byte_delimiter`
(also drops its `LC_ALL=C.UTF-8`: the reference is byte-based in every locale),
`test_non_utf8_delimiter` (the bytes `A2 E3` are two delimiters, not one
gb18030 character; and a two-column row uses only the first, the cycle restarting
per row at `paste.c:221`).
