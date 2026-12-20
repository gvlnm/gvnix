# `cut` usage

`gvnix cut` removes sections from each line exactly as GNU `cut` 9.4 does. Its output is
text rows (`line`, `lineno`) you can filter, reformat and route, and inside `gvnix run` it
also selects **fields by name** from an upstream gvnix command (`ls -l | cut -f name,size`).
The options every command shares (`--sql`, `--emit`, routing, ports, `explain`) are
explained once in [../USAGE.md](../USAGE.md); this page shows them on `cut`.

The outputs below come from a few small files:

```text
passwd       alice:x:1000:1000:Alice Smith:/home/alice:/bin/bash     (3 lines, ':'-separated)
scores.tsv   id<TAB>name<TAB>city<TAB>score, then 3 rows              (tab-separated)
scores.csv   name,city,score, then 3 rows
app.log      2026-11-14 10:00:05 ERROR db timeout after 3s           (4 lines)
app.jsonl    {"ts":"2026-11-14T10:00:01Z","level":"INFO","service":"api","msg":"started"}  (3 records)
src/         lib.rs (94 bytes), main.rs (34 bytes)
```

## 1. As GNU `cut`

```sh
gvnix cut -f2,4 scores.tsv               # fields 2 and 4; TAB is the default delimiter
# name	score
# ana	82
# …
gvnix cut -f4,2 scores.tsv               # the same: fields come out in input order, not list order
gvnix cut -f2- scores.tsv                # ranges: N, N-, -M, N-M, and lists of them
gvnix cut -d, -f1,3 scores.csv           # -d: a one-character delimiter
# name,score
# ana,82
gvnix cut -d: -f1,5 --output-delimiter=' | ' passwd   # --output-delimiter: join the fields with ' | '
# alice | Alice Smith
# bob | Bob Jones
# daemon | daemon
gvnix cut -d: --complement -f2-6 passwd  # everything except fields 2-6
# alice:/bin/bash
# bob:/bin/zsh
# daemon:/usr/sbin/nologin
printf 'a,b\nno comma\nc,d\n' | gvnix cut -d, -f2      # a line without the delimiter is printed whole
# b
# no comma
# d
printf 'a,b\nno comma\nc,d\n' | gvnix cut -s -d, -f2   # -s: skip it
# b
# d
gvnix cut -b12-19 app.log                # bytes 12 to 19
# 10:00:01
# 10:00:05
# …
gvnix cut -c-4,6-7 app.log               # -c is a byte list too, as in GNU 9.4 (-n is accepted and ignored)
# 202611
# …
printf 'a,b\0c,d\0' | gvnix cut -z -d, -f2   # -z: records end with NUL, not newline
```

Exactly one of `-b`, `-c`, `-f` is required, and the delimiter must be one character; the
errors and exit codes are GNU's:

```sh
gvnix cut -d:: -f1 passwd      # a delimiter that is not one character: the error
# cut: the delimiter must be a single character
# Try 'cut --help' for more information.
```

Every GNU option is supported. `-c` counts bytes, not characters, in every locale (GNU 9.4
does the same): `printf 'é1\n' | gvnix cut -c1` prints the first byte of `é`.

## 2. Fields

Over text, `cut` has the text fields (`gvnix help cut --schema -f2`):

| Field | Type | |
|---|---|---|
| `line` | text (bytes if not UTF-8) | the line as `cut` prints it, without the terminator |
| `lineno` | u64 | 1-based line number |

Over rows from an upstream gvnix command (section 6), `-f name,…` makes the output the
upstream's named fields themselves, with their own types.

## 3. Filter, number, aggregate

`--sql` runs on what `cut` prints: `line` is the cut line, `lineno` its input line number.

```sh
gvnix cut -d' ' -f3- app.log --sql "WHERE line LIKE 'ERROR%'"   # --sql runs on what cut prints
# ERROR db timeout after 3s
# ERROR api connection reset
gvnix cut -d' ' -f3- app.log --sql "WHERE regexp_expr(line, '/^ERROR/ and not /db/')"   # regexp_expr: and, or, not over regexes
# ERROR api connection reset
gvnix cut -f2,4 scores.tsv --sql "WHERE lineno > 1"     # drop the header line
# ana	82
# ben	91
# cai	77
gvnix cut -d: -f7 passwd --sql "SELECT line AS shell, count(*) AS n GROUP BY line"   # GROUP BY: one row per distinct shell
# /bin/bash	1
# /bin/zsh	1
# /usr/sbin/nologin	1
gvnix cut -d: -f1 passwd --select lineno,line   # --select: chosen fields, in that order
# 1	alice
# 2	bob
# 3	daemon
```

## 4. Other formats

```sh
gvnix cut -d: -f1,7 passwd --emit jsonl   # each cut line is a row: line and lineno
# {"line":"alice:/bin/bash","lineno":1}
# {"line":"bob:/bin/zsh","lineno":2}
# {"line":"daemon:/usr/sbin/nologin","lineno":3}
gvnix cut -d: -f1 passwd --emit csv   # --emit csv: the rows, with a header line
# line,lineno
# alice,1
# …
gvnix cut -d: -f1,7 passwd --emit 'fmt:{lineno:>3}  {line}'   # fmt: you write the row's layout
#   1  alice:/bin/bash
#   2  bob:/bin/zsh
#   3  daemon:/usr/sbin/nologin
```

`--in` decodes the standard input (or the previous stage) first, so `cut` sees each record
as its fields separated by tabs:

```sh
gvnix cut -f2,4 --in jsonl < app.jsonl     # {"ts":…,"level":"INFO","service":"api","msg":"started"}
# INFO	started
# ERROR	timeout after 3s
# WARN	slow request
```

## 5. Route in one pass

```sh
# accounts with a login shell to stdout, the others to nologin.txt
gvnix cut -d: -f1,7 passwd --out_NoLogin="line LIKE '%nologin'" --port NoLogin=nologin.txt   # the matching lines go to nologin.txt, the rest to stdout
# alice:/bin/bash
# bob:/bin/zsh
#   (nologin.txt: daemon:/usr/sbin/nologin)

# a JSONL copy of every line (+= copies and goes on; it comes first so it sees every row),
# then the ERROR lines to errors.txt, the rest to stdout
gvnix cut -d' ' -f3- app.log --out_All+=TRUE --port 'All=file:all.jsonl?format=jsonl' \
  --out_Err="line LIKE 'ERROR%'" --port Err=errors.txt   # += copies every row first, then Err takes the ERROR lines
# INFO api started
# WARN api slow request

# a missing operand as an error record instead of a message on stderr (exit status stays 1)
gvnix cut -f1 nope passwd --err_Missing="errno = 'ENOENT'" --port 'Missing=file:missing.jsonl?format=jsonl'   # a missing file: an error record, routable
#   (missing.jsonl: {"applet":"cut","path":"nope","errno":"ENOENT","code":2,"message":"nope: No such file or directory","lineno":null})

gvnix cut -d: -f1 passwd --port 'out=file:users.csv?format=csv'   # stdout itself as a CSV file
gvnix cut -d: -f1,7 passwd --routes @shells       # rules and ports kept in .gvnix/routes/shells.yml
```

Rules run in command-line order and the first match wins, so a `+=` copy rule placed after
`--out_Err` sees only the rows `Err` did not take.

## 6. Fields by name, in pipelines

Inside `gvnix run` the stages pass rows, and `-f` accepts the upstream's **field names**:

```sh
gvnix run 'ls -l src | cut -f name,size'   # -f name: pick fields by name from the upstream
# lib.rs	94
# main.rs	34
gvnix run 'ls -l src | cut -f size,name'                  # names come out in the order given
# 94	lib.rs
# 34	main.rs
gvnix run 'ls -l src | cut -f name,size --emit jsonl'   # named fields keep their own types
# {"name":"lib.rs","size":94}
# {"name":"main.rs","size":34}
gvnix run 'ls -l | cut -f name,size,kind --sql "WHERE kind = '"'"'file'"'"' ORDER BY size DESC LIMIT 3" --select name,size'   # --sql filters and sorts named fields
#   (the three largest files: name, then size)
gvnix run 'ls -l src | cut -f name,mode_str,owner'   # more upstream fields: mode_str, owner, kind
# lib.rs	-rw-rw-r--	alice
# main.rs	-rw-rw-r--	alice
gvnix run 'ls -l src | cut -f name,size > sizes.txt'   # the rows go to a file
```

- The list is a name list when every item looks like a field name (`name`, `owner.name`);
  anything else (`2`, `1-3`) is GNU's position list.
- The projection is pushed into the upstream: `gvnix run 'ls | cut -f name,size'` makes `ls`
  compute `size` without `-l`, and `ls` computes nothing you did not name.
- `--complement` gives the upstream's other fields: `gvnix run 'ls -l src | cut -f name --complement'`.
- A name listed twice gives one column (`-f name,name`).
- A name the upstream does not have is refused before anything runs, with GNU's message:
  `cut: invalid field value ‘name,nosuch’` (exit 1).
- `-d`, `-s`, `-z` and `--output-delimiter` describe text and are refused with a name list
  (`cut: option ‘-d’ (‘--delimiter’) does not apply to a list of field names`, exit 1).
  Use `--emit csv`, `--emit tsv` or a `fmt:` template to choose the output format.

In a shell pipe each command runs on its own and the pipe carries text, so names do not
work there (`gvnix ls -l | gvnix cut -f name` is GNU's `invalid field value ‘name’`); use
positions, or `gvnix run`. Text stages chain as usual:

```sh
gvnix run 'tr a-z A-Z < passwd | cut -d: -f1'   # a text pipeline: cut on the text
# ALICE
# BOB
# DAEMON
```

## 7. Look before running

```sh
gvnix explain 'ls -l src | cut -f name,size'   # explain: the projection is pushed into ls
# stage 1: ls -l src
#   …
#   output: rows coreutils.ls {name, size}
# stage 2: cut -f name,size
#   runs: in process
#   input: rows
#   output: rows coreutils.ls {name, size}
#   lowering: project name, size
# …
gvnix cut -d: -f1 passwd --sql "WHERE line LIKE 'a%'" --explain   # --explain on a text cut
gvnix actions cut -f1 passwd scores.tsv          # cut.read on both operands
```

## 8. Planned

- Field names in a plain shell pipe (`gvnix ls -l | gvnix cut -f name,size`), through the
  pipe handshake between two gvnix processes (M7).
- Names that are not identifier-shaped (`2`, `a-b`, non-ASCII) cannot be selected by name;
  a syntax for them is an open question.
