# `from` changelog

## 0.1.1 — cbor, bson; `--schema` is the core's (api-0.36)

- FORMAT may be `cbor` or `bson` (the core's decoders, api-0.36). Goldens `from-cbor`,
  `from-bson`.
- `from`'s own (refused) `--schema` flag is gone: `--schema @NAME` is now a core option
  that works with `from` (02 §13.2); a clash would fail the lint.

## 0.1.0 — M4 minimal (api-0.33)

- `from FORMAT [FILE…]` for jsonl, ljsonl, csv, tsv, msgpack: the applet copies FILEs (or
  stdin) and declares `output_format`; the core decodes, so `--sql`, `--select`, `--emit`
  and `--out_*` work on the records' fields. Goldens: structured (15), errors (8),
  pipeline (6); G10 on `jsonl-1e6`.
- The full card's other flags and formats are listed and refused until M6.
