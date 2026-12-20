# `from` notes

## Known differences from GNU

None: `from` is gvnix-native (no GNU counterpart).

## Structured mode

- `from FORMAT [FILE…]` copies its input; it declares `output_format` (04 §8) and the core
  decodes the bytes (02 §13.2, crates/gvnix-runner/src/decode.rs). So everything after the
  applet — field inference, `--sql`, `--select`, `--out_*`, `--emit` — is the core's, and
  `--in FMT` on any other applet behaves the same way on that applet's input.
- Fields: those of the first 100 records, in the order they first appear, typed by their
  first non-null value; `{line[, lineno]}` records give `gvnix.text@1`. A key a record lacks
  is NULL. CSV/TSV cells are text (`CAST(size AS INT)` to compare numbers) unless the core's
  `--schema @NAME` (api-0.36) declares the fields.
- The output defaults to FORMAT (JSONL in, JSONL out); `--emit text` writes the fields
  separated by tabs.
- Bad input stops `from` with the decoder's message and exit 1, after the records before it
  (owner, 2026-11-14). A field first seen after the first 100 records is such an error too.
- Data is never code: a field name with a control character is refused; messages escape what
  they quote.

## Deliberate deviations (approved by Claude)

- M4 minimal (owner, 2026-11-14): `--infer`, `--delimiter`, `--header`,
  `--no-header`, `--flatten`, `--on-error`, and the formats `text`, `arrow`, `parquet` are in
  `--help` and refused with "not supported by gvnix yet" until M6 (spec card §1). `--schema`
  is the core's since 0.1.1 (api-0.36).

## Open questions for review

None.
