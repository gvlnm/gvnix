# `cat` usage

`gvnix cat` concatenates files exactly as GNU `cat` 9.4 does, and gives every line it prints
the fields `line` and `lineno`, which you can filter, aggregate, route and reformat. The
options every command shares (`--sql`, `--emit`, `--in`, routing, ports, `explain`) are
explained once in [../USAGE.md](../USAGE.md); this page shows them on `cat`.

`cat` is a line tool: it does not know formats. To work on the fields of JSONL, CSV or
msgpack records, use `from FMT` or `--in FMT` ([§5](#5-records-in-jsonl-from-and---in)).

### Example files

The examples on this page (and on the `head`, `tail`, `tee` and `rev` pages) use these
files:

```text
$ cat app.log
2026-11-14 08:00:01 INFO  api: started on :8080
2026-11-14 08:00:02 INFO  db: connected to primary
2026-11-14 08:01:17 WARN  api: slow request /orders 1250ms
2026-11-14 08:02:40 ERROR db: timeout after 3s
2026-11-14 08:02:41 INFO  db: retry 1 ok
2026-11-14 08:05:09 ERROR api: upstream 502 from payments
2026-11-14 08:06:00 INFO  api: health ok
2026-11-14 08:07:33 WARN  db: replica lag 4s
$ cat users.csv
id,name,city
1,Ana,Lisbon
2,Bo,Oslo
3,Cy,Rome
4,Di,Oslo
$ cat app.jsonl
{"ts":"2026-11-14T08:00:01Z","level":"INFO","service":"api","msg":"started on :8080"}
{"ts":"2026-11-14T08:02:40Z","level":"ERROR","service":"db","msg":"timeout after 3s"}
{"ts":"2026-11-14T08:02:41Z","level":"INFO","service":"db","msg":"retry 1 ok"}
{"ts":"2026-11-14T08:05:09Z","level":"ERROR","service":"api","msg":"upstream 502 from payments"}
{"ts":"2026-11-14T08:07:33Z","level":"WARN","service":"db","msg":"replica lag 4s"}
```

`server.conf` is a small config file with comments, a tab and runs of blank lines.

## 1. As GNU `cat`

```sh
gvnix cat app.log users.csv          # concatenate
echo header | gvnix cat - users.csv  # `-` is standard input (may repeat; read once)
gvnix cat -n server.conf             # number every line (numbers continue across files)
#      1	# server config
#      2	port = 8080
#      3
#      4
#      5	# logging
#      …
gvnix cat -b server.conf             # number non-blank lines only (overrides -n)
gvnix cat -s server.conf             # squeeze runs of blank lines into one (across files too)
gvnix cat -E users.csv               # $ at each line end
# id,name,city$
# 1,Ana,Lisbon$
gvnix cat -T server.conf             # TAB as ^I:  level^I= info
gvnix cat -A server.conf             # -vET: everything visible
# level^I= info$
printf 'caf\xc3\xa9\r\n\x01x\x7f\n' | gvnix cat -v    # ^ and M- notation (-e = -vE, -t = -vT)
# cafM-CM-)^M
# ^Ax^?
gvnix cat -u app.log                 # -u is accepted and ignored (POSIX)
```

Every GNU `cat` option is supported; nothing is refused. A last line without a newline stays
without one (and `-E` prints `$` only where a newline was).

## 2. Fields

`gvnix help cat --schema` shows them:

| Field | Type | |
|---|---|---|
| `line` | text (bytes if not UTF-8) | the line as `cat` prints it, without the newline |
| `lineno` | u64 | 1-based number of the line in `cat`'s output |

`line` is the *printed* line: with `-n` it starts with the number and a tab, with `-A` it
ends in `$`. So filter plain lines without those options, or match what is printed:

```sh
gvnix help cat --schema           # the fields --sql and routes can see: line, lineno
gvnix cat -n server.conf --sql "WHERE line LIKE '%=%'"      # still cat -n text, numbers kept
#      2	port = 8080
#      6	level	= info
#      8	host = 0.0.0.0
gvnix cat -A server.conf --sql "WHERE line LIKE '%^I%'"   # match the printed line: ^I and $ are what -A shows
# level^I= info$
```

A line that is not valid UTF-8 is kept as bytes: in JSON it is `{"$bytes":"Yf9i"}`.

## 3. Filter, sort, aggregate

```sh
gvnix cat app.log --sql "WHERE line LIKE '%ERROR%'"            # grep-like, still cat text
# 2026-11-14 08:02:40 ERROR db: timeout after 3s
# 2026-11-14 08:05:09 ERROR api: upstream 502 from payments
gvnix cat -n app.log --sql "WHERE line LIKE '%ERROR%'"         # with the original line numbers
#      4	2026-11-14 08:02:40 ERROR db: timeout after 3s
#      6	2026-11-14 08:05:09 ERROR api: upstream 502 from payments
gvnix cat server.conf --sql "WHERE line <> '' AND line NOT LIKE '#%'"   # config without comments
# port = 8080
# level	= info
# host = 0.0.0.0
gvnix cat app.log --sql "SELECT lineno, line WHERE line REGEXP 'WARN'"   # take fields out of a match
# 3	2026-11-14 08:01:17 WARN  api: slow request /orders 1250ms
# 8	2026-11-14 08:07:33 WARN  db: replica lag 4s
gvnix cat app.log --sql "WHERE line LIKE '%ERROR%'" --select lineno   # just the line numbers
# 4
# 6
gvnix cat app.log --sql 'ORDER BY length(line) DESC LIMIT 2'   # the two longest lines
gvnix cat app.log users.csv --sql 'SELECT count(*) AS lines, max(lineno) AS last'   # count and last lineno
# 13	13
```

**Pattern expressions** combine regexes with `and`, `or`, `not` (each regex compiled
alone):

```sh
gvnix cat app.log --sql "WHERE regexp_expr(line, '/ERROR|WARN/ and not / db: /')"   # and, or, not: db lines out
# 2026-11-14 08:01:17 WARN  api: slow request /orders 1250ms
# 2026-11-14 08:05:09 ERROR api: upstream 502 from payments
```

**Extract and group.** `GROUP BY` and `ORDER BY` may use a select alias (or repeat the
expression):

```sh
gvnix cat app.log --sql "SELECT regexp_extract(line, '(INFO|WARN|ERROR)') AS level, count(*) AS n
                        GROUP BY level ORDER BY n DESC, level"   # how many lines of each level
# INFO	4
# ERROR	2
# WARN	2
gvnix cat app.log --sql "SELECT regexp_extract(line, ' (\w+): ', 1) AS svc, count(*) AS n
                        WHERE regexp_like(line, 'error|warn', 'i')
                        GROUP BY regexp_extract(line, ' (\w+): ', 1) ORDER BY svc"   # errors and warnings, per service
# api	2
# db	2
gvnix cat app.log --sql "SELECT regexp_extract(line, '(\d+)ms', 1) AS ms WHERE line LIKE '%ms'"   # the request time out of the text
# 1250
```

**Saved filters**: with `.gvnix/filters/problems.sql` holding
`WHERE regexp_expr(line, '/ERROR|WARN/')`:

```sh
gvnix cat app.log --sql @problems   # the saved filter: the ERROR and WARN lines
```

Mistakes are found before anything is read:

```sh
gvnix cat app.log --sql "WHERE lne LIKE 'x'"   # a misspelt field: refused before reading
# cat: --sql 'WHERE lne LIKE 'x'': column 7: unknown field 'lne' (fields: line, lineno)   (exit 1)
```

## 4. Other formats

```sh
gvnix cat app.log --sql "WHERE lineno BETWEEN 3 AND 4" --emit jsonl   # rows as JSON lines
# {"line":"2026-11-14 08:01:17 WARN  api: slow request /orders 1250ms","lineno":3}
# {"line":"2026-11-14 08:02:40 ERROR db: timeout after 3s","lineno":4}
gvnix cat users.csv --sql 'lineno > 1' --emit csv   # the whole line as one CSV cell
# line,lineno
# "1,Ana,Lisbon",2
# …
gvnix cat app.log --sql "WHERE line LIKE '%ERROR%'" --emit 'fmt:{lineno:>3}: {line|upper}'   # a template: width, and |upper
#   4: 2026-11-14 08:02:40 ERROR DB: TIMEOUT AFTER 3S
#   6: 2026-11-14 08:05:09 ERROR API: UPSTREAM 502 FROM PAYMENTS
gvnix cat app.log --emit 'fmt:{lineno:03} {line:.30}' --sql 'LIMIT 3'   # zero-padded number, truncated text
# 001 2026-11-14 08:00:01 INFO  api:
# 002 2026-11-14 08:00:02 INFO  db:
# 003 2026-11-14 08:01:17 WARN  api:
```

## 5. Records in JSONL: `from` and `--in`

`cat` reads lines. Three ways to get at the fields of records:

```sh
# 1. from: the neutral record streamer (output in the input's format)
gvnix from jsonl app.jsonl --sql "WHERE level <> 'INFO'" --emit 'fmt:{level:5} {service}: {msg}'   # from: the records' own fields
# ERROR db: timeout after 3s
# ERROR api: upstream 502 from payments
# WARN  db: replica lag 4s

# 2. --in FMT decodes cat's input (standard input); cat then reads each record's text,
#    the fields separated by tabs. --sql still sees line and lineno.
gvnix cat --in jsonl --sql "WHERE regexp_expr(line, '/ERROR/ and /db/')" < app.jsonl   # decode stdin: fields as tab-separated text
# 2026-11-14T08:02:40Z	ERROR	db	timeout after 3s
gvnix cat -n --in jsonl < app.jsonl   # numbered records, one per line
#      1	2026-11-14T08:00:01Z	INFO	api	started on :8080
#      …

# 3. --in FMT,at=output decodes the lines cat prints: --sql, --select and routes see the
#    record's fields, and the output is JSONL unless --emit says otherwise.
gvnix cat app.jsonl --in jsonl,at=output --sql "WHERE level = 'ERROR'" --select service,msg   # --sql sees the record's fields
# {"service":"db","msg":"timeout after 3s"}
# {"service":"api","msg":"upstream 502 from payments"}
gvnix cat app.jsonl --in jsonl,at=output --emit 'fmt:{ts} {level:5} {service}: {msg}'   # or a template of the record's fields
# 2026-11-14T08:00:01Z INFO  api: started on :8080
# …
```

Without `at=output`, a record field is not a `cat` field:
`gvnix cat --in jsonl --sql "WHERE level = 'ERROR'" < app.jsonl` is
`unknown field 'level' (fields: line, lineno)`. Give `--in` (without `at=output`) the
records on standard input, as above, not as a FILE operand.

## 6. Route in one pass

```sh
# errors to errors.log, warnings to warn.log, the rest to stdout (first match wins)
gvnix cat app.log --out_Err="line LIKE '%ERROR%'" --port Err=errors.log \
                 --out_Warn="line LIKE '%WARN%'" --port Warn=warn.log   # first match wins; the rest go to stdout
# 2026-11-14 08:00:01 INFO  api: started on :8080
# 2026-11-14 08:00:02 INFO  db: connected to primary
# 2026-11-14 08:02:41 INFO  db: retry 1 ok
# 2026-11-14 08:06:00 INFO  api: health ok

# += copies: every line on stdout, a JSONL copy of the errors on the side
gvnix cat app.log --out_Err+="line LIKE '%ERROR%'" --port 'Err=file:err.jsonl?format=jsonl' | wc -l   # += copies: all out, errors beside
# 8
# err.jsonl: {"line":"2026-11-14 08:02:40 ERROR db: timeout after 3s","lineno":4} …

gvnix cat app.log --out_Err="line LIKE '%ERROR%'" --port Err=fd:3 3>fd3.txt   # a shell descriptor
gvnix cat app.log --out_All+=TRUE --port 'All=file:copy.log?append=true' > /dev/null   # appends
gvnix cat app.log --port 'out=file:all.jsonl?format=jsonl'    # stdout itself, as a JSONL file
gvnix cat app.log --routes @levels                            # rules in .gvnix/routes/levels.yml
```

**Errors** are records too (`applet`, `path`, `errno`, `code`, `message`, `lineno`):

```sh
gvnix cat nope.log app.log --sql 'LIMIT 1' \
  --err_Missing="errno = 'ENOENT'" --port 'Missing=missing.jsonl?format=jsonl'   # a missing file is an error record
# 2026-11-14 08:00:01 INFO  api: started on :8080           (exit 1: a file was missing)
# missing.jsonl: {"applet":"cat","path":"nope.log","errno":"ENOENT","code":2,
#                 "message":"nope.log: No such file or directory","lineno":null}
```

A rule without a port is refused before anything runs:
`gvnix cat app.log --out_Err="line LIKE '%ERROR%'"` →
`cat: --out_Err: no --port Err=URI binding (rows are never dropped silently)` (exit 2).

## 7. In pipelines

```sh
gvnix run 'cat app.log | head -n 2'   # the first 2 lines
gvnix run 'cat app.log --sql "WHERE line LIKE '"'"'%ERROR%'"'"'" | wc -l'     # 2
gvnix run 'cat app.log | rev | head -n 1'   # the last line, reversed
# 0808: no detrats :ipa  OFNI 10:00:80 41-11-6202
gvnix run 'cat users.csv | tail -n +2 > rows.csv'                            # drop the header
gvnix run 'cat app.jsonl | from jsonl --sql "WHERE level = '"'"'ERROR'"'"'" --select service,msg'   # cat's bytes into from, filtered
# {"service":"db","msg":"timeout after 3s"}
# {"service":"api","msg":"upstream 502 from payments"}
```

## 8. Look before running

```sh
gvnix explain 'cat app.log --sql "WHERE line LIKE '"'"'%ERROR%'"'"'" | wc -l'   # the plan: query, lowering, actions
# stage 1: cat app.log --sql "WHERE line LIKE '%ERROR%'"
#   runs: in process
#   input: bytes
#   output: rows gvnix.text {line, lineno}
#   lowering: none
#   + query: --sql 'WHERE line LIKE '%ERROR%''
#     plan: Applet > Filter
#     output: gvnix.text {line, lineno} as the applet's text
# stage 2: wc -l
#   …
gvnix cat --in jsonl --explain                 # shows "+ decode first: jsonl records on its input"
gvnix cat app.log --dry-run --stats            # authorized, not run
# …
# authorization: allowed
# estimate: reads 1 file(s), 390 bytes (directories and standard input not counted)
gvnix actions cat app.log users.csv            # cat.read on each operand
```

## 9. Waiting with `retry`

`retry` runs a command until it succeeds; a read of a file that is not there yet fails until
the run that writes it is done. The tried command's stdin and stdout are the null device,
so this watches for the file, it does not print it:

```sh
gvnix retry --tries 20 --min-sleep 1s -- cat report.txt   # until report.txt exists
```

`applets/retry/USAGE.md` shows the options in full.

## 10. Planned

- `FROM cat('app.log')` and joins in the full `gvnix sql` (M6).
- Every GNU `cat` option already works; nothing for `cat` itself is scheduled.
