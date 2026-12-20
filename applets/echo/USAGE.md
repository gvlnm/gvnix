# `echo` usage

`gvnix echo` prints its arguments exactly as GNU `echo` 9.4 does. Its output is text rows
(`line`, `lineno`) that you can filter, reformat and route. The options every command
shares (`--sql`, `--emit`, routing, ports, `explain`) are explained once in
[../USAGE.md](../USAGE.md); this page shows them on `echo`.

**`echo` takes every argument literally.** `gvnix echo --sql x` prints `--sql x`, as GNU
does. gvnix options go after the marker `--gvnix` ([../USAGE.md §10](../USAGE.md#10-when-a-gvnix-option-name-clashes)):

```sh
gvnix echo a b --gvnix --emit jsonl       # {"line":"a b"}
```

## 1. As GNU `echo`

```sh
$ gvnix echo hello world  # every argument, one space between
hello world
$ gvnix echo -n no newline               # -n: no trailing newline
no newline$
$ gvnix echo -e 'a\tb\nc'                # -e: interpret escapes
a	b
c
$ gvnix echo -E 'a\tb'                   # -E: don't (the default)
a\tb
$ gvnix echo -e 'stop\c here'            # \c ends all output, the newline too
stop$
$ gvnix echo -e '\x41\0102é'        # \xHH, \0NNN, \uHHHH
ABé
$ gvnix echo -ne 'x\ty'                  # options combine: -neE
```

Escapes with `-e`: `\\ \a \b \c \e \f \n \r \t \v`, `\0NNN` (octal), `\xHH`, `\uHHHH`.

Only leading `-n`, `-e`, `-E` (and combinations such as `-neE`) are options; anything else,
`--` included, is printed:

```sh
$ gvnix echo -x -- -n  # only -n -e -E lead: the rest is printed
-x -- -n
$ gvnix echo a --help                    # --help/--version only as the sole argument
a --help
```

With `POSIXLY_CORRECT=1`, as in GNU, escapes are always interpreted and only a first
argument of exactly `-n` is an option (`POSIXLY_CORRECT=1 gvnix echo -e 'a\tb'` prints
`-e a<TAB>b`).

## 2. Fields

`echo` has the text schema (`gvnix help echo --schema`):

| Field | Type | |
|---|---|---|
| `line` | text (bytes if not UTF-8) | one output line without its newline |
| `lineno` | u64 | 1-based line number; computed when a query or template names it |

`echo -e 'a\nb'` makes two rows. `-n` changes only the text: `echo -n abc --gvnix --emit
jsonl` is still `{"line":"abc"}`.

## 3. Filter and reformat (after `--gvnix`)

```sh
$ gvnix echo -e 'one\ntwo\nthree' --gvnix --sql "WHERE line LIKE 't%'"  # WHERE filters the lines
two
three
$ gvnix echo -e 'b\na\nc' --gvnix --sql 'ORDER BY line'  # ORDER BY reorders them
a
b
c
$ gvnix echo -e 'one\ntwo\nthree' --gvnix --sql "SELECT upper(line) AS u, length(line) AS len"  # computed columns per line
ONE	3
TWO	3
THREE	5
$ gvnix echo -e 'one\ntwo\nthree' --gvnix --sql "SELECT lineno, line"  # lineno: the line's number
1	one
2	two
3	three
$ gvnix echo -e 'one\ntwo\nthree' --gvnix --emit jsonl  # jsonl: one object per line
{"line":"one"}
{"line":"two"}
{"line":"three"}
$ gvnix echo -e 'one\ntwo\nthree' --gvnix --select lineno,line --emit csv  # named fields, csv
lineno,line
1,one
2,two
3,three
$ gvnix echo hello --gvnix --emit 'fmt:{line|upper} has {line|length} chars'  # fmt: a layout per line
HELLO has 5 chars
$ gvnix echo -e 'a,1\nb,2' --gvnix --emit 'fmt:[{line:>6}]'  # {line:>6} right-aligns
[   a,1]
[   b,2]
$ gvnix echo -e 'a\x00b' --gvnix --emit jsonl  # a NUL inside a line: escaped as \u0000
{"line":"a\u0000b"}
```

## 4. Route lines

```sh
$ gvnix echo -e 'ok 1\nERROR disk\nok 2' --gvnix --out_Err="line LIKE 'ERROR%'" --port Err=err.txt  # matches go to err.txt
ok 1
ok 2
$ cat err.txt
ERROR disk
gvnix echo -e 'a\nb' --gvnix --out_All+=TRUE --port All=copy.txt        # a copy of every line
gvnix echo hi --gvnix --port 'out=file:hi.jsonl?format=jsonl'          # stdout as a JSONL file
```

## 5. In pipelines

Inside `gvnix run` the marker works the same way:

```sh
$ gvnix run 'echo hello world | wc -w'  # gvnix run: pipes as in a shell
2
$ gvnix run 'echo -e "b\na\nc" | nl'  # the lines, numbered by nl
     1	b
     2	a
     3	c
$ gvnix run 'echo -e "x\ny\nz" --gvnix --sql "WHERE line <> '"'"'y'"'"'" | wc -l'  # filter inside the pipeline
2
```

## 6. Look before running

```sh
$ gvnix echo hi --gvnix --explain  # what this run would do
stage 1: echo hi --gvnix --explain
  runs: in process
  input: bytes
  output: text (gvnix.text {line})
  lowering: opaque
actions:
  echo.print (Read)
gvnix explain 'echo hi --gvnix --emit jsonl'  # the stage and the --emit plan
gvnix actions echo hi                    # echo.print, no resources
```

## 7. Limits of the marker

- A lone `--gvnix` argument is always the marker, so `gvnix echo --gvnix` cannot print the
  word `--gvnix` (GNU prints it). Spell it with an escape: `gvnix echo -e '\x2d-gvnix'`.
- After the marker only gvnix options are allowed: `gvnix echo --gvnix -n a` is
  `echo: only gvnix options may follow '--gvnix', got '-n'` (exit 2).

## 8. Planned

Nothing beyond what is above: every GNU `echo` option is in scope and implemented.
