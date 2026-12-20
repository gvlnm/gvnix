# `to` changelog

## 0.1.0 — M6-lite (api-0.112)

- `to FORMAT [FILE]` for jsonl, ljsonl, csv, tsv, msgpack, cbor, bson: the rows arriving on
  the stage input are written by the core's own encoders (`formats::encoder`), so
  `… | to csv out.csv` writes what `… --emit csv > out.csv` writes. Goldens: structured (21),
  errors (13), pipeline (8).
- `FILE` is written to a hidden temporary file in its own directory and renamed into place
  once the output is complete; an error, a cancelled pipeline or a full disk leaves nothing
  under `FILE`'s name. Without `--force`, an existing `FILE` is `to: FILE: File exists`,
  exit 1.
- `--compress=zstd|gzip|none` (default `none`), never taken from the file's name;
  `--header`/`--no-header` for csv/tsv (the header on by default, one line, from the first
  row's fields); `--force`; `--help`; `--version`.
- One action, `to.write` (class Write), on `FILE` with `--force` as its attribute; a denied
  write ends the run before a byte is written, with status 126.
- Bounded memory: rows are encoded in 64 KiB batches, one write per batch (spec card §8).
- The card's out-of-scope items (`--batch`, `--union`, URI sinks, arrow/parquet) are refused
  by name with "not supported by gvnix yet" (spec card §3).