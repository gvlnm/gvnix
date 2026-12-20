# `updatedb` usage

Source: docs/applets/updatedb.md (spec card) — behaviour is settled there, not here.

`gvnix updatedb` walks a tree and writes the database `gvnix locate` reads, option for option
as plocate 1.1.19's `updatedb` does — and every path it indexes is also handed to you as
typed fields you can filter, sort, aggregate, route and reformat, which plocate keeps to
itself. The options every command shares (`--sql`, `--select`, `--emit`, routing, ports,
`explain`) are explained once in [../USAGE.md](../USAGE.md); this page shows them on
`updatedb`. Everything below was run, in a directory holding

```console
$ find proj -type f | sort
proj/.git/config
proj/README.md
proj/big.bin
proj/build/prod/app.o
proj/docs/guide.md
proj/src/main.rs
proj/src/util.rs
$ ln -s ../src proj/docs/link      # and one symlink
```

so the trees are small enough to read. `updatedb` prints the paths it stores as absolute
paths — that is plocate's rule, `realpath` of the `-U` root — so the lines below say
`/tmp/ug/proj` where you would see your own working directory.

## 1. As plocate's `updatedb`

```sh
gvnix updatedb                          # index the default root, this week's database
gvnix updatedb -U proj                  # …from a root of your own
gvnix updatedb -U proj -o proj.db       # …into a named file, this run only
gvnix updatedb -U proj -o proj.db -v    # …saying each path as it is read
gvnix updatedb -U proj -o proj.db -v -n .git     # leave .git's contents out
gvnix updatedb -U proj -o proj.db -v -e /tmp/ug/proj/build   # leave one directory out
gvnix updatedb -U proj -o proj.db -v -f proc     # leave a filesystem type out
gvnix updatedb -U proj -o proj.db -l 0           # no visibility check (§9: accepted, inert)
gvnix updatedb -U proj -o proj.db -b 16          # plocate's block size (same)
gvnix updatedb --prune-bind-mounts no -U proj    # bind mounts are not pruned by default
gvnix updatedb -h                         # plocate's own help, with gvnix's differences in it
gvnix updatedb -V                         # updatedb (gvnix 0.1.0) (plocate 1.1.19)
```

`-n`, `-e` and `-f` add to what the config file lists; `--prunenames`, `--prunepaths` and
`--prunefs` replace those lists instead, and either form takes a space-separated list. After
anything that *added*, a replacing option is refused the way plocate refuses it, and `-n`
twice is not:

```console
$ gvnix updatedb -n .git --prunenames .svn -U proj -o proj.db  # a replacing option after an adding one: refused
updatedb: --prunenames would override earlier command-line argument
$ gvnix updatedb -n .git -n .svn -U proj -o proj.db    # two -n: both pruned, as plocate takes them
```

`-e` entries are matched as absolute directories; the directory itself was already printed by
its parent, so pruning `build` takes `build/prod` and everything under it and leaves the line
for `build` standing:

```console
$ gvnix updatedb -U proj -o p3.db -v -e /tmp/ug/proj/build  # -e prunes one absolute directory
/tmp/ug/proj/.git
/tmp/ug/proj/README.md
/tmp/ug/proj/src
/tmp/ug/proj/docs
/tmp/ug/proj/build
/tmp/ug/proj/big.bin
/tmp/ug/proj/.git/config
/tmp/ug/proj/docs/link
/tmp/ug/proj/docs/guide.md
/tmp/ug/proj/src/main.rs
/tmp/ug/proj/src/util.rs
```

…while `-n .git` takes a name wherever it appears, at any depth, and — this is plocate's
rule, not an oversight — leaves the pruned directory's own line:

```console
$ gvnix updatedb -U proj -o p2.db -v -n .git  # -n prunes a name at any depth
/tmp/ug/proj/.git
/tmp/ug/proj/README.md
…
```

The order of those lines is `readdir`'s order, on both sides of plocate's comparison: it is
the order the entries are read in, before the sort that only the database file goes through
(§3's `ORDER BY` is how to ask for another one).

`/etc/updatedb.conf` is read as plocate reads it, and nothing else is:

```
PRUNE_BIND_MOUNTS = "no"
PRUNENAMES = ".git .hg .svn .bzr"
PRUNEPATHS = "/tmp /var/spool /var/cache /snap /proc /sys"
PRUNEFS = "nfs smbfs cifs tmpfs devtmpfs fuse.portal overlay"
```

An unknown variable in it stops the run, naming the file and the line; a file that is not
there is not an error, and the built-in lists stand. `gvnix updatedb -D` and
`--debug-pruning` are refused — plocate dumps its own index statistics, which gvnix has no
database of:

```console
$ gvnix updatedb --debug-pruning -U proj  # refused: plocate dumps statistics gvnix has none
updatedb: option 'debug-pruning' is not supported by gvnix yet
Try 'updatedb --help' for more information.
```

## 2. Fields

`gvnix describe updatedb -U proj` shows them; they are the schema `gvnix.locate@1`, the rows
`gvnix locate` reads. All thirteen are there without any option asking for them.

| Field | Type | |
|---|---|---|
| `path` | path | the full path as stored (the `-U` root itself is not a row) |
| `name` | path | the last component of `path` |
| `depth` | u64 | 0 for the root's entries, +1 per directory below that |
| `kind` | text | `file`, `dir`, `symlink`, `fifo`, `socket`, `block`, `char`, `other` |
| `size` | u64 | bytes |
| `mode` | mode | the permission bits (`0664` prints as `436` in rows) |
| `uid`, `gid` | u64 | owner and group |
| `mtime`, `ctime` | time | nanoseconds since the epoch, in every structured format |
| `inode`, `nlink` | u64 | |
| `target` | path | a symlink's target, null for anything else |

## 3. Filter, sort, aggregate

A `--sql` fragment is a `WHERE`/`SELECT`/`ORDER BY` over those fields — no `FROM`, since a
fragment always reads the applet's own output:

```console
$ gvnix updatedb -U proj -o proj.db --sql "SELECT count(*)"  # how many paths were indexed
13
$ gvnix updatedb -U proj -o proj.db --sql "SELECT kind, count(*) AS n GROUP BY kind"  # one count per kind
dir     5
file    7
symlink 1
$ gvnix updatedb -U proj -o proj.db --sql "SELECT name, size WHERE kind = 'file' ORDER BY size DESC LIMIT 3"  # the three biggest files
app.o   2048
big.bin 512
util.rs 14
$ gvnix updatedb -U proj -o proj.db --sql @big --select name,size      # .gvnix/filters/big.sql
big.bin 512
app.o   2048
```

The database is still written in full: `--sql` chooses what you are *told*, not what is
stored (§2 of the card — the walk and the write are the run's effect; the rows are its
report). `WHERE target IS NOT NULL` is how you ask what the links point at:

```console
$ gvnix updatedb -U proj -o proj.db --emit jsonl --select name,target --sql "WHERE target IS NOT NULL"  # where the symlinks point
{"name":"link","target":"../src"}
```

## 4. Other formats

```console
$ gvnix updatedb -U proj -o proj.db --select name,size --emit tsv  # rows as TSV, with a header
name    size
.git    4096
README.md       9
src     4096
…
$ gvnix updatedb -U proj -o proj.db --select path,kind,size --emit jsonl  # rows as JSON lines
{"path":"/tmp/ug/proj/.git","kind":"dir","size":4096}
{"path":"/tmp/ug/proj/README.md","kind":"file","size":9}
…
$ gvnix updatedb -U proj -o proj.db --emit 'fmt:{kind:>6}  {path}'  # any template over the fields
   dir  /tmp/ug/proj/.git
  file  /tmp/ug/proj/README.md
   dir  /tmp/ug/proj/src
symlink  /tmp/ug/proj/docs/link
```

With `--emit` (or `--select`, or `--sql`) the `-v` lines are not printed: the rows are the
answer. Ask for `-v`'s own text by leaving all four alone, or reproduce it with
`--emit 'fmt:{path}'`.

## 5. Route in one pass

One walk, several destinations — the directories to a file, the rest to stdout, in the same
run that writes the database:

```console
$ gvnix updatedb -U proj -o proj.db --emit jsonl --select kind,name \
    --out_Dirs "kind = 'dir'" --port "Dirs=file:dirs.jsonl?format=jsonl"  # dirs to dirs.jsonl, the rest on stdout
{"kind":"file","name":"README.md"}
{"kind":"file","name":"big.bin"}
{"kind":"file","name":"config"}
{"kind":"file","name":"app.o"}
{"kind":"symlink","name":"link"}
{"kind":"file","name":"guide.md"}
{"kind":"file","name":"main.rs"}
{"kind":"file","name":"util.rs"}
$ cat dirs.jsonl
{"kind":"dir","name":".git"}
{"kind":"dir","name":"src"}
{"kind":"dir","name":"docs"}
{"kind":"dir","name":"build"}
{"kind":"dir","name":"prod"}
```

A route is written against what the run projects: with `--select name` alone, a predicate on
`kind` is refused as `unknown field 'kind' (fields: name)`.

## 6. In pipelines

```console
$ gvnix run 'updatedb -U proj -o pz.db --select name,size --emit jsonl | from jsonl --sql "WHERE size > 1000" --select name'  # filter the index in a pipeline
{"name":".git"}
{"name":"src"}
{"name":"docs"}
{"name":"build"}
{"name":"prod"}
{"name":"app.o"}
```

`updatedb` reads no port: like a shell pipeline with plocate's, what arrives on its standard
input is left alone.

## 7. This week's database, and the weeks before it

With no `-o` the database is this week's file in your own place, `0600`, and the run also
does the housekeeping a cron entry would otherwise do (§2 of the card):

```console
$ gvnix updatedb -U proj                # write this week's database in your own place
$ ls .gvnix/locate
2026-W01.sqlite
$ gvnix updatedb -U proj --keep 2 --plain 0  # keep two weeks, all of them compressed
$ ls .gvnix/locate
2026-W01.sqlite.zst
```

The file is `0600` and named for the ISO week it belongs to; `-U proj` twice in one week
replaces that week's database, which is the whole point of running it weekly.

Four weeks are kept by default and the newest two stay plain; `--keep N` and `--plain N`
change that, and `--plain 0` — above — leaves nothing uncompressed, so the week's file went
to zstd on the same run that wrote it. Both options are refused with an explicit `-o`, since
a named file is not a week list:

```console
$ gvnix updatedb -U proj --keep 2 -o p5.db  # refused: --keep has nothing to trim with -o
updatedb: --keep has nothing to trim with an explicit -o
```

Nothing is scheduled: run `gvnix updatedb` weekly from whatever you already run weekly.
`gvnix locate` reads the compressed weeks itself.

## 8. Look before running

```console
$ gvnix actions updatedb -U proj  # every read, write and delete the run would do
{
  "actions": [
    { "class": "Read", "name": "updatedb.read", "resources": [{"path": "proj"}] },
    { "class": "Read", "name": "updatedb.read_conf", "resources": [{"path": "/etc/updatedb.conf"}] },
    { "class": "Read", "name": "updatedb.read_proc", "resources": [{"path": "/proc/mounts"}] },
    { "attrs": {"weekly": true}, "class": "Write", "name": "updatedb.write",
      "resources": [{"path": "/var/lib/gvnix/locate"}, {"path": "$GVNIX_HOME/locate"}] },
    { "attrs": {"keep": 4, "plain": 2}, "class": "Delete", "name": "updatedb.prune",
      "resources": [{"path": "/var/lib/gvnix/locate"}, {"path": "$GVNIX_HOME/locate"}] }
  ],
  "applet": "updatedb"
}
$ gvnix updatedb -U proj -o proj.db --dry-run --stats  # the plan and the estimate, nothing written
stage 1: updatedb -U proj -o proj.db --dry-run --stats
  runs: in process
  input: bytes
  output: rows gvnix.locate {path, name, depth, kind, size, mode, uid, gid, mtime, ctime, inode, nlink, target}
  lowering: opaque
actions:
  updatedb.read (Read) proj
  updatedb.read_conf (Read) /etc/updatedb.conf
  updatedb.read_proc (Read) /proc/mounts
  updatedb.write (Write) proj.db
authorization: allowed
estimate: reads 2 file(s), 583 bytes (directories and standard input not counted)
```

The weekly write names both places, root's `/var/lib/gvnix/locate` and your own
`$GVNIX_HOME/locate`, because which one it is depends on who runs it; the `Delete` is the week
list that goes with it, and it is absent under `-o` (§7). With a policy that denies the write
the run stops before anything is read, at 126.

## 9. What is not plocate's

`-l` and `-b` are accepted and do nothing, the default output is a gvnix database and not
`/var/lib/plocate/plocate.db`, and the file that comes out is `gvnix.locate@1` rather than
plocate's own format. `applets/updatedb/NOTES.md` keeps the list; the card's §7 is why.
