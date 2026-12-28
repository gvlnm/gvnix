# 11. Snapshots: "what changed since Monday?" for files, sizes, hashes, processes and ports

> gvnix 0.1.0 · [all guides](README.md) · every output below is a real run on the
> [demo tree](README.md#follow-along)

Most incidents start with "something changed". A file that was replaced, a permission that
widened, a directory that grew, a process or a listening port that was not there yesterday.
The usual tools answer "what is there now", and the comparison with "then" is left to you:
`find > before.txt`, `diff`, and a column layout that changed in between.

Any gvnix command whose rows have a key can store them with `--snapshot NAME` and compare
later with `--diff NAME`. You get one row per added or removed key, and one per field that
changed.

| Command | Key | Typical question |
|---|---|---|
| `find`, `ls`, `stat`, `du` | path | files added, removed, resized, re-permissioned |
| `sha256sum`, `md5sum`, `cksum`, … | path | a file whose content changed |
| `df` | mount | mounted or unmounted, fuller |
| `ps` | pid + start time | processes started since |
| `ss`, `netstat` | address + port | a new listening port |
| `ip` | interface, address, route | network configuration changes |

## 1. Take one, change things, ask

```
$ gvnix find project -type f --snapshot monday > /dev/null
$ gvnix echo x > project/src/extra.rs; gvnix rm project/notes/README.md; gvnix chmod 600 project/Cargo.toml
$ echo '// changed' >> project/src/lib.rs
$ gvnix find project -type f --diff monday --diff-ignore atime,ctime,mtime
changed	project/Cargo.toml	mode	644	600
changed	project/src/lib.rs	size	22	33	11
added	project/src/extra.rs
removed	project/notes/README.md
```

The columns are `change`, `key`, `field`, `old`, `new`, `delta` (for numbers). `--diff-ignore`
leaves out fields that change all the time (access and change times).

The diff is rows, so everything else works on it:

```
$ gvnix find project -type f --diff monday --diff-ignore atime,ctime,mtime --emit jsonl
{"change":"changed","key":"project/Cargo.toml","field":"mode","old":"644","new":"600","delta":null}
{"change":"changed","key":"project/src/lib.rs","field":"size","old":"22","new":"33","delta":11}
{"change":"added","key":"project/src/extra.rs","field":null,"old":null,"new":null,"delta":null}
{"change":"removed","key":"project/notes/README.md","field":null,"old":null,"new":null,"delta":null}

$ gvnix find project -type f --diff monday --diff-ignore atime,ctime,mtime --sql "WHERE field = 'mode'" --select key,old,new
project/Cargo.toml	644	600
```

Name the row's own fields (`path`, `size`, … of `find`) to see them for added and removed rows too:

```sh
gvnix find project -type f --diff monday --sql "WHERE change = 'added'" --select path,size
gvnix ps -e --diff procs --sql "WHERE change <> 'changed'" --select change,pid,comm,args
gvnix du .venv --diff before-install \
  --sql "SELECT path, CASE change WHEN 'added' THEN size WHEN 'removed' THEN -size ELSE delta END AS grew
         WHERE change <> 'changed' OR field = 'size' ORDER BY grew DESC LIMIT 20"
```

The last one says what filled a Python environment, new packages included. In the page of
`gvnix serve` it is a ready question: *What changed?* → *What did pip install add?*

## 2. A check for cron and CI: `--fail-on-change`

```
$ gvnix find project -type f --diff monday --diff-ignore atime,ctime,mtime --fail-on-change > /dev/null; echo "exit $?"
exit 1
```

Exit 0 when nothing changed, 1 when something did, so a pipeline step or a cron line can act on it:

```cron
# every hour: a changed file under /etc mails root (only when something changed)
0 * * * *  gvnix find /etc -xdev --diff s:etc --diff-ignore atime,ctime --fail-on-change > /tmp/etc.diff || mail -s "/etc changed on $(hostname)" root < /tmp/etc.diff
```

## 3. Content, not just metadata: checksums

A file replaced by one of the same size and date shows up only in its hash:

```
$ gvnix sha256sum project/src/*.rs --snapshot src-sums > /dev/null
$ echo '// changed' >> project/src/lib.rs
$ gvnix sha256sum project/src/*.rs --diff src-sums
changed	project/src/lib.rs	hash	dac844c77f543831b56e25175248ce9458f053734b5a7a13445cacee969331cf	b05ce9ef65d4d6869fee23e1f919de9f4b290b59406fa7b9ea43708b9ff5a6ab
```

On a server, as root, the set-uid programs and their hashes make a small, strong check:

```sh
sudo gvnix find / -xdev -type f -perm /6000 -print0 | xargs -0 gvnix sha256sum --snapshot s:suid-sums
sudo gvnix find / -xdev -type f -perm /6000 -print0 | xargs -0 gvnix sha256sum --diff s:suid-sums --fail-on-change
```

## 4. Names, places, and never overwriting by accident

```
$ gvnix find project -type f --snapshot monday > /dev/null; echo "exit $?"
find: --snapshot monday: the snapshot exists: /home/you/.gvnix/snapshots/find/monday.sqlite, taken 2026-12-21 09:06:45.155651048 by 'find project -type f --snapshot monday'; --snapshot-force monday replaces it, or use another name
exit 1

$ gvnix find project -type f --snapshot-force monday > /dev/null; echo "exit $?"
exit 0
```

| Written as | Place | Who |
|---|---|---|
| `NAME` or `u:NAME` | `~/.gvnix/snapshots/APPLET/NAME.sqlite` | you |
| `s:NAME` | `/var/lib/gvnix/snapshots/APPLET/NAME.sqlite` | the system (root writes, everyone compares) |

Each command has its own names (`find --snapshot x` and `du --snapshot x` are two files). Under
`sudo`, "yours" is root's home, so a system baseline is written `s:NAME`.

```
$ gvnix snapshot list
u:find/friday	25 rows	2026-12-21 09:06:45.174917852	find project -type f --snapshot friday
u:find/monday	25 rows	2026-12-21 09:06:45.155651048	find project -type f --snapshot monday
u:sha256sum/src-sums	3 rows	2026-12-21 09:06:45.159861470	sha256sum project/src/config.rs project/src/lib.rs project/src/main.rs --snapshot src-sums

$ gvnix snapshot show find/monday | head -7
name: monday
place: user (/home/you/.gvnix/snapshots/find/monday.sqlite)
command: find project -type f --snapshot monday
schema: gvnix.find@1
key: path
created: 2026-12-21 09:06:45.155651048
rows: 25
```

Two stored snapshots compare with each other, and so do two `locate` databases ([guide 10](10-locate-updatedb.md)):

```
$ gvnix snapshot diff --diff-ignore atime,ctime,mtime find/a find/b
changed	project/Cargo.toml	mode	644	600
```

A snapshot is a plain SQLite file (`sqlite3 FILE 'SELECT * FROM rows'` reads it), compressed and
indexed, so `--diff` with a `--sql` filter on a stored field reads only the matching rows, even
for millions of files. `gvnix snapshot rm find/friday` deletes one.

## 5. Beyond files

```sh
gvnix ps -e --snapshot procs                                     # processes now
gvnix ps -e --diff procs --sql "WHERE change = 'added'"          # started since (guide 08)

sudo gvnix ss -tlnp --snapshot s:listeners                       # listening sockets
gvnix ss -tln --diff s:listeners --sql "WHERE change = 'added'"  # a port that started listening

gvnix df --snapshot mounts                                       # file systems
gvnix df --diff mounts --sql "WHERE field = 'use_pct' AND delta >= 10"   # 10 points fuller

gvnix du -s /var/log/* --snapshot logs                           # directory sizes
gvnix du -s /var/log/* --diff logs --sql "WHERE field = 'size' ORDER BY delta DESC LIMIT 5"
```

## 6. Changes as events

`hostname()` puts the machine's name in each row, and a port sends the rows to your alerting
instead of the terminal ([guide 13](13-ports.md)):

```sh
sudo gvnix find / -xdev -type f -perm /6000 --diff s:suid \
  --sql "SELECT hostname() AS host, change, key, field, old, new" \
  --port 'out=nats://nats.example.net/security.{host}.suid?js=true&cred=nats'
```

Nothing is sent when nothing changed. Run it from a timer on every host, and one subscriber sees
the whole fleet's changes.

## 7. Cheat sheet

| You want | Command |
|---|---|
| a baseline | `gvnix COMMAND … --snapshot NAME` (`s:NAME` for the system's) |
| what changed | `gvnix COMMAND … --diff NAME --diff-ignore atime,ctime` |
| only additions | `… --diff NAME --sql "WHERE change = 'added'"` |
| a check that fails | `… --diff NAME --fail-on-change` |
| replace the baseline | `… --snapshot-force NAME` |
| list, show, compare, delete | `gvnix snapshot list`, `show`, `diff OLD NEW`, `rm` |
| a snapshot's rows, queried | `gvnix snapshot rows APPLET/NAME --sql … --emit …` (`diff` takes them too) |

## What it does not do (yet)

- `mode` is a number in rows: `octal(mode)` writes it as `644`, `has_mode(mode, 'o+w')` tests bits.
- Snapshots are not signed yet: someone who can write `~/.gvnix` (or root, for `s:`) can change a
  baseline. Keep system baselines on a read-only copy if that matters.
- Full list: [LIMITATIONS.md](../LIMITATIONS.md) §11.
