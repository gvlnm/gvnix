# `du` usage

`gvnix du` estimates file space usage exactly as GNU `du` 9.4 does, and gives every entry it
prints typed fields — path, size, depth, kind, times — that you can filter, sort, aggregate,
route and reformat. The options every command shares (`--sql`, `--select`, `--emit`, routing,
ports, `explain`) are explained once in [../USAGE.md](../USAGE.md); this page shows them on
`du`.

The examples below run in a tree like this (the numbers are a file system's — ext4, 4 KiB
blocks — so yours will differ in the last digits, not in the shape):

```
backup/report.gz   data/big.bin (1 MiB)   data/keep.txt   data/notes.txt
data/tmp/cache.log   data/link -> ../data   hard/keep2.txt (a hard link of data/keep.txt)
list-pats   filelist   logs/app.log
```

## 1. As GNU `du`

```sh
gvnix du data                     # one row per directory, children before their parent
gvnix du -a data                  # every file too
gvnix du -s data                  # only the total for each operand  (--max-depth=0)
gvnix du -d 1 data                # totals one level down
gvnix du -S data                  # a directory without what is inside it
gvnix du -c data backup           # and a grand total, as the last row
gvnix du -h data                  # 1.1M; --si uses powers of 1000 (1.1M → 1.0M)
gvnix du -k data ; gvnix du -m data   # KiB, MiB; -B SIZE scales by SIZE (1K, 1024, 1M, 0b10100)
gvnix du -b data                  # apparent size in bytes (= --apparent-size --block-size=1)
gvnix du --apparent-size data     # the bytes the files hold, not the blocks they use
gvnix du -t 100K -a data          # only entries of 100 KiB or more; -t -100K: only smaller
gvnix du --exclude='*.log' data   # exclude by pattern; -X FILE: one pattern per line
gvnix du --time -a data           # the newest mtime in each subtree; --time=atime / ctime
gvnix du --time --time-style=iso data   # full-iso, long-iso, iso, or a +strftime (%F_%T_%z)
gvnix du --inodes data            # count entries, not bytes
gvnix du -l data                  # count every hard link (once by default)
gvnix du -0 data                  # NUL-terminated rows, for `xargs -0`
gvnix du -x data                  # stay on one file system
gvnix du -L data/link             # follow symlinks; -H (or -D, or -H) only the operands; -P none
gvnix du --files0-from=filelist   # operand names, NUL-terminated, from a file (`-` = stdin)
```

```console
$ gvnix du data                       # the estimate of each directory, in 1K blocks
8	data/tmp
1048	data
$ gvnix du -a data                    # every file and directory, children first
1028	data/big.bin
4	data/notes.txt
4	data/keep.txt
4	data/tmp/cache.log
8	data/tmp
1048	data
$ gvnix du -sh data                   # -s -h: one human-readable total
1.1M	data
$ gvnix du -c data backup             # -c: the last row is the grand total
8	data/tmp
1048	data
8	backup
1056	total
```

A directory's row is the sum of everything under it, printed after the rows it counts (a
hard link is counted once, whichever name comes first); an unreadable directory prints a
diagnostic on `err` and its partial size, and the run exits 1.

`--time` prints local time in the run's zone: `TZ` and `TZDIR`, or `/etc/localtime` when
`TZ` is unset, read the way glibc reads them — a zone file (`TZ=Europe/Berlin`), a POSIX
string with DST rules (`TZ=EST5EDT,M3.2.0,M11.1.0`), UTC when nothing names a zone. The
offset and abbreviation shown are the ones IN EFFECT at each mtime, DST included, so the
same tree reads differently at `TZ=America/New_York` and `TZ=UTC`; `--time-style=+%F_%T_%z`
prints them.

```console
$ gvnix du -l -c hard data/keep.txt     # the same file twice, counted twice
8	hard
4	data/keep.txt
12	total
$ gvnix du -a data/link                 # a symlink operand is itself, until you ask
0	data/link
$ gvnix du -L data/link                 # -L walks the directory it points at
8	data/link/tmp
1048	data/link
$ gvnix du -X list-pats -a data         # patterns from a file
1028	data/big.bin
4	data/keep.txt
1036	data
```

`du` reads no input port: in a pipeline, what is in front of it is dropped, as with `sh`.
`--files0-from=-` and `-X -` are the two places where it does read the stage input — its
own argument lists, not data.

```console
$ gvnix du -0 data | tr '\0' '\n'      # -0: NUL after each row, for xargs -0
8	data/tmp
1048	data
$ cat filelist | gvnix du --files0-from=-  # operands from the stage's own stdin
8	data/tmp
1048	data
8	backup
```

## 2. Fields

`gvnix help du --schema -a --time` and `gvnix describe du -a --time` list them; every one can
be used in `--sql`, `--select` and routes, whatever option normally shows it. Schema
`coreutils.du@1`, one row per entry `du` would print:

| Field | Type | |
|---|---|---|
| `path` | path | the entry as the operand named it (`data/tmp`, or `./data/tmp`) |
| `size` | u64 | **bytes**: device usage, or apparent size with `--apparent-size`/`-b` |
| `apparent_size` | u64 | the apparent size always (`--apparent-size` adds it to the row) |
| `blocks` | u64 | the number in the first column: `size` in `--block-size` units, rounded up (UNIX) |
| `inodes` | u64 | the entries counted (`--inodes`) |
| `depth` | u64 | levels below the operand; 0 is an operand itself |
| `kind` | text | `file` or `dir` |
| `mtime` | time | the `--time` value of the entry, or the newest in its subtree |
| `btime` | time | the entry's own birth time, `null` where the file system has none |
| `is_total` | bool | true for the `-c` row |

`--select`, a route condition or `--sql` asks for the fields it reads, and only those are
computed — `btime` costs one `statx` and appears in a row only because something asked for
it. `size` is the byte count; the text you see is `blocks`, which is why `-h` changes the
text without changing a single row.

## 3. With the query stage

```console
$ gvnix du --emit jsonl -d 1 data     # rows as JSON lines, one level deep
{"path":"data/tmp","size":8192,"blocks":8,"depth":1,"kind":"dir"}
{"path":"data","size":1073152,"blocks":1048,"depth":0,"kind":"dir"}

$ gvnix du -a data --sql "WHERE size > 100K"  # keep big entries, du's own text
1028	data/big.bin
1048	data

$ gvnix du -a data --sql "WHERE kind = 'dir'" --select path,size  # directories, as two columns
data/tmp	8192
data	1073152

$ gvnix du -a data --sql "ORDER BY size DESC LIMIT 3" --select "path, size"  # the three biggest
data	1073152
data/big.bin	1052672
data/tmp	8192

$ gvnix du -a data --out_Big="size > 100K AND kind = 'file'" --port "Big=file:big.txt"  # big files to big.txt, the rest on stdout
4	data/notes2.txt
0	data/link
4	data/keep.txt
4	data/tmp/cache.log
8	data/tmp
1048	data
$ cat big.txt
1028	data/big.bin
```

A fragment that keeps `du`'s schema (`WHERE`, `ORDER BY`, `LIMIT`) is printed as `du`
prints it, with the block-size flags you gave still in charge; a `SELECT` list is
tab-separated field values, in bytes and without rounding.

Because every `size` is a sum over the entries below it, no `depth`, `path`, `kind` or
`size` term can be pushed into the walk: the entries a filter would drop are exactly the
ones the kept rows count. `gvnix explain` says so in one line:

```console
$ gvnix explain 'du -a data --sql "WHERE size > 100K" | cat'  # the filter cannot leave the walk
stage 1: du -a data --sql 'WHERE size > 100K'
  runs: in process
  input: bytes
  output: rows coreutils.du {path, size, blocks, depth, kind}
  lowering: opaque
  + query: --sql 'WHERE size > '100K''
    plan: Applet > Filter
    output: coreutils.du {path, size, blocks, depth, kind} as the applet's text
```

`gvnix run` puts `du` in a pipeline with the other applets; the rows it emits are text like
any other, so the columns split on the tab:

```console
$ gvnix run 'du -a data | sort -k1 -n -r | head -3'  # du's rows in a gvnix pipeline
1048	data
1028	data/big.bin
8	data/tmp
```

## 4. Actions

`gvnix actions du data backup` shows what an invocation asks for: one `du.read` action whose
scope is the operands (the current directory when there are none), marked `recursive`.
Every directory the walk opens, and every name a `--files0-from` list holds, is checked
against that grant as it is reached.

## 5. Snapshots: what grew

`du` rows are keyed by `path` (and the total line). See the shared guide's §13 (`../USAGE.md`) for where snapshots live (`u:`/`s:`) and the diff rows' fields.

```sh
gvnix du -s /var/log/* --snapshot logs                       # each log directory's size today
gvnix du -s /var/log/* --diff logs --sql "WHERE field = 'size' AND delta > 100000000"   # grew by more than 100 MB
gvnix du -s /var/log/* --diff logs --sql "WHERE field = 'size' ORDER BY delta DESC LIMIT 5" --select key,old,new,delta   # the five that grew most, in bytes
```

## 6. Planned

* `-H`'s and `--time=ctime` output on platforms without those stat fields.
* Letting the plan push `-t SIZE` into the walk (see `CONTRACT_REQUEST.md`).
* The `btime` field for routing on file age: `--out_MaxFiles='size > 1M AND btime >= now() - 7d'`.
