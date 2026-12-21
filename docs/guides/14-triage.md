# 14. Triage: one pass, rows sorted into destinations by SQL conditions

> gvnix 0.1.0 · [all guides](README.md) · every output below is a real run on the
> [demo tree](README.md#follow-along)

Splitting a stream is a classic shell chore: `tee >(grep ERROR > errors) >(grep WARN > warns)`,
`awk '/ERROR/{print > "e"} /WARN/{print > "w"}'`, or reading the same file three times. Each
leaves something to get wrong: a line that matched nothing silently disappears, or a line that
matched two patterns is written twice.

Every gvnix command can **route** its rows. The rules are SQL conditions, tried in order. A row
goes to the first port whose condition holds; rows no rule takes go on to standard output (or the
`out` port). Nothing is dropped silently.

## 1. The rules

| Rule | Meaning |
|---|---|
| `--out_X='cond' --port X=URI` | a row matching `cond` goes to port X; **first match wins** |
| `--out_X+='cond'` | a **copy** goes to X and the row goes on (like `tee`) |
| (no match) | standard output, or `--port out=URI` |
| `--err_X='cond' --port X=URI` | error records (`applet`, `path`, `errno`, `code`, `message`) to X instead of stderr |
| `--routes @name` | rules and ports from `.gvnix/routes/name.yml` |

```
$ gvnix seq 10 --out_Big='n > 7' --port Big=big.txt --out_Even='n % 2 = 0' --port Even=even.txt
1
3
5
7
$ echo "big: $(gvnix cat big.txt | gvnix tr '\n' ' ')"; echo "even: $(gvnix cat even.txt | gvnix tr '\n' ' ')"
big: 8 9 10
even: 2 4 6
```

8 and 10 are even too, but they went to `Big`: the first matching rule wins, so a row is never in
two places by accident. When you *want* two places, make it a copy:

```
$ gvnix seq 10 --out_All+=TRUE --port All=all.txt --out_Big='n > 7' --port Big=big.txt
1
…
7
$ echo "all: $(gvnix wc -l < all.txt)"; echo "big: $(gvnix cat big.txt | gvnix tr '\n' ' ')"
all: 10
big: 8 9 10
```

## 2. A log into three files, in one read

```
$ gvnix cat project/logs/app.log --out_Err="line LIKE '% ERROR %'" --port Err=errors.log \
                                 --out_Warn="line LIKE '% WARN %'" --port Warn=warnings.log > info.log
$ wc -l errors.log warnings.log info.log
   75 errors.log
  181 warnings.log
 1744 info.log
 2000 total
```

75 + 181 + 1744 = 2000: every line accounted for, once.

## 3. Rules in a file

For anything you run more than once, keep the rules and ports together:

```yaml
# .gvnix/routes/app.yml   (used as --routes @app; ./.gvnix, ~/.gvnix, then /etc/gvnix)
version: 1
rules:
  - {out: Db, when: "level = 'ERROR' AND msg LIKE 'db:%'"}
  - {out: Errors, when: "level = 'ERROR'"}
  - {out: Audit, when: "msg LIKE 'http:%'", copy: true}
ports:
  Db: file:db-errors.jsonl?format=jsonl
  Errors: file:other-errors.jsonl?format=jsonl
  Audit: file:http.jsonl?format=jsonl&append=true
```

Over the JSON-lines version of the log (`ts`, `level`, `msg`; [guide 12](12-text-pipelines.md) §5 makes it):

```
$ gvnix from jsonl app.jsonl --routes @app > rest.jsonl
$ wc -l db-errors.jsonl other-errors.jsonl http.jsonl rest.jsonl
    39 db-errors.jsonl
    36 other-errors.jsonl
   482 http.jsonl
  1925 rest.jsonl
  2482 total
$ head -1 db-errors.jsonl
{"ts":"2026-12-10 00:28:16","level":"ERROR","msg":"db: query took 12ms"}
```

Database errors first, then the other errors, and a copy of every HTTP line (appended, for an
audit trail) while those lines also continue to `rest.jsonl`. `explain` shows the routes and every
file the run will write, before it writes anything:

```
$ gvnix explain 'from jsonl app.jsonl --routes @app'
stage 1: from jsonl app.jsonl --routes @app
  …
    route --out_Db="level = 'ERROR' AND msg LIKE 'db:%'" -> Db=file:db-errors.jsonl?format=jsonl
    route --out_Errors="level = 'ERROR'" -> Errors=file:other-errors.jsonl?format=jsonl
    route --out_Audit+="msg LIKE 'http:%'" -> Audit=file:http.jsonl?format=jsonl&append=true
actions:
  gvnix.routes.read (Read) /home/you/.gvnix/routes/app.yml
  from.read (Read) app.jsonl
  port.write (Write) /home/you/http.jsonl
  port.write (Write) /home/you/db-errors.jsonl
  port.write (Write) /home/you/other-errors.jsonl
```

## 4. Mistakes are refused before anything runs

```
$ gvnix from jsonl app.jsonl --out_Db="level = 'ERROR'" --port Db=x.jsonl --out_Db2="level = 'WARN'"
from: --out_Db2: no --port Db2=URI binding (rows are never dropped silently)
[exit 2]

$ gvnix from jsonl app.jsonl --out_Db="level = 'ERROR'" --port Db=x.jsonl --port Unused=y.txt
from: --port Unused: no --out_Unused or --err_Unused rule uses it
[exit 2]

$ gvnix from jsonl app.jsonl --out_Db="levl = 'ERROR'" --port Db=x.jsonl
from: --out_Db="levl = 'ERROR'": column 1: unknown field 'levl' (fields: ts, level, msg)
[exit 1]
```

## 5. Errors are rows too

Instead of matching stderr text, route the error records by their `errno`:

```
$ gvnix cat nope project/Cargo.toml --err_Missing="errno = 'ENOENT'" --port 'Missing=missing.jsonl?format=jsonl'
[package]
name = "demo"
version = "0.1.0"
$ cat missing.jsonl
{"applet":"cat","path":"nope","errno":"ENOENT","code":2,"message":"nope: No such file or directory","lineno":null}
```

A backup or cleanup job can keep "file vanished" (`ENOENT`) apart from "permission denied"
(`EACCES`) and only page on the second.

## 6. Across machines: triage at the receiving end

Ports can be network destinations, so triage works on a fleet's events as well. Each host
publishes alarms to NATS ([guide 13](13-ports.md)); one subscriber sorts them:

```sh
gvnix from jsonl --port 'in=nats://nats.example.net/alarms.>?cred=nats' \
  --sql "SELECT host, state, status, attempt" \
  --out_Refused="status = 7"  --port Refused=/var/log/alarms/refused.jsonl \
  --out_Http="status = 22"    --port Http=/var/log/alarms/http-errors.jsonl \
  --emit jsonl
```

A port can as well be another NATS subject, an MQTT topic or an S3 object: forward one kind to a
pager bridge, archive another. The complete, tested setup with a compose file is in
[guide 18](18-health-checks-on-alpine.md).

## 7. `triage` the command

`gvnix triage` does nothing but route: it passes its input through, so it is the explicit name
for "only sort these rows" in a pipeline. Every other command takes the same `--out_`/`--routes`
options, so you rarely need it.

## 8. Cheat sheet

| You want | Command |
|---|---|
| matching rows to a file, the rest on | `--out_X='cond' --port X=file.txt` |
| a copy, and the row goes on | `--out_X+='cond' --port X=…` |
| everything to a file, and the terminal | `--out_All+=TRUE --port All=all.jsonl` |
| errors by kind | `--err_X="errno = 'EACCES'" --port X=…` |
| rules kept in a file | `--routes @name` (`.gvnix/routes/name.yml`) |
| see before running | `gvnix explain 'COMMAND …'` |

## What it does not do (yet)

- Only "first match wins" (with copies). `--mode all` (every matching rule) and `goto` are planned.
- `~` (regex match) in a route condition is refused today; use `LIKE`, `REGEXP` or `regexp_expr`.
- Error records cannot go to MQTT or NATS ports.
- Full list: [LIMITATIONS.md](../LIMITATIONS.md).
