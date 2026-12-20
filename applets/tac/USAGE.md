# `tac` usage

`gvnix tac` writes each FILE to standard output, last record first, exactly as GNU coreutils
9.4 `tac` does. A record ends with the separator (newline by default; `-s` chooses another,
`-b` moves it to the front of its record). Every record it prints is a row with the text
field `line` — `lineno` stays absent, because the records come out in an order the input
does not have — so the gvnix options (`--sql`, `--emit`, `--in`, routing, ports, `explain`)
are explained once in [../USAGE.md](../USAGE.md); this page shows them on `tac`. The
example files (`app.log`, `paths.txt`) are listed in [cat's usage](../cat/USAGE.md#example-files);
`paths.txt` holds:

```text
/var/log/nginx/access.log
/etc/nginx/nginx.conf
/home/ana/notes.txt
/srv/app/config.yaml
```

## 1. As GNU `tac`

```sh
gvnix tac app.log                                # the log, last record first
# 2026-11-14 08:07:33 WARN  db: replica lag 4s
# 2026-11-14 08:06:00 INFO  api: health ok
# 2026-11-14 08:05:09 ERROR api: upstream 502 from payments
# …
printf 'a\nb\nc' | gvnix tac                     # a last record without a separator stays so: c\na\n
printf 'abc\nde\n' | gvnix tac -b               # -b: the separator is attached before its record
gvnix tac -s , s.txt                            # -s, --separator=STRING: another separator
gvnix tac --separator=, s.txt                # --separator=STRING: the long form of -s
printf 'a\0b\0' | gvnix tac -s ''               # -s '' is the NUL byte, as in GNU
# b\0a\0
gvnix tac a.txt s.txt                           # each operand is reversed on its own, in order
printf 'p\nq\n' | gvnix tac - -                 # `-` is standard input, and each `-` reads it again
```

Operands are files; with none, `tac` reads standard input. As in GNU, a bad operand is
reported and skipped and the other operands are still written in order, exit 1:

```sh
$ gvnix tac nope.txt a.txt   # a bad operand: reported and skipped, the rest still printed
abc
de
tac: failed to open 'nope.txt' for reading: No such file or directory   # on stderr
$ echo $?
1
```

`-r`/`--regex` is **refused in 0.1.0** (it lands with tac 0.1.1, step 2; `--help` still
lists it, because the reference does):

```sh
$ gvnix tac -r -s 'x' a.txt   # -r is refused in 0.1.0 (it lands with tac 0.1.1)
tac: option '-r' is not supported by gvnix yet
Try 'tac --help' for more information.
```

`--help` and `--version` print gvnix's text, not GNU's, and they end the option loop there,
as glibc's does: `gvnix tac --help --definitely-invalid` prints the help and exits 0.

## 2. Fields

`gvnix help tac --schema` shows them:

| Field | Type | |
|---|---|---|
| `line` | text (bytes if not UTF-8) | the record's bytes, without its separator |
| `lineno` | u64 | **absent**: the records are reversed, so no input numbering survives |

`--sql` sees the records in the order `tac` prints them, so a `WHERE` finds the last
matching record of the input first.

```sh
gvnix help tac --schema   # line; lineno is listed but never present
```

## 3. Filter, aggregate

```sh
$ gvnix tac app.log --sql "WHERE line LIKE '%ERROR%'"   # the newest failure first
2026-11-14 08:05:09 ERROR api: upstream 502 from payments
2026-11-14 08:02:40 ERROR db: timeout after 3s
$ gvnix tac app.log --sql 'SELECT count(*) AS n'   # aggregate: how many records
8
```

## 4. Other formats

```sh
$ gvnix tac paths.txt --emit jsonl --sql 'LIMIT 2'   # records as JSON, the last two
{"line":"/srv/app/config.yaml"}
{"line":"/home/ana/notes.txt"}
$ gvnix tac paths.txt --emit 'fmt:{line|upper}' --sql 'LIMIT 2'   # a template of your own
/SRV/APP/CONFIG.YAML
/HOME/ANA/NOTES.TXT
$ gvnix tac paths.txt --port 'out=file:tac.tsv?format=tsv'      # stdout as a TSV file
```

## 5. Records: `--in` and `from`

`--in FMT` decodes the input (standard input) first, and `tac` reverses each record's text
(one field: its value; several: the values separated by tabs):

```sh
$ printf '{"word":"level"}\n{"word":"stats"}\n' | gvnix tac --in jsonl   # --in decodes records first
stats
level
```

## 6. Route in one pass

```sh
gvnix tac paths.txt --out_Logs="line LIKE '%.log'" --port Logs=logs.txt   # .log paths to logs.txt, the rest to stdout
# /srv/app/config.yaml
# /home/ana/notes.txt
# /etc/nginx/nginx.conf
# logs.txt:   /var/log/nginx/access.log
```

Error records carry `applet`, `path`, `errno`, `code`, `message`; route them on `message`
or `path`:

```sh
gvnix tac nope.txt a.txt --err_Gone="message LIKE '%No such file%'" --port Gone=gone.txt   # the error record to gone.txt
# gone.txt: tac: failed to open 'nope.txt' for reading: No such file or directory
```

## 7. In pipelines

```sh
gvnix run 'tac paths.txt | head -2'             # in one process
# /srv/app/config.yaml
# /home/ana/notes.txt
gvnix run 'tac a.txt s.txt | wc -l'             # 3
gvnix run 'cat app.log | tac | tac'             # the classic: back to the original order
```

## 8. Look before running

```sh
$ gvnix explain 'tac app.log | head -2'   # the plan: tac then head, one file resource
stage 1: tac app.log
  runs: in process
  input: bytes
  output: rows gvnix.text {line}
  lowering: opaque
…
actions:
  tac.read (Read) app.log
$ gvnix tac app.log --dry-run --stats   # the estimate: reads 1 file, how many bytes
$ gvnix actions tac app.log             # tac.read, its resource the operand
```

## 9. Planned

- `-r`/`--regex`: the regex separator (tac 0.1.1, step 2; its GNU case is recorded in
  NOTES.md and goes live with it).