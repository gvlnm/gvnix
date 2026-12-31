# 13. Ports: send any command's rows to a file, S3, MQTT, NATS or Telegram, without glue scripts

> gvnix 0.1.0 · [all guides](README.md) · real runs against local test servers: NATS 2.11 with
> JetStream, Eclipse Mosquitto 2, and RustFS (an S3-compatible store), on the
> [demo tree](README.md#follow-along)

Getting a command's output somewhere else usually means glue: redirect to a file, then
`aws s3 cp`, `mosquitto_pub -l`, a small Python script with a NATS client. Every gvnix command
has **ports**: `--port out=URI` sends its rows to that URI instead of standard output, and
`--port in=URI` reads its input from one. The same flag on `df`, `find`, `ps`, `grep` or `retry`.

| URI | Where |
|---|---|
| `file:path` or a bare `path` | a file (`?append=true` to add to it) |
| `fd:3` | an inherited descriptor (`3>out.txt` in the shell) |
| `null:`, `stdout:`, `stderr:` | discard, or the process's own streams |
| `s3://bucket/key?endpoint=URL&cred=NAME` | an S3 object, written or read |
| `mqtt://host/topic`, `mqtts://…` | MQTT messages, one per row (out only) |
| `nats://host/subject` | NATS messages, out and in; `js=true` JetStream, `kv=BUCKET` key-value |
| `telegram://chat?cred=NAME` | messages from your bot to people and groups (out only) |
| `@scheme/name` | a saved profile (section 6) |

Common parameters: `?format=jsonl` (any `--emit` format), `?append=true`,
`?on_error=fail|drop|port:Y`. A topic or subject may contain `{field}`: one message per row, to a
subject built from the row (`alarms.{host}.disk`).

## 1. Files and descriptors

```
$ gvnix seq 5 --out_Big='n > 3' --port 'Big=null:'
1
2
3
```

`--out_NAME='condition'` sends matching rows to the port `NAME`; the rest go on to `out` (standard
output unless you name it). `fd:3` writes to a descriptor the shell opened, so one command can
fill several files: `gvnix ls -R --out_Big='size > 1M' --port Big=fd:3 3>big.txt > rest.txt`.
Routing has its own guide: [14](14-triage.md).

## 2. S3: write an object, read it back

A credential named `s3` (fields `access_key_id`, `secret_access_key`), here as a file
([guide 15](15-secrets.md) has the environment form for containers):

```
$ mkdir -p ~/.gvnix/creds && chmod 700 ~/.gvnix/creds
$ printf 'access_key_id: demoaccess\nsecret_access_key: demosecret123\nhosts: [localhost]\n' > ~/.gvnix/creds/s3.yml
$ chmod 600 ~/.gvnix/creds/s3.yml
$ gvnix secret check s3
s3: fields access_key_id, secret_access_key
```

Every file's disk usage, as JSON lines, straight into an object; then read back and queried:

```
$ gvnix du -a project --emit jsonl --select path,size \
    --port 'out=s3://demo-bucket/du.jsonl?endpoint=http://localhost:9000&cred=s3'; echo "exit $?"
exit 0

$ gvnix from jsonl --port 'in=s3://demo-bucket/du.jsonl?endpoint=http://localhost:9000&cred=s3' --sql "ORDER BY size DESC LIMIT 3"
{"path":"project","size":33554432}
{"path":"project/target","size":25460736}
{"path":"project/target/debug","size":25456640}
```

Only the big ones to S3, as CSV, the rest on the terminal, in one walk:

```
$ gvnix find project -type f --sql "WHERE size > 1M" --select path,size \
    --out_Big='size > 5M' --port 'Big=s3://demo-bucket/big.csv?endpoint=http://localhost:9000&cred=s3&format=csv'
project/assets/demo.gif	1331200
project/target/debug/demo	2457600
project/target/debug/deps/libdemo_part4.rlib	1843200
project/target/debug/deps/libdemo_part3.rlib	3174400
project/backups/db-2026-12-15.dump.gz	5242880

$ gvnix from csv --port 'in=s3://demo-bucket/big.csv?endpoint=http://localhost:9000&cred=s3'
path,size
project/target/debug/deps/libdemo_part2.rlib,7372800
project/target/debug/deps/libdemo_part1.rlib,9728000
project/backups/db-2026-12-01.dump,2147483648
```

AWS, MinIO, Ceph, Garage, RustFS: any S3-compatible store. `endpoint=` is left out for AWS
(`region=` then matters); other stores use path-style addressing by default. Large outputs are
uploaded in parts as they are produced, not held in memory.

## 3. MQTT: an alarm per host, to a broker

```
$ gvnix df --sql "SELECT hostname() AS host, target, use_pct WHERE use_pct > 10" \
    --port 'out=mqtt://localhost/alarms/{host}/disk?format=jsonl' /
$ gvnix seq 3 --port 'out=mqtt://localhost/alarms/demo/count?qos=1'
```

What a subscriber (`mosquitto_sub -t 'alarms/#' -v`) received:

```
alarms/demo/disk {"host":"demo","target":"/","use_pct":53}
alarms/demo/count 1
alarms/demo/count 2
```

A topic with `{field}`s gets one JSON message per row; one without gets the command's text, one
message per line. `qos=0|1`, `retain=true` (the broker keeps the last message per topic), and a
`will=` the broker publishes if the connection dies ([guide 18](18-health-checks-on-alpine.md)
uses that for health). In production: `mqtts://` (TLS) and `cred=NAME` (fields `username`,
`password`).

## 4. NATS: publish, store, keep the latest, subscribe

```sh
# core publish: delivered to whoever is subscribed now
gvnix ls -l project/src --sql "WHERE kind = 'file'" --port 'out=nats://localhost/files.src'

# JetStream: stored by a stream and acknowledged; a resend after a reconnect is stored once
gvnix df --sql "SELECT hostname() AS host, * WHERE use_pct > 90" --port 'out=nats://nats.lan/alarms.{host}.disk?js=true&cred=nats'

# key-value: the latest value per key; heartbeat=30 rewrites it, so a dead writer's key expires
gvnix retry --every 10s --sql "SELECT hostname() AS host, *" \
  --port 'out=nats://nats.lan/{host}.web?kv=health&heartbeat=30&cred=nats' 'curl -fsS http://localhost:8080/health'

# subscribe: the first stage reads messages instead of stdin (here: stop after 100)
gvnix from jsonl --port 'in=nats://nats.lan/alarms.>?max=100&cred=nats' --select host,target,use_pct
```

When something is wrong, it says so before you wonder where the messages went:

```
$ gvnix seq 3 --port 'out=nats://localhost/no.such?js=true'; echo "exit $?"
seq: --port out: write error: nats://localhost: no JetStream stream stores 'no.such'
exit 1
```

A complete, tested setup (NATS with a password, a stream, a key-value bucket, a watcher and a
subscriber that sorts alarms into files) is in [guide 18](18-health-checks-on-alpine.md).

## 5. Telegram: a message to the people on duty

Once: write to @BotFather in Telegram, send `/newbot`, and keep the token it gives you as a secret. Then write
something to your new bot, or add it to a group and write `/start@YOUR_BOT` there, and ask for the numbers:

```sh
gvnix secret set ops-bot token          # encrypted (guide 15, section 8), or creds/ops-bot.yml
gvnix ports chats ops-bot               # -1001234567890   supergroup   Operations
```

From then on any command can write to that chat:

```sh
# only when a disk is over 90 %: no rows, no message
gvnix df --sql "SELECT hostname() AS host, target, use_pct WHERE use_pct > 90" \
  --port 'out=telegram://-1001234567890?cred=ops-bot&format=fmt:{host}: {target} is {use_pct}% full'

# a service: one message when it fails and one when it is back
gvnix retry --every 30s --sql "SELECT hostname() AS host, state" \
  --port 'out=telegram://-1001234567890?cred=ops-bot&format=fmt:web shop on {host}: {state}' \
  'curl -fsS http://localhost:8080/health'
```

- All rows of one run are one message. After 10 messages in a run (`max=`) the last one says how many lines were
  left out, so a bad night is not a thousand messages. `silent=true` sends without a sound.
- Several chats: `telegram://-1001234567890,55501234`, or a list in a profile (`gvnix ports new telegram/ops`).
  `gvnix ports test telegram/ops` checks the token and sends nothing.
- Telegram can read what you send. Send "disk 93% on db1", not log lines with customer data.
- Do not make it the only alarm of a critical system: without internet no message arrives, and a computer that is
  off sends none. Something elsewhere should notice silence (section 4, `heartbeat`).

## 6. Profiles: keep the settings in a file

```
$ gvnix ports new s3/backup
wrote /home/you/.gvnix/ports/s3/backup.yml (mode 0600); use it as --port NAME=@s3/backup
```

Edited to:

```yaml
# ~/.gvnix/ports/s3/backup.yml
kind: s3
version: 1
bucket: demo-bucket
key: reports/today.jsonl
endpoint: http://localhost:9000
credential: "@cred:s3"
options: { format: jsonl }
```

```
$ gvnix ports check
ok   s3/backup
1 profile(s), 0 problem(s)

$ gvnix ports show s3/backup
# /home/you/.gvnix/ports/s3/backup.yml
kind: s3
…
# resolves to: s3://demo-bucket/reports/today.jsonl?format=jsonl

$ gvnix df --select target,use_pct --port 'out=@s3/backup?key=reports/df-2026-12-21.jsonl' /; echo "exit $?"
exit 0
```

Profiles are looked up in `./.gvnix`, `~/.gvnix`, then `/etc/gvnix`; `<name>.<profile>.yml`
overlays are chosen with `--profile prod` or `GVNIX_PROFILE`. A typo in a profile
(`endpoitn:`) is an error, not a silently ignored key. Secrets are never in the profile itself: it
names a credential.

## 7. Cheat sheet

| You want | Command |
|---|---|
| rows to a file as JSON | `gvnix COMMAND --port 'out=file:rows.jsonl?format=jsonl'` |
| matching rows to a second file | `--out_X='cond' --port X=x.txt` |
| an S3 object | `--port 'out=s3://BUCKET/KEY?endpoint=URL&cred=NAME'` |
| read S3 back | `gvnix from jsonl --port 'in=s3://…'` |
| an MQTT message per row | `--port 'out=mqtts://broker/topic/{field}?cred=NAME'` |
| NATS, stored | `--port 'out=nats://host/subject?js=true&cred=NAME'` |
| subscribe | `gvnix from jsonl --port 'in=nats://host/subject.>?max=N'` |
| save settings | `gvnix ports new s3/NAME`, then `--port out=@s3/NAME` |

## What it does not do (yet)

The network ports are **previews** in 0.1; their URIs and profile keys may still change.

- TLS (`https://`, `mqtts://`, NATS TLS) on Linux only.
- S3: one object per port (no prefixes or listings), no anonymous reads, a fixed 8 MiB part size.
- MQTT: publish only, MQTT 3.1.1, QoS 0 or 1.
- NATS: user/password or token (no NKEY or JWT `.creds`), no cluster failover, no request-reply.
- Telegram: sending only.
- `gvnix ports test` does not reach S3, MQTT or NATS yet.
- A profile with `options: { format: … }` is for writing; to read the same object, give the
  `in=` port as a URI.
- Error records (`--err_X`) cannot go to MQTT, NATS or Telegram.
- Full list: [LIMITATIONS.md](../LIMITATIONS.md) §7.
