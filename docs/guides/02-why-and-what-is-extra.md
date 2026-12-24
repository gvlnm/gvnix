# 02. Why another coreutils, and what is extra

> gvnix 0.1.0 · [all guides](README.md)

There are good coreutils already: GNU's, BusyBox, uutils. gvnix is not trying to be a faster
`cat`. It starts from a different question: **the text these tools print is read by programs as
often as by people, so why do programs have to parse it?**

## The problem with text

A typical piece of operations glue:

```sh
df -P | awk 'NR > 1 && $5+0 > 90 {print $6}' | while read m; do
  curl -fsS -X POST -d "disk $m on $(hostname) is full" "$ALERT_URL"
done
```

It works until a mount point has a space in it, `df` wraps a long device name, a locale prints
`90,0`, the alert endpoint needs a token (now in `ps` output and shell history), or someone asks
"when did that start?". Each tool is fine; the seams between them are where things break.

The gvnix version:

```sh
gvnix df --sql "SELECT hostname() AS host, target, use_pct WHERE use_pct > 90" \
  --port 'out=mqtts://broker.example.net/alarms/{host}/disk?cred=mq'
```

Named, typed fields; a condition instead of a column number; one message per full disk to a topic
built from the row; the password named, not written. Same `df` underneath:
`gvnix df` alone prints exactly what GNU `df` prints.

## Only some mount points: `grep`, or a condition

Say only the disks under `/data` matter. These outputs are from a machine with a few small, nearly
full demo disks; one of them has a space in its name.

**Simple: names that start with `/data`.** With the usual tools:

```console
$ df -P | grep ' /data' | awk '$5+0 > 90 {print $6, $5}'
/database 97%
/data 94%
/data/backup-1 97%
/data/photos 96%
/data/old 95%
```

There is no `/data/old`. The disk is `/data/old scans`, and `awk` cut its name at the space. With
gvnix, `target` is the mount point, whatever is in it:

```console
$ gvnix df --sql "SELECT target, use_pct WHERE target LIKE '/data%' AND use_pct > 90"
/database	97
/data	94
/data/backup-1	97
/data/photos	96
/data/old scans	95
```

**More powerful: regular expressions.** Now `/data` and `/srv` with everything below them, but not
`/database`, and no backup or scratch disks, in upper or lower case. With the usual tools that is
one `grep` to keep, one to drop, and `awk` for the number:

```console
$ df -P | grep -E ' /(data|srv)(/|$)' | grep -Eiv 'backup|scratch' | awk '$5+0 > 90 {print $6, $5}'
/data 94%
/data/photos 96%
/srv/db 93%
/data/old 95%
```

Each `grep` looks at the whole line, so a device called `backup-vg` would drop its disk too.
`regexp_expr` looks at one field, and combines patterns with `and`, `or`, `not` and parentheses:

```console
$ gvnix df --sql "SELECT target, use_pct
    WHERE regexp_expr(target, '/^\/(data|srv)(\/|$)/ and not /backup|scratch/i')
      AND use_pct > 90"
/data	94
/data/photos	96
/srv/db	93
/data/old scans	95
```

Each pattern stands between slashes, so a slash inside one is written `\/`; the `i` after the last
one ignores case. For a single pattern, `target REGEXP '^/(data|srv)(/|$)'` is enough. The same
conditions work on any command's fields: `name` in `ls`, `path` in `find`, `line` in `cat`
([SQL.md](../SQL.md)).

## What is extra, and where it is explained

| Extra | What it gives you | Guide |
|---|---|---|
| `--sql`, `--select` | filter, sort, group, compute on any command's output | [04](04-ls.md), [05](05-find.md), [12](12-text-pipelines.md) |
| `--emit` | JSON lines, CSV, TSV, MessagePack, CBOR, BSON, or a text template | [01](01-introduction.md) |
| `--snapshot`, `--diff` | "what changed since Monday?" for files, hashes, processes, ports | [11](11-snapshots.md) |
| ports | send rows to files, S3, MQTT, NATS; read them back | [13](13-ports.md) |
| routing | one pass, rows sorted to destinations by conditions | [14](14-triage.md) |
| `@cred:NAME` | secrets named in commands, bound to hosts, never on the command line | [15](15-secrets.md) |
| policies and audit | what commands may do (paths, classes, network), one JSON line per decision | [16](16-policies.md), [17](17-curl-and-network-policy.md) |
| `retry` | waits and health watchers with thresholds, one row per state change | [18](18-health-checks-on-alpine.md) |
| one binary | a FROM-scratch image that is still debuggable | [19](19-gvnix-image-for-apps.md) |
| `explain`, `actions`, `--dry-run` | what a command will do, before it does it | [07](07-rm.md), [16](16-policies.md) |
| `gvnix serve` | read-only tasks as forms in a browser | [20](20-playground-and-team-snippets.md) |
| `--examples`, `help X --schema` | commented examples and field lists for every command | [01](01-introduction.md) |

None of it is on unless you use it. With no new option, scripts written for GNU tools keep
working: that is what the differential tests check.

## Why one binary

- **Containers.** The gvnix image is `FROM scratch` plus one 33 MB file: `ls`, `ps`, `ss`, `curl`,
  a shell and the rest, for amd64 and arm64. No libc, no package manager, nothing else to patch
  ([guide 19](19-gvnix-image-for-apps.md)). Or copy the binary into any image:
  `COPY --from=docker.io/gssmahadevan/gvnix:0.1.0 /usr/bin/gvnix /usr/local/bin/gvnix`.
- **One policy.** Because every command is gvnix, one policy file and one audit log cover all of
  them. In an image where gvnix is the only program besides your app, that policy is the
  container's whole command-line surface.
- **Pipelines in one process.** `gvnix run 'find … | sort | uniq -c'` passes rows between stages
  inside one process instead of re-parsing text at each `|` ([guide 12](12-text-pipelines.md)).

## How it is tested

Every command is checked against the tool it replaces before it is merged: differential tests that
run both on the same inputs and compare output, messages and exit codes byte for byte; fuzzing
(odd file names, invalid UTF-8, huge lines, FIFOs); golden files; benchmarks. Where it still
differs, the difference is written down in [LIMITATIONS.md](../LIMITATIONS.md), not hidden.
[COMPARISON.md](../COMPARISON.md) has measured sizes and start-up times against BusyBox, GNU and
uutils, and how to repeat the measurements.

## Who built it

gvnix was built by AI agents under one person's direction: Claude as the master agent
(architecture, the shared core, reviews), and Qwen3.8 and Qwen4-35B, open-weight models run
locally, as workers writing most commands against written contracts and test gates. The gates are
the point: a command is merged when the tests say it matches GNU, not when it looks right.
See [CREDITS.md](../../CREDITS.md).

## When not to use it (yet)

- You need a command or option it does not have yet (`awk`, `xargs`, `timeout`; see
  [LIMITATIONS.md](../LIMITATIONS.md) §2).
- You need the smallest possible image for an embedded device: BusyBox is far smaller.
- You need a platform other than Linux x86-64/arm64 (macOS is a preview).
- The network ports and `curl` are previews in 0.1; their URIs may still change.

GPL-3.0-or-later. Bug reports and "it differs from GNU here" reports are the most useful thing
you can send: https://github.com/gvlnm/gvnix/issues
