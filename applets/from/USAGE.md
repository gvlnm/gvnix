# `from` usage: reading records, and processing logs

`gvnix from FORMAT [FILE…]` reads records in a structured format (JSON lines, CSV, msgpack,
CBOR, BSON, …) and turns each into a row with typed fields. `from` is gvnix's own command;
there is no GNU counterpart. It only reads: the **core** decodes the records, so
everything the gvnix options do ([../USAGE.md](../USAGE.md)) works on the records' own
fields — `--sql`, `--select`, `--emit` (including `fmt:` templates), `--schema`, routing
with `--out_*`/`--err_*`, ports, `gvnix run` and `explain`. That makes `from` the tool for
logs: filter them with SQL and pattern expressions, print them for people, split errors from
warnings, and convert between formats, in one pass.

Contents: [command line](#1-command-line) · [fields](#2-fields) ·
[a log, step by step](#3-a-log-step-by-step) · [schemas](#4-schemas---schema-name) ·
[templates](#5-text-for-people---emit-fmt) · [routing](#6-route-errors-and-warnings-in-one-pass) ·
[converting](#7-convert-between-formats) · [pipelines](#8-in-pipelines-and---in) ·
[bad input](#9-missing-keys-and-bad-input) · [explain](#10-look-before-running) ·
[planned](#11-planned)

## 1. Command line

```sh
gvnix from jsonl app.jsonl                     # JSON lines in, JSON lines out
gvnix from jsonl app.jsonl app2.jsonl          # several files, read in order
cat app.jsonl | gvnix from jsonl               # standard input (also: -)
gvnix from csv users.csv                       # the first line is the header
gvnix from csv users.csv --emit jsonl          # convert
gvnix from jsonl app.jsonl --emit text         # fields separated by tabs
```

| FORMAT | Records |
|---|---|
| `jsonl` | one JSON object per line |
| `ljsonl` | JSON lines with a leading `"l"` key holding the line length (what `--emit ljsonl` writes) |
| `csv`, `tsv` | a header line, then one record per line; every cell is text unless a schema says otherwise |
| `msgpack`, `cbor`, `bson` | binary records, one map (document) each, back to back |

Without `--emit` the output is in the input's format (CSV in, CSV out). `--emit` picks any
other: `jsonl`, `ljsonl`, `csv`, `tsv`, `msgpack`, `cbor`, `bson`, `text`, `fmt:TEMPLATE`.

```sh
$ gvnix from                 # no format: a usage error (exit 1)
from: missing format operand
Try 'from --help' for more information.
$ gvnix from xml x           # an unknown format: the list of the ones there is
from: invalid format ‘xml’ (formats: jsonl, ljsonl, csv, tsv, msgpack, cbor, bson)
Try 'from --help' for more information.
```

## 2. Fields

The fields are the records' keys.

- **Without a schema** they are those of the first 100 records, in the order they first
  appear, each typed by its first non-null value (an integer field that also holds a
  fraction is f64). CSV and TSV cells are text. A field that first appears after record 100
  stops the command (exit 1).
- **With `--schema @name`** ([§4](#4-schemas---schema-name)) the schema file fixes the fields
  and their types, and mistakes in `--sql`, `--select`, routes and templates are found before
  anything is read.
- A key a record lacks is NULL (`IS NULL` finds it), and is written back as `null`.
- A nested object or array arrives as its JSON text; `json_get(field, '$.a.b')` reads into it
  (§3).
- A field name holding a control character is refused: data is never code.

## 3. A log, step by step

The examples use this file, `app.jsonl` (`ts` is in epoch seconds, `ms` is a duration in
milliseconds):

```json
{"ts":1794650400,"level":"INFO","service":"api","msg":"started on :8080","ms":12}
{"ts":1794650401,"level":"WARN","service":"db","msg":"slow query, retry 1","ms":950}
{"ts":1794650402,"level":"ERROR","service":"db","msg":"Timeout after 3s","ms":3000}
{"ts":1794650403,"level":"INFO","service":"api","msg":"GET /health 200","ms":2}
{"ts":1794650404,"level":"ERROR","service":"api","msg":"upstream db timeout, retry 2","ms":3001}
{"ts":1794650405,"level":"DEBUG","service":"cache","msg":"hit ratio 0.93","ms":1}
```

**Filter and project.** A `WHERE` keeps whole records; `--select` keeps some fields.

```sh
$ gvnix from jsonl app.jsonl --sql "WHERE level = 'ERROR'" --select service,msg   # ERROR records, these two fields only
{"service":"db","msg":"Timeout after 3s"}
{"service":"api","msg":"upstream db timeout, retry 2"}
$ gvnix from jsonl app.jsonl --sql "WHERE level ILIKE 'error'" --select msg --emit text   # ILIKE is case-blind; text: one field per line
Timeout after 3s
upstream db timeout, retry 2
$ gvnix from jsonl app.jsonl --sql "WHERE msg REGEXP '^GET '" --select msg   # REGEXP: messages starting with GET
{"msg":"GET /health 200"}
```

**Pattern expressions** combine regexes with `and`, `or`, `not` and parentheses; each regex
is compiled alone, so nothing backtracks:

```sh
$ gvnix from jsonl app.jsonl --schema @app-log \
    --sql "WHERE level IN ('ERROR','WARN') AND regexp_expr(msg, '/timeout/i or (/slow/ and not /retry 2/)')" \
    --emit 'fmt:{ts|iso} {level:5} {service}: {msg}'   # and, or, not over patterns; each regex alone
2026-11-14T10:00:01Z WARN  db: slow query, retry 1
2026-11-14T10:00:02Z ERROR db: Timeout after 3s
2026-11-14T10:00:04Z ERROR api: upstream db timeout, retry 2
```

**Sort, limit, aggregate.**

```sh
$ gvnix from jsonl app.jsonl --schema @app-log --sql "ORDER BY ms DESC LIMIT 2" --emit 'fmt:{ms:>5} ms  {service}  {msg}'   # sort by a field: the two largest
 3001 ms  api  upstream db timeout, retry 2
 3000 ms  db  Timeout after 3s
$ gvnix from jsonl app.jsonl --sql "SELECT service, count(*) AS n, max(ms) AS worst GROUP BY service ORDER BY worst DESC"   # per service: how many, and the worst
{"service":"api","n":3,"worst":3001}
{"service":"db","n":2,"worst":3000}
{"service":"cache","n":1,"worst":1}
$ gvnix from jsonl app.jsonl --sql "SELECT level, count(*) AS n GROUP BY level ORDER BY n DESC, level" --emit text   # records per level, tab-separated
ERROR	2
INFO	2
DEBUG	1
WARN	1
$ gvnix from jsonl app.jsonl --sql "WHERE level = 'ERROR'" --sql "SELECT count(*) AS errors"   # --sql twice: filter first, then count
{"errors":2}
```

**Pull values out of text** with `regexp_extract(s, re, group)`:

```sh
$ gvnix from jsonl app.jsonl --sql "SELECT service, regexp_extract(msg, 'retry ([0-9]+)', 1) AS retry WHERE msg LIKE '%retry%'"   # regexp_extract pulls a value out of the text
{"service":"db","retry":"1"}
{"service":"api","retry":"2"}
```

**Time.** With a schema that declares `ts` a time ([§4](#4-schemas---schema-name)), compare it
with RFC 3339 text, `now()`, durations, and `within_last`:

```sh
$ gvnix from jsonl app.jsonl --schema @app-log --sql "WHERE ts >= '2026-11-14T10:00:03Z'" --emit 'fmt:{ts|iso} {msg|quote}'   # a time field compared with RFC 3339 text
2026-11-14T10:00:03Z "GET /health 200"
2026-11-14T10:00:04Z "upstream db timeout, retry 2"
2026-11-14T10:00:05Z "hit ratio 0.93"
gvnix from jsonl app.jsonl --schema @app-log --sql "WHERE within_last(ts, 30d)"   # within_last: every record of the last 30 days
$ gvnix from jsonl app.jsonl --schema @app-log --sql "SELECT min(ts) AS first, max(ts) AS last, count(*) AS n" \
    --emit 'fmt:{first|iso} .. {last|iso}: {n} records'   # the file's span and its record count
2026-11-14T10:00:00Z .. 2026-11-14T10:00:05Z: 6 records
```

**Nested JSON.** `{"id":1,"http":{"status":500,"path":"/a"}}` gives the field `http` with
the object's JSON text:

```sh
$ gvnix from jsonl nested.jsonl --sql "WHERE json_get(http, '\$.status') >= 500" --emit 'fmt:{id} {http}'   # json_get reads into the nested object
1 {"status":500,"path":"/a"}
$ gvnix from jsonl nested.jsonl --sql "SELECT id, json_get(http, '\$.status') AS status"   # a nested value as its own field
{"id":1,"status":500}
{"id":2,"status":200}
```

**Saved filters**: `--sql @name` reads `filters/name.sql` from `./.gvnix`, `$GVNIX_HOME` or
`/etc/gvnix`.

```sh
$ cat .gvnix/filters/alert.sql
WHERE level IN ('ERROR', 'WARN')
$ gvnix from jsonl app.jsonl app2.jsonl --sql @alert --emit 'fmt:{level:5} {service:<5} {msg}'   # --sql @name: the saved filter above
WARN  db    slow query, retry 1
ERROR db    Timeout after 3s
ERROR api   upstream db timeout, retry 2
ERROR auth  bad token
```

## 4. Schemas: `--schema @name`

A schema file names the fields and their types. `--schema @app-log` reads
`schemas/app-log.yml` from `./.gvnix`, then `$GVNIX_HOME` (default `~/.gvnix`), then
`/etc/gvnix`; `--schema path/to/file.yml` reads a file.

```yaml
# .gvnix/schemas/app-log.yml
version: 1
fields:
  - {name: ts, type: time, unit: s}     # epoch seconds; text is read as RFC 3339
  - {name: level, type: str}
  - {name: service, type: str}
  - {name: msg, type: str}
  - {name: ms, type: u64}
```

Types: `bool`, `i64`, `u64`, `f64`, `str`, `bytes`, `time`, `dur`, `list`. `unit` (`s`,
`ms`, `us`, `ns`; default `ns`) says how a number in a `time` or `dur` field is counted.

What a schema gives you:

- **Real types.** `ts` is a time, so `{ts|iso}`, `ts >= '2026-…'` and `within_last` work;
  CSV cells become numbers:
  ```sh
  $ gvnix from csv users.csv --sql "WHERE uid >= 1000"   # without a schema, CSV cells are text
  from: --sql 'WHERE uid >= 1000': column 7: cannot compare uid (text) with 1000 (integer) (use CAST(uid AS INTEGER))
  $ gvnix from csv users.csv --sql "WHERE CAST(uid AS INT) >= 1000" --select name,shell   # CAST makes the cell a number to compare
  name,shell
  alice,/bin/bash
  bob,/usr/bin/zsh
  $ gvnix from csv users.csv --schema @users --sql "WHERE uid >= 1000" --emit jsonl   # with a schema, uid is a number
  {"name":"alice","uid":1000,"shell":"/bin/bash"}
  {"name":"bob","uid":1001,"shell":"/usr/bin/zsh"}
  ```
- **Checks before running.** Unknown fields in `--sql`, `--select`, routes and templates are
  reported before the file is opened:
  ```sh
  $ gvnix from jsonl app.jsonl --schema @app-log --sql "WHERE lvl = 'ERROR'"   # a misspelt field: refused before reading
  from: --sql 'WHERE lvl = 'ERROR'': column 7: unknown field 'lvl' (fields: ts, level, service, msg, ms)
  $ gvnix from jsonl app.jsonl --schema @app-log --emit 'fmt:{nope}'      # exit 2
  from: --emit: fmt: column 1: unknown field 'nope' (fields: ts, level, service, msg, ms)
  ```
  Without a schema the same mistakes are found once the first records have been read
  (exit 1).
- **Records checked against it.** A key the schema lacks, or a value that does not fit,
  stops the command with the record number (exit 1); a key the schema has but a record lacks
  is NULL:
  ```sh
  $ gvnix from jsonl extra.jsonl --schema @app-log   # a key the schema lacks stops the run
  from: jsonl: record 1: field ‘extra’ is not in the schema (/…/.gvnix/schemas/app-log.yml)
  $ gvnix from jsonl badtype.jsonl --schema @app-log   # a value that does not fit: with the record number
  from: jsonl: record 1: field 'ms': a string does not fit U64
  $ gvnix from jsonl badts.jsonl --schema @app-log   # 'yesterday' is not a time for the field
  from: jsonl: record 1: field 'ts': 'yesterday' is not a time
  ```

`--schema` is for decoded records only: `gvnix ls --schema @app-log` is an error (exit 2:
"use it with --in FMT (or from FMT)").

## 5. Text for people: `--emit 'fmt:…'`

A template prints one line per record ([../USAGE.md §3](../USAGE.md#3---emit-output-formats)
has the full table):

```sh
$ gvnix from jsonl app.jsonl --schema @app-log --emit 'fmt:{ts} {level:<5} {service:>6} {ms:>8} {msg:.20}'   # padding and truncation: :<5, :>6, :.20
2026-11-14 10:00:00 INFO     api       12 started on :8080
…
2026-11-14 10:00:04 ERROR    api     3001 upstream db timeout,
$ gvnix from jsonl app.jsonl --schema @app-log --emit 'fmt:{ts|iso} {level:^7}|{msg|json}'   # |iso and |json are filters on the field
2026-11-14T10:00:00Z  INFO  |"started on :8080"
2026-11-14T10:00:01Z  WARN  |"slow query, retry 1"
…
$ gvnix from jsonl app.jsonl --schema @app-log --emit 'fmt:{{"{level}"}}  {ms:05}  {msg|length}'   # {{…}} prints itself; |length counts
{"INFO"}  00012  16
{"WARN"}  00950  19
…
$ gvnix from csv users.csv --emit 'fmt:{name:<6} {shell|basename}'   # |basename: any one-argument SQL function
alice  bash
bob    zsh
svc    nologin
```

`{ts}` prints a time as `YYYY-MM-DD HH:MM:SS`, `{ts|iso}` as RFC 3339; `|quote` and `|json`
escape control characters, so a log line cannot send escape sequences to your terminal; any
one-argument SQL function is a filter (`|lower`, `|upper`, `|basename`, `|length`, …).

## 6. Route errors and warnings in one pass

Rules are tried in command-line order and the **first match wins**; `+=` sends a copy and
lets the record go on; what no rule takes goes to stdout.

```sh
$ gvnix from jsonl app.jsonl --out_Err="level = 'ERROR'" --port Err=errors.jsonl \
                            --out_Warn="level = 'WARN'" --port Warn=warnings.jsonl   # first match wins; the rest go to stdout
{"ts":1794650400,"level":"INFO","service":"api","msg":"started on :8080","ms":12}
{"ts":1794650403,"level":"INFO","service":"api","msg":"GET /health 200","ms":2}
{"ts":1794650405,"level":"DEBUG","service":"cache","msg":"hit ratio 0.93","ms":1}
$ cat warnings.jsonl
{"ts":1794650401,"level":"WARN","service":"db","msg":"slow query, retry 1","ms":950}
```

A port writes the command's format (`--emit`) unless its URI says `?format=`. Here people
read the console, every record is copied to CSV, and errors are appended as JSONL to a file
that grows across runs:

```sh
$ gvnix from jsonl app.jsonl --schema @app-log --sql "WHERE level <> 'DEBUG'" \
    --emit 'fmt:{ts|iso} {level:5} {msg}' \
    --out_All+=TRUE --port 'All=file:all.csv?format=csv' \
    --out_Err="level = 'ERROR'" --port 'Err=file:errors.jsonl?format=jsonl&append=true'   # += copies and lets the record go on
2026-11-14T10:00:00Z INFO  started on :8080
2026-11-14T10:00:01Z WARN  slow query, retry 1
2026-11-14T10:00:03Z INFO  GET /health 200
$ cat errors.jsonl
{"ts":1794650402000000000,"level":"ERROR","service":"db","msg":"Timeout after 3s","ms":3000}
{"ts":1794650404000000000,"level":"ERROR","service":"api","msg":"upstream db timeout, retry 2","ms":3001}
```

(With a schema, times are written as integer nanoseconds in JSON and CSV.)

More ports:

```sh
gvnix from jsonl app.jsonl --out_Err="level = 'ERROR'" --port Err=fd:3 3>errors.txt   # a shell descriptor
gvnix from jsonl app.jsonl --out_Err="level = 'ERROR'" --port Err=errors.jsonl --port out=null:   # errors only
gvnix from jsonl app.jsonl --port 'out=file:copy.jsonl?append=true'                   # stdout itself to a file
gvnix from jsonl app.jsonl --out_Err="level = 'ERROR'" --port Err=@file/errors        # a port profile (gvnix ports new file/errors)
```

**Rules in a file**: `--routes @triage` reads `routes/triage.yml`; its rules come before the
command line's.

```yaml
# .gvnix/routes/triage.yml
version: 1
rules:
  - {out: All, when: "TRUE", copy: true}
  - {out: Err, when: "level = 'ERROR'"}
  - {out: Warn, when: "level = 'WARN'"}
ports:
  All: file:all.csv?format=csv
  Err: file:errors.txt?append=true
  Warn: warnings.txt
```

```sh
$ gvnix from jsonl app.jsonl --routes @triage --emit 'fmt:{level:5} {msg}'   # --routes @name: rules in .gvnix/routes/
INFO  started on :8080
INFO  GET /health 200
DEBUG hit ratio 0.93
$ cat errors.txt
ERROR Timeout after 3s
ERROR upstream db timeout, retry 2
```

**Error records** (`applet`, `path`, `errno`, `code`, `message`, `lineno`) go to stderr, or
where `--err_*` or `--port err=` sends them. A missing file is reported and the other files
are still read (exit 1):

```sh
$ gvnix from jsonl nope.jsonl app.jsonl --sql "WHERE level = 'ERROR'" --select msg \
    --err_Missing="errno = 'ENOENT'" --port 'Missing=file:missing.jsonl?format=jsonl'   # a missing file becomes an error record
{"msg":"Timeout after 3s"}
{"msg":"upstream db timeout, retry 2"}
$ cat missing.jsonl
{"applet":"from","path":"nope.jsonl","errno":"ENOENT","code":2,"message":"nope.jsonl: No such file or directory","lineno":null}
```

Rows are never dropped silently: a rule without its `--port`, or a `--port` no rule uses, is
an error before anything runs (exit 2).

## 7. Convert between formats

```sh
gvnix from csv users.csv --emit jsonl > users.jsonl               # CSV out as JSON lines
gvnix from jsonl app.jsonl --select level,service --emit csv > levels.csv   # project fields, write CSV
gvnix from tsv t.tsv --emit csv                                   # TSV to CSV
gvnix from jsonl app.jsonl --emit msgpack > app.msgpack           # to msgpack
gvnix from jsonl app.jsonl --schema @app-log --emit cbor > app.cbor    # times become CBOR tag 1
gvnix from jsonl app.jsonl --schema @app-log --emit bson > app.bson    # times become BSON datetimes
gvnix from jsonl app.jsonl --emit ljsonl > app.ljsonl             # to ljsonl: lengths with the JSON
```

Reading them back, the binary formats keep their types, so no schema is needed:

```sh
$ gvnix from msgpack app.msgpack --sql "WHERE level = 'ERROR'" --emit jsonl   # binary keeps types: no schema needed
{"ts":1794650402,"level":"ERROR","service":"db","msg":"Timeout after 3s","ms":3000}
{"ts":1794650404,"level":"ERROR","service":"api","msg":"upstream db timeout, retry 2","ms":3001}
$ gvnix from cbor app.cbor --sql "WHERE service = 'db'" --emit 'fmt:{ts|iso} {msg}'   # the time field is a time again
2026-11-14T10:00:01Z slow query, retry 1
2026-11-14T10:00:02Z Timeout after 3s
$ gvnix from bson app.bson --select ts,level --sql "LIMIT 2" --emit jsonl   # BSON datetimes: epoch nanoseconds
{"ts":1794650400000000000,"level":"INFO"}
{"ts":1794650401000000000,"level":"WARN"}
$ gvnix from ljsonl app.ljsonl --sql "WHERE ms > 900" --select msg   # the "l" key is the line's length
{"l":37,"msg":"slow query, retry 1"}
{"l":34,"msg":"Timeout after 3s"}
{"l":46,"msg":"upstream db timeout, retry 2"}
$ gvnix seq 3 --emit cbor | gvnix from cbor --emit jsonl     # any command's rows, round-tripped
{"n":1,"line":"1"}
{"n":2,"line":"2"}
{"n":3,"line":"3"}
```

## 8. In pipelines, and `--in`

`from FORMAT | to FORMAT` converts, schema or not: `to` takes the fields from the rows
(`gvnix run 'from csv users.csv | to jsonl'`, `curl -s URL | from jsonl | to csv`). Any other
next stage reads fields when the pipeline is planned, before a record is read: without
`--schema` it gets the records back in `from`'s format (or `--emit`'s), as text, so give
`from` the `--schema`, or the `--sql`/`--select`, there.

```sh
$ gvnix run 'from jsonl app.jsonl --sql "WHERE level = '"'"'ERROR'"'"'" | wc -l'   # 2: the ERROR records, counted
2
$ gvnix run 'tail -n 2 app.jsonl | from jsonl --select service,msg'   # decode the last 2 lines
{"service":"api","msg":"upstream db timeout, retry 2"}
{"service":"cache","msg":"hit ratio 0.93"}
$ gvnix run 'cat app.jsonl | from jsonl --schema @app-log --emit "fmt:{ts|iso} {msg}" | head -n 2'   # from's text lines through a pipeline
2026-11-14T10:00:00Z started on :8080
2026-11-14T10:00:01Z slow query, retry 1
$ gvnix run 'from jsonl app.jsonl --emit text | cut -f 2,4' | head -n 2   # no schema: the next stage reads text
INFO	started on :8080
WARN	slow query, retry 1
gvnix run 'from jsonl app.jsonl --sql "WHERE ms > 900" --emit "fmt:{service} {msg}" > slow.txt'   # a pipeline may end in a redirect
```

With `--schema` (and no `--emit`) the fields are known before the command runs, so the next
stage gets **rows** and reads fields by name:

```sh
$ gvnix run 'from jsonl app.jsonl --schema @app-log | cut -f level,msg' | head -n 2   # with a schema: rows, so cut -f names
INFO	started on :8080
WARN	slow query, retry 1
```

Without a schema the fields are only known once records arrive, so the next stage reads
`from`'s output as text lines (in the `--emit` format): use `--emit text` and field numbers
for `cut -f`, as above.

`--in FORMAT` does the same decoding on any other command's input, and
`--in FORMAT,at=output` on its output:

```sh
$ gvnix wc -l --in jsonl < app.jsonl                    # counts records
6
$ gvnix cat app.jsonl --in jsonl,at=output --sql "WHERE level = 'ERROR'" --select msg   # decode cat's output, then filter it
{"msg":"Timeout after 3s"}
{"msg":"upstream db timeout, retry 2"}
```

## 9. Missing keys and bad input

```sh
$ cat app2.jsonl
{"ts":1794650406,"level":"ERROR","service":"auth","msg":"bad token"}
{"ts":1794650407,"level":"INFO","msg":"no service key"}
$ gvnix from jsonl app2.jsonl --sql "WHERE service IS NULL"   # a key a record lacks is NULL
{"ts":1794650407,"level":"INFO","service":null,"msg":"no service key"}
```

A record that does not decode stops `from` after the records before it, with the line or
record number (exit 1). Nothing is skipped silently.

```sh
$ gvnix from jsonl bad.jsonl         # line 3 is `not json`
{"a":1}
{"a":2}
from: jsonl: line 3: expected ident at column 2
```

## 10. Look before running

```sh
gvnix from jsonl app.jsonl --schema @app-log --explain       # the decode stage (with the schema's fields), routes, actions
gvnix help from --schema jsonl app.jsonl --schema @app-log   # the declared fields as rows
gvnix explain 'from jsonl app.jsonl --schema @app-log --sql "WHERE level = '"'"'ERROR'"'"'" --out_Db="service = '"'"'db'"'"'" --port Db=db.jsonl | wc -l'   # the plan and the actions of the whole run
gvnix from jsonl app.jsonl --dry-run --stats                  # authorized, not run
# estimate: reads 1 file(s), 510 bytes (directories and standard input not counted)
gvnix actions from jsonl app.jsonl other.jsonl                # from.read on each file
```

The actions are `from.read` on every FILE, `gvnix.schema.read` on the schema file, and
`port.write` on every file port.

## 11. Planned

Refused today with "not supported by gvnix yet" (exit 1), and listed in `--help`; they come
with the full `from` card in M6:

- `--infer=N`: infer types from the first N records (default 1000; today: 100).
- `--delimiter=C`, `--header` / `--no-header` for CSV and TSV.
- `--flatten[=SEP]`: nested objects as dotted fields (`http.status`); today use `json_get`.
- `--on-error=fail|skip|port`: skip bad records, or send them to a port, instead of stopping.
- Formats `text`, and `arrow` / `parquet` (feature `arrow`).

Later:

- `to FORMAT` (M6), the writing counterpart.
- Schema-compiled decoders: protobuf, flatbuffers, Avro, with declared framing
  (`--in protobuf:len32`) (M6).
- Following a growing log, `tail -F app.log --in jsonl --schema @app-log …`, frame-safe
  across rotation, with bad records as error records (`tail -f` is M5).
- XML and YAML streams (spec card §3, no milestone yet).
- `FROM` a command in the full `gvnix sql` (M6).
