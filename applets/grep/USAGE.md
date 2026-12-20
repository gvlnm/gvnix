# `grep` — select lines that match

`gvnix grep` prints the lines of its operands (or the stage input) that match PATTERNS,
with GNU grep 3.11's options, output and exit codes. Shared options (`--sql`, `--select`,
`--emit`, `--out_*`, `--explain`) are in [../USAGE.md](../USAGE.md); this page shows what
they do to `grep`'s own fields. Every example below was run.

```
Usage: grep [OPTION]... PATTERNS [FILE]...
```

Exit status: **0** if any line was selected, **1** if none was, **2** on error even when
other files matched (`-q` with a match is 0).

## The fixtures

```
$ cat book.txt
Get the book
buy a Book
nothing
get up
$ cat log.txt
error: bad
info: ok
ERROR now
$ find src -type f | sort
src/a.py  src/sub.py  src/skip.md      # the two .py files contain a TODO line
```

## Choosing the pattern syntax

| Option | Meaning |
|---|---|
| `-G`, `--basic-regexp` | BRE (the default): `\(a\)\{2\}`, `\|`, `\+`, `\?` are GNU extensions |
| `-E`, `--extended-regexp` | ERE: `(a|b)+` |
| `-F`, `--fixed-strings` | literal strings (fastest for many `-e`) |
| `-e PATTERNS`, `-f FILE` | more patterns; newlines inside one `-e` split it; `-f -` reads the stage input |
| `-i`, `-y`, `--ignore-case` / `--no-ignore-case` | case folding (the last one wins) |
| `-w`, `-x` | the match must be a whole word / the whole line |
| `-v`, `--invert-match` | select the lines that do **not** match |
| `-z`, `--null-data` | records end in NUL, not newline |

```
$ gvnix grep get book.txt            # the matching lines (BRE by default)
get up
$ gvnix grep -i book book.txt        # -i: fold case, so Get and buy a Book too
Get the book
buy a Book
$ gvnix grep -v get book.txt         # -v: print the lines that do NOT match
Get the book
buy a Book
nothing
$ gvnix grep -E 'get|buy' book.txt   # -E: extended regex, so the | alternation
buy a Book
get up
$ gvnix grep -F 'e: b' log.txt ; echo $?      # -F: literal string, no regex, so no match
1
$ gvnix grep -w get book.txt         # -w: the match must be a whole word
get up
$ gvnix grep -x 'get up' book.txt    # -x: the whole line must match
get up
```

## Choosing what to print

| Option | Meaning |
|---|---|
| (default) | the matching lines |
| `-c`, `--count` | one count per file instead of the lines |
| `-l`, `--files-with-matches` / `-L`, `--files-without-match` | the file names only |
| `-o`, `--only-matching` | only the matched part, one per line |
| `-q`, `--quiet` | nothing; the exit status is the answer |
| `-m NUM`, `--max-count=NUM` | stop after NUM selected lines per file (0 fails without reading) |
| `-s`, `--no-messages` | hide the file-error messages (the status still says 2) |
| `-n`, `--line-number` / `-b`, `--byte-offset` | prefix the line number / byte offset |
| `-H`, `--with-filename` / `-h`, `--no-filename` | force / suppress the file-name prefix |
| `--label=NAME` | the name to print for the stage input |
| `-Z`, `--null` | a NUL instead of the `:` after a file name |
| `-A N`, `-B N`, `-C N`, `-N` | trailing / leading / both context lines (a bare `-N` is `-C N`) |
| `--group-separator=SEP`, `--no-group-separator` | the line between non-adjacent context groups |
| `-a`, `--text`, `-I`, `--binary-files=TYPE` | treat files as text / skip binary ones |
| `-r`, `--recursive`, `-R`, `--dereference-recursive` | search directories; `-R` follows links |
| `--include=GLOB`, `--exclude=GLOB`, `--exclude-dir=GLOB` | which files a recursive search reads |
| `--line-buffered`, `--color=never` | accepted; colouring itself is out of scope |

```
$ gvnix grep -n -i book book.txt     # -n: prefix each line with its number
1:Get the book
2:buy a Book
$ gvnix grep -b buy book.txt         # -b: prefix the byte offset of the match
13:buy a Book
$ gvnix grep -c -i book book.txt     # -c: one count per file, not the lines
2
$ gvnix grep -l -i book book.txt log.txt   # -l: names of files WITH a match
book.txt
$ gvnix grep -L -i book book.txt log.txt   # -L: names of files WITHOUT a match
log.txt
$ gvnix grep -o -i 'b.o.' book.txt   # -o: only the matched part, one per line
book
Book
$ gvnix grep -m 2 -i e log.txt       # -m 2: stop after 2 selected lines
error: bad
ERROR now
$ gvnix grep -q -i book book.txt; echo $?   # -q: silent; the status is the answer
0
$ gvnix grep -H -i book < book.txt   # -H: force the file-name prefix (stdin)
(standard input):Get the book
(standard input):buy a Book
$ gvnix grep --label=STDIN -H -i book < book.txt   # --label: the name for stdin
STDIN:Get the book
STDIN:buy a Book
```

Context lines are marked with `-` where a match is marked with `:`, and two context
groups that are not adjacent in the file are separated by `--`:

```
$ gvnix grep -n -A1 ERROR log.txt    # -A1: the match plus 1 line after it
3:ERROR now
$ gvnix grep -A1 -B1 ERROR log.txt   # -A1 -B1: one line before and after
info: ok
ERROR now
$ gvnix grep -i -C1 -e 'get the' -e 'get up' book.txt   # -C1: a line of context around each match
Get the book
buy a Book
nothing
get up
$ gvnix seq 10 | gvnix grep -C1 -e 2 -e 8   # groups that do not touch are split by --
1
2
3
--
7
8
9
```

A recursive search names the file, and drops the `./` only when it searches the default
`.`:

```
$ gvnix grep -r TODO src             # -r: search the directory tree recursively
src/a.py:TODO fix
src/sub.py:TODO other
$ gvnix grep -rn --include='*.py' TODO src   # --include: only read matching files
src/a.py:1:TODO fix
src/sub.py:1:TODO other
$ gvnix grep -r --exclude-dir=sub --exclude='*.md' TODO src   # skip a dir and a file glob
src/a.py:TODO fix
```

A file whose data contains a NUL (or, in a UTF-8 locale, an invalid encoding) is binary:
its lines are not printed, and `grep: FILE: binary file matches` goes to **stderr**.
`-a` forces text, `-I` skips the file.

## The fields (`gvnix.grep@1`)

| # | Field | Type | Present |
|---|---|---|---|
| 1 | `file` | Path | always (blank when the run prints no prefix) |
| 2 | `lineno` | U64 | `-n` |
| 3 | `byte_offset` | U64 | `-b` (the match's offset with `-o`) |
| 4 | `line` | Str | the line |
| 5 | `match` | Str | `-o` |
| 6 | `kind` | Str | `match` \| `context` \| `separator` |
| 7 | `count` | U64 | `-c` (one row per file, with `file`) |

```
$ gvnix grep -i book --emit jsonl < book.txt   # --emit jsonl: one JSON row per matching line
{"file":"(standard input)","line":"Get the book","kind":"match"}
{"file":"(standard input)","line":"buy a Book","kind":"match"}
$ gvnix grep -c -i book log.txt book.txt --emit jsonl   # with -c: one row per file, with its count
{"file":"log.txt","count":0}
{"file":"book.txt","count":2}
```

## gvnix features on those fields

```
$ gvnix grep -n -i book --sql 'WHERE lineno = 1' < book.txt   # --sql: query rows by lineno
1:Get the book
$ gvnix grep -n -i book --select line --emit jsonl < book.txt   # --select: keep just the line field
{"line":"Get the book"}
{"line":"buy a Book"}
$ gvnix grep -A1 -i 'get the' --out_Ctx='kind = "context"' --port Ctx=file:ctx.txt < book.txt   # route context rows to a file
Get the book
$ cat ctx.txt
buy a Book
$ gvnix grep -n -i book --explain < book.txt   # --explain: how the stage runs
stage 1: grep -n -i book --explain
  runs: in process
  input: bytes
  output: rows gvnix.grep {file, lineno, line, kind}
  lowering: opaque
actions:
  grep.read (Read)
```

`grep PAT` on a structured input (one plain pattern, no context, `-c`, `-l`, `-L`, `-o`
or `-m`) lowers to a filter on the `line` field, so a pipeline can run it without
building rows; anything else is opaque. `gvnix describe grep -n -b -o ab` shows the mask
each option set produces.

## Planned

* `-P` (PCRE) and colouring (`--color=always`): both refused today (spec card §3).
* Back-references in BRE/ERE: refused with a clear message today; GNU compiles them.
* `-D`/`-d` (devices, directories) and `--exclude-from`, `-u`, `-T`, `-U`.
* A shared core helper for the `--include`/`--exclude` glob matcher, which `du` and
  `grep` each carry a copy of (see `CONTRACT_REQUEST.md`).
