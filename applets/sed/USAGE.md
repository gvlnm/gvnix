# `sed` usage

`gvnix sed` edits text streams exactly as GNU `sed` 4.9 does. Its output is text, so every
gvnix feature on text works after it. The options every command shares (`--sql`,
`--select`, `--emit`, routing, ports, `explain`) are explained once in
[../USAGE.md](../USAGE.md); this page shows them on `sed`.

## 1. As GNU `sed`

```sh
gvnix sed 's/old/new/' file              # first match on each line; g: all, 2: the second, 2g: from the second
gvnix sed -E 's/(\w+) (\w+)/\2 \1/'      # extended regexes (-r too); \U \L \u \l \E change case
gvnix sed -n '/error/p' log              # print only what matches (-n: no automatic printing)
gvnix sed '2,4d; /^#/d' file             # addresses: N  $  /re/  \%re%  first~step  a,+N  a,~N  0,/re/  addr!
gvnix sed -e '1i\' -e 'header' file      # i, a, c: insert, append, change (one-line forms: `1i header`)
gvnix sed ':a;N;$!ba;s/\n/,/g' file      # labels, branches (b t T), N D P G H g h x
gvnix sed -i.bak 's/a/b/' *.txt          # in place, with backups (-i alone: none; -i'old_*': a name pattern)
gvnix sed -s -n '$=' a b                 # files separately: $, line numbers, ranges per file
gvnix sed -n 'w out.txt' file            # w FILE, W, s///w FILE; /dev/stdout and /dev/stderr too
gvnix sed '1r header.txt; $R more.txt'   # r FILE (whole), R FILE (a line at a time), 0r before line 1
gvnix sed -n l file                      # show unprintable characters (-l N, `l N`: wrap width)
gvnix sed -z 's/\n/ /g'                  # NUL-separated records
gvnix sed -f script.sed file             # scripts from files (#n on the first line is -n)
gvnix sed '5q; 10Q'                      # quit (with an exit code: q5)
```

Not supported yet, refused with a message: the `e` command and `s///e`, `--sandbox`,
`--follow-symlinks`, `--debug`, back-references inside a regex (`\(a\)\1`).

## 2. Fields

sed writes text: each output line is a row with `line` and `lineno` for whatever reads
rows after it. Structured input reaches sed as the text it renders to (JSON lines from
`from jsonl FILE --select …`).

```sh
gvnix help sed --schema 's/^ *//'   # the fields of this exact command line
```

## 3. gvnix features on `sed`

```sh
gvnix sed 's/^ *//' notes --sql "WHERE line LIKE 'TODO%'"   # edit first, then filter the edited text
# TODO buy milk
gvnix sed -n '/ERROR/p' app.log --sql "SELECT count(*) AS errors"   # sed prints, SQL aggregates
# 2
gvnix sed 's/,/\t/g' data.csv --emit jsonl   # the edited text as JSON records
# {"line":"a\tb","lineno":1}
gvnix sed 's/^/> /' --out_Long="length(line) > 80" --port Long=file:long.txt   # long edited lines to long.txt, the rest to stdout
```

`sed -n '/re/p'` is planned as `WHERE line REGEXP re`, so `explain` shows it as a filter.

## 4. Planned

- Back-references in regexes (a backtracking matcher in the core).
- `--debug`; `e` and `s///e` behind an Exec action.
