# `wc` usage

`gvnix wc` counts newlines, words, characters and bytes exactly as GNU `wc` 9.4 does, and
gives one typed row per input plus the **total row** (`is_total`), which you can filter,
sort, aggregate, route and reformat. The options every command shares (`--sql`, `--emit`,
routing, ports, `explain`) are explained once in [../USAGE.md](../USAGE.md); this page
shows them on `wc`.

The outputs below come from a few small files: `poem.txt` (4 lines, one empty), `app.log`
(4 log lines), `passwd` (3 lines), `src/main.rs` (3 lines), `src/lib.rs` (6 lines),
`Cargo.toml` (2 lines), `utf8.txt` (`naïve café<TAB>ok` and `日本語`).

## 1. As GNU `wc`

```sh
gvnix wc poem.txt                         # lines, words, bytes
#   4  23 124 poem.txt
gvnix wc poem.txt app.log passwd          # one line per file and a total
#   4  23 124 poem.txt
#   4  24 172 app.log
#   3   5 141 passwd
#  11  52 437 total
gvnix wc -l src/main.rs src/lib.rs        # -l lines, -w words, -c bytes
#   3 src/main.rs
#   6 src/lib.rs
#   9 total
gvnix wc -m utf8.txt                      # -m characters (UTF-8); -c gives 26 bytes
# 18 utf8.txt
LC_ALL=C gvnix wc -m utf8.txt             # under LC_ALL=C every byte is one character
# 26 utf8.txt
gvnix wc -L utf8.txt poem.txt             # -L widest line: tabs to multiples of 8, CJK counts 2
#  18 utf8.txt
#  44 poem.txt
#  44 total
gvnix wc -wl poem.txt                     # columns are always lines, words, chars, bytes, width
#   4  23 poem.txt
gvnix wc < poem.txt                       # standard input: no name
#   4  23 124
gvnix wc -l --total=only poem.txt app.log # --total=auto (default), always, only, never
# 8
gvnix wc -l --total=never poem.txt app.log   # no total row
#   4 poem.txt
#   4 app.log
gvnix wc -l --total=always poem.txt   # even for a single input
# 4 poem.txt
# 4 total
printf 'poem.txt\0app.log\0' > list0
gvnix wc -l --files0-from=list0           # operands from a NUL-separated list (- reads stdin)
#   4 poem.txt
#   4 app.log
#   8 total
```

Column widths are GNU's, computed from the file sizes before anything is read. Words are
split on space, tab, newline, vertical tab, form feed and carriage return. A missing file is
reported and counting goes on (exit 1). Every GNU option is supported.

## 2. Fields

`gvnix help wc --schema -lw` shows them and which ones these arguments compute.

```sh
gvnix help wc --schema -lw          # the fields, and which ones -lw computes
```

| Field | Type | |
|---|---|---|
| `file` | path | the operand as given, `-` for a `-` operand; NULL for standard input without a name and for the total row |
| `lines` | u64 | newlines (`-l`) |
| `words` | u64 | words (`-w`) |
| `chars` | u64 | characters (`-m`) |
| `bytes` | u64 | bytes (`-c`) |
| `max_line_length` | u64 | widest line (`-L`) |
| `is_total` | bool | true for the total row |

Without options `wc` computes `lines`, `words` and `bytes`. **With count options, only those
counts are computed**: `wc -l --sql "WHERE words > 10"` is refused before anything runs
(`field 'words' is not computed by wc with these arguments`, exit 1). Add the option for
each count you name: `wc -lw --sql "WHERE words > 10"`. `file` and `is_total` are always there.

## 3. Filter, sort, aggregate

A `WHERE` keeps `wc`'s own format. The total row is a row too, and it is the total of
**every** input, not of the rows the filter kept: exclude it with `NOT is_total`.

```sh
gvnix wc -l poem.txt app.log passwd src/main.rs src/lib.rs --sql "WHERE lines > 3"   # files over 3 lines; the total is every input's
#   4 poem.txt
#   4 app.log
#   6 src/lib.rs
#  20 total
gvnix wc -l poem.txt app.log passwd src/main.rs src/lib.rs --sql "WHERE lines > 3 AND NOT is_total"   # drop the total row
#   4 poem.txt
#   4 app.log
#   6 src/lib.rs
gvnix wc -l poem.txt app.log passwd src/main.rs src/lib.rs --sql "WHERE NOT is_total ORDER BY lines DESC LIMIT 2"   # sort by a field, the two largest
#   6 src/lib.rs
#   4 poem.txt
gvnix wc -l poem.txt app.log passwd --sql "WHERE is_total"   # the total row alone
#  11 total
gvnix wc -L poem.txt app.log passwd --sql "WHERE max_line_length > 43 AND NOT is_total"   # filter on the widest line
#  44 poem.txt
#  46 app.log
#  51 passwd
gvnix wc -l poem.txt app.log passwd --sql "WHERE regexp_expr(file, '/\.(txt|log)$/')"   # match on the file name
#   4 poem.txt
#   4 app.log
gvnix wc poem.txt app.log passwd --select file,words     # a projection: tab-separated
# poem.txt	23
# app.log	24
# passwd	5
# 	52
gvnix wc poem.txt app.log passwd src/main.rs src/lib.rs --sql "SELECT count(*) AS files,
    sum(lines) AS lines, max(lines) AS longest, avg(bytes) AS avg_bytes WHERE NOT is_total"   # aggregates over all the inputs
# 5	20	6	113.0
gvnix wc -l src/main.rs src/lib.rs Cargo.toml --sql "SELECT ext(file) AS ext, sum(lines) AS lines
    WHERE NOT is_total GROUP BY ext(file)"   # lines per file extension
# rs	9
# toml	2
gvnix wc -l poem.txt app.log passwd src/lib.rs --sql @long   # .gvnix/filters/long.sql: WHERE NOT is_total AND lines > 3
```

**A filter on `file` skips the other inputs without opening them.** The terms of the first
`--sql`'s `WHERE` that only read `file` are checked before an operand is opened, so a file
the filter rejects is not read, and not reported if it is missing:

```sh
gvnix wc poem.txt nope --sql "WHERE file = 'poem.txt'"    # exit 0, nothing on stderr
#   4  23 124 poem.txt
```

## 4. Other formats

```sh
gvnix wc -l poem.txt app.log passwd src/lib.rs --emit jsonl   # rows as JSON lines
# {"file":"poem.txt","lines":4,"is_total":false}
# {"file":"app.log","lines":4,"is_total":false}
# {"file":"passwd","lines":3,"is_total":false}
# {"file":"src/lib.rs","lines":6,"is_total":false}
# {"file":null,"lines":17,"is_total":true}
gvnix wc poem.txt app.log --emit csv   # CSV, the total row too
# file,lines,words,bytes,is_total
# poem.txt,4,23,124,false
# app.log,4,24,172,false
# ,8,47,296,true
gvnix wc -mc utf8.txt --emit jsonl   # chars and bytes side by side
# {"file":"utf8.txt","chars":18,"bytes":26,"is_total":false}
gvnix wc -c poem.txt app.log --emit 'fmt:{file:<10} {bytes|human:>6}'   # |human: sizes for people
# poem.txt      124
# app.log       172
#               296
gvnix wc -lc poem.txt app.log --emit 'fmt:{is_total} {file} {lines}'   # the total row as its own field
# false poem.txt 4
# false app.log 4
# true  8
```

`--in` decodes the standard input first, so `wc -l` counts records (a JSONL record per
line here) and `-w`/`-c` count the records' fields as text, separated by tabs:

```sh
gvnix wc -l --in jsonl < app.jsonl   # wc -l counts decoded records, not lines
# 3
```

## 5. Route in one pass

```sh
# files over 4 lines to big.txt, the rest and the total to stdout
gvnix wc -l poem.txt app.log src/main.rs src/lib.rs --out_Big='lines > 4 AND NOT is_total' --port Big=big.txt   # big files to big.txt, the rest to stdout
#   4 poem.txt
#   4 app.log
#   3 src/main.rs
#  17 total
#   (big.txt:   6 src/lib.rs)

# the total row as JSONL, the per-file rows as text
gvnix wc -l poem.txt app.log --out_Total='is_total' --port 'Total=file:total.jsonl?format=jsonl'   # the total row to a port
#   4 poem.txt
#   4 app.log
#   (total.jsonl: {"file":null,"lines":8,"is_total":true})

# missing files to missing.txt instead of stderr (the exit status stays 1)
gvnix wc -l poem.txt nope app.log --err_Missing="errno = 'ENOENT'" --port Missing=missing.txt   # missing files to a port, not stderr
#   4 poem.txt
#   4 app.log
#   8 total
#   (missing.txt: wc: nope: No such file or directory)

gvnix wc poem.txt app.log --port 'out=file:counts.csv?format=csv'   # stdout itself as a CSV file
```

## 6. In pipelines

`wc` at the end of a `gvnix run` pipeline counts what the stages before it produce:

```sh
gvnix run 'seq 100 | wc -l'   # 100 lines
# 100
gvnix run 'cat app.log --sql "WHERE line LIKE '"'"'%ERROR%'"'"'" | wc -l'   # how many ERROR lines
# 2
gvnix run 'ls -R --sql "WHERE kind = '"'"'file'"'"'" --select path | wc -l'    # count files
gvnix run 'from jsonl app.jsonl | wc -l'   # records counted, not lines
# 3
gvnix run 'fold -s -w 20 poem.txt | wc -l'   # the wrapped lines, counted
# 9
```

## 7. Look before running

```sh
gvnix explain 'wc -l poem.txt app.log --sql "WHERE file LIKE '"'"'%.txt'"'"' AND lines > 1"'   # the plan: early filter, query, actions
# stage 1: wc -l poem.txt app.log --sql "WHERE file LIKE '%.txt' AND lines > 1"
#   runs: in process
#   input: bytes
#   output: rows coreutils.wc {file, lines, is_total}
#   lowering: opaque
#   early filter: file LIKE '%.txt'
#   + query: --sql 'WHERE file LIKE '%.txt' AND lines > 1'
#     plan: Applet > Filter
#     output: coreutils.wc {file, lines, is_total} as the applet's text
# actions:
#   wc.read (Read) poem.txt, app.log
gvnix wc -l poem.txt --dry-run --stats      # authorized, not run; "reads 1 file(s), 124 bytes"
gvnix wc -l --sql 'WHERE lins > 1' poem.txt   # a misspelt field: refused, the fields listed
# wc: --sql 'WHERE lins > 1': column 7: unknown field 'lins' (fields: file, lines, words, chars, bytes, max_line_length, is_total)
```

The `early filter` line is the part of the `WHERE` that decides which inputs are opened.

## 8. Waiting with `retry`

`retry` runs a command until it succeeds; the tried command's stdin and stdout are the null
device, so this waits for a file, it does not print it:

```sh
gvnix retry --tries 20 --min-sleep 1s -- wc -l results.txt   # until the run wrote results.txt
```

`applets/retry/USAGE.md` shows the options in full.

## 9. Planned

- `FROM wc('src/main.rs', 'src/lib.rs')` and joins with other commands in the full
  `gvnix sql` (M6).
