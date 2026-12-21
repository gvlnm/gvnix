# 12. `grep`, `sed`, `sort`, `uniq`: the classic pipelines, and when SQL is shorter

> gvnix 0.1.0 · [all guides](README.md) · every output below is a real run on the
> [demo tree](README.md#follow-along) (`project/logs/app.log`: 2000 lines, the same for everyone)

Text pipelines are the heart of Unix, and gvnix does not replace them: `grep`, `sed`, `sort`,
`uniq`, `cut`, `tr`, `head`, `tail` and friends are GNU-compatible and compose as always. What
gvnix adds is a second way for the questions a pipeline answers clumsily (counting, grouping,
picking fields out of lines), and a way to turn a log into rows once and query it from then on.

## 1. The classic way: works as you expect

```
$ gvnix grep -c ERROR project/logs/app.log
75

$ gvnix grep -rn TODO project
project/notes/README.md:2:TODO: release notes
project/src/net/tcp.rs:2:// TODO: timeouts
project/src/net/dns.rs:2:// TODO: timeouts
project/src/net/udp.rs:2:// TODO: timeouts

$ gvnix sed -n '/ERROR/{s/ ERROR / !! /;p}' project/logs/app.log | gvnix head -2
2026-12-10 00:28:16 !! db: query took 12ms
2026-12-10 01:11:17 !! db: query took 12ms
```

"Which errors, how often" the classic way:

```
$ gvnix grep ERROR project/logs/app.log | gvnix cut -d" " -f4- | gvnix sort | gvnix uniq -c | gvnix sort -rn
     20 db: query took 12ms
     20 cache: miss key=user:42
     19 db: timeout after 3s
     16 http: GET /health 200
```

## 2. One process instead of five: `gvnix run` and `__p__`

Each `gvnix` in a shell pipe is a process. Inside `gvnix run '…'` the stages run in **one**
process, as threads:

```
$ gvnix run 'grep ERROR project/logs/app.log | cut -d" " -f4- | sort | uniq -c | sort -rn'
     20 db: query took 12ms
     20 cache: miss key=user:42
     19 db: timeout after 3s
     16 http: GET /health 200
```

The same without quoting, from any shell (`__p__` is the pipe):

```
$ gvnix grep ERROR project/logs/app.log __p__ wc -l
75
```

That matters in tight loops and on small machines; for a one-off it is a matter of taste.

## 3. The same questions in SQL

Every text command's lines are rows with the fields `line` and `lineno`. Counting:

```
$ gvnix grep ERROR project/logs/app.log --sql "SELECT count(*) AS errors"
75
```

Grouping by a part of the line, here the day:

```
$ gvnix cat project/logs/app.log --sql "SELECT substr(line, 1, 10) AS day, count(*) AS errors WHERE line LIKE '% ERROR %' GROUP BY substr(line, 1, 10) ORDER BY day"
2026-12-10	8
2026-12-11	4
2026-12-12	8
2026-12-13	7
2026-12-14	13
2026-12-15	3
2026-12-16	8
2026-12-17	7
2026-12-18	9
2026-12-19	8
```

Picking a field out with a regex, then grouping on it, with no `cut` column counting:

```
$ gvnix cat project/logs/app.log --sql "SELECT regexp_extract(line, ' (INFO|WARN|ERROR) ', 1) AS level, count(*) AS n GROUP BY level ORDER BY n DESC"
INFO	1744
WARN	181
ERROR	75

$ gvnix cat project/logs/app.log --sql "SELECT regexp_extract(line, '(INFO|WARN|ERROR) (.*)$', 2) AS msg, count(*) AS n WHERE line LIKE '% ERROR %' GROUP BY msg ORDER BY n DESC"
db: query took 12ms	20
cache: miss key=user:42	20
db: timeout after 3s	19
http: GET /health 200	16
```

Line numbers come for free:

```
$ gvnix grep -n ERROR project/logs/app.log --select lineno,line --sql "WHERE line LIKE '%timeout%' LIMIT 3"
135	2026-12-10 02:14:38 ERROR db: timeout after 3s
177	2026-12-10 02:56:32 ERROR db: timeout after 3s
321	2026-12-11 05:20:20 ERROR db: timeout after 3s
```

## 4. Split a stream in one pass

```
$ gvnix grep ERROR project/logs/app.log --out_Timeout="line LIKE '%timeout%'" --port Timeout=timeouts.txt > other-errors.txt
$ gvnix wc -l timeouts.txt other-errors.txt
  19 timeouts.txt
  56 other-errors.txt
  75 total
```

No `tee >(grep …)`, no reading the file twice. With `tail -F`, the same split runs live on a
growing log. Routing: [guide 14](14-triage.md).

## 5. Turn a log into rows once, then query it

Parse once into JSON lines (typed, named fields), then ask anything without regexes:

```
$ gvnix cat project/logs/app.log --sql "SELECT substr(line,1,19) AS ts, regexp_extract(line, ' (INFO|WARN|ERROR) ', 1) AS level, regexp_extract(line, '(INFO|WARN|ERROR) (.*)$', 2) AS msg" --emit jsonl > app.jsonl
$ gvnix head -2 app.jsonl
{"ts":"2026-12-10 00:00:00","level":"WARN","msg":"db: timeout after 3s"}
{"ts":"2026-12-10 00:01:07","level":"INFO","msg":"db: query took 12ms"}

$ gvnix from jsonl app.jsonl --sql "WHERE level = 'ERROR' AND regexp_expr(msg, '/timeout/ or /miss/')" --sql "SELECT msg, count(*) AS n GROUP BY msg"
{"msg":"cache: miss key=user:42","n":20}
{"msg":"db: timeout after 3s","n":19}

$ gvnix from jsonl app.jsonl --emit 'fmt:{ts} {level:<5} {msg}' --sql "WHERE level <> 'INFO' LIMIT 3"
2026-12-10 00:00:00 WARN  db: timeout after 3s
2026-12-10 00:10:10 WARN  http: GET /health 200
2026-12-10 00:14:38 WARN  db: query took 12ms
```

`--sql` can repeat: each one runs on the previous one's result. If your application already writes
JSON logs, skip the parsing: `gvnix from jsonl app.jsonl --sql "…"`. A `--schema` file fixes the
field types (times in epoch seconds, for example) so mistakes are caught before reading:
[applets/USAGE.md §4](../../applets/USAGE.md#4---in-from-and---schema-reading-formats).

## 6. Which to use

| Task | Classic | SQL |
|---|---|---|
| find lines | `grep` | (same) |
| edit lines | `sed` | (same) |
| count matches | `grep -c` | (same) |
| count per value | `cut \| sort \| uniq -c \| sort -rn` | `--sql "SELECT x, count(*) GROUP BY x ORDER BY 2 DESC"` |
| a field from a line | `awk '{print $4}'`, `cut -d' ' -f4` | `regexp_extract(line, re, n)` |
| several conditions | `grep \| grep -v \| grep` | `WHERE … AND regexp_expr(…)` |
| split into files | `tee >(…)` | `--out_X=… --port X=file` |
| JSON logs | `jq` | `gvnix from jsonl --sql …` |

## What it does not do (yet)

- `awk` is not included. Most of its everyday uses are covered by `cut`, `--sql` and `fmt:`
  templates; scripts that need awk the language still need awk.
- Regexes in `--sql` are Rust regexes (no backreferences); `grep` and `sed` keep POSIX regexes
  with GNU's extensions, with a few known differences ([LIMITATIONS.md](../LIMITATIONS.md) §3).
- Full list: [LIMITATIONS.md](../LIMITATIONS.md).
