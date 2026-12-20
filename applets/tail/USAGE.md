# `tail` usage

`gvnix tail` prints the last part of files exactly as GNU `tail` 9.4 does, follow mode
included ([§9](#9-following-a-file)), and gives every line it prints the fields `line` and
`lineno`, which you can filter, sort, route and reformat. The options every command shares
(`--sql`, `--emit`, `--in`, routing, ports, `explain`) are explained once in
[../USAGE.md](../USAGE.md); this page shows them on `tail`. The example files (`app.log`,
`users.csv`, `app.jsonl`) are listed in [cat's usage](../cat/USAGE.md#example-files).

`tail` is a line tool: it does not know formats. Records go through `from FMT` or
`--in FMT` ([§5](#5-records-from-and---in)).

## 1. As GNU `tail`

```sh
gvnix tail app.log                   # the last 10 lines
gvnix tail -n 2 app.log              # the last 2   (--lines=2; obsolete form: tail -2)
# 2026-11-14 08:06:00 INFO  api: health ok
# 2026-11-14 08:07:33 WARN  db: replica lag 4s
gvnix tail -n +2 users.csv           # from line 2 on: drop a header (+1 prints everything)
# 1,Ana,Lisbon
# 2,Bo,Oslo
# 3,Cy,Rome
# 4,Di,Oslo
gvnix tail +4 users.csv              # obsolete form of -n +4
gvnix tail -c 12 app.log             # the last 12 bytes: lica lag 4s
gvnix tail -c +370 app.log           # from byte 370 on
gvnix tail -q -n 1 app.log users.csv # no headers (--quiet, --silent)
gvnix tail -v -n 1 users.csv         # always a header (--verbose)
# ==> users.csv <==
# 4,Di,Oslo
printf 'a\0b\0c\0' | gvnix tail -z -n 2 | tr '\0' '\n'   # NUL-terminated lines
gvnix seq 100000 | gvnix tail -n 2    # a pipe: kept in a ring buffer of 2 lines
```

A regular file is read backwards from its end, so `tail -n 1` of a huge log costs the same
as of a small one. Counts take the suffixes `b`, `kB`, `K`, `MB`, `M`, … as in `head`.

**Not supported:** `--max-unchanged-stats=N` (the number of unchanged `stat`s after which
a polled file is re-opened; out of scope for this applet, refused like the other GNU
options this port does not implement):

```sh
gvnix tail --max-unchanged-stats=2 app.log   # refused, as the other GNU-only options
# tail: option '--max-unchanged-stats' is not supported by gvnix yet
# Try 'tail --help' for more information.        (exit 1)
```

Following itself is here — [`-f`, `-F`, `--follow`, `--retry`, `--pid`, `-s`](#9-following-a-file).

## 2. Fields

`gvnix help tail --schema` shows them:

| Field | Type | |
|---|---|---|
| `line` | text (bytes if not UTF-8) | a line as `tail` prints it, without the newline |
| `lineno` | u64 | 1-based number of the line in `tail`'s output (not its line number in the file) |

So `tail -n 2` of an 8-line file gives `lineno` 1 and 2. As with `head`, the `==> f <==`
headers and blank separators of several files are rows too; use `-q` to get data lines only.

```sh
gvnix help tail --schema            # the declared fields: line, lineno
gvnix tail -n 2 app.log --emit jsonl   # lineno counts tail's output, not the file
# {"line":"2026-11-14 08:06:00 INFO  api: health ok","lineno":1}
# {"line":"2026-11-14 08:07:33 WARN  db: replica lag 4s","lineno":2}
```

## 3. Filter, sort

`--sql` runs on what `tail` prints:

```sh
gvnix tail -n 5 app.log --sql "WHERE regexp_expr(line, '/ERROR|WARN/ and not /lag/')"   # errors and warnings, the lag one out
# 2026-11-14 08:02:40 ERROR db: timeout after 3s
# 2026-11-14 08:05:09 ERROR api: upstream 502 from payments
gvnix tail -n 4 app.log --sql 'ORDER BY lineno DESC'          # newest first
# 2026-11-14 08:07:33 WARN  db: replica lag 4s
# 2026-11-14 08:06:00 INFO  api: health ok
# 2026-11-14 08:05:09 ERROR api: upstream 502 from payments
# 2026-11-14 08:02:41 INFO  db: retry 1 ok
gvnix tail -n +2 users.csv --sql "WHERE line LIKE '%,Oslo'"   # skip the header, then filter
# 2,Bo,Oslo
# 4,Di,Oslo
gvnix tail -n 2 app.log --sql 'SELECT lineno, line'   # the printed lines, their fields
# 1	2026-11-14 08:06:00 INFO  api: health ok
# 2	2026-11-14 08:07:33 WARN  db: replica lag 4s
gvnix tail -n 3 app.log --sql @problems    # .gvnix/filters/problems.sql: WHERE regexp_expr(line, '/ERROR|WARN/')
```

## 4. Other formats

```sh
gvnix tail -n +2 users.csv --emit 'fmt:{lineno:>2} | {line}'   # users.csv minus its header, numbered
#  1 | 1,Ana,Lisbon
#  2 | 2,Bo,Oslo
#  …
gvnix tail -n 3 app.log --select line --emit tsv   # the line field alone, tab-separated
gvnix tail -n 3 app.log --emit 'fmt:{line|json}'   # |json escapes the line for safety
# "2026-11-14 08:05:09 ERROR api: upstream 502 from payments"
# …
gvnix tail -n 1 app.log --emit msgpack | gvnix from msgpack --emit jsonl   # any output through a binary format and back
# {"line":"2026-11-14 08:07:33 WARN  db: replica lag 4s","lineno":1}
```

## 5. Records: `from` and `--in`

The use case: a service writes JSON logs, and `tail` shows them as readable text, filtered
on their fields.

```sh
# --in FMT,at=output decodes the lines tail prints; --sql/--select/routes see the fields
gvnix tail -n 3 app.jsonl --in jsonl,at=output --emit 'fmt:{level:5} {service}: {msg}'   # the last 3 records, decoded and formatted
# INFO  db: retry 1 ok
# ERROR api: upstream 502 from payments
# WARN  db: replica lag 4s

# with a schema file, ts is a time and mistakes are found before reading
gvnix tail -n 4 app.jsonl --in jsonl,at=output --schema @app-log \
  --sql "WHERE ts >= '2026-11-14T08:05:00Z'" --emit 'fmt:{ts|iso} {level:5} {service}: {msg}'   # with a schema: ts is a time, checked early
# 2026-11-14T08:05:09Z ERROR api: upstream 502 from payments
# 2026-11-14T08:07:33Z WARN  db: replica lag 4s
gvnix tail -n 4 app.jsonl --in jsonl,at=output --schema @app-log --sql "WHERE lvl = 'x'"   # unknown field: refused before reading
# tail: --sql 'WHERE lvl = 'x'': column 7: unknown field 'lvl' (fields: ts, level, service, msg)

# tail, then from
gvnix run 'tail -n 3 app.jsonl | from jsonl --select level,msg'   # tail's lines into from, projected
# {"level":"INFO","msg":"retry 1 ok"}
# {"level":"ERROR","msg":"upstream 502 from payments"}
# {"level":"WARN","msg":"replica lag 4s"}

# --in FMT decodes tail's input (standard input): tail counts records, each read as its
# fields separated by tabs
gvnix tail -n 2 --in jsonl < app.jsonl   # --in decodes stdin: fields as tab-separated text
# 2026-11-14T08:05:09Z	ERROR	api	upstream 502 from payments
# 2026-11-14T08:07:33Z	WARN	db	replica lag 4s
```

`.gvnix/schemas/app-log.yml` here declares `ts` (`time`), `level`, `service`, `msg` (`str`);
the format is in [../USAGE.md §4](../USAGE.md#4---in-from-and---schema-reading-formats).
After a line-selecting command only line formats make sense (`jsonl`, `ljsonl`): CSV loses
its header to `tail`.

## 6. Route in one pass

```sh
# of the last 6 lines: errors to errors.log, a JSONL copy of the warnings, the rest to stdout
gvnix tail -n 6 app.log --out_Err="line LIKE '%ERROR%'" --port Err=errors.log \
                       --out_Warn+="line LIKE '%WARN%'" --port 'Warn=warn.jsonl?format=jsonl'   # first match wins; the rest go to stdout
# 2026-11-14 08:01:17 WARN  api: slow request /orders 1250ms
# 2026-11-14 08:02:41 INFO  db: retry 1 ok
# 2026-11-14 08:06:00 INFO  api: health ok
# 2026-11-14 08:07:33 WARN  db: replica lag 4s
# warn.jsonl: {"line":"2026-11-14 08:01:17 WARN  api: slow request /orders 1250ms","lineno":1} …

# routes on decoded records
gvnix tail -n 3 app.jsonl --in jsonl,at=output --sql "WHERE level <> 'INFO'" \
  --out_Err="level = 'ERROR'" --port Err=errs.jsonl   # routes see the record's fields
# {"ts":"2026-11-14T08:07:33Z","level":"WARN","service":"db","msg":"replica lag 4s"}
# errs.jsonl: {"ts":"2026-11-14T08:05:09Z","level":"ERROR","service":"api","msg":"upstream 502 from payments"}

# a port profile: gvnix ports new file/applog, then edit path/format/append
gvnix tail -n 5 app.log --out_Err="line LIKE '%ERROR%'" --port Err=@file/applog   # a port profile: gvnix ports new file/applog, then edit path/format/append
gvnix ports show file/applog   # the profile's resolved URI
# …
# resolves to: file:errors.jsonl?format=jsonl&append=true
```

Error records carry `applet`, `path`, `errno` (`ENOENT`, `EACCES`, `EISDIR`, …), `code` (the
same error as a number: 2, 13, 21) and `message`. `tail` fills both errno fields for every
I/O error it reports: an operand it could not open, and an operand whose read failed — a
directory operand is of that second kind, because `tail` opens it and fails on the read, as
GNU does. A usage-like complaint (`invalid number of bytes: ‘x’`) has no I/O error behind
it, so it keeps no `errno` and an `errno =` rule does not take it. Routing moves the
record, it does not forgive it: the exit code stays GNU's 1, and a read failure that GNU
says ends the run still ends it (`tail -c +1 d f.txt` never reaches `f.txt`).

```sh
gvnix tail -n 1 nope.log app.log --err_Missing="errno = 'ENOENT'" --port Missing=missing.txt   # a missing file is an error record too
# ==> app.log <==
# 2026-11-14 08:07:33 WARN  db: replica lag 4s                 (exit 1)
# missing.txt: tail: cannot open 'nope.log' for reading: No such file or directory

# two rules, two kinds of failure; the directory operand's EISDIR matches nothing, so it
# stays on stderr
gvnix tail -n 1 nope.log locked d app.log \
  --err_Missing="errno = 'ENOENT'" --port Missing=m.txt \
  --err_Perm="errno = 'EACCES'"    --port Perm=p.txt   # two failures, two ports; EISDIR stays on stderr
# ==> d <==
#
# ==> app.log <==
# 2026-11-14 08:07:33 WARN  db: replica lag 4s                 (exit 1)
# stderr:   tail: error reading 'd': Is a directory
# m.txt:    tail: cannot open 'nope.log' for reading: No such file or directory
# p.txt:    tail: cannot open 'locked' for reading: Permission denied

# the records themselves, as JSONL, with their errno
gvnix tail nope.log d --port 'err=file:err.jsonl?format=jsonl' > /dev/null   # the error records themselves, as JSONL
# err.jsonl: {"applet":"tail","path":"nope.log","errno":"ENOENT","code":2,…}
#            {"applet":"tail","path":"d","errno":"EISDIR","code":21,…}
```

## 7. In pipelines

```sh
gvnix run 'tail -n 4 app.log | rev'   # the lines, reversed
gvnix run 'cat app.log | tail -n 2 --sql "SELECT lineno, line"'   # fields of the last 2 lines of stdin
gvnix run 'cat users.csv | tail -n +2 > rows.csv'   # drop the header line
```

## 8. Look before running

```sh
gvnix explain 'tail -n 3 app.jsonl | from jsonl --sql "WHERE level = '"'"'ERROR'"'"'"'   # each stage's plan, then the actions
# stage 1: tail -n 3 app.jsonl
#   …
# stage 2: from jsonl --sql "WHERE level = 'ERROR'"
#   …
#   + decode: jsonl records the applet writes (fields from the first 100 records)
#     query: --sql 'WHERE level = 'ERROR''
#     output: jsonl
# actions:
#   tail.read (Read) app.jsonl
gvnix explain 'tail -n 3 --in jsonl'     # "+ decode first: jsonl records on its input"
gvnix tail -n 3 app.log --dry-run --stats   # authorized, not run
gvnix actions tail -n 3 app.log           # tail.read on app.log
```

## 9. Following a file

`tail -f app.log` prints the last part of the file and then stays, printing what is
appended. The three ways to ask, and what each one means, are GNU's:

| form | meaning |
|---|---|
| `-f`, `--follow`, `--follow=descriptor` | follow the **descriptor**: the file stays interesting even if its name is removed, but a re-created name is not picked up |
| `-F`, `--follow=name --retry` | follow the **name**: re-open it when it disappears, is replaced or is truncated — what a rotating log needs |
| `--follow=name` | the name, without waiting for it to appear; a name that is not there at the start ends the run (`no files remaining`, exit 1) |

`--retry` on its own re-opens a file that fails to open at the start; `--pid=PID` ends a
following run when that process is gone; `-s N` sets how long a wait is when the port
polls instead of using the kernel's watch. All three follow GNU's messages and warnings —
including the two that only make sense without following (`warning: --retry ignored;
--retry is useful only when following`) — and none of them changes the exit status except
where GNU's does. `--max-unchanged-stats` stays refused ([§1](#1-as-gnu-tail)).

```sh
gvnix tail -f app.log                 # print the end, then what is appended
gvnix tail -F app.log                 # and follow a rotation or a rename
gvnix tail -f a.log b.log             # both, with a header before each new file
gvnix tail -F app.log --pid=12345     # stop when that process is gone
gvnix tail -f app.log -s 0.5          # wait half a second between reads
```

A following `tail` prints what appears, and says what it had to do to keep following:

```console
$ gvnix tail -F app.log     # the end of the file, then what is appended
one
two
                                          # `mv app.log app.log.1` and a new app.log
tail: 'app.log' has become inaccessible: No such file or directory
tail: 'app.log' has appeared;  following new file
after rotation
```

A truncation is reported (`f: file truncated`) and reading starts again from the top; a
file replaced under `-F` is re-opened (`'f' has been replaced;  following new file`). With
several files, the header before each file appears exactly when GNU's does — only when
there is something to print under that name ([NOTES.md](NOTES.md), "Following: headers").

Following composes with pipelines and with the record side, and it stays cheap: reading
what is new is a seek, so following a file that grows by 100 MiB costs no memory
(NOTES.md, "Following: memory and the 100 MiB append"). A reader that closes ends the run:

```console
$ gvnix run 'tail -f app.log | head -n 1'   # head closes: the run ends, status 0
first
$ echo $?
0
```

A following `tail` can feed a query or a record decoder. One thing to know: today the rows
or records that come after a stage that has not ended are produced **when the run ends**,
not while it follows (`CONTRACT_REQUEST.md` §4). A run that ends by itself — `--pid` of a
process that goes away — therefore still gives the right answer, all of it:

```console
$ sleep 3 & [1] 4102
$ gvnix tail -f app.log --pid=4102 --sql "WHERE line LIKE 'ERROR%'"   # stops with the process; all rows arrive
ERROR disk full
$ gvnix tail -F app.jsonl --in jsonl,at=output --emit jsonl --pid=4102   # records decoded; a bad one is reported
{"a":1}
{"a":2}
tail: --in jsonl: line 2: expected ident at column 2     (on stderr, exit 1)
```

The bad record does not stop the run: the decoder reports it and re-synchronises at the
next one, and a truncation or rotation discards the record it cut short
(`Output::boundary()`, `CONTRACT_REQUEST.md` §4).

### Records and a binary format: start at a record boundary

A line format has line breaks to re-synchronise on, so `--in jsonl,at=output` after a
followed `tail` can pick up at the next line. A binary format (msgpack, cbor) has no such
marker: the *records* are the stream, and half a record is not a record. So a following run
over one has to start where a record starts, and `tail` itself changes nothing for that —
it is the byte position you ask for that decides:

```sh
gvnix tail -F app.msgpack -c +1 --in msgpack,at=output   # every record in the file
gvnix tail -F app.msgpack -n 0  --in msgpack,at=output   # only records appended after now
```

`-c +1` is the form that reads the whole file, and it is what the case
`tail-F-msgpack-rotate` uses. Real run (`x.jsonl` = `{"a":1}`, `{"a":2}`; the `.msg` file
is `gvnix from jsonl x.jsonl --emit msgpack`, i.e. the bytes `81a16101 81a16102`):

```console
$ gvnix tail -F x.msg -c +1 --in msgpack,at=output --emit 'fmt:a={a}' --pid=4102   # every record, from the first
a=1
a=2
```

`-n 0` / `-c 0` means "from the end of the file", where nothing has been read yet — so the
plan for a field-dependent consumer has no fields to plan against. That is visible, and it
is not a following bug: with a record appended after the run starts, the same command says
so on stderr and then prints the record when it arrives:

```
tail: --emit: fmt: column 3: unknown field 'a' (fields: )      # nothing read yet
a=3                                                            # appended 0.5 s later
```

Use `--schema @name` (or a format that does not name fields) with `-n 0`, or `-c +1` and
let the filter drop what was already there.

What the boundary rule buys in the following case: after a truncation or a rotation, `tail`
marks the restart (`Output::boundary()`), and the decoder skips to the next whole record
instead of failing on the glued-together bytes — its message says exactly that ("the
records up to where the input restarts are skipped", `crates/gvnix-runner/src/decode.rs:206`).

## 10. Planned

- **Schema-compiled decoders (M6):** protobuf, flatbuffers, Avro (`--in protobuf:len32`),
  tested on `tail -F` of a growing, rotating log.
- `--max-unchanged-stats` (out of scope for now; refused).
