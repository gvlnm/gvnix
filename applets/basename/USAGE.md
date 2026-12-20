# `basename` usage

`gvnix basename` strips the directory and an optional suffix from file names exactly as GNU
`basename` 9.4 does. It never touches the file system. Every name it prints is a row with
the text fields `line` and `lineno`, so the gvnix options (`--sql`, `--emit`, routing,
ports, `explain`), explained once in [../USAGE.md](../USAGE.md), work on its output. This
page shows them on `basename`.

## 1. As GNU `basename`

```sh
gvnix basename /usr/bin/sort                     # sort
gvnix basename include/stdio.h .h                # stdio      (NAME SUFFIX form)
gvnix basename -a any/str1 any/str2              # str1, str2 (--multiple: every operand is a NAME)
gvnix basename -s .h include/stdio.h lib/foo.h   # stdio, foo (--suffix=SUFFIX implies -a)
gvnix basename --suffix=.tar.gz -- /tmp/x.tar.gz # x
gvnix basename /a/b/                             # b          (trailing slashes go first)
gvnix basename /                                 # /
gvnix basename .txt .txt                         # .txt       (a suffix that is the whole name stays)
gvnix basename -z -a a/b c/d | od -c             # b \0 d \0  (--zero: NUL after each name)
```

Option parsing stops at the first operand, as in GNU (`basename x -q` prints `x`). Usage
errors are GNU's, with exit 1:

```sh
$ gvnix basename a b c   # more operands than names: GNU's error, exit 1
basename: extra operand ‘c’
Try 'basename --help' for more information.
```

Every GNU option is supported.

## 2. Fields

`gvnix help basename --schema -a x y` shows them.

| Field | Type | |
|---|---|---|
| `line` | text (bytes if not UTF-8) | one result name, without the terminator |
| `lineno` | u64 | 1-based position of the name; computed when `--sql`, `--select`, a route or a template names it |

## 3. Filter, project, aggregate

```sh
$ gvnix basename -a /var/log/syslog /etc/hosts.bak --sql "WHERE line LIKE '%.bak'"  # keep by pattern; basename's own text
hosts.bak
$ gvnix basename -a src/main.rs src/lib.rs docs/a.md --sql "WHERE lineno > 1"  # keep rows by position
lib.rs
a.md
$ gvnix basename -a src/main.rs src/lib.rs docs/a.md --sql "WHERE regexp_expr(line, '/\.rs$/ and not /^lib/')"  # regexp_expr: /re/, and, not
main.rs
$ gvnix basename -a src/main.rs src/lib.rs docs/a.md --sql "SELECT ext(line) AS ext, count(*) AS n GROUP BY ext(line)"  # one count per extension
rs	2
md	1
$ gvnix basename -a src/main.rs src/lib.rs docs/a.md --select lineno,line  # project: tab-separated columns
1	main.rs
2	lib.rs
3	a.md
```

A `WHERE` keeps `basename`'s own text; a projection or aggregate prints tab-separated
columns. A mistake is reported before anything runs:

```sh
$ gvnix basename -a x/y --sql "WHERE lin = 1"   # unknown field: refused before anything runs
basename: --sql 'WHERE lin = 1': column 7: unknown field 'lin' (fields: line, lineno)
```

## 4. Other formats

```sh
$ gvnix basename -a /var/log/syslog /etc/hosts --emit jsonl  # rows as JSON lines
{"line":"syslog"}
{"line":"hosts"}
$ gvnix basename -a /var/log/syslog /etc/hosts.bak --select line --emit csv  # rows as CSV, with a header
line
syslog
hosts.bak
$ gvnix basename -a src/main.rs src/lib.rs docs/a.md --emit 'fmt:{line|upper:>10}|'  # upper case, right-aligned to 10
   MAIN.RS|
    LIB.RS|
      A.MD|
```

With `--emit`, `-z` no longer chooses the terminator: the format does
(`basename -z -a a/b c/d --emit jsonl` prints two JSON lines).

## 5. Route in one pass

```sh
# Rust files to rs.txt, the rest to stdout
$ gvnix basename -a src/main.rs src/lib.rs docs/a.md --out_Rs='line LIKE "%.rs"' --port Rs=rs.txt  # .rs names to rs.txt, the rest on stdout
a.md
$ cat rs.txt
main.rs
lib.rs

# everything on stdout, and a JSONL copy
gvnix basename -a src/main.rs src/lib.rs docs/a.md --out_All+=TRUE --port 'All=file:all.jsonl?format=jsonl'  # stdout too, plus a JSONL copy

# stdout itself to a file, appending on every run
gvnix basename -a src/main.rs --port 'out=file:names.jsonl?format=jsonl&append=true'  # stdout as JSONL, appended
gvnix basename -a docs/a.md   --port 'out=file:names.jsonl?format=jsonl&append=true'  # a second run appends, not overwrites
# names.jsonl: {"line":"main.rs"}  {"line":"a.md"}
```

`basename` has no run-time errors (it reads nothing), so `--err_*` rules never match; usage
errors happen before routing starts.

## 6. In pipelines

```sh
$ gvnix run 'basename -a src/main.rs src/lib.rs docs/a.md | wc -l'  # in a gvnix pipeline: count the names
3
$ gvnix run 'basename -s .rs src/main.rs src/lib.rs | tr a-z A-Z'  # pipe results into another stage
MAIN
LIB
gvnix run 'basename -a src/main.rs src/lib.rs docs/a.md | head -n 2 > two.txt'  # a run's stdout goes to a file
```

## 7. Look before running

```sh
gvnix explain 'basename -a src/main.rs docs/a.md --sql "WHERE line LIKE '"'"'%.rs'"'"'" | wc -l'  # plan, pushdown and actions, run nothing
gvnix basename -a x/y --dry-run          # planned and authorized, not run
gvnix actions basename /a/b              # basename.compute (Read), no resources
```

## 8. Planned

- Nothing for the GNU options: all are supported.
- Windows `\` separators are compiled in but not claimed or tested yet (spec card §6).
