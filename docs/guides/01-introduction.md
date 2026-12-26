# 01. gvnix in five minutes

> gvnix 0.1.0 · [all guides](README.md) · every output below is a real run on the
> [demo tree](README.md#follow-along)

gvnix is one static binary that contains the commands you use every day: GNU coreutils
(`ls`, `cp`, `sort`, `du`, `df`, …), findutils (`find`, `locate`, `updatedb`), `grep`, `sed`,
procps (`ps`, `pgrep`, `pkill`, `free`, `vmstat`, …), iproute2 (`ip`, `ss`) and `curl`. 117
commands in 0.1, for Linux x86-64 and arm64, with a macOS preview.

Two promises:

1. **Without new options, each command behaves like the one it replaces**: same options, same
   output byte for byte, same messages and exit codes. Every command is tested against the real
   GNU, procps or iproute2 tool before it is released, and where it differs,
   [LIMITATIONS.md](../LIMITATIONS.md) says so.
2. **With a few shared options, every command gives typed rows**: filter and sort them with SQL,
   pick fields, write JSON lines or CSV, send them somewhere, compare them with last week's.

## The same `ls`

```
$ gvnix ls -l project
total 32
-rw-r--r-- 1 app app   42 Dec 15 10:00 Cargo.toml
drwxr-xr-x 3 app app 4096 Dec 15 10:00 assets
drwxr-xr-x 2 app app 4096 Dec 15 10:00 backups
drwxr-xr-x 3 app app 4096 Dec 15 10:00 logs
drwxr-xr-x 2 app app 4096 Dec 15 10:00 notes
drwxr-xr-x 4 app app 4096 Dec 15 10:00 src
drwxr-xr-x 3 app app 4096 Dec 15 10:00 target
drwxr-xr-x 2 app app 4096 Dec 15 10:00 tmp
```

## Plus a condition

`--sql` takes the part of a SQL query after `FROM`. When the result keeps the command's own
fields, the output is still the command's own format:

```
$ gvnix ls -l project --sql "WHERE kind = 'dir'"
total 28
drwxr-xr-x 3 app app 4096 Dec 15 10:00 assets
drwxr-xr-x 2 app app 4096 Dec 15 10:00 backups
…
```

## Plus a question `find` alone cannot answer

```
$ gvnix find project -type f --sql "WHERE size > 1M ORDER BY size DESC LIMIT 3" --select path,size
project/backups/db-2026-12-01.dump	2147483648
project/target/debug/deps/libdemo_part1.rlib	9728000
project/target/debug/deps/libdemo_part2.rlib	7372800

$ gvnix find project -type f --sql "SELECT ext(path) AS type, count(*) AS files, round(sum(size) * 1.0 / 1M, 1) AS mb GROUP BY type ORDER BY mb DESC LIMIT 4"
dump	1	2048.0
rlib	6	21.9
gz	1	5.0
	1	2.3
```

Space per file type, in one command. (The empty type is `demo`, a file without an extension.)
No `-printf`, `sort -k`, `awk '{s+=$1}'` or column counting.

## Rows for programs

```
$ gvnix du -s project/* --emit jsonl --select path,size | gvnix head -3
{"path":"project/Cargo.toml","size":4096}
{"path":"project/assets","size":2371584}
{"path":"project/backups","size":5246976}
```

`--emit jsonl | csv | tsv | msgpack | cbor | bson`, or a template: `--emit 'fmt:{path} {size|human}'`.
Fields are named and typed, so scripts stop parsing columns that move between versions.

## Every command explains itself

The fields a command has:

```
$ gvnix help ls --schema | gvnix head -6
coreutils.ls@1
  name             Path       Free      linux,macos,windows,other-unix entry name as listed
  path             Path       Free      linux,macos,windows,other-unix path relative to the operand
  dir              Path       Free      linux,macos,windows,other-unix directory being listed (group key for -R); empty for file operands
  kind             Str        Stat      linux,macos,windows,other-unix file/dir/symlink/fifo/socket/block/char/other  (absent with these arguments)
  size             U64        Stat      linux,macos,windows,other-unix size in bytes  (absent with these arguments)
```

Commented examples, the GNU way first:

```
$ gvnix ls --examples | gvnix head -6
Examples of ls (`ls --examples=WORD` shows the ones that match WORD):

As GNU `ls`
  gvnix ls                            # names, in columns on a terminal, one per line otherwise
  gvnix ls -la                        # long format, hidden entries too (-A: without . and ..)
  gvnix ls -lh /var/log               # sizes as 4.0K 1.5M  (--si: powers of 1000)
```

And what it would do, before doing it:

```
$ gvnix explain 'find project -name "*.log" -delete'
stage 1: find project -name '*.log' -delete
  runs: in process
  input: bytes
  output: rows gvnix.text {line, lineno}
  lowering: opaque
actions:
  find.read (Read) project
  find.delete (Delete) project
```

Those **actions** are what policies check ([guide 16](16-policies.md)) and what the audit log
records.

## Get it

```sh
# a binary: Linux x86-64 (also linux-arm64, macos-universal)
curl -LO https://github.com/gvlnm/gvnix/releases/download/v0.1.2/gvnix-0.1.2-linux-x86_64.tar.gz
tar xzf gvnix-0.1.2-linux-x86_64.tar.gz && ./gvnix-0.1.2-linux-x86_64/gvnix --list

# or the image (FROM scratch, amd64 and arm64)
docker run --rm docker.io/gssmahadevan/gvnix ls -l --sql "WHERE size > 0" /etc

# or click instead of type: the playground page
gvnix serve --open
```

It does not replace anything on your system unless you ask: run `gvnix ls`, or make
`gv-ls`-style links with `gvnix install-links --prefixed DIR`.

## Where next

- [02. Why another coreutils, and what is extra](02-why-and-what-is-extra.md)
- [03. What it changes for sysadmins, DevOps and developers](03-for-sysadmins-devops-developers.md)
- The command guides start with [04. `ls`](04-ls.md); the [index](README.md) lists them all.

## What it does not do (yet)

- 0.1 is a **preview**: 117 commands, not all of coreutils' options in every command
  ([LIMITATIONS.md](../LIMITATIONS.md) §2), no `awk`, `xargs` or `timeout` yet.
- Linux x86-64 and arm64; macOS is a preview of a subset; no Windows build (WSL works).
- Full list: [LIMITATIONS.md](../LIMITATIONS.md).
