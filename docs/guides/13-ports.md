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
| `file:path` or a bare `path` | a file (`?append=true` to add to it), written or read |
| `fd:3` | an inherited descriptor (`3>out.txt` in the shell) |
| `null:`, `stdout:`, `stderr:` | discard, or the process's own streams |
| `s3://bucket/key?endpoint=URL&cred=NAME` | an S3 object, written or read |
| `mqtt://host/topic`, `mqtts://…` | MQTT messages, one per row (out only) |
| `nats://host/subject` | NATS messages, out and in; `js=true` JetStream, `kv=BUCKET` key-value |
| `telegram://chat?cred=NAME` | messages from your bot to people and groups (out only) |
| `@scheme/name` | a saved profile (section 6) |

Common parameters: `?format=jsonl` (any `--emit` format), `?append=true`,
`?on_error=fail|drop|port:Y`, `?compress=…` ([packed files](#packed-files-and-objects)). A topic or subject may contain `{field}`: one message per row, to a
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
s3: fields access_key_id, secret_access_key (from the file)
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

### Packed files and objects

*From 0.1.9.* A file or object whose name ends in `.gz`, `.bz2`, `.xz` or `.zst` is packed on the way out, each port for itself:

```
gvnix from jsonl access.jsonl --out_Err='status >= 500' --port 'Err=file:errors.csv.gz?format=csv' --port 'out=file:rest.jsonl.zst'
```

On the way in, an object is unpacked when its first bytes say that it is packed, whatever its name:

```
gvnix from jsonl --port 'in=s3://demo-bucket/day1.jsonl.gz?endpoint=http://localhost:9000&cred=s3' --sql "SELECT status, count(*) AS n GROUP BY status"
```

- Nothing is stored in between, and memory stays small: the data is packed and unpacked as it flows.
- What is packed already is not packed again: `gvnix gzip -9 -c log --port out=file:log.gz` is packed once.
- Commands about the bytes themselves, such as `sha256sum`, `gunzip` and `split`, get a packed object as it is.
- A download that is cut short or damaged is an error, with status 1.
- `?compress=none` turns all this off; `?compress=gzip`, `bzip2`, `xz` or `zstd` asks for a format, whatever the name.
- With `?append=true` the new part follows the old one in the same file; `gunzip` and the others read both.

### Several inputs

*From 0.1.9.* `--port in=` can be given more than once: objects from different stores, and files, packed or not.

```
gvnix from jsonl --port 'in=s3://logs-a/day1.jsonl.gz?cred=aws' --port 'in=s3://logs-b/day1.jsonl.zst?cred=b&endpoint=https://s3.example' --port in=file:today.jsonl --sql "SELECT source, count(*) AS n WHERE status >= 500 GROUP BY source"
```

- **`*` stands for all that fit**: `in=s3://logs/2027/01/*.gz`, in the order of their names. It does not go into deeper folders; `**` does
  (`2027/**.gz`, S3 only). A `file:` name can have it as well, in quotes: `'in=file:logs/*.jsonl'`. When nothing fits, it is an error.
- Four are read, unpacked and decoded at the same time (`?parallel=N`, up to 64), and the rows keep the order of the inputs. All are opened
  first: when one is not there, nothing is written.
- **`?order=any` on one of them is much faster** when the order does not matter, as for counts and sums: no input waits for another.
  Four packed logs with 3.2 million records were counted in 0.23 s, and in 0.9 s in order.
- `source` is the input a row came from. It is there only when the query names it (and a field of that name in the data goes first).
- **The fields may differ.** They are put together by name, from the first 100 records of each input, or its own CSV header. A field that
  an input does not have is NULL in its rows; a note tells it when the query names that field. With more than 200 inputs, the first 200
  are looked at.
- **Only the fields a query reads have to agree.** An `id` that is a number here and a list there stops `SELECT *`, but not
  `SELECT time, level`. Whole numbers and fractions go together, and so do numbers and texts that are numbers.
- When an input fails, the command stops with status 1, and an S3 output is not written. With `?on_error=skip` on that input, the others
  are read and the output is written; the message names the input, and the status is still 1. Records from before the failure are in the result.
- Each input is one stream, plain or packed. A tar or zip archive is not: it has names and folders. One archive, as the only input,
  goes to the command that reads it: `gvnix tar -xO --port in=s3://… | gvnix from jsonl`, or
  `gvnix unzip -p - data.jsonl --port in=s3://… | gvnix from jsonl`. `unzip` stores the archive first, because a zip has its index at the end.
- **The fields can be declared in the port's profile**, for logs that say nothing about themselves. Each schema is a file
  `~/.gvnix/schemas/NAME.yml`, the same that `--schema @NAME` reads. One is `schema: "@weblog"`. For the versions of a log, a list; each
  input gets the first that fits it:

  ```yaml
  # ~/.gvnix/ports/s3/weblogs.yml
  kind: s3
  version: 1
  bucket: logs
  key: "2026/**.gz"
  credential: "@cred:aws"
  schemas:
    - { schema: "@weblog-v2", from: 2026-07-01 }     # the date in its name is this or later
    - { schema: "@weblog-v1", key: "2026/old/**" }   # its name
    - { schema: "@weblog-v1", has: [code] }          # fields in its first 100 records
  ```

  The versions are put together by name, so `SELECT time, COALESCE(status, code) AS status` reads all of them. What fits no entry is read
  by its first records; with `--schema-required` it is an error, before any row is written. `?schema=@NAME` on the command line goes
  before `--schema`, and that before the profile; `?schema=none` turns the profile's off. `gvnix ports check` reads the schema files too, and
  `gvnix explain` lists which schema is for what.
- **Different names for the same thing** are put right once, in the profile, with `select:`. Every query then sees one set of names:

  ```yaml
  select: '"@timestamp" AS time, LOWER(level) AS severity, *'
  ```

  It is the list of a `SELECT`, for each record of an input by itself, before the inputs are put together. `*` is every other field; one that the
  list makes itself is not there twice. A field that an input does not have is NULL, so `COALESCE(status, code) AS status, *` fits
  all versions; a note names a field that no input has. `source` can be used in it. An entry of `schemas:` can have a `select:` of its own, which goes before the one for all, and may
  then leave the schema out: `{ key: "nginx/**", select: "msg AS text, *" }`. On the command line: `?select=…` (write `&` as `%26`).
- **A log can say its fields itself**, on its first line. `gvnix … --emit jsonl+schema` writes it, and `from jsonl` and `--in jsonl` read it wherever it
  comes from: a file, a pipe or a port.

  ```json
  {"$gvnix_schema":{"fields":[{"name":"time","type":"time","unit":"ns"},{"name":"size","type":"u64"}]}}
  {"time":1767225600000000000,"size":42}
  ```

  So a time is still a time when it is read again. `--schema` and the schemas of a port go before it, and it is enough for `--schema-required`. Files with the same
  first line can be put after each other. Other programs take the line for a record, which is why it is written only when asked for.
- **Web addresses** are inputs too, alone or among others: `'in=https://h/logs/day1.jsonl.gz?day=1#cred=web&on_error=skip'`. What comes after
  `?` is the server's; **our settings come after `#`**, which is never sent. In a profile (`gvnix ports new http/NAME`) the address is
  `url:`, and `@http/NAME?order=any` takes settings as usual.
- A web login is a secret with `username` and `password`, or `token`. It goes over https only (http on this computer), and to that server
  only, also when it redirects. From https a redirect to http is refused. Messages, `source` and the audit log show `?…` in place of
  the query, as it may hold a key.
- A lost web connection is taken up again where it ended when the server says that the file is still the same (`ETag`, `Last-Modified`).
  Otherwise it is an error: never a file put together from two versions.
- Commands that read lines (`grep`, `wc`, `sort`) get the inputs as one text. Commands about the bytes of one input, such as
  `sha256sum`, take one.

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

Two files: who sends (the bot's token, a secret) and who receives (numbers, no secret).

| File | Holds |
|---|---|
| `~/.gvnix/creds/ops-bot.yml` | `token:` of the bot |
| `~/.gvnix/ports/telegram/ops.yml` | `chats:`, the people and groups; another file for another audience |

### Make the bot

In Telegram, open **@BotFather** (with the blue check mark), send `/newbot`, and give it a name and a username
that ends in `bot`. The answer has the token, like `123456789:AAE…`. Store it:

```sh
gvnix secret set ops-bot token      # asks for it and stores it encrypted (guide 15, section 8)
```

Without a TPM, write `token: "123456789:AAE…"` into `~/.gvnix/creds/ops-bot.yml` and `chmod 600` that file.
Who has the token can write as your bot. `/revoke` at @BotFather gives a new one and ends the old.

### Find the numbers of people and groups

A bot reaches only chats that know it, so the first step is always on their side:

| Who | What to do in Telegram | The number looks like |
|---|---|---|
| **a person** (user ID) | they open `https://t.me/YOUR_BOT`, press **Start** and write "hi" | `55501234` |
| **a group** (group ID) | group → Add members → your bot; then write `/start@YOUR_BOT` in the group | `-1001234567890`, or a short `-4567890` |
| **a channel** | channel → Administrators → add your bot, allowed to post; then post something | `-1001234567890` |
| a public group or channel | the same, but no number is needed: its `@name` will do | `@our_alarms` |

Within 24 hours, ask gvnix which chats wrote to the bot:

```
$ gvnix ports chats ops-bot
-1001234567890	supergroup	Operations
55501234	private	@ana
```

Copy the numbers as they are, with the minus sign. They belong into the profile:

```yaml
# ~/.gvnix/ports/telegram/ops.yml      (gvnix ports new telegram/ops writes a start)
kind: telegram
version: 1
chats:
  - 55501234            # Ana
  - -1001234567890      # the group Operations
credential: "@cred:ops-bot"
```

```sh
gvnix ports test telegram/ops                                    # is the token right? sends nothing
gvnix echo "hello from $(hostname)" --gvnix --port out=@telegram/ops   # a real message
```

**A topic of a group:** right-click the topic → Copy link. In `https://t.me/c/1234567890/5` the group is
`-1001234567890` (`-100` and the first number) and the topic is `5`: `thread: 5` in the profile. The link of a
message in a private group shows the group's number in the same way.

**When a number does not show up:**

- *Nobody wrote:* a bot sees only what came after it joined, and Telegram keeps it for 24 hours. Write again. In a group,
  bots normally see only commands, so write `/start@YOUR_BOT`, not "hi".
- *`Conflict: …`*: another program uses the same bot (a webhook, or one that also asks for its messages). Make a
  bot of its own for gvnix.
- *`Bad Request: chat not found`* when sending: a wrong number, or the person has not pressed Start.
- *`Forbidden: bot was blocked by the user`*, or *kicked from the group*: they removed it; add it again.
- *The group has another number now:* it grew into a supergroup. gvnix still delivers, and a note tells you the new one.

There are bots in Telegram that tell you your number. You do not need them, and they are not ours: do not add them to a
group with colleagues.

### Send

```sh
# only when a disk is over 90 %: no rows, no message
gvnix df --sql "SELECT hostname() AS host, target, use_pct WHERE use_pct > 90" \
  --port 'out=@telegram/ops?format=fmt:{host}: {target} is {use_pct}% full'

# a service: one message when it fails and one when it is back
gvnix retry --every 30s --sql "SELECT hostname() AS host, state" \
  --port 'out=@telegram/ops?format=fmt:web shop on {host}: {state}' \
  'curl -fsS http://localhost:8080/health'

# without a profile
gvnix uptime --port 'out=telegram://55501234,-1001234567890?cred=ops-bot'
```

- All rows of one run are one message. After 10 messages in a run (`max=`) the last one says how many lines were
  left out, so a bad night is not a thousand messages; a command that keeps running may send 10 more each hour.
  `silent=true` sends without a sound.
- gvnix only sends. What people write to the bot is not answered, and never runs anything.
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
- Several inputs: no NATS among them yet.
- Web addresses: reading only (GET); no `*`, no proxy, no headers of your own. For those, `gvnix curl … | gvnix from …`.
- S3: one object per out port, no anonymous reads, a fixed 8 MiB part size.
- MQTT: publish only, MQTT 3.1.1, QoS 0 or 1.
- NATS: user/password or token (no NKEY or JWT `.creds`), no cluster failover, no request-reply.
- Telegram: sending only.
- `gvnix ports test` does not reach S3, MQTT or NATS yet.
- A profile with `options: { format: … }` is for writing; to read the same object, give the
  `in=` port as a URI.
- Error records (`--err_X`) cannot go to MQTT, NATS or Telegram.
- Full list: [LIMITATIONS.md](../LIMITATIONS.md) §7.
