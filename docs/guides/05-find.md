# 05. `find`: GNU's expressions, plus SQL, rows and "what changed since"

> gvnix 0.1.0 · [all guides](README.md) · every output below is a real run on the
> [demo tree](README.md#follow-along)

`find` is the most powerful everyday command and the hardest to read back a month later:
`-printf '%s %p\n' | sort -rn | head`, `-exec stat`, `xargs du`. `gvnix find` keeps every GNU
expression and adds three things: a SQL question over the files it found, rows for scripts,
and snapshots, so "what changed since Monday" is one command.

## 1. The everyday way: GNU expressions

```
$ gvnix find project/src -name '*.rs'
project/src/lib.rs
project/src/net/tcp.rs
project/src/net/dns.rs
project/src/net/udp.rs
project/src/config.rs
project/src/cli/args.rs
project/src/main.rs

$ gvnix find project -type f -newermt '2026-12-18'
project/logs/app.log
project/target/debug/demo

$ gvnix find project/logs -type f -printf '%s %p\n'
307200 project/logs/old/app-2026-11.log
93548 project/logs/app.log

$ gvnix find project -name '*.rs' -exec gvnix wc -l {} +
  2 project/src/lib.rs
  3 project/src/net/tcp.rs
  …
 18 total
```

`-prune`, `-maxdepth`, `-xdev`, `-perm`, `-user`, `-regex`, `-delete`, `-exec … +`, `-print0` and
most `-printf` directives behave as in GNU findutils. Pruning is the one way to skip a directory
without reading it:

```sh
gvnix find project -path project/target -prune -o -type f -name '*.rs' -print
```

## 2. The biggest files, sorted, in one command

GNU's answer is `find -printf '%s %p\n' | sort -rn | head`. With SQL, the sort is part of the question:

```
$ gvnix find project -type f --sql "WHERE size > 1M ORDER BY size DESC" --select path,size
project/backups/db-2026-12-01.dump	2147483648
project/target/debug/deps/libdemo_part1.rlib	9728000
project/target/debug/deps/libdemo_part2.rlib	7372800
project/backups/db-2026-12-15.dump.gz	5242880
project/target/debug/deps/libdemo_part3.rlib	3174400
project/target/debug/demo	2457600
project/target/debug/deps/libdemo_part4.rlib	1843200
project/assets/demo.gif	1331200
```

Combine the two: GNU expressions choose **which** files are read, SQL decides **what to do with
them**. `-path … -prune` keeps `find` out of a directory; `--sql` cannot (it sees rows only after the
walk found them).

## 3. Which directory holds the space?

```
$ gvnix find project -type f --sql "SELECT dirname(path) AS dir, count(*) AS files, sum(size) AS bytes GROUP BY dirname(path) ORDER BY bytes DESC LIMIT 5"
project/backups	2	2152726528
project/target/debug/deps	6	22988800
project/target/debug	1	2457600
project/assets	1	1331200
project/assets/img	3	1027072
```

## 4. How old? Arithmetic on times

`now() - mtime` is a duration; dividing by `1d` gives days:

```
$ gvnix find project -type f --sql "SELECT path, round((now() - mtime) / 1d, 1) AS days_old WHERE mtime < now() - 14d ORDER BY mtime"
project/logs/old/app-2026-11.log	21.0
project/tmp/scratch.txt	21.0
project/backups/db-2026-12-01.dump	21.0
```

(Your numbers depend on today's date.) Other units: `30s`, `15m`, `12h`, `7d`.

## 5. Security checks: set-uid files

`octal(mode)` prints a mode as you would write it, and `has_mode` tests bits as `-perm` does
(`'/6000'`: set-uid or set-gid):

```
$ chmod 4755 project/target/debug/demo
$ gvnix find project -type f --sql "SELECT path, owner, octal(mode) AS mode WHERE has_mode(mode, '/6000')"
project/target/debug/demo	app	4755
```

On a real system, as root: `gvnix find / -xdev -type f --sql "SELECT path, owner, octal(mode)
AS mode WHERE has_mode(mode, '/6000')"` lists every set-uid and set-gid program. Section 7 turns
that into a daily check.

## 6. Rows for scripts, and one walk for several files

```
$ gvnix find project -type f -name '*.log' --emit jsonl --select path,size,mtime
{"path":"project/logs/old/app-2026-11.log","size":307200,"mtime":1796025600000000000}
{"path":"project/logs/app.log","size":93548,"mtime":1797701400000000000}
```

JSON lines keep their types, so `gvnix from jsonl` can go on computing with them later:

```
$ gvnix find project -type f --sql "WHERE size > 1M" --select path,size --emit jsonl > big.jsonl
$ gvnix from jsonl big.jsonl --sql "SELECT count(*) AS files, sum(size) AS bytes"
{"files":8,"bytes":2178633728}
```

(CSV comes back as text: `sum()` over a CSV column is refused. Keep JSON lines for data you will
compute with again.)

Big files to a JSON file, the rest to standard output, in the same walk:

```
$ gvnix find project -type f --out_Big='size > 1M' --port 'Big=big.jsonl?format=jsonl' --select path,size > small.txt
$ head -3 big.jsonl
{"path":"project/assets/demo.gif","size":1331200}
{"path":"project/target/debug/demo","size":2457600}
{"path":"project/target/debug/deps/libdemo_part4.rlib","size":1843200}
$ wc -l small.txt
17 small.txt
```

## 7. What changed since then? Snapshots

```
$ gvnix find project -type f --snapshot tree > /dev/null
$ echo hi > project/src/new.rs; rm project/tmp/scratch.txt; echo more >> project/logs/app.log
$ gvnix find project -type f --diff tree --diff-ignore atime,ctime,mtime
added	project/src/new.rs
changed	project/logs/app.log	size	93548	93553	5
removed	project/tmp/scratch.txt
```

The diff is rows too (`change`, `key`, `field`, `old`, `new`, `delta`), so SQL picks what you care about:

```
$ gvnix find project -type f --diff tree --diff-ignore atime,ctime,mtime --sql "WHERE change = 'added'" --select key
project/src/new.rs
```

### A daily set-uid check, as root

```sh
# once, after you checked the system: the baseline, in the system's place (/var/lib/gvnix)
sudo gvnix find / -xdev -type f -perm /6000 --snapshot s:suid

# every day (cron or a systemd timer): exit 1, and the rows, when one appears or changes
sudo gvnix find / -xdev -type f -perm /6000 --diff s:suid --fail-on-change

# the same, a file that GAINED set-uid or set-gid among all of /usr and /etc
sudo gvnix find /usr /etc -xdev --snapshot s:system
sudo gvnix find /usr /etc -xdev --diff s:system \
  --sql "WHERE field = 'mode' AND has_mode(new, '/6000') AND NOT has_mode(old, '/6000')"
```

A crontab line that mails only when something changed:

```cron
15 3 * * *  gvnix find / -xdev -type f -perm /6000 --diff s:suid --fail-on-change > /tmp/suid.diff || mail -s "set-uid change on $(hostname)" root < /tmp/suid.diff
```

Or send each change to your alerting as an event ([guide 13](13-ports.md)):

```sh
gvnix find / -xdev -type f -perm /6000 --diff s:suid --sql "SELECT hostname() AS host, *" \
  --port 'out=nats://nats.example.net/security.{host}.suid?cred=nats'
```

## 8. Cheat sheet

| You want | Command |
|---|---|
| GNU `find`, unchanged | `gvnix find . -name '*.rs' -newermt '2026-12-18'` |
| the 10 biggest files below | `gvnix find . -type f --sql "ORDER BY size DESC LIMIT 10" --select path,size` |
| space per directory | `gvnix find . -type f --sql "SELECT dirname(path), sum(size) GROUP BY dirname(path)"` |
| older than 90 days, as days | `gvnix find . -type f --sql "SELECT path, round((now() - mtime) / 1d) WHERE mtime < now() - 90d"` |
| set-uid programs | `gvnix find / -xdev -type f --sql "WHERE has_mode(mode, '/6000')" --select path,owner` |
| what changed since a snapshot | `gvnix find DIR --diff NAME --diff-ignore atime,ctime` |
| more | `gvnix find --examples`, `gvnix help find --schema` |

## What it does not do (yet)

- `--sql` filters after the walk; it does not stop `find` from reading a directory. Use `-prune`.
- Not yet: `-fstype`, `-context`, `-ok`/`-okdir` and the `-printf` directive `%Z`; the full list is in
  [LIMITATIONS.md](../LIMITATIONS.md) §2 and §9.
- A snapshot diff names only the key and the changed fields in 0.1 (not the whole old row).
