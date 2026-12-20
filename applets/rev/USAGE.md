# `rev` usage

`gvnix rev` reverses each line character by character, as util-linux `rev` 2.39 does, and
gives every line it prints the fields `line` and `lineno`, which you can filter, route and
reformat. The options every command shares (`--sql`, `--emit`, `--in`, routing, ports,
`explain`) are explained once in [../USAGE.md](../USAGE.md); this page shows them on `rev`.
The example files (`users.csv`, `app.log`) are listed in
[cat's usage](../cat/USAGE.md#example-files); `paths.txt` holds:

```text
/var/log/nginx/access.log
/etc/nginx/nginx.conf
/home/ana/notes.txt
/srv/app/config.yaml
```

## 1. As util-linux `rev`

```sh
gvnix rev users.csv   # the CSV file, each line reversed
# ytic,eman,di
# nobsiL,anA,1
# olsO,oB,2
# …
printf 'héllo wörld\n' | gvnix rev          # characters, not bytes: dlröw olléh
printf 'no newline' | gvnix rev             # a last line without newline stays so: enilwen on
printf 'abc\0def\0' | gvnix rev -0 | tr '\0' '\n'    # NUL-terminated lines (--zero)
# cba
# fed
gvnix rev paths.txt | gvnix cut -d/ -f1 | gvnix rev    # the classic: the last field of each line
# access.log
# nginx.conf
# notes.txt
# config.yaml
```

Operands are files; with none, `rev` reads standard input. As in util-linux, `-` is not
standard input (`rev -` looks for a file named `-`). `--help` and `--version` print gvnix's
text, not util-linux's.

## 2. Fields

`gvnix help rev --schema` shows them:

| Field | Type | |
|---|---|---|
| `line` | text (bytes if not UTF-8) | the reversed line, without the newline |
| `lineno` | u64 | 1-based number of the line in `rev`'s output |

`--sql` sees the reversed text, so a suffix of the original is a prefix of `line`.

```sh
gvnix help rev --schema   # line and lineno; the reversed line's own numbering
```

## 3. Filter, aggregate

```sh
gvnix rev paths.txt --sql "WHERE line LIKE 'gol.%'"           # paths ending in .log
# gol.ssecca/xnign/gol/rav/
gvnix rev paths.txt --sql "SELECT lineno, line WHERE regexp_expr(line, '/^(fnoc|lmay)\./')"   # regexp_expr inside SQL
# 2	fnoc.xnign/xnign/cte/
# 4	lmay.gifnoc/ppa/vrs/
gvnix rev users.csv --sql 'SELECT count(*) AS n, max(length(line)) AS widest'   # aggregate over the reversed lines
# 5	12
```

## 4. Other formats

```sh
gvnix rev paths.txt --emit jsonl --sql 'LIMIT 1'   # records as JSON
# {"line":"gol.ssecca/xnign/gol/rav/","lineno":1}
gvnix rev paths.txt --emit 'fmt:{line|upper}' --sql 'lineno <= 2'   # a template of your own
# GOL.SSECCA/XNIGN/GOL/RAV/
# FNOC.XNIGN/XNIGN/CTE/
gvnix rev paths.txt --port 'out=file:rev.tsv?format=tsv'      # stdout as a TSV file
# rev.tsv:
# line	lineno
# gol.ssecca/xnign/gol/rav/	1
# …
```

## 5. Records: `--in` and `from`

`rev` reads lines. `--in FMT` decodes its input (standard input) first, and `rev` reverses
each record's text (one field: its value; several: the values separated by tabs):

```sh
printf '{"word":"level"}\n{"word":"stats"}\n{"word":"gvnix"}\n' | gvnix rev --in jsonl   # --in decodes records first
# level
# stats
# xobu
```

## 6. Route in one pass

```sh
gvnix rev paths.txt --out_Logs="line LIKE 'gol.%'" --port Logs=logs.txt \
  --out_Conf+="regexp_expr(line, '/^fnoc\./ or /^lmay\./')" --port 'Conf=conf.jsonl?format=jsonl'   # the .log paths to logs.txt, the configs to conf.jsonl, the rest to stdout
# .log paths to logs.txt; a JSONL copy of the config files; the rest to stdout
# fnoc.xnign/xnign/cte/
# txt.seton/ana/emoh/
# lmay.gifnoc/ppa/vrs/
# logs.txt:   gol.ssecca/xnign/gol/rav/
# conf.jsonl: {"line":"fnoc.xnign/xnign/cte/","lineno":2}
#             {"line":"lmay.gifnoc/ppa/vrs/","lineno":4}
```

Error records carry `applet`, `path`, `errno`, `code`, `message`. `rev` does not fill in
`errno` or `code` yet (both `null`), so route its errors on `message` or `path`:

```sh
gvnix rev nope.log app.log --err_Gone="message LIKE '%No such file%'" --port Gone=gone.txt   # the error record to gone.txt
# gone.txt: rev: cannot open nope.log: No such file or directory
```

## 7. In pipelines

```sh
gvnix run 'rev paths.txt | cut -d/ -f1 | rev'           # in one process
gvnix run 'cat paths.txt | rev | sort | rev'            # sort by the end of the line
# /etc/nginx/nginx.conf
# /var/log/nginx/access.log
# /srv/app/config.yaml
# /home/ana/notes.txt
gvnix run 'rev paths.txt --sql "WHERE line LIKE '"'"'gol.%'"'"'" | wc -l'    # 1
```

## 8. Look before running

```sh
gvnix explain 'rev paths.txt | cut -d/ -f1 | rev'   # the plan: three stages, all in process
# stage 1: rev paths.txt
#   runs: in process
#   input: bytes
#   output: rows gvnix.text {line, lineno}
#   lowering: opaque
# …
# actions:
#   rev.read (Read) paths.txt
#   cut.read (Read)
#   rev.read (Read)
gvnix rev paths.txt --dry-run --stats   # the estimate: what would be read
gvnix actions rev paths.txt             # the action list: rev.read on the operand
```

## 9. Planned

- `errno` and `code` in `rev`'s error records (today `null`).
- `FROM rev(…)` in the full `gvnix sql` (M6).
