# `tee` usage

`gvnix tee` copies standard input to standard output and to files exactly as GNU `tee` 9.4
does. What it passes on to standard output are lines with the fields `line` and `lineno`,
which you can filter, route and reformat; the FILEs always get the full, unchanged copy.
The options every command shares (`--sql`, `--emit`, `--in`, routing, ports, `explain`) are
explained once in [../USAGE.md](../USAGE.md); this page shows them on `tee`. The example
files (`app.log`, `app.jsonl`) are listed in [cat's usage](../cat/USAGE.md#example-files).

`tee` is a line tool: it does not know formats. Records go through `from FMT` or `--in FMT`
([§5](#5-records---in-and-from)).

## 1. As GNU `tee`

```sh
gvnix cat app.log | gvnix tee copy.log | gvnix wc -l       # 8, and copy.log has all 8 lines
echo 'deploy 1.4.2' | gvnix tee -a history.txt a.txt b.txt   # several files; -a appends
echo 'deploy 1.4.3' | gvnix tee -a history.txt > /dev/null   # appending again: nothing on stdout now
# history.txt: deploy 1.4.2
#              deploy 1.4.3
echo hi | gvnix tee -                 # `-` is a file named "-" (POSIX), not stdout
echo x | gvnix tee nodir/out.txt      # a failing FILE: the others and stdout still get the data
# tee: nodir/out.txt: No such file or directory
# x                                                       (exit 1)
gvnix seq 3 | gvnix tee -i i.txt       # ignore interrupts: finish the copy
gvnix seq 3 | gvnix tee -p out.txt | head -1     # -p: a closed pipe is not an error (warn-nopipe)
gvnix seq 100000 | gvnix tee --output-error=warn s.txt | head -n 1   # warn: the broken pipe is only a warning
# 1
# tee: 'standard output': Broken pipe                    (s.txt still gets all 100000 lines)
gvnix seq 3 | gvnix tee --output-error=exit /dev/full   # exit: the failed write stops the run, status 1
# 1
# 2
# 3
# tee: /dev/full: No space left on device                (exit 1)
```

`--output-error[=MODE]` takes `warn`, `warn-nopipe`, `exit`, `exit-nopipe`. Every GNU `tee`
option is supported; nothing is refused.

## 2. Fields

`gvnix help tee --schema` shows them:

| Field | Type | |
|---|---|---|
| `line` | text (bytes if not UTF-8) | a line `tee` passes on, without the newline |
| `lineno` | u64 | 1-based number of the line in `tee`'s output |

**The gvnix options act on standard output only.** `--sql`, `--select`, `--emit` and the
routes work on the copy `tee` passes on; each FILE operand gets every byte of the input,
as GNU `tee` writes it:

```sh
gvnix tee full.log --sql "WHERE line LIKE '%ERROR%'" < app.log    # stdout: the errors
# 2026-11-14 08:02:40 ERROR db: timeout after 3s
# 2026-11-14 08:05:09 ERROR api: upstream 502 from payments
# full.log: all 8 lines
```

## 3. Filter, reformat

```sh
gvnix tee full2.log --emit jsonl --sql 'LIMIT 2' < app.log    # full2.log: 8 lines of text
# {"line":"2026-11-14 08:00:01 INFO  api: started on :8080","lineno":1}
# {"line":"2026-11-14 08:00:02 INFO  db: connected to primary","lineno":2}
gvnix run 'cat app.log | tee snap2.log --sql "WHERE line LIKE '"'"'%db:%'"'"'" | wc -l'   # SQL filters stdout only; the file gets all bytes
# 4                                                          (snap2.log: 8 lines)
```

## 4. Route in one pass

Routes do with rows what `tee` does with bytes, so `tee` plus routes is a full splitter:

```sh
gvnix tee all.log --out_Err+="regexp_expr(line, '/ERROR/ or /WARN/')" \
  --port 'Err=file:problems.jsonl?format=jsonl' < app.log | wc -l   # a raw copy in all.log, a JSONL copy of the problems, stdout
# 8
# problems.jsonl:
# {"line":"2026-11-14 08:01:17 WARN  api: slow request /orders 1250ms","lineno":3}
# {"line":"2026-11-14 08:02:40 ERROR db: timeout after 3s","lineno":4}
# {"line":"2026-11-14 08:05:09 ERROR api: upstream 502 from payments","lineno":6}
# {"line":"2026-11-14 08:07:33 WARN  db: replica lag 4s","lineno":8}

gvnix tee --out_Err="line LIKE '%ERROR%'" --port Err=errors.log < app.log > rest.log   # without +, matching lines go to the port instead of stdout
# errors.log: 2 lines, rest.log: 6 lines
```

Error records (`applet`, `path`, `errno`, `code`, `message`) name the FILE that failed:

```sh
echo x | gvnix tee ro/out.txt --port 'err=file:err-tee.jsonl?format=jsonl'    # ro/ is read-only
# x                                                         (exit 1)
# err-tee.jsonl: {"applet":"tee","path":"ro/out.txt","errno":"EACCES","code":13,
#                 "message":"ro/out.txt: Permission denied","lineno":null}
```

## 5. Records: `--in` and `from`

```sh
gvnix tee --in jsonl dec.txt < app.jsonl | head -2   # --in FMT: stdout and the FILE get each record's text, fields tabbed
# 2026-11-14T08:00:01Z	INFO	api	started on :8080
# 2026-11-14T08:02:40Z	ERROR	db	timeout after 3s

gvnix tee --in jsonl,at=output raw.jsonl --sql "WHERE level='ERROR'" < app.jsonl   # raw.jsonl keeps the JSONL, stdout is filtered on the fields
# {"ts":"2026-11-14T08:02:40Z","level":"ERROR","service":"db","msg":"timeout after 3s"}
# {"ts":"2026-11-14T08:05:09Z","level":"ERROR","service":"api","msg":"upstream 502 from payments"}
# raw.jsonl: all 5 records

gvnix run 'tail -n 3 app.jsonl | tee last3.jsonl | from jsonl --select level,msg'   # keep the raw records, show fields
# {"level":"INFO","msg":"retry 1 ok"}
# {"level":"ERROR","msg":"upstream 502 from payments"}
# {"level":"WARN","msg":"replica lag 4s"}
```

## 6. In pipelines

```sh
gvnix run 'cat app.log | tee snap.log | wc -l'      # 8, and snap.log
```

Inside `gvnix run`, a later stage that stops reading (`… | tee f | head -n 1`) is not an
error: `tee` ends with status 0, where a shell pipeline reports 141 (SIGPIPE).

## 7. Look before running

```sh
gvnix explain 'cat app.log | tee snap.log | wc -l'   # the plan: cat, tee, wc, all in process
# …
# stage 2: tee snap.log
#   runs: in process
#   input: bytes
#   output: text (gvnix.text {line, lineno})
#   lowering: none
# …
# actions:
#   cat.read (Read) app.log
#   tee.write (Write) snap.log
#   wc.read (Read)
gvnix seq 3 | gvnix tee x.txt --dry-run       # authorized, nothing written: x.txt is not created
gvnix actions tee -a history.txt out.txt     # tee.write on both, attr append: true
```

## 8. Planned

- Passing rows through unchanged: today `tee` passes on *text*, so a stage after it in
  `gvnix run` sees `line`/`lineno`, not the fields of the stage before (revisited after M3,
  see `NOTES.md`).
- `tee -p` noticing a closed pipe while it waits for input (it notices at the next write
  today); designed together with `tail -f` (M5).
