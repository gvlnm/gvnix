# `to` notes

## Known differences from GNU

None: `to` is gvnix-native (no GNU counterpart), so there is nothing to differ from. What
there is, differs from the *shell*:

- `to f` never leaves a partial `f`. The bytes go to a hidden random temporary file
  (`.f.to-tmp-xxxxxx`) in `f`'s own directory and are renamed into place once the encoder,
  the compressor and the destination have all finished (spec card §7.2). `> f` would show the
  stream as it grew.
- An existing `f` is an error, not a truncation: `to: f: File exists`, exit 1, before a row is
  read. `--force` replaces it. (`>` truncates.)
- Compression is `--compress=zstd|gzip|none` and is never taken from the file's name.
- A cancelled pipeline removes the temporary file and leaves `f` as it was, with the
  cancellation's status (130); `sh` would leave what it had written.

## Structured mode

- `to` is a **sink** with a rows input and a bytes output: it declares the text schema
  (`gvnix.text@1` = `{line, lineno}`) with an all-absent `present` mask and no row output, so
  a projection or query the core could push down finds nothing to answer with (04 §8) and the
  rows arrive whole. `--sql`, `--select`, `--out_*` and ports are the core's, applied to the
  rows before `to` sees them; `to` writes what it is given.
- A byte stream arriving at a rows port is `gvnix.text@1` (spec card §7.3), so
  `cat f | to jsonl` writes `{line, lineno}`. A structured producer (`seq`, `find -l`,
  `from …`) brings its own schema and its own fields become the columns.
- The bytes are the core's: `formats::encoder(name, schema)` per row, `formats::compress_writer`
  for the compression, `FinishWrite::finish()` before the file is closed. Nothing is encoded
  by hand and no `serde_json`/`csv` crate is used (spec card §1.1, §11); `to <FMT> f` and
  `… --emit <FMT> > f` write the same bytes.
- csv/tsv have one header line, written once from the fields of the first row (`--header`,
  the default). A producer whose fields change mid-stream stops `to` there —
  `to: the input's fields changed at row N (csv has one header)`, exit 1, `f` not written —
  because a second set of fields has nowhere to go. The self-describing formats name their
  fields with every row, so they swap in a new encoder mid-stream and the bytes stay readable.
  No applet changes its fields mid-stream today (`from` renders its rows for a text consumer);
  `--union` is the option for it (§3 of the card). Pinned by
  `run::tests::a_schema_change_stops_csv_and_continues_the_rest`, which feeds two schemas
  through one encoder; the golden `to-schema-change-csv` pins the header of a producer that
  has fields of its own.
- Memory is bounded by the batch: rows are encoded into 64 KiB, which is handed to the
  compressor and to the destination, and cancellation is checked once per batch. A 1 GiB
  stream costs a 1 GiB stream's worth of writing and a batch's worth of memory (spec card
  §8 `to-bounded-mem`; 14 s for 1 GiB in a release build, ~30 MiB peak).
- A downstream that stops reading ends the run quietly with the bytes it took (spec card
  §7.4): `to` adds no diagnosis of its own for a write to standard output, since the core
  answers a write error there.

## Deliberate deviations (approved by Claude)

- M6-lite (owner, 2026-12-02): the card's out-of-scope items are listed in `--help` and
  refused by name with `option '--batch'/'--union' is not supported by gvnix yet`, and a URI
  where `FILE` belongs with `URI sink '<uri>' is not supported by gvnix yet (FILE is a path)`
  (spec card §3). `arrow`/`parquet` are not in `--help`: the encoders are not in
  `formats::ENCODERS` yet.
- A `FILE` that is a directory is answered `to: f: Is a directory` rather than `File exists`:
  no `--force` would replace one, and the errno says what is in the way.
- The temporary file's name is hidden and random, so it answers neither an `ls` of the moment
  nor a `*f*` glob afterwards; `sort`'s temporary files are unlinked up front, and this one
  has to stay findable to be renamed into place.

## Recorded numbers (G10, no GNU baseline)

Spec card §10: gvnix-native, so the numbers are recorded here and must stay within 10% of them
(`cargo xtask gate to --only G10`). Release build, 2026-12-04, `jsonl-1e6` (1 000 000 records)
on the stage input:

| Row | What | Wall | Peak RSS |
|---|---|---|---|
| `to-1` | `gvnix to csv out.csv --force` over `jsonl-1e6` | 4620 ms | 7 556 KiB |
| `to-2` | `gvnix to jsonl out.jsonl.zst --force --compress=zstd`, the same corpus | 701 ms | 10 816 KiB |

The card's rows are the pipelines `from jsonl {corpus:jsonl-1e6} | to csv out.csv`; a
*pipeline* benchmark row is held against a GNU pipeline (`bench_pipeline` requires
`gnu_stages`, 06 §9), and `to` has none, so each row above runs `to` on its own over the same
corpus. `from`'s decode half has its own row over the same corpus
(`applets/from/benches/bench.yaml`). The file is rewritten by every timed run (`--force`), so
no row is timed on a file that is already there. Note that the corpus arrives as a byte
stream, so the rows are `gvnix.text@1` (`line`, `lineno`) and `to-1` writes two columns; the
structured path is the same encoder over more fields, and `to-bounded-mem` (1 GiB, 14 s,
~30 MiB) is the scale check for it.

## Open questions for review

- `--compress=zstd` is Linux-only (the core's compressor, spec card §6); elsewhere the run
  ends with the core's error naming the methods. Windows and macOS are checked for the build
  (G1), not for zstd.