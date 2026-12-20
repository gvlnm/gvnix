# `uniq` usage

`gvnix uniq` reports or omits **adjacent** repeated lines exactly as GNU `uniq` 9.4 does, and
gives the lines it keeps typed fields you can filter, sort, route and reformat. The options
every command shares (`--sql`, `--select`, `--emit`, routing, ports, `explain`) are explained
once in [../USAGE.md](../USAGE.md); this page shows them on `uniq`.

The examples below all use one file, sorted so its duplicates are adjacent:

```sh
$ cat log.txt
ERROR disk full
ERROR disk full
INFO backup started
WARN low memory
WARN low memory
WARN low memory
```

## 1. As GNU `uniq`

```sh
gvnix uniq log.txt                       # merge adjacent duplicates; with no INPUT, stdin
gvnix uniq -c log.txt                    # prefix each line with its group size
gvnix uniq -d log.txt                    # only groups of two or more, once each
gvnix uniq -D log.txt                    # every line of every group
gvnix uniq -u log.txt                    # only lines that stand alone
gvnix uniq --all-repeated=separate log.txt   # like -D, a blank line between groups
gvnix uniq --all-repeated=prepend log.txt    # ... and before each group
gvnix uniq --group log.txt               # every line, groups separated by a blank line
gvnix uniq --group=prepend log.txt       # METHOD = separate (the default), prepend,
gvnix uniq --group=append log.txt        #          append, both
gvnix uniq -f 1 log.txt                  # compare from field 2 on
gvnix uniq -s 2 log.txt                  # compare from character 2 on
gvnix uniq -w 5 log.txt                  # compare at most 5 characters
gvnix uniq -i log.txt                    # ignore case while comparing
gvnix uniq -z log.txt                    # records end at NUL, not at a newline
gvnix uniq log.txt out.txt               # the second operand is an OUTPUT file (truncated)
gvnix uniq - -                           # `-` INPUT is standard input, `-` OUTPUT standard output
```

Five things worth knowing before you reach for them:

* **Only adjacent duplicates merge.** `a b a` stays three lines — `uniq` never remembers a
  line once another one has followed it. Sort first (`gvnix run 'sort f | uniq'`) or use
  `sort -u`.
* A **field** is a run of blanks (spaces and TABs), then non-blank characters; the separator
  belongs to the key that follows it. Fields are skipped **before** characters, so `-f 1 -s 1`
  starts two characters into the second field, and `-w` counts **bytes**. `-N` (obsolete)
  means `-f N` and `+N` means `-s N`.
* Comparing is by bytes: `-i` folds ASCII letters only, and an input that is not valid UTF-8,
  or contains NUL bytes, comes back unchanged.
* `-c` with `-D` or `--all-repeated` is GNU's usage error, not a combination:
  `uniq: printing all duplicated lines and repeat counts is meaningless`, exit 1.
* Nothing is buffered but one line: a group's row is emitted when the group ends, so `-D` over
  a million identical lines, or a single 64 MiB line with no newline, stay in bounded memory.

The comparison options are easier to see on a small input:

```sh
$ printf 'a x\nb x\n' | gvnix uniq -f1      # the key of both lines is " x"
a x
$ printf 'ab\nac\nad\n' | gvnix uniq -s2    # -s 2 leaves both keys empty
ab
$ printf 'abc1\nabc2\nabd\n' | gvnix uniq -w3   # -w 3: compare only the first 3 characters
abc1
abd
$ printf 'WARN low\nwarn low\ninfo\n' | gvnix uniq -i   # -i: 'WARN' and 'warn' are one group
WARN low
info
$ printf 'a\nb\nb\nb\nc\nc\n' | gvnix uniq --group   # every line; a blank line between groups
a

b
b
b

c
c
```

## 2. Fields

`gvnix help uniq --schema` lists them; every one can be used in `--sql`, `--select`, routes
and templates, whatever the arguments are:

```sh
$ gvnix help uniq --schema   # help --schema: the fields; count is absent, not computed
coreutils.uniq@1
  line             Str        Free      linux,macos,windows,other-unix the line (first of its group)
  count            U64        Free      linux,macos,windows,other-unix group size  (absent with these arguments)
```

| Field | Type | |
|---|---|---|
| `line` | text | the group's first line, as its bytes: text when it is UTF-8, raw bytes otherwise |
| `count` | u64 | the group's size — how many identical lines ran together |

`count` is only **computed** when it is asked for: `-c`, or a query, a route or a `fmt:`
template that names it (what [../USAGE.md §1](../USAGE.md) calls pushdown). Without either,
`gvnix help uniq --schema` marks the field absent and the run never counts:

```sh
$ gvnix help uniq --schema -c   # with -c, the count field is present
coreutils.uniq@1
  line             Str        Free      linux,macos,windows,other-unix the line (first of its group)
  count            U64        Free      linux,macos,windows,other-unix group size
```

`uniq` collapses **adjacent** duplicates only, so it is not a `GROUP BY` and the planner keeps
it as one opaque stage (`gvnix explain` says `lowering: opaque`). A filter is applied after
each group ends; nothing of `uniq` is ever pushed into the stage before it.

The group separators of `--group` and `--all-repeated[=separate|prepend]` are not a field of
this schema — no row owns them. They travel as a *side row* of `coreutils.uniq.sep@1`, one
field `before`, emitted where the run (which is reading the input) sees a group start. GNU puts
a separator at the start of a group, and a group starts at every line that differs from the
line before it, printed or not: `a a b a a` with `--all-repeated=separate` separates its two
groups although the `b` between them is never printed. Four equal rows cannot tell that input
from `a a a a`, which takes no separator, so the formatter is told rather than left to guess.
Like every side row it is not data: `--emit` never writes it. A query that leaves the rows to
this command's formatter keeps them — `gvnix uniq --all-repeated=separate --sql "WHERE line = 'a'"`
still prints the blank line — and a projection that renders the rows itself does not, exactly
as `ls -R --select name` prints no directory headers:

```sh
$ gvnix uniq --all-repeated=separate --select line in.txt   # the rows, without the separators
```

## 3. Filter, sort, aggregate

```sh
$ gvnix uniq --sql "WHERE count > 2" log.txt      # no -c needed; the text stays plain uniq
WARN low memory
$ gvnix uniq -c --sql "WHERE count > 2" log.txt   # the same filter, text now shows the count
      3 WARN low memory
$ gvnix uniq -c --sql "ORDER BY count DESC" log.txt   # ORDER BY over groups, biggest first
      3 WARN low memory
      2 ERROR disk full
      1 INFO backup started
$ gvnix uniq --sql "WHERE line LIKE 'ERROR%'" --select line,count --emit tsv log.txt   # --select and --emit tsv on the fields
line	count
ERROR disk full	2
$ gvnix uniq -c --sql "WHERE count = 1" log.txt   # the lines that stand alone, counted
      1 INFO backup started
```

`WHERE`, `ORDER BY` and `LIMIT` see whole groups: `count` exists only once the line after the
group has been read, so a filter can never drop a group before it ends.

## 4. Other formats

```sh
$ gvnix uniq --emit jsonl --select line,count log.txt   # --emit jsonl: the rows as JSON
{"line":"ERROR disk full","count":2}
{"line":"INFO backup started","count":1}
{"line":"WARN low memory","count":3}
$ gvnix uniq --select line,count --emit csv log.txt   # --emit csv: with a header line
line,count
ERROR disk full,2
INFO backup started,1
WARN low memory,3
$ gvnix uniq --emit 'fmt:{count}x {line}' --select count,line log.txt   # fmt: you write the row's layout
2x ERROR disk full
1x INFO backup started
3x WARN low memory
$ gvnix uniq -c --select line --emit jsonl log.txt   # -c shows the count in the TEXT only
{"line":"ERROR disk full"}
```

`--emit` changes the representation, never the selection: the rows are the lines the flags
choose, and the plain text is what GNU prints for those flags.

## 5. Route in one pass

```sh
# the groups of two or more to a file, the singles to standard output, in one read
$ gvnix uniq --out_Dups='count > 1' --port Dups=dups.txt log.txt   # groups of 2+ to dups.txt, singles to stdout
INFO backup started
$ cat dups.txt
ERROR disk full
WARN low memory

# a missing INPUT as a record with its errno, instead of parsing stderr
$ gvnix uniq nope --err_Missing='errno = "ENOENT"' --port Missing=missing.txt; echo "rc=$?"   # a missing INPUT: a record with its errno
rc=1
$ cat missing.txt
{"applet":"uniq","path":"nope","errno":"ENOENT","code":2,"message":"nope: No such file or directory","lineno":null}
```

Error records carry `applet`, `path`, `errno` (`ENOENT`, `EACCES`, `EISDIR`, …), `code`,
`message`. A read failure is GNU's `uniq: error reading <operand>: <reason>` and names the
operand; a failed write is `uniq: write error: <reason>`. Both set exit status 1.

Usage errors are the reference's, in its order — an option value checked inside GNU's own
getopt loop is reported before a later unknown option:

```sh
$ gvnix uniq -c -D; echo "rc=$?"   # -c with -D: GNU's usage error
uniq: printing all duplicated lines and repeat counts is meaningless
Try 'uniq --help' for more information.
rc=1
$ gvnix uniq log.txt out.txt extra.txt   # a third operand: "extra operand"
uniq: extra operand ‘extra.txt’
Try 'uniq --help' for more information.
rc=1
$ gvnix uniq --group=bogus log.txt   # an invalid METHOD: GNU lists the valid ones
uniq: invalid argument ‘bogus’ for ‘--group’
Valid arguments are:
  - ‘prepend’
  - ‘append’
  - ‘separate’
  - ‘both’
Try 'uniq --help' for more information.
rc=1
$ gvnix uniq -f x -Q log.txt          # the bad number wins, `-Q` is never reached
uniq: x: invalid number of fields to skip
rc=1
```

## 6. In pipelines

```sh
$ gvnix run 'sort log.txt | uniq -c'          # sort's rows feed uniq; one process
      2 ERROR disk full
      1 INFO backup started
      3 WARN low memory
$ gvnix run 'cat log.txt | uniq -c | wc -l'   # a stage after uniq reads its fields, not its text
3
$ gvnix run 'uniq -c --sql "WHERE count > 1" log.txt'   # a query in a pipeline: one process
      2 ERROR disk full
      3 WARN low memory
$ gvnix uniq -c log.txt | sort -k1 -n         # in a shell pipe: GNU sees GNU's text
```

Through `gvnix run`, a stage that asks for `count` gets it, and one that asks only for `line`
makes `uniq` skip the counting. Output ends early when the stage behind it closes: a
`head -1` after `uniq -D` stops the run there.

## 7. Look before running

```sh
gvnix explain 'uniq --sql "WHERE count > 1" log.txt'   # fields, lowering, actions
gvnix actions uniq log.txt out.txt                     # uniq.read on INPUT, uniq.write on OUTPUT
gvnix help uniq --schema                               # which fields your arguments compute
gvnix uniq log.txt --dry-run --stats                   # authorized and estimated, not run
```

`gvnix explain` on the first of those prints:

```
stage 1: uniq --sql 'WHERE count > 1' log.txt
  runs: in process
  input: bytes
  output: rows coreutils.uniq {line, count}
  lowering: opaque
  + query: --sql 'WHERE count > 1'
    plan: Applet > Filter
    output: coreutils.uniq {line, count} as the applet's text
actions:
  uniq.read (Read) log.txt
```

## 8. Planned

- Nothing of `uniq` is pushed into the plan: a group's size is known only when the group ends,
  so `lowering` stays `opaque` and a `WHERE count …` runs as a filter after the stage. A
  windowed aggregate over adjacent runs is a core question, not an applet one.
- `FROM uniq(…)` in the full `gvnix sql` (M6).

Every GNU 9.4 option of `uniq` is in scope: none is refused.
