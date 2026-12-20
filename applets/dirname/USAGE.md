# `dirname` usage

`gvnix dirname` strips the last component from file names exactly as GNU `dirname` 9.4
does. It never touches the file system. Every result is a row with the text fields `line`
and `lineno`, so the gvnix options (`--sql`, `--emit`, routing, ports, `explain`), explained
once in [../USAGE.md](../USAGE.md), work on its output. This page shows them on `dirname`.

## 1. As GNU `dirname`

```sh
gvnix dirname /usr/bin/              # /usr
gvnix dirname dir1/str dir2/str      # dir1, dir2   (one line per NAME)
gvnix dirname stdio.h                # .            (no slash: the current directory)
gvnix dirname /a                     # /
gvnix dirname //                     # /
gvnix dirname a//b//                 # a
gvnix dirname -z a/b c/d | od -c     # a \0 c \0    (--zero: NUL after each name)
gvnix dirname a/b -z                 # options are read after operands too, as in GNU
gvnix dirname -- -x/y                # -x           (-- ends the options)
```

Unlike `basename`, GNU `dirname` reads options anywhere, so `dirname x -q` is
`invalid option -- 'q'` (exit 1). `dirname` with no operand:

```sh
$ gvnix dirname   # no operand: GNU's error, exit 1
dirname: missing operand
Try 'dirname --help' for more information.
```

Every GNU option is supported.

## 2. Fields

`gvnix help dirname --schema a/b` shows them.

| Field | Type | |
|---|---|---|
| `line` | text (bytes if not UTF-8) | one result directory, without the terminator |
| `lineno` | u64 | 1-based position of the NAME; computed when `--sql`, `--select`, a route or a template names it |

## 3. Filter, project, aggregate

```sh
$ gvnix dirname /var/log/app.log /var/log/old/app.log /etc/hosts --sql "WHERE line LIKE '/var/%'"  # keep parents under /var; dirname's own text
/var/log
/var/log/old
$ gvnix dirname /var/log/syslog /var/log/auth.log /etc/hosts /etc/passwd /srv/app/run.log \
    --sql "SELECT line AS dir, count(*) AS n GROUP BY line ORDER BY n DESC, dir"  # one count per parent directory
/etc	2
/var/log	2
/srv/app	1
```

## 4. Other formats

```sh
$ gvnix dirname /var/log/app.log /var/log/old/app.log /etc/hosts --sql "WHERE line LIKE '/var/%'" --emit jsonl  # rows as JSON lines
{"line":"/var/log"}
{"line":"/var/log/old"}
$ gvnix dirname /var/log/app.log /var/log/old/app.log /etc/hosts --select lineno,line --emit csv  # rows as CSV, with a header
lineno,line
1,/var/log
2,/var/log/old
3,/etc
$ gvnix dirname /var/log/app.log /var/log/old/app.log /etc/hosts --emit 'fmt:{lineno:>2}: {line} (parent {line|dirname})'  # templates nest: {line|dirname} strips again
 1: /var/log (parent /var)
 2: /var/log/old (parent /var/log)
 3: /etc (parent /)
```

Template filters are SQL functions, so `{line|dirname}` and `{line|basename}` work on any
field of any command. With `--emit`, the format chooses the terminator, not `-z`.

## 5. Route in one pass

```sh
# /etc to etc.txt, everything else to stdout
$ gvnix dirname /var/log/app.log /etc/hosts --out_Etc="line = '/etc'" --port Etc=etc.txt  # /etc rows to etc.txt, the rest on stdout
/var/log
$ cat etc.txt
/etc

# everything to stdout, and a JSONL copy of the /etc rows
$ gvnix dirname /var/log/syslog /etc/hosts --out_Etc+="line = '/etc'" --port 'Etc=file:etc.jsonl?format=jsonl'  # /etc rows as JSON, everything on stdout
/var/log
/etc
$ cat etc.jsonl
{"line":"/etc"}

gvnix dirname /var/log/syslog /etc/hosts --port 'out=file:dirs.txt?append=true'   # stdout to a file
```

`dirname` has no run-time errors (it reads nothing), so `--err_*` rules never match.

## 6. In pipelines

```sh
$ gvnix run 'dirname /var/log/app.log /var/log/x.log /etc/hosts | wc -l'  # in a gvnix pipeline: count the results
3
$ gvnix run 'dirname /var/log/app.log /etc/hosts --sql "WHERE line <> '"'"'/etc'"'"'" | tee dirs.txt'  # filter, then tee to a file and stdout
/var/log
```

## 7. Look before running

```sh
gvnix explain 'dirname /var/log/syslog /etc/hosts --select line | wc -l'  # plan and actions, run nothing
gvnix dirname a/b --explain              # the same for one command
gvnix dirname a/b --dry-run              # planned and authorized, not run
gvnix actions dirname /a/b               # dirname.compute (Read), no resources
```

## 8. Planned

- Nothing for the GNU options: all are supported.
- Windows `\` separators are deferred (spec card §6).
