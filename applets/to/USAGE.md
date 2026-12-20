# `to` usage

`gvnix to FORMAT [FILE]` turns the rows arriving on its input into a file or a byte stream in
one of the core's own formats. `to` is gvnix's own command: there is no GNU counterpart. The
formats are the same encoders `--emit` uses ([../USAGE.md](../USAGE.md) §3), so
`… | to csv out.csv` writes exactly what `… --emit csv > out.csv` writes; what `to` adds is
the file, the compression, and the safety around them. The options every command shares
(`--sql`, `--select`, `--emit`, routing, ports) are explained once in
[../USAGE.md](../USAGE.md); this page shows them on `to`.

Contents: [command line](#1-command-line) · [the formats](#2-the-formats) ·
[a file](#3-a-file) · [compression](#4-compression) · [csv and tsv](#5-csv-and-tsv) ·
[the rows](#6-the-rows) · [the shared options](#7-the-shared-options) ·
[safety](#8-safety) · [planned](#9-planned)

## 1. Command line

```sh
gvnix to jsonl                       # rows from standard input, JSON lines out
seq 3 | gvnix to jsonl               # the same with a producer
gvnix to csv out.csv < rows.txt      # to a file (rows in a file are rows too)
gvnix to jsonl -                     # `-` is standard output, and is the default
gvnix to jsonl --compress=zstd out.jsonl.zst   # zstd on the way out
gvnix to csv --no-header out.csv     # no line of field names
gvnix to csv out.csv --force         # replace an existing out.csv
```

| Argument | |
|---|---|
| `FORMAT` | `jsonl`, `ljsonl`, `csv`, `tsv`, `msgpack`, `cbor`, `bson`. Required |
| `[FILE]` | where to write it; with none, or `-`, standard output |

`FORMAT` is required: without it, and for an unknown name, `to` says what it takes and exits
1.

```sh
$ gvnix to               # no format: a usage error (exit 1)
to: missing format operand
Try 'to --help' for more information.
$ gvnix to xml           # an unknown format: the list of the ones there is
to: invalid format ‘xml’ (formats: jsonl, ljsonl, csv, tsv, msgpack, cbor, bson)
Try 'to --help' for more information.
```

| Option | |
|---|---|
| `--compress=zstd\|gzip\|none` | compress the output (default `none`) |
| `--header` | `csv`/`tsv`: write the field names as the first line (the default) |
| `--no-header` | `csv`/`tsv`: no line of field names |
| `--force` | replace an existing `FILE` |
| `--help`, `--version` | print, then exit without reading a row |

`--header` and `--no-header` are `csv`/`tsv` options: with any other format they are a usage
error (`to: --header is a csv/tsv option, not a jsonl one`), and the last one given wins.

## 2. The formats

| FORMAT | Bytes |
|---|---|
| `jsonl` | one JSON object per line |
| `ljsonl` | JSON lines with a leading `"l"` key holding the line's length |
| `csv`, `tsv` | a header line of field names, then one line per row |
| `msgpack`, `cbor`, `bson` | one binary document per row, back to back |

`to` writes with the core's encoder, never its own, so a `to` output and an `--emit` output of
the same format are the same bytes, and `from` reads either:

```sh
gvnix seq 3 | gvnix to msgpack m.bin            # binary records
gvnix to cbor c.bin | gvnix from cbor --emit jsonl   # … and back to JSON lines
```

## 3. A file

`FILE` is written to a temporary file in **its own directory** and renamed into place once the
output is complete, so `FILE` never holds half a stream — not on an error, not on a cancelled
pipeline, not on a full disk.

```sh
gvnix seq 3 | gvnix to jsonl out.jsonl          # out.jsonl appears only when it is complete
gvnix to csv --compress=gzip data.csv.gz < data.csv   # gzip on the way to the file
```

Without `--force`, an existing `FILE` is an error and is left exactly as it was; the run stops
before a row is read.

```sh
$ gvnix to jsonl out.jsonl < rows.txt   # an existing FILE is refused, left as it was
to: out.jsonl: File exists
$ gvnix to jsonl out.jsonl --force < rows.txt   # now it is replaced
```

The temporary file is hidden and random (`.out.jsonl.to-tmp-x4k9pz`) and never appears in an
`ls` of the moment; it is removed on every way out. `FILE` is renamed into, so it stays in the
file system it was written in, and its mode is the one a `> FILE` would give.

## 4. Compression

```sh
gvnix to jsonl --compress=zstd out.jsonl.zst   # zstd
gvnix to jsonl --compress=gzip out.jsonl.gz    # gzip (also: .z, but nothing reads the name)
gvnix to jsonl --compress=none out.jsonl       # the default: the bytes as they are
```

The compression is what you asked for and never what the file is called: `out.jsonl.gz`
without `--compress` is plain JSON lines. `zstd` is Linux; elsewhere it is an error naming the
methods.

## 5. csv and tsv

`csv` and `tsv` quote what has to be quoted, and their first line names the fields.

```sh
gvnix ls -l | gvnix to csv ls.csv               # header: name,size,mtime,mode,uid,gid
gvnix ls -l | gvnix to csv --no-header ls.csv   # data only
gvnix ls -l | gvnix to tsv --compress=gzip ls.tsv.gz   # tab-separated, gzipped on the way
```

A file has one header, so a producer whose fields change mid-stream stops `to` there
(`to: the input's fields changed at row N (csv has one header)`, exit 1, `FILE` not written).
The self-describing formats carry the field names with every row, so they start a new encoding
instead. No applet changes its fields mid-stream today; `--union` (§9) is the option for it.

## 6. The rows

`to` writes the rows it is given, in the order they arrive.

- A **byte stream** (`cat file | gvnix to jsonl`, `gvnix sh -c 'cat f | to csv'`) is `gvnix.text@1`
  rows: `line` and `lineno`. So `printf 'one\ntwo\n' | gvnix to jsonl` writes
  `{"line":"one","lineno":1}` and `{"line":"two","lineno":2}`.
- A **structured producer** in the same `gvnix sh` pipeline (`seq`, `find`, `from csv …`, anything with
  `--emit`/`--select` upstream) brings its own fields, and those are the columns:
  `gvnix sh -c 'seq 3 | to csv'` writes `n,line` and then `1,1`, `2,2`, `3,3`. Between two
  separate processes (`gvnix seq 3 | gvnix to csv` in bash) only bytes pass, so `to` sees
  `line` and `lineno`.
- The header is written once, from the fields of the first row.

`to` has no row output: it is a sink, and the bytes are its output.

## 7. The shared options

Everything in [../USAGE.md](../USAGE.md) works on the rows `to` is given, because the core
applies it before the rows reach `to`:

```sh
gvnix sh -c 'seq 3 --select n | to jsonl'       # {"n":1}, {"n":2}, {"n":3}
gvnix cat app.log | gvnix to jsonl --sql "WHERE lineno > 1"   # --sql runs before the rows reach to
gvnix sh -c 'find . -type f --select path,size --sql "WHERE size > 1000" | to csv'   # filter on the producer: see below
```

In 0.1 the shared options written on `to` itself (`--sql`, `--select`, `--out_*`) are checked
against `line` and `lineno` even when a `gvnix sh` producer sends rows with other fields, so
`… | to csv --sql "WHERE size > 1000"` is refused. Put them on the producer, as above.

An unknown field is a usage error naming the fields there are:

```sh
$ gvnix to jsonl --select nope < rows.txt   # an unknown field: refused, naming the fields
to: --select 'nope': column 8: unknown field 'nope' (fields: line, lineno)
```

## 8. Safety

- `FILE` is only ever created by a rename of a complete temporary file (§3), and an existing
  `FILE` is never touched without `--force`.
- A write the policy denies ends the run before a byte is written, with the status of a denied
  action (126) and the action `to.write` on `FILE`:
  `gvnix auth policy …`; `gvnix actions to jsonl out.jsonl` shows the same.
- A downstream that stops reading (`| head`) ends the run quietly, with the bytes it took.
- Status: 0, 1 for any error (usage, a refused `FILE`, an unreadable input), 126 for a denied
  write, 130 for a cancelled run, 70 when a stage panicked.

## 9. Planned

Refused by name until the next release, each with
`to: option '--union' is not supported by gvnix yet` (spec card §3): `arrow` and `parquet`
(and their `--batch=N`), URI sinks (`s3://bucket/key` — `FILE` is a path), and `--union`, one
`csv`/`tsv` file across rows whose schema changes.