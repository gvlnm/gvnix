# 10. `locate` and `updatedb`: an index of your own files, that answers SQL

> gvnix 0.1.0 · [all guides](README.md) · every output below is a real run on the
> [demo tree](README.md#follow-along)

`locate` is instant because it reads an index instead of the disk. The usual index is one
database for the whole system, built by root at night, and it knows only names. `gvnix updatedb`
builds an index of **your** directories, as you, whenever you like; and the index keeps each
file's kind, size, owner and times, so `gvnix locate` can answer "which files over 1 GB" without
touching the disk.

## 1. Build an index, search it

```
$ gvnix updatedb -U project -o project.db; echo "exit $?"
exit 0

$ gvnix locate -d project.db main.rs
/home/you/project/src/main.rs

$ gvnix locate -d project.db -b '*.png'
/home/you/project/assets/img/banner.png
/home/you/project/assets/img/icon.png
/home/you/project/assets/img/logo.png

$ gvnix locate -d project.db src net          # both words in the same path
/home/you/project/src/net
/home/you/project/src/net/dns.rs
/home/you/project/src/net/tcp.rs
/home/you/project/src/net/udp.rs

$ gvnix locate -d project.db -c rs
7
```

The options are plocate's: `-b` (the file name only), `-i` (ignore case), `-r`/`--regex`,
`-c` (count), `-l N` (limit), `-0`, `-e` (only paths that still exist):

```
$ gvnix rm project/tmp/scratch.txt
$ gvnix locate -d project.db scratch
/home/you/project/tmp/scratch.txt
$ gvnix locate -d project.db -e scratch; echo "exit $?"
exit 1
```

## 2. Your weekly index, without `-d`

With no `-o`, `updatedb` writes **this week's** database in your own place, mode `0600`, and
`locate` without `-d` reads the newest one:

```
$ gvnix updatedb -U project
$ gvnix ls -R .gvnix
.gvnix:
locate

.gvnix/locate:
2026-W52.sqlite

$ gvnix locate main.rs
/home/you/project/src/main.rs
```

Four weeks are kept, the older ones compressed (`--keep N`, `--plain N` change that). Nothing is
scheduled for you: add it to your crontab, for example every Monday at 07:00 for your home and
your projects:

```cron
0 7 * * 1  gvnix updatedb -U /home/you -n node_modules -n target -n .git
```

`-n NAME` leaves a directory name out at any depth (`node_modules`, `target`, `.git`); `-e PATH`
leaves one absolute path out. Leaving `target` out of the demo tree:

```
$ gvnix updatedb -U project -n target -o small.db
$ gvnix locate -d small.db -c ''; gvnix locate -d project.db -c ''
29
38
```

## 3. Questions a name index cannot answer

The pattern `''` matches everything; `--sql` does the rest, on the index alone:

```
$ gvnix locate -d project.db --sql "WHERE kind = 'file' AND size > 1M ORDER BY size DESC" --select path,size ''
/home/you/project/backups/db-2026-12-01.dump	2147483648
/home/you/project/target/debug/deps/libdemo_part1.rlib	9728000
/home/you/project/target/debug/deps/libdemo_part2.rlib	7372800
/home/you/project/backups/db-2026-12-15.dump.gz	5242880
/home/you/project/target/debug/deps/libdemo_part3.rlib	3174400
/home/you/project/target/debug/demo	2457600
/home/you/project/target/debug/deps/libdemo_part4.rlib	1843200
/home/you/project/assets/demo.gif	1331200

$ gvnix locate -d project.db --sql "SELECT ext(name) AS ext, count(*) AS n, sum(size) AS bytes WHERE kind = 'file' GROUP BY ext(name) ORDER BY bytes DESC LIMIT 4" ''
dump	1	2147483648
rlib	6	22988800
gz	1	5242880
	1	2457600

$ gvnix locate -d project.db --emit jsonl --select path,size,mtime log
{"path":"/home/you/project/logs","size":4096,"mtime":1797328800000000000}
{"path":"/home/you/project/assets/img/logo.png","size":148480,"mtime":1797328800000000000}
{"path":"/home/you/project/logs/app.log","size":93548,"mtime":1797701400000000000}
{"path":"/home/you/project/logs/old","size":4096,"mtime":1797328800000000000}
{"path":"/home/you/project/logs/old/app-2026-11.log","size":307200,"mtime":1796025600000000000}
```

(`log` matched `logo.png` too: a plain pattern is a substring. `-b '*.log'` is the exact form.)

On a home directory with a few million files this is the difference between a `find` that reads
the disk for minutes and an answer from the index in a second, with the caveat that the index is
as old as its last `updatedb`.

`updatedb` can answer while it builds, with the same SQL:

```
$ gvnix updatedb -U project -o project.db --sql "SELECT kind, count(*) AS n GROUP BY kind"
dir	13
file	25
```

## 4. What appeared or disappeared since last week

Two indexes can be compared with `gvnix snapshot diff`; a database file is given as a path
(`./week1.db`, or the weekly files in `~/.gvnix/locate/`):

```
$ gvnix updatedb -U project -o week1.db
$ … a week of work: a file added, one removed, a log written …
$ gvnix updatedb -U project -o week2.db
$ gvnix snapshot diff --diff-ignore ctime,mtime,inode ./week1.db ./week2.db
added	/home/you/project/logs/new.log
added	/home/you/project/src/extra.rs
removed	/home/you/project/notes/README.md

$ gvnix snapshot diff --diff-ignore ctime,mtime,inode --fail-on-change ./week1.db ./week2.db > /dev/null; echo "exit $?"
exit 1
```

With the weekly files: `gvnix snapshot diff ~/.gvnix/locate/2026-W51.sqlite
~/.gvnix/locate/2026-W52.sqlite` (the newest two weeks stay uncompressed by default).

## 5. Before you index a big tree

`--dry-run --stats` shows what `updatedb` would read and write, and runs nothing:

```
$ gvnix updatedb -U project -o project.db --dry-run --stats
stage 1: updatedb -U project -o project.db --dry-run --stats
  runs: in process
  input: bytes
  output: rows gvnix.locate {path, name, depth, kind, size, mode, uid, gid, mtime, ctime, inode, nlink, target}
  lowering: opaque
actions:
  updatedb.read (Read) project
  updatedb.read_conf (Read) /etc/updatedb.conf
  updatedb.read_proc (Read) /proc/mounts
  updatedb.write (Write) project.db
authorization: allowed
estimate: …
```

## 6. Cheat sheet

| You want | Command |
|---|---|
| index a directory | `gvnix updatedb -U DIR -o DIR.db`, or weekly: `gvnix updatedb -U DIR` |
| leave noise out | `-n node_modules -n target -n .git` |
| search | `gvnix locate NAME`, `gvnix locate -d DB -b '*.pdf'` |
| big files, from the index | `gvnix locate --sql "WHERE size > 1G" --select path,size ''` |
| what changed since last week | `gvnix snapshot diff --diff-ignore ctime,mtime,inode ./old.db ./new.db` |
| what kinds of files you have | `gvnix locate --sql "SELECT ext(name), count(*) GROUP BY ext(name)" ''` |
| more | `gvnix locate --examples`, `gvnix updatedb --examples` |

## What it does not do (yet)

- The system-wide database (root's index of the whole machine, readable by each user for what
  they may see) is not served yet: each user indexes their own trees.
- An index is as fresh as its last `updatedb`: a file made since is not found (`find` reads the disk).
- Full list: [LIMITATIONS.md](../LIMITATIONS.md).
