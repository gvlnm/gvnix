# `comm` usage

`gvnix comm` compares two sorted inputs line by line exactly as GNU `comm` 9.4 does — three
columns, indented by the columns still printed — and gives one typed row per line it wrote,
with the **column** the line belongs to. That column is a field, so the usual `--sql`,
`--select`, routing, ports and `--emit` work on it. The options every command shares are
explained once in [../USAGE.md](../USAGE.md); this page shows them on `comm`.

Everything below was run against two small files:

```
$ cat a.txt; cat b.txt
apple            banana
banana           cherry
cherry           elderberry
durian           fig
fig              grape
```

## 1. As GNU `comm`

Lines unique to FILE1 come out unindented, lines unique to FILE2 after one TAB, and lines
found in both after two — so the columns can be read by eye:

```sh
gvnix comm a.txt b.txt | cat -A | sed 's/\$$//'   # column 1: no indent, 2: one TAB, 3: two TABs
# apple
# ^I^Ibanana
# ^I^Icherry
# durian
# ^Ielderberry
# ^I^Ifig
# ^Igrape
gvnix comm -12 a.txt b.txt        # -1 -2: only the lines in both
# banana
# cherry
# fig
gvnix comm -3 a.txt b.txt         # -3: the lines unique to each input
# apple
# durian
# 	elderberry
# 	grape
gvnix comm -1 a.txt b.txt         # suppressing a column moves the ones after it left
# 	banana
# 	cherry
# elderberry
# 	fig
# grape
gvnix comm --output-delimiter=, a.txt b.txt   # any string instead of a TAB
# apple
# ,,banana
# ,,cherry
# durian
# ,elderberry
# ,,fig
# ,grape
gvnix comm --total a.txt b.txt | tail -1   # the summary: only FILE1, only FILE2, both
# 2	2	3	total
gvnix comm - b.txt < a.txt        # `-` is the stage input, either operand
gvnix comm a.txt - < b.txt        # …and the same output
```

With `-` for both operands one stream is read by both sides, its lines alternating between them
exactly as the reference's two `stdin` handles do — and the run ends where the reference's does,
with the second close of that stream failing:

```sh
gvnix comm - - < a.txt      # both operands '-': the second close fails, as the reference's does
# apple
# 	banana
# cherry
# 	durian
# fig
# comm: -: Bad file descriptor                      exit 1
gvnix comm --total - - < a.txt      # …and with --total, the error exits first, so there
# (the same five lines, the same message, no summary line)   exit 1
```

That message is the reference's own (`src/comm.c:388-391`); in a pipeline the record is a normal
error record, routable on `errno = 'EBADF'`, and the rows are unaffected.

`--output-delimiter=` (an empty string) means the NUL byte, and the same value may be
repeated; two *different* values are refused with `multiple output delimiters specified`
(exit 1) before anything is read — and before a later `--help`, because the reference reports
option values inside the same pass that prints the help. What follows `--help` is never looked
at: `gvnix comm --help --bogus` prints the help and exits 0.

`-z` compares NUL-terminated lines (the output then ends its lines with NUL too, the summary
included):

```sh
gvnix comm -z az.bin bz.bin | od -c   # -z: NUL-terminated lines, output ends in NUL too
# 0000000   a   p   p   l   e  \0  \t  \t   b   a   n   a   n   a  \0  \t
# 0000020   c   h   e   r   r   y  \0
```

### Input order: `--check-order`, `--nocheck-order`

`comm u.txt b.txt` where `u.txt` is `fig`, `apple`, `cherry` (not in order):

```
	banana
	cherry
	elderberry
		fig
comm: file 1 is not in sorted order
apple
cherry
	grape
comm: input is not in sorted order
```
exit 1.

That is GNU's default: the comparison continues, one warning per input is enough, and the
warnings appear **after** the output that was written before them — which is where the
reference puts them too. `--check-order` makes the first disorder fatal (no `input is not in
sorted order` line); `--nocheck-order` never checks and exits 0. The default only checks once
an unpairable line has been seen, so comparing a file with itself never warns, however
unsorted it is. Both flags may be given; the last one wins, as with the reference.

Order is the locale's (`LC_ALL`, `LC_COLLATE`, `LANG`), the same collation `sort` and `ls` use:
input written by `sort` in your locale is read back as sorted. A locale name the system does not
provide is the C order, as the reference's failed `setlocale` leaves it (`LC_ALL=not-a-locale
comm --check-order f1 f2` compares `B` before `a`, and the golden
`comm-locale-name-that-is-no-locale` pins it). One deliberate exception: a name that *is* well
formed but has no collation data (`xx_YY`) is the CLDR root order, because gvnix does not ask the
host which locales happen to be installed — the reference would say `C` there, so this is a
documented deviation (NOTES.md, deviation 7). In `C`, `POSIX` and `C.UTF-8` all three commands
answer byte order.

## 2. Fields

`gvnix help comm --schema a.txt b.txt` shows them:

```
coreutils.comm@1
  line             Str        Free      linux,macos,windows,other-unix the line
  column           U64        Free      linux,macos,windows,other-unix 1 = only in FILE1, 2 = only in FILE2, 3 = both
```

| Field | Type | |
|---|---|---|
| `line` | str | the line, without its terminator; bytes that are not UTF-8 are kept as they were read |
| `column` | u64 | 1 = only FILE1, 2 = only FILE2, 3 = both |

Both fields are always there — no option changes the mask. `-1`/`-2`/`-3` instead keep the
rows of the suppressed column from being emitted at all, and they set the indentation of the
columns that remain.

The `--total` summary is not a row of this schema (there is no line it belongs to): it is a
*side row* of `coreutils.comm.total@1` with `unique1`, `unique2` and `shared`, which this
command's formatter writes as GNU's summary line. Like every side row it is not data: it is
not written by `--emit`, and it is dropped by a projection, but a `WHERE` that keeps the
schema keeps it.

Actions (`gvnix help comm --actions`):

```
  comm.read                Read    read FILE1 and FILE2 in line order and print the three columns
```

## 3. Filter, sort, aggregate

A `WHERE` keeps `comm`'s own format, indentation included:

```sh
gvnix comm a.txt b.txt --sql "WHERE column = 3"     # what `comm -12` prints, as a query
# 		banana
# 		cherry
# 		fig
gvnix comm a.txt b.txt --sql "WHERE column != 3"    # what `-3` prints
# apple
# durian
# 	elderberry
# 	grape
gvnix comm a.txt b.txt --sql "WHERE line LIKE '%rr%'"   # WHERE over the line, any column
# 		cherry                              (shared)
# 	elderberry                            (only FILE2)
gvnix comm a.txt b.txt --sql "SELECT count(*) AS n WHERE column = 3"   # SELECT counts the rows
# 3
gvnix comm --total a.txt b.txt --sql "WHERE column = 1"   # WHERE keeps the schema, so the summary travels
# apple
# durian
# 2	2	3	total                        (the summary travels with the rows)
```

`ORDER BY` sorts the rows, and each row is still printed as its column asks — so the shared
lines come first, indented twice, and the run's summary no longer matches what is on screen:

```sh
gvnix comm a.txt b.txt --sql "ORDER BY column DESC, line LIMIT 3"   # ORDER BY re-sorts the rows
# 		banana
# 		cherry
# 		fig
```

## 4. Route and reformat

```sh
gvnix comm --emit jsonl a.txt b.txt   # each line is a row: line and column
# {"line":"apple","column":1}
# {"line":"banana","column":3}
# {"line":"cherry","column":3}
# {"line":"durian","column":1}
# {"line":"elderberry","column":2}
# {"line":"fig","column":3}
# {"line":"grape","column":2}
gvnix comm --select line --emit jsonl a.txt b.txt   # only the line, no column
# {"line":"apple"}
# {"line":"banana"}
gvnix comm a.txt b.txt --out_Shared='column = 3' --port Shared=file:shared.txt   # rows the rule takes go to shared.txt
# apple                     (on stdout: the rows no rule took)
# durian
# 	elderberry
# 	grape
$ cat shared.txt
# 		banana
# 		cherry
# 		fig
gvnix comm nope.txt b.txt --err_Missing='errno = '"'"'ENOENT'"'"'' \
     --port Missing=file:miss.jsonl?format=jsonl   # a missing FILE1: an error record, stderr stays clean
# (nothing on stderr; miss.jsonl holds the error record)
# {"applet":"comm","path":"nope.txt","errno":"ENOENT","code":2,"message":"nope.txt: No such file or directory","lineno":null}
```

The same with CSV/TSV, and with a template:

```sh
gvnix comm --emit csv a.txt b.txt | head -3   # --emit csv: with a header line
# line,column
# apple,1
# banana,3
gvnix comm --emit 'fmt:{line} #{column}' a.txt b.txt | head -2   # fmt: you write the row's layout
# apple #1
# banana #3
```

## 5. In a pipeline

The first operand `-` reads the stage input, so `comm` compares a pipeline against a file —
and the rows of an upstream applet are compared as the text the user sees, which is what GNU
compares:

```sh
gvnix run 'seq 1 5 | comm - f.txt'      # f.txt holds 2, 4, 6
# 1
# 		2
# 3
# 		4
# 5
# 	6
gvnix run 'cat a.txt | comm - b.txt | head -n 2'   # '-' reads the stage input; head stops early
# apple
# 		banana
```

`--explain` shows what will run:

```sh
gvnix comm a.txt b.txt --explain   # --explain: the stage and its actions
# stage 1: comm a.txt b.txt --explain
#   runs: in process
#   input: bytes
#   output: rows coreutils.comm {line, column}
#   lowering: opaque
# actions:
#   comm.read (Read) a.txt, b.txt
```

`gvnix describe comm a.txt b.txt` answers the same question as JSON before anything runs:
`present: [line, column]`, `output: Rows`, `lowering: Opaque`.

## 6. Planned

- **Graph input.** Both inputs as named ports (`<:left <:right`) with F9's syntax: today a
  second edge into `comm` is only reachable through the core's own test harness
  (`testing::run_diamond`), and a `-` operand reads the stage input.
- **A `total` field.** The summary is a side row because spec card §4's field list is
  append-only and has no total marker; if the card ever adds one, `--total` becomes a row of
  `coreutils.comm@1` like `wc`'s total, and `--emit` would write it.
- **Locale-ordered output checks.** The comparison follows `LC_COLLATE` through the core's
  collator; a `--total` per column as a query aggregate (`SELECT count(*) GROUP BY column`)
  already works today and needs nothing from the applet.
