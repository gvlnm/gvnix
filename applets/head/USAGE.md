# `head` usage

`gvnix head` prints the first part of files exactly as GNU `head` 9.4 does, and gives every
line it prints the fields `line` and `lineno`, which you can filter, route and reformat.
The options every command shares (`--sql`, `--emit`, `--in`, routing, ports, `explain`) are
explained once in [../USAGE.md](../USAGE.md); this page shows them on `head`. The example
files (`app.log`, `users.csv`, `app.jsonl`) are listed in
[cat's usage](../cat/USAGE.md#example-files).

`head` is a line tool: it does not know formats. Records go through `from FMT` or `--in FMT`
([§5](#5-records-from-and---in)).

## 1. As GNU `head`

```sh
gvnix head app.log                   # the first 10 lines
gvnix head -n 3 app.log              # the first 3   (--lines=3; obsolete form: head -3)
gvnix head -n -6 app.log             # all but the last 6
# 2026-11-14 08:00:01 INFO  api: started on :8080
# 2026-11-14 08:00:02 INFO  db: connected to primary
gvnix head -c 19 app.log             # the first 19 bytes: 2026-11-14 08:00:01
gvnix head -c -100 app.log           # all but the last 100 bytes
gvnix head -c 1K app.log             # suffixes: b=512, kB=1000, K=1024, MB, M, GB, G, …
gvnix head -n 2 app.log users.csv    # a header per file, a blank line between
# ==> app.log <==
# 2026-11-14 08:00:01 INFO  api: started on :8080
# 2026-11-14 08:00:02 INFO  db: connected to primary
#
# ==> users.csv <==
# id,name,city
# 1,Ana,Lisbon
gvnix head -q -n 1 app.log users.csv # never print headers (--quiet, --silent)
gvnix head -v -n 1 users.csv         # always print them (--verbose)
printf 'a\0b\0c\0' | gvnix head -z -n 2 | tr '\0' '\n'   # NUL-terminated lines
gvnix seq 1000000 | gvnix head -n 2   # stops reading after 2 lines
```

Every GNU `head` option is supported; nothing is refused. `head` stops reading as soon as it
has printed what was asked, so in a pipeline the stage before it sees its output closed
(the `yes | head` case), and the rest of a shared input is left for the next reader.

## 2. Fields

`gvnix help head --schema` shows them:

| Field | Type | |
|---|---|---|
| `line` | text (bytes if not UTF-8) | a line as `head` prints it, without the newline |
| `lineno` | u64 | 1-based number of the line in `head`'s output |

`lineno` counts what `head` prints. With more than one file the `==> f <==` headers and the
blank separator lines are rows too, so filter with `-q` when you only want data lines:

```sh
gvnix help head --schema            # the declared fields: line, lineno
gvnix head -n 2 app.log users.csv --emit jsonl   # headers are rows too: filter with -q
# {"line":"==> app.log <==","lineno":1}
# {"line":"2026-11-14 08:00:01 INFO  api: started on :8080","lineno":2}
# {"line":"2026-11-14 08:00:02 INFO  db: connected to primary","lineno":3}
# {"line":"","lineno":4}
# {"line":"==> users.csv <==","lineno":5}
# …
```

## 3. Filter, aggregate

`--sql` runs on what `head` prints, so `head -n N` picks the lines first and `--sql` filters
those:

```sh
gvnix head -n 5 app.log --sql "WHERE line LIKE '%INFO%'"        # INFO lines among the first 5
# 2026-11-14 08:00:01 INFO  api: started on :8080
# 2026-11-14 08:00:02 INFO  db: connected to primary
# 2026-11-14 08:02:41 INFO  db: retry 1 ok
gvnix head -n 1 app.log --sql "WHERE line LIKE '%ERROR%'"        # nothing: line 1 is not an error
gvnix cat app.log --sql "WHERE line LIKE '%ERROR%' LIMIT 1"      # the first error: filter, then limit
gvnix head -q -n 2 app.log users.csv --sql "WHERE regexp_expr(line, '/^\d+,/ or /ERROR|WARN/')"   # data lines or log problems
# 1,Ana,Lisbon
gvnix head -n 3 app.log --select lineno --sql 'WHERE lineno > 1'   # the printed line numbers only
# 2
# 3
gvnix head -n 6 app.log --sql 'SELECT count(*) AS n, max(length(line)) AS widest'   # how many, and the widest line
# 6	58
```

## 4. Other formats

```sh
gvnix head -n 3 app.log --emit jsonl   # rows as JSON lines
# {"line":"2026-11-14 08:00:01 INFO  api: started on :8080","lineno":1}
# …
gvnix head -n 2 app.log --emit ljsonl   # with the line's length
# {"l":77,"line":"2026-11-14 08:00:01 INFO  api: started on :8080","lineno":1}
# …
gvnix head -n 4 app.log --select line --emit csv   # the line field as CSV
# line
# 2026-11-14 08:00:01 INFO  api: started on :8080
# …
gvnix head -n 3 app.log --emit 'fmt:{lineno}. {line:.19}'   # a template: number, then truncated line
# 1. 2026-11-14 08:00:01
# 2. 2026-11-14 08:00:02
# 3. 2026-11-14 08:01:17
```

## 5. Records: `from` and `--in`

```sh
# --in FMT decodes head's input (standard input); head then counts records, each one
# read as its fields separated by tabs
gvnix head -n 2 --in jsonl --emit jsonl < app.jsonl   # head counts decoded records
# {"line":"2026-11-14T08:00:01Z\tINFO\tapi\tstarted on :8080","lineno":1}
# {"line":"2026-11-14T08:02:40Z\tERROR\tdb\ttimeout after 3s","lineno":2}

# --in FMT,at=output decodes the lines head prints: --sql sees the record's fields
gvnix head -n 3 app.jsonl --in jsonl,at=output --sql "WHERE level = 'ERROR'" --select service,msg   # the record's fields, projected
# {"service":"db","msg":"timeout after 3s"}

# from, then head: the first record that is not INFO
gvnix run 'from jsonl app.jsonl --sql "WHERE level <> '"'"'INFO'"'"'" | head -n 1'   # the first record that is not INFO
# {"ts":"2026-11-14T08:02:40Z","level":"ERROR","service":"db","msg":"timeout after 3s"}
```

With a schema (`--schema @app-log`, see [../USAGE.md §4](../USAGE.md#4---in-from-and---schema-reading-formats))
the fields and types are fixed, so a misspelt field is reported before anything runs.

## 6. Route in one pass

```sh
# of the first 6 lines: errors and warnings to bad.log, the rest to stdout
gvnix head -n 6 app.log --out_Bad="regexp_expr(line, '/ERROR|WARN/')" --port Bad=bad.log   # errors and warnings to bad.log, the rest to stdout
# 2026-11-14 08:00:01 INFO  api: started on :8080
# 2026-11-14 08:00:02 INFO  db: connected to primary
# 2026-11-14 08:02:41 INFO  db: retry 1 ok
# bad.log: the WARN line and the two ERROR lines
gvnix head -n 1 app.log --port 'out=file:first.jsonl?format=jsonl'   # stdout as a JSONL file
```

Error records carry `applet`, `path`, `errno` (`ENOENT`, `EACCES`, `EISDIR`, …), `code` (the
same error as a number: 2, 13, 21) and `message`. `head` fills both errno fields for every
I/O error it reports: an operand it could not open, and an operand whose read failed — a
directory operand is of that second kind, because `head` opens it and fails on the read, as
GNU does. A usage-like complaint (`invalid number of bytes: ‘x’`) has no I/O error behind
it, so it keeps no `errno` and an `errno =` rule does not take it. Routing moves the
record, it does not forgive it: the exit code stays GNU's 1.

```sh
gvnix head -n 1 nope.log app.log --err_Missing="errno = 'ENOENT'" --port Missing=missing.txt   # a missing file is an error record too
# ==> app.log <==
# 2026-11-14 08:00:01 INFO  api: started on :8080           (exit 1)
# missing.txt: head: cannot open 'nope.log' for reading: No such file or directory

# two rules, two kinds of failure; the directory operand's EISDIR matches nothing, so it
# stays on stderr
gvnix head -n 1 nope.log locked d app.log \
  --err_Missing="errno = 'ENOENT'" --port Missing=m.txt \
  --err_Perm="errno = 'EACCES'"    --port Perm=p.txt   # two failures, two ports; EISDIR stays on stderr
# ==> d <==
#
# ==> app.log <==
# 2026-11-14 08:00:01 INFO  api: started on :8080           (exit 1)
# stderr:   head: error reading 'd': Is a directory
# m.txt:    head: cannot open 'nope.log' for reading: No such file or directory
# p.txt:    head: cannot open 'locked' for reading: Permission denied

# the records themselves, as JSONL, with their errno
gvnix head nope.log d --port 'err=file:err.jsonl?format=jsonl' > /dev/null   # the error records themselves, as JSONL
# err.jsonl: {"applet":"head","path":"nope.log","errno":"ENOENT","code":2,…}
#            {"applet":"head","path":"d","errno":"EISDIR","code":21,…}
```

## 7. In pipelines

```sh
gvnix run 'seq 1000000000 | head -n 3'     # seq stops as soon as head has its 3 lines
gvnix run 'cat app.log | head -n 3 --sql "WHERE line LIKE '"'"'%db%'"'"'"'   # only the db lines of the first 3
# 2026-11-14 08:00:02 INFO  db: connected to primary
gvnix run 'sql "SELECT value FROM range(0, 10) ORDER BY value DESC" | head -n 3'   # head over any producer's rows
```

## 8. Look before running

`head -n N` on one input is lowered to a `limit N` in the plan:

```sh
gvnix head -n 1 app.log --explain   # the plan: head -n 1 is lowered to limit 1
# stage 1: head -n 1 app.log --explain
#   runs: in process
#   input: bytes
#   output: text (gvnix.text {line, lineno})
#   lowering: limit 1
# actions:
#   head.read (Read) app.log
gvnix explain 'cat app.log | head -n 3'   # two stages, each planned
gvnix head -n 3 app.log --dry-run --stats   # authorized, not run
```

## 9. Waiting with `retry`

`retry` runs a command until it succeeds; the tried command's stdin and stdout are the null
device, so this waits for a file, it does not print it:

```sh
gvnix retry --tries 20 --min-sleep 1s -- head -n 1 report.txt   # until report.txt exists
```

`applets/retry/USAGE.md` shows the options in full.

## 10. Planned

- `FROM head(…)` in the full `gvnix sql` (M6).
