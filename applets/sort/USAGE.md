# `sort` usage

`gvnix sort` sorts lines exactly as GNU `sort` 9.4 does — keys, every ordering option,
`-m`, `-c`, `-u`, `-o` naming an input, `--debug` — with memory bounded by spilling sorted
runs to temporary files, one merge batch of them open at a time and every one removed on
exit, on cancel and on a panic. On rows from a structured command it sorts by typed
fields (`-k size`) and passes the rows on. The options every command shares (`--sql`,
`--emit`, routing, ports, `explain`) are explained once in [../USAGE.md](../USAGE.md); this
page shows them on `sort`. The examples were run on these files:

```sh
$ cat fruit.txt            # banana 3 / apple 10 / cherry 2 / apple 1
$ cat pw.txt               # alice:x:1000 / bob:x:33 / root:x:0
```

## 1. As GNU `sort`

```sh
$ gvnix sort fruit.txt                    # whole lines; byte order in C, C.UTF-8
# apple 1
# apple 10
# banana 3
# cherry 2
$ gvnix sort -k2n fruit.txt               # -k: from field 2; n: numerically
# apple 1
# cherry 2
# banana 3
# apple 10
$ gvnix sort -k1,1 -k2,2nr fruit.txt      # field 1, then field 2 numeric, reversed
# apple 10
# apple 1
# banana 3
# cherry 2
$ gvnix sort -t: -k3,3n pw.txt            # -t: fields separated by ':'
# root:x:0
# bob:x:33
# alice:x:1000
$ gvnix sort -h sizes.txt                 # -h: 512 < 10K < 2M < 1G
# 512
# 10K
# 2M
# 1G
$ gvnix sort -V ver.txt                   # -V: version order
# v1.2
# v1.9
# v1.10
$ gvnix sort -M mon.txt                   # -M: JAN < FEB < … < DEC, any case
# Jan
# feb
# Mar
$ gvnix sort -u -k1,1 fruit.txt           # -u: the first line of each equal key
# apple 10
# banana 3
# cherry 2
$ gvnix sort -s -k1,1 fruit.txt           # -s: equal keys stay in input order
# apple 10
# apple 1
# banana 3
# cherry 2
$ gvnix sort -c fruit.txt                 # -c: check only (-C: silently), status 1
# sort: fruit.txt:2: disorder: apple 10
$ gvnix sort -m s1 s2                     # -m: merge sorted files
# a
# b
# c
# d
$ printf 'b\0a\0' | gvnix sort -z | tr '\0' '\n'   # -z: NUL-terminated records
# a
# b
$ gvnix sort --files0-from=list0          # the files named, NUL-separated, in list0 (s1, s2)
# a
# b
# c
# d
$ gvnix sort -o fruit.txt fruit.txt       # -o may name an input: read first, then written
$ seq 1 200000 | gvnix sort -S 1M -T /tmp -rn | head -n 2   # 1 MiB buffer, runs in /tmp
# 200000
# 199999
$ gvnix sort --debug -k2n fruit.txt       # what each key compares, and warnings
# sort: text ordering performed using ‘C.UTF-8’ sorting rules
# sort: key 1 is numeric and spans multiple fields
# sort: note numbers use ‘.’ as a decimal point in this locale
# apple 1
#       _
# _______
# …
```

Also: `-b` (ignore leading blanks), `-d` (dictionary order), `-f` (fold case), `-i`
(printable characters only), `-g` (general numbers: `1e3`, `0x10`, `inf`, `nan`), `-r`,
`--sort=WORD` (`numeric`, `general-numeric`, `human-numeric`, `month`, `version`,
`random`), per-key options (`-k2,2fr`, `-k1.3b,1.5`), the obsolete `+1 -2`,
`--batch-size=N` (merge fan-in, 16 by default: an N the open-file limit cannot carry is
refused as GNU's `specify_nmerge` refuses it, and a merge never opens more runs than the
descriptors free at the moment), `--parallel=N` (threads sorting a buffer:
the processors available, at most 8, by default; `GVNIX_THREADS` caps it),
`-T DIR` (repeatable), `-S SIZE` (`b`, `K`, `M`, `G`, …, `%` of memory; default 32 MiB, see
NOTES.md). `--compress-program` is listed but refused:

```sh
$ gvnix sort --compress-program=gzip fruit.txt   # refused today, with GNU's message
# sort: option '--compress-program' is not supported by gvnix yet
# Try 'sort --help' for more information.
```

### Random order

`-R` groups equal keys and shuffles the groups. `--random-source=FILE` takes the 16 bytes
GNU takes, so the order is GNU's own; without it the run's seed decides, so `--seed N` or
`GVNIX_SEED=N` repeats a shuffle exactly:

```sh
$ gvnix sort -R --seed 7 fruit.txt      # -R: shuffle groups; --seed 7 repeats exactly
# apple 10
# banana 3
# apple 1
# cherry 2
$ GVNIX_SEED=7 gvnix sort -R fruit.txt      # the same order
```

### Locale

Text follows the locale (`LC_ALL`, `LC_COLLATE`, `LANG`): byte order in `C`, `POSIX` and
`C.UTF-8`; otherwise the core's collation, tuned to glibc's (`LC_ALL=en_US.UTF-8`: `a A ab
a-c b B e E é`). `-n` uses the locale's digit grouping there (`1,000` is a thousand in
`en_US`, one in C).

## 2. Fields

On text, `sort`'s rows are `gvnix.text@1`:

| Field | Type | |
|---|---|---|
| `line` | text (bytes when not UTF-8) | the line, without its terminator |
| `lineno` | u64 | its position in sort's output (1 = first) |

On rows from a structured command (`ls`, …) the output has the input's schema and fields,
in sorted order (`-k NAME` below).

## 3. Filter, select, route

```sh
$ gvnix sort -k2n fruit.txt --sql "WHERE line LIKE 'apple%'"   # --sql filters the sorted output
# apple 1
# apple 10
$ gvnix sort fruit.txt --emit jsonl   # each output line is a row: line and lineno
# {"line":"apple 1","lineno":1}
# {"line":"apple 10","lineno":2}
# {"line":"banana 3","lineno":3}
# {"line":"cherry 2","lineno":4}
$ gvnix sort fruit.txt --out_Apples="line LIKE 'apple%'" --port Apples=file:apples.txt   # rows the rule matches go to apples.txt
# banana 3
# cherry 2                                 (apples.txt: apple 1, apple 10)
```

Errors are records too (`applet`, `path`, `errno`, `code`, `message`): `--err_E='errno =
"ENOENT"' --port E=file:missing.txt` routes `cannot read: …` there.

## 4. Sorting rows by field

After a structured command, `-k NAME` sorts by the field's typed value — numbers as
numbers, times as times, text by the collation — and `-r`, `-u`, `-s` apply. The rows keep
their schema, so `--select`, `--sql` and `--emit` see every field (the producer is asked
for the key field too):

```sh
$ gvnix run 'ls d | sort -r -k size --select name,size --emit jsonl'   # -k size: sort rows by the typed field
# {"name":"a.log","size":3}
# {"name":"c.log","size":2}
# {"name":"b.txt","size":1}
$ gvnix run 'ls -l d | sort -k size --sql "WHERE size > 1" --select name'   # then --sql and --select on those fields
# c.log
# a.log
```

A numeric key position (`-k5,5n`) on such a pipeline sorts the producer's text, as GNU
would. Sorted rows print as their producer prints them (`ls -l d | sort -k size` shows
`ls -l` lines), unless `--emit` picks a format.

## 5. In pipelines

```sh
gvnix run 'cat log.txt | sort | uniq -c | sort -rn | head'   # sort holds its input, then streams
gvnix run 'cat big.txt | sort -S 64M -T /scratch > sorted.txt'   # -S: buffer size, -T: where the runs spill
```

`sort` must read everything before it writes; with a bounded buffer the rest of the
pipeline still runs in constant memory. `head` stopping early stops sort's writing.

## 6. Look before running

```sh
$ gvnix explain 'cat fruit.txt | sort -r'   # explain: sort lowers to a plan node
# stage 1: cat fruit.txt
# …
# stage 2: sort -r
#   runs: in process
#   input: bytes
#   output: text (gvnix.text {line, lineno})
#   lowering: sort line DESC
# actions:
#   cat.read (Read) fruit.txt
#   sort.read (Read)
#   sort.tmp (Write)
$ gvnix actions sort -o out.txt -T /var/tmp in.txt    # sort.read in.txt, sort.write out.txt,
                                                     # sort.tmp /var/tmp
```

## 7. Planned

- `--compress-program` (needs Exec).
- Several threads for merging runs (today only a buffer's sort uses `--parallel`).
- Per-key options on field names (`-k size:r`).
