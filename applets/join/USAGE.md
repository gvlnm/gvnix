# `join` usage

`gvnix join` joins two sorted files on a common field exactly as GNU `join` 9.4 does — one line
per pair of matching lines, the join field then the other fields of each side — and gives one
row per line it wrote, with the line and its number as fields. That is enough for the usual
`--sql`, `--select`, routing, ports and `--emit` to work on it; the options every command
shares are explained once in [../USAGE.md](../USAGE.md), and this page shows them on `join`.

Everything below was run against these files:

```
$ cat a.txt;  echo ---;  cat b.txt
1 one            1 ONE
2 two            3 THREE
3 three          5 FIVE
4 four
```

and, where an example needs another shape: `c.csv` = `1,a,AA`/`2,b,BB`/`3,c,CC`,
`d.csv` = `1,x`/`2,y`/`5,z`, `m.csv` = `A,1`/`B,2`/`C,3`, `n.csv` = `1,x`/`2,y`,
`u.txt` = `3 three`/`1 one`/`2 two` (not in order), `h1.txt` = `id name`/`1 one`/`2 two`,
`h2.txt` = `id key`/`1 ONE`/`3 THREE`, `A1.txt` = `A one`/`B two`, `B1.txt` = `a ONE`/`b
TWO`, `B2.txt` = `a ONE`/`B TWO`, `g.txt` = `2`/`4`/`6`, `w1.txt` = `a b`/`c d`,
`w3.txt` = `a b`/`x y`, and `z1.bin`/`z2.bin`, the same lines as `a.txt`/`b.txt` ended
with NUL instead of a newline.

## 1. As GNU `join`

```sh
gvnix join a.txt b.txt             # join two files on field 1: one line per pair
# 1 one ONE
# 3 three THREE
gvnix join -a1 a.txt b.txt       # FILE1's lines that found no pair, in line order
# 1 one ONE
# 2 two
# 3 three THREE
# 4 four
gvnix join -a2 a.txt b.txt       # …FILE2's
gvnix join -v1 a.txt b.txt       # -v: only the unpairable lines, nothing joined
# 2 two
# 4 four
gvnix join -v1 -a2 a.txt b.txt   # the two flags combine as the reference's do
```

Fields are counted from 1 and separated as the option says. With no `-t`, a blank-separated
field is any run of blanks, and leading blanks are dropped; `-t CHAR` means exactly that
byte, so a CSV joins on a column:

```sh
gvnix join -t, c.csv d.csv       # c.csv: 1,a,AA  2,b,BB  3,c,CC   d.csv: 1,x  2,y  5,z
# 1,a,AA,x
# 2,b,BB,y
gvnix join -j 2 -t, c.csv d.csv   # -j N joins on field N of both files: here a,b,c against
#                                    x,y,z, so nothing pairs
gvnix join -t, -1 2 -2 1 m.csv n.csv   # -1 N, -2 N choose the field per file
# m.csv: A,1  B,2  C,3      n.csv: 1,x  2,y
# 1,A,x
# 2,B,y
gvnix join -t '' w1.txt w3.txt  # -t '': the whole line is one field, so lines must be equal
# w1.txt: a b / c d      w3.txt: a b / x y
# a b
```

`-o FORMAT` decides what a pair becomes — the join field is `0`, a file's fields are `F.f`,
`auto` takes the field count from the first line of each file, and `-e TEXT` fills the fields
a line does not have (an empty `-e` value is the same as no `-e` at all):

```sh
gvnix join -o '1.1,2.2' a.txt b.txt   # a comma-separated list in one argument
# 1 ONE
# 3 THREE
gvnix join -o '0 1.2 2.2' a.txt b.txt # or blank separated
# 1 one ONE
# 3 three THREE
gvnix join -o auto -e - -a1 a.txt b.txt   # -e -: fill a field a line does not have with '-'
# 1 one ONE
# 2 two -
# 3 three THREE
# 4 four -
```

`-i` folds case in the key, with the same fold `sort -f` uses, which is what lets a file
ordered `a`, `B` be accepted:

```sh
gvnix join -i A1.txt B1.txt           # A1.txt: A one, B two     B1.txt: a ONE, b TWO
# A one ONE
# B two TWO
gvnix join A1.txt B1.txt              # without it, nothing matches: the keys differ by case
gvnix join --check-order A1.txt B2.txt   # B2.txt: a ONE, B TWO
# join: B2.txt:2: is not sorted: B TWO          (exit 1: the byte `a` is above `B`)
gvnix join -i --check-order A1.txt B2.txt   # -i folds case, so the order check passes too
# A one ONE
# B two TWO                               (folded, `a` and `A` are the same key, and
#                                         `A` is below `B`: the order is legal)
```

`--header` prints the first line of each file as a pair and keeps its field count for `-o
auto`:

```sh
gvnix join --header h1.txt h2.txt   # h1.txt: id name / 1 one / 2 two   h2.txt: id key / 1 ONE / 3 THREE
# id name key
# 1 one ONE
gvnix join --header -a1 h1.txt h2.txt   # --header: the header prints as the first pair
# id name key
# 1 one ONE
# 2 two
```

`-z` ends lines with NUL instead of a newline; the output follows the input:

```sh
gvnix join -z z1.bin z2.bin | od -c   # -z: records end in NUL, not newline
# 0000000   1       o   n   e       O   N   E  \0   3       t   h   r   e
# 0000020   e       T   H   R   E   E  \0
```

Either operand may be `-`, which is the stage input. Two `-` operands are refused, because
they would be one stream read twice, and the reference says so with the errno `getopt` left
behind:

```sh
gvnix join a.txt - < b.txt        # '-' is the stage input: FILE2 comes from stdin
# 1 one ONE
# 3 three THREE
gvnix join - - < a.txt            # two '-' operands: refused, one stream read twice
# join: both files cannot be standard input: No such file or directory   (exit 1)
```

The argument walk is GNU's, so an option may take the *next operand* as its value, and
an option may follow the file names — `join -o 1.1 2.2 a b` is a two-field format and two
files, not four files. A format list may also be spread over arguments: the operand that
a third one displaces is parsed as the next field specification, and the list keeps
going until an argument is a real operand.

```sh
gvnix join -o 1.1 1.2 a.txt b.txt   # two specifications, two files: FILE1's first two fields
# 1 one
# 3 three
gvnix join a.txt -j1 1 b.txt        # `-j1` after a file takes the NEXT operand as its field
# 1 one ONE
# 3 three THREE
gvnix join a.txt -o 1.1 b.txt 1.2   # so a file name displaced into the list is parsed as a
# join: invalid file number in field spec: ‘b.txt’   (exit 1)
```

A third operand that is not an option's value is still the reference's error:

```sh
gvnix join a.txt b.txt u.txt      # a third operand: "extra operand 'u.txt'"
# join: extra operand 'u.txt'
# Try 'join --help' for more information.          (exit 1)
```

When there is instead *too little* to run, the reference names the last argument it saw
(`quote (argv[argc - 1])`, `src/join.c:1149`) — and `add_field_list` writes a NUL over
the first `,`, ` ` or TAB of the argument it parses (`*p++ = '\0'`, `:902-903`), so an
argument that was that parser's input prints only up to that byte. Only an argument the
field-list parser actually ran on is cut: an operand that merely continues a list is stored
as a name (`:970-971` parses only a displaced one, which needs a later argument), and
`-o auto` never reaches the parser.

```sh
gvnix join a.txt -o1.1,2.2     # -o's value, glued: the value's first separator ends it
# join: missing operand after ‘-o1.1’
gvnix join a.txt -o 1.1,2.2    # the same, as its own argument
# join: missing operand after ‘1.1’
gvnix join a.txt -o '0 1.2'    # a list spread over a space
# join: missing operand after ‘0’
gvnix join -o 1.1 2.2,3.3      # the last argument only continues the list: quoted whole
# join: missing operand after ‘2.2,3.3’
gvnix join a.txt -e a,b        # the value of another option is not a list
# join: missing operand after ‘a,b’
```

(All five end with the `Try 'join --help' for more information.` line and exit 1. They were
run against the reference on this host and in the pinned container, and are recorded as the
goldens `join-err-operand-o-glued`, `-o-spaced`, `-o-space`, `-o-tab` and
`-o-list-tail`.)

## 2. Input order: `--check-order`, `--nocheck-order`

`join` reads two files that must be sorted on the join field. What "sorted" means is the
locale's (`LC_ALL`, `LC_COLLATE`, `LANG`) — the same collation `sort` and `comm` use, so
input written by `sort` in your locale is read back as sorted; `C`, `POSIX` and `C.UTF-8`
compare by bytes.

With the default setting, an out-of-order input is complained about once per file, **after**
the output already written, and the run ends with the summary and exit 1:

```sh
gvnix join u.txt b.txt          # u.txt: 3 three / 1 one / 2 two
# stdout: 3 three THREE
# stderr: join: u.txt:2: is not sorted: 1 one
#         join: input is not in sorted order          exit 1
```

`--check-order` makes the first disorder fatal, with no summary line; `--nocheck-order`
never checks and exits 0. The default only checks once a line has actually been seen
unpairable, which is why comparing a file with itself never warns however unsorted it is:

```sh
gvnix join --check-order u.txt b.txt   # --check-order: the first disorder is fatal
# stderr: join: u.txt:2: is not sorted: 1 one          exit 1, nothing on stdout
gvnix join --nocheck-order u.txt b.txt   # --nocheck-order: never checks, exit 0
# 3 three THREE                                              exit 0
gvnix join --check-order a.txt a.txt   # a file joined with itself pairs every line
# 1 one one            (a file joined with itself pairs every line, and each pair prints
# 2 two two             both sides — the join field, then FILE1's fields, then FILE2's)
# 3 three three
# 4 four four
```

Both spellings may be given; the last wins, as with the reference. With a NUL-delimited
run the diagnostic prints the line's raw bytes up to an embedded NUL, exactly as the
reference's `%.*s` does — the `join-unsorted-nul-line` and `join-z-unsorted` goldens pin
the bytes.

## 3. Fields

`gvnix help join --schema a.txt b.txt` shows them; no option changes the mask (the
`join-describe-every-flag` case checks that for the whole flag list):

```
gvnix.text@1
  line             StrOrBytes Free      linux,macos,windows,other-unix one text line without the terminator
  lineno           U64        Free      linux,macos,windows,other-unix 1-based number of the line in the stream the row was read from: a command's output (tail -n 2 gives 1 and 2)
```

| Field | Type | |
|---|---|---|
| `line` | str or bytes | the line this run wrote: the pair, in `-o` order if one was asked for; bytes that are not UTF-8 are kept as read |
| `lineno` | u64 | the number of that line **in the output**, not in either input |

`gvnix describe join a.txt b.txt` answers the same question as JSON before anything runs:
`output: Rows`, `present: [line, lineno]`, `lowering: Opaque`. When rows are fed in —
`seq 1 5 | join - f.txt` — they are read as the text their own formatter writes, which is
what GNU compares; the field-union schema the spec card §4.1 sketches for that case is
not built yet (§"Planned").

Actions (`gvnix help join --actions`, and `gvnix actions join …`):

```
  join.read                Read    open FILE1 and FILE2, read them in line order, write the join
```

## 4. Filter, sort, aggregate

A `WHERE` keeps `join`'s own text output:

```sh
gvnix join a.txt b.txt --sql "WHERE line LIKE '%THREE%'"   # --sql WHERE keeps join's own text output
# 3 three THREE
gvnix join -a1 -a2 a.txt b.txt --sql "WHERE lineno % 2 = 0"   # lineno numbers the output lines
# 2 two
# 4 four
gvnix join -a1 -a2 a.txt b.txt --sql "WHERE regexp_expr(line, '/^[23]/')"   # regexp_expr: a regex on the line
# 2 two
# 3 three THREE
gvnix join a.txt b.txt --sql "SELECT count(*) AS n"   # aggregate over the pairs
# 2
```

`ORDER BY` sorts the rows the run produced, and each row is still printed as its line:

```sh
gvnix join -a1 -a2 a.txt b.txt --sql "ORDER BY lineno DESC LIMIT 2" --emit jsonl   # ORDER BY / LIMIT, then --emit jsonl
# {"line":"5 FIVE","lineno":5}
# {"line":"4 four","lineno":4}
```

A field this stage does not make present is a plan-time error that names the fields it does:

```sh
gvnix join a.txt b.txt --sql "WHERE name = 'x'"   # a field join does not make: a plan-time error
# join: --sql "WHERE name = 'x'": column 7: unknown field 'name' (fields: line, lineno)   exit 1
```

## 5. Route and reformat

```sh
gvnix join a.txt b.txt --emit jsonl   # each output line is a row: line and lineno
# {"line":"1 one ONE","lineno":1}
# {"line":"3 three THREE","lineno":2}
gvnix join a.txt b.txt --emit tsv   # --emit tsv: the rows as TSV, with a header
# line	lineno
# 1 one ONE	1
# 3 three THREE	2
gvnix join a.txt b.txt --select line --emit jsonl   # the line only
# {"line":"1 one ONE"}
gvnix join a.txt b.txt --emit 'fmt:{lineno} {line}'   # fmt: you write the row's layout
# 1 1 one ONE
# 2 3 three THREE
```

Ports take rows by condition; `+=` copies a row instead of moving it, and a port may be a
file, a descriptor of the calling shell, or stdout itself:

```sh
gvnix join -a1 -a2 a.txt b.txt --out_Pairs='lineno = 1' --port Pairs=file:pairs.txt   # --out_Pairs: rows the rule matches go to pairs.txt
# 2 two                    (stdout: what no rule took)
# 3 three THREE
# 4 four
# 5 FIVE
$ cat pairs.txt
# 1 one ONE
gvnix join -a1 -a2 a.txt b.txt --out_All+=TRUE --port All=file:all.txt > screen.txt   # += copies a row: file and stdout hold the same run
$ cmp all.txt screen.txt          # the copy and stdout are the same run
gvnix join a.txt b.txt --out_Paired=TRUE --port Paired=fd:3 3>paired.txt > /dev/null   # a port may be an fd of the calling shell
```

A missing operand is an error record, routable like any other (`applet`, `path`, `errno`,
`code`, `message`, `lineno`):

```sh
gvnix join nope.txt b.txt --err_Missing='errno = "ENOENT"' --port Missing=file:miss.jsonl?format=jsonl   # a missing operand: an error record, routable
$ cat miss.jsonl
# {"applet":"join","path":"nope.txt","errno":"ENOENT","code":2,"message":"nope.txt: No such file or directory","lineno":null}
```

## 6. In a pipeline

`-` reads the stage input, so a pipeline joins against a file, and `join` runs as a middle
stage exactly as it does in a shell:

```sh
gvnix run 'seq 1 6 | join - g.txt'      # - joins the stage input with g.txt: 2, 4, 6
# 2
# 4
# 6
gvnix run 'join -a1 -a2 a.txt b.txt | grep -c ""'   # join as a middle stage: counted by grep
# 5
```

Both inputs at once, as named ports, is what the core's diamond harness does
(`testing::run_diamond`, the `join-diamond` case): a stage wired with `left` and `right`
takes the second `-` from `right`, and the merge advances whichever side has the smaller
key — it never reads one input to its end.

`--explain` shows what will run:

```sh
gvnix join a.txt b.txt --explain   # --explain: what will run, before it runs
# stage 1: join a.txt b.txt --explain
#   runs: in process
#   input: bytes
#   output: rows gvnix.text {line, lineno}
#   lowering: opaque
# actions:
#   join.read (Read) a.txt, b.txt
```

## 7. Planned

- **`-j name`, `-1 name`, `-2 name` on structured input.** The spec card §1 asks for a join
  on a field *name*, and §4.1 for the union of the two input schemas with `l.`/`r.` prefixes
  on a collision. Today a row input is read as its text rendering and a name is refused with
  GNU's own message (`join: invalid field number: ‘name’`, exit 1): the join is on lines, and
  there is nothing in the plan yet to take field names from. Needs the plan `Join` node below
  and the schema of both inputs at describe time.
- **The plan `Join` node** (F5): today `join` lowers to `opaque`, so `gvnix explain` shows no
  merge and a `LIMIT` is applied after the whole join. The group buffers this applet already
  has are what a `Join` node would drive.
- **Graph input outside a test harness.** A second edge into `join` from another stage
  (`<:left`/`<:right`, F9's syntax) is only reachable through the core's own diamond
  harness today; in a shell pipeline one operand is the stage input and the other a file.
- **Reading one input from a port URI** (`--port in=file:…`) rather than an operand, once
  the runner lets a stage name its inputs.
