# 06. `du` and `df`: where the space went, what grew, and which disk is filling

> gvnix 0.1.0 · [all guides](README.md) · every output below is a real run on the
> [demo tree](README.md#follow-along)

"The disk is full" starts the same way every time: `df -h`, then `du -sh * | sort -h`, then
the same again in the biggest directory, and nobody remembers what it looked like last week.
`gvnix du` and `gvnix df` print GNU's output unchanged, sort and filter with SQL, remember
yesterday's numbers with snapshots, and can send "this disk is 90% full" to your alerting.

## 1. The everyday way: same as GNU

```
$ gvnix du -sh project/*
4.0K	project/Cargo.toml
2.3M	project/assets
5.1M	project/backups
400K	project/logs
8.0K	project/notes
40K	project/src
25M	project/target
8.0K	project/tmp

$ gvnix df -h /
Filesystem      Size  Used Avail Use% Mounted on
overlay         3.6T  1.8T  1.7T  53% /
```

### Disk usage is not file size

`du` counts the blocks a file uses; `ls` shows the bytes it holds. They differ for sparse files
(disk images, database files, some backups), and that difference has hidden many a full disk:

```
$ gvnix du -sh project/backups
5.1M	project/backups

$ gvnix du -sh --apparent-size project/backups
2.1G	project/backups

$ gvnix ls -lh project/backups
total 5.0M
-rw-r--r-- 1 app app 2.0G Nov 30 08:00 db-2026-12-01.dump
-rw-r--r-- 1 app app 5.0M Dec 15 10:00 db-2026-12-15.dump.gz
```

In rows, `du`'s `size` field is the disk usage in bytes (the apparent size with `--apparent-size`).

## 2. The biggest, sorted, readable: no `sort -h`

```
$ gvnix du -a project --sql "WHERE kind = 'file' ORDER BY size DESC LIMIT 5" --emit 'fmt:{size|human:>6}  {path}'
  9.3M  project/target/debug/deps/libdemo_part1.rlib
  7.1M  project/target/debug/deps/libdemo_part2.rlib
  5.0M  project/backups/db-2026-12-15.dump.gz
  3.1M  project/target/debug/deps/libdemo_part3.rlib
  2.4M  project/target/debug/demo
```

`-a` includes files; `kind = 'dir'` keeps only directories. The same for one level, as rows:

```
$ gvnix du -d 1 project --emit jsonl --select path,size
{"path":"project/notes","size":8192}
{"path":"project/src","size":40960}
{"path":"project/assets","size":2371584}
{"path":"project/logs","size":409600}
{"path":"project/target","size":25460736}
{"path":"project/tmp","size":8192}
{"path":"project/backups","size":5246976}
{"path":"project","size":33554432}
```

## 3. What grew since yesterday?

Take a snapshot of the directory sizes; later, `--diff` prints only what changed, with the
growth in `delta`:

```
$ gvnix du -s project/* --snapshot dirs > /dev/null
$ gvnix head -c 3M /dev/zero > project/logs/big.log       # something grows
$ gvnix du -s project/* --diff dirs --sql "WHERE field = 'size'" --select key,old,new,delta
project/logs	409600	3555328	3145728

$ gvnix du -s project/* --diff dirs --sql "WHERE field = 'size' AND delta > 1M" --emit 'fmt:{key} grew by {delta|human}'
project/logs grew by 3.0M
```

On a server: `gvnix du -s /var/log/* /var/lib/* --snapshot daily` from a nightly job, and
`--diff daily --sql "WHERE field = 'size' ORDER BY delta DESC LIMIT 5"` in the morning shows the
five directories that grew most. The snapshot is replaced with `--snapshot-force daily`.

## 4. `df`: filter, format, JSON

```
$ gvnix df --emit 'fmt:{target} is {use_pct}% full, {avail|human} free' /
/ is 53% full, 1.7T free

$ gvnix df --select target,size,avail,use_pct --emit jsonl /
{"target":"/","size":3936818806784,"avail":1780937764864,"use_pct":53}

$ gvnix df -i --select target,iuse_pct /
/	11
```

`use_pct` is GNU's `Use%` as a number, so `--sql "WHERE use_pct > 90"` keeps the almost-full ones
and prints them in `df`'s own table. More fields: `gvnix help df --schema` (`source`, `fstype`,
`size`, `used`, `avail`, `itotal`, `iused`, `iavail`, `iuse_pct`, `target`).

## 5. Alarms: a full disk becomes an event

With `hostname()` in the row, one command works on every machine:

```
$ gvnix df --sql "SELECT hostname() AS host, target, use_pct WHERE use_pct > 50" --emit jsonl /
{"host":"demo","target":"/","use_pct":53}
```

Send those rows to a broker instead of the terminal. Nothing is sent when no disk is over the line:

```sh
# MQTT (TLS, the credential "mq" from ~/.gvnix/creds/mq.yml; see guide 15)
gvnix df --sql "SELECT hostname() AS host, target, use_pct WHERE use_pct > 90" \
  --port 'out=mqtts://broker.example.net/alarms/{host}/disk?cred=mq'

# NATS JetStream: stored and acknowledged
gvnix df --sql "SELECT hostname() AS host, target, use_pct WHERE use_pct > 90" \
  --port 'out=nats://nats.example.net/alarms.{host}.disk?js=true&cred=nats'
```

### Every 5 minutes, with a systemd timer

`/etc/systemd/system/disk-alarm.service`:

```ini
[Unit]
Description=Send an alarm for file systems over 90% full

[Service]
Type=oneshot
User=gvnix-alarm
Environment=GVNIX_CRED_NATS__USERNAME=disk-alarm
EnvironmentFile=/etc/gvnix/disk-alarm.env
ExecStart=/usr/local/bin/gvnix df -l --sql "SELECT hostname() AS host, target, use_pct WHERE use_pct > 90" \
  --port "out=nats://nats.example.net/alarms.{host}.disk?js=true&cred=nats&ca=/etc/gvnix/nats-ca.pem"
```

`/etc/gvnix/disk-alarm.env` (mode 0600, root's) holds `GVNIX_CRED_NATS__PASSWORD=…`. Then
`/etc/systemd/system/disk-alarm.timer`:

```ini
[Timer]
OnBootSec=2min
OnUnitActiveSec=5min

[Install]
WantedBy=timers.target
```

`systemctl enable --now disk-alarm.timer`. `-l` keeps it to local file systems. The receiving
side, routing alarms by host or by mount, is in [guide 14](14-triage.md).

### Mounts that appeared or disappeared

```sh
gvnix df --snapshot mounts                                    # today
gvnix df --diff mounts --sql "WHERE change <> 'changed'"      # mounted or unmounted since
gvnix df --diff mounts --sql "WHERE field = 'use_pct' AND delta >= 10"   # 10 points fuller
```

## 6. Cheat sheet

| You want | Command |
|---|---|
| GNU, unchanged | `gvnix du -sh *`, `gvnix df -h` |
| the 10 biggest files, readable | `gvnix du -a --sql "WHERE kind = 'file' ORDER BY size DESC LIMIT 10" --emit 'fmt:{size\|human:>6}  {path}'` |
| sparse files (big but small on disk) | compare `du -sh` with `du -sh --apparent-size` |
| what grew | `gvnix du -s DIR/* --snapshot d` … `--diff d --sql "WHERE field = 'size'"` |
| almost-full disks | `gvnix df --sql "WHERE use_pct > 90"` |
| an alarm per host | `gvnix df --sql "SELECT hostname() AS host, * WHERE use_pct > 90" --port 'out=nats://…'` |
| more | `gvnix du --examples`, `gvnix df --examples` |

## What it does not do (yet)

- The network ports are previews in 0.1: MQTT publishes only (QoS 0 or 1); NATS supports
  user/password or a token, not NKEY or JWT credentials; TLS on Linux only.
- There is no built-in scheduler: use cron or a systemd timer as above, or `gvnix retry --every`
  for a check whose exit status is the health ([guide 18](18-health-checks-on-alpine.md)).
- Full list: [LIMITATIONS.md](../LIMITATIONS.md).
