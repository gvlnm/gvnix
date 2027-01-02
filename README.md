# gvnix

GNU-compatible command-line tools in one static binary, where every command also gives
**typed rows**: filter, sort and aggregate them with SQL (`--sql`), pick fields (`--select`),
write JSON lines or CSV (`--emit`), and send them to files, S3, MQTT, NATS or Telegram (`--port`),
under one policy and audit log.

**Rather click than type?** `gvnix serve --open` opens [the playground page](docs/PLAYGROUND.md) in your
browser: ready-made tasks (biggest files, full disks, memory per program), results as tables,
nothing changed on your computer.

![gvnix find --sql: space per file type, in MB](docs/demo/03-space-by-type.gif)

More short recordings: [gvnix in action](docs/DEMO.md). Step by step, with real outputs: [the guides](docs/guides/README.md).

```sh
gvnix ls -l                                   # GNU ls -l, byte for byte
gvnix ls -l --sql "WHERE size > 1M ORDER BY size DESC LIMIT 5"
gvnix ps --emit jsonl --select pid,comm,rss   # rows, not text to parse
gvnix df --sql "WHERE use_pct > 90"            # only the full file systems
gvnix ls --examples                           # commented examples of any command
```

Release 0.1 is a preview: 132 commands, each checked against the tool it replaces
(differential tests against the real GNU/procps/iproute2 tools, fuzzing, benchmarks).
Where it differs, [LIMITATIONS](docs/LIMITATIONS.md) says so.

## Try it

```sh
podman run --rm docker.io/gssmahadevan/gvnix                       # lists the commands
podman run --rm docker.io/gssmahadevan/gvnix ls -l --sql "WHERE size > 0" /etc
docker run --rm --user 1000 docker.io/gssmahadevan/gvnix ps --emit jsonl
```

Your own files, read-only (`:ro`: nothing in the container can change them). Linux:

```sh
docker run --rm --user "$(id -u):$(id -g)" -v /:/host:ro docker.io/gssmahadevan/gvnix du -d 1 -h /host/home
podman run --rm -v /:/host:ro docker.io/gssmahadevan/gvnix find /host/var/log -type f --sql "SELECT path, size ORDER BY size DESC LIMIT 5"
```

Windows, WSL and macOS lines are in [Try gvnix on your own files](docs/TRY.md). The image is
built for x86-64 and arm64 (Apple silicon); Docker and Podman pick the right one.

The image is `FROM scratch` plus gvnix: no libc, no package manager; `sh` is gvnix's own. Build from
source with Rust (`rust-toolchain.toml` pins the version):

```sh
cargo build --release -p gvnix-cli    # target/release/gvnix
./target/release/gvnix --list         # the commands; link one as its name to run it as `ls`, …
```

## Read more

- [Guides](docs/guides/README.md): ls, find, du, ps, snapshots, ports, policies, images, one topic each, with real outputs
- [gvnix in action](docs/DEMO.md): short recordings of real runs
- [The playground page](docs/PLAYGROUND.md): gvnix in your browser, no commands to learn
- [Without a terminal](docs/DESKTOP.md): an icon for Windows and macOS (a preview)
- [What every command can do](applets/USAGE.md): rows, `--sql`, `--select`, `--emit`, ports, snapshots and diffs, `explain`
- [Try gvnix on your own files](docs/TRY.md): read-only mounts on Linux, WSL, Windows and macOS
- [Known differences from the tools gvnix replaces](docs/LIMITATIONS.md)
- [How gvnix compares](docs/COMPARISON.md): sizes, start-up, containers
- [Outputs and ports](docs/OUTPUTS.md)
- [Architecture](docs/02-architecture.md), [the applet contract](docs/04-linkage-contract.md), [the gates](docs/05-gates.md), [testing](docs/06-testing.md)

## The commands

Each links to its page: GNU's options and text, its row fields, and examples.

### GNU coreutils

| Command | What it does | Version |
|---|---|---|
| [`arch`](applets/arch/USAGE.md) | Prints the machine hardware name | 0.1.1 |
| [`b2sum`](applets/b2sum/USAGE.md) | Computes and checks BLAKE2b digests | 0.1.0 |
| [`base32`](applets/base32/USAGE.md) | Encodes and decodes base32 | 0.1.0 |
| [`base64`](applets/base64/USAGE.md) | Encodes and decodes base64 | 0.1.0 |
| [`basename`](applets/basename/USAGE.md) | Strips the directory and an optional suffix from file names | 0.1.1 |
| [`basenc`](applets/basenc/USAGE.md) | Encodes and decodes in thirteen text encodings | 0.1.0 |
| [`cat`](applets/cat/USAGE.md) | Concatenates files | 0.1.1 |
| [`chgrp`](applets/chgrp/USAGE.md) | Changes the group of files | 0.1.0 |
| [`chmod`](applets/chmod/USAGE.md) | Changes file modes | 0.1.0 |
| [`chown`](applets/chown/USAGE.md) | Changes file owner and group | 0.1.0 |
| [`cksum`](applets/cksum/USAGE.md) | Prints and checks checksums | 0.1.0 |
| [`comm`](applets/comm/USAGE.md) | Compares two sorted inputs line by line | 0.1.2 |
| [`cp`](applets/cp/USAGE.md) | Copies files and trees | 0.1.6 |
| [`csplit`](applets/csplit/USAGE.md) | Cuts a file into pieces at line numbers and regular-expression matches | 0.1.2 |
| [`cut`](applets/cut/USAGE.md) | Removes sections from each line | 0.1.2 |
| [`date`](applets/date/USAGE.md) | Prints (and can describe) an instant | 0.1.1 |
| [`df`](applets/df/USAGE.md) | Reports the space and inode usage of file systems | 0.1.2 |
| [`dircolors`](applets/dircolors/USAGE.md) | Prints the shell commands that set `LS_COLORS` | 0.1.0 |
| [`dirname`](applets/dirname/USAGE.md) | Strips the last component from file names | 0.1.1 |
| [`du`](applets/du/USAGE.md) | Estimates file space usage | 0.1.4 |
| [`echo`](applets/echo/USAGE.md) | Prints its arguments | 0.1.0 |
| [`env`](applets/env/USAGE.md) | Prints the environment, or runs a command in a modified one | 0.1.1 |
| [`expand`](applets/expand/USAGE.md) | Turns tabs into spaces | 0.1.0 |
| [`expr`](applets/expr/USAGE.md) | Evaluates its expression | 0.1.1 |
| [`factor`](applets/factor/USAGE.md) | Prints the prime factors of its numbers | 0.1.0 |
| [`false`](applets/false/USAGE.md) | Does nothing and exits 1 | 0.1.0 |
| [`fmt`](applets/fmt/USAGE.md) | Reflows each paragraph to a width | 0.1.0 |
| [`fold`](applets/fold/USAGE.md) | Wraps lines to a width | 0.1.1 |
| [`groups`](applets/groups/USAGE.md) | Prints the group memberships of the current process, or of each USERNAME you name | 0.1.1 |
| [`head`](applets/head/USAGE.md) | Prints the first part of files | 0.1.2 |
| [`hostid`](applets/hostid/USAGE.md) | Prints the host's numeric identifier as eight lower-case hexadecimal digits | 0.1.0 |
| [`id`](applets/id/USAGE.md) | Prints user and group identity | 0.1.0 |
| [`install`](applets/install/USAGE.md) | Copies files and makes directories | 0.1.3 |
| [`join`](applets/join/USAGE.md) | Joins two sorted files on a common field | 0.1.1 |
| [`link`](applets/link/USAGE.md) | Makes a hard link | 0.1.0 |
| [`ln`](applets/ln/USAGE.md) | Makes links between files | 0.1.2 |
| [`logname`](applets/logname/USAGE.md) | Prints the user's *login* name | 0.1.0 |
| [`ls`](applets/ls/USAGE.md) | Lists directory contents | 0.3.0 |
| [`md5sum`](applets/md5sum/USAGE.md) | Computes and checks MD5 digests | 0.1.0 |
| [`mkdir`](applets/mkdir/USAGE.md) | Makes directories | 0.1.1 |
| [`mkfifo`](applets/mkfifo/USAGE.md) | Creates named pipes | 0.1.1 |
| [`mknod`](applets/mknod/USAGE.md) | Creates special files | 0.1.0 |
| [`mktemp`](applets/mktemp/USAGE.md) | Makes one temporary file or directory from a TEMPLATE and prints its name | 0.1.3 |
| [`mv`](applets/mv/USAGE.md) | Moves and renames files | 0.1.4 |
| [`nl`](applets/nl/USAGE.md) | Numbers lines exactly | 0.1.3 |
| [`nproc`](applets/nproc/USAGE.md) | Prints the number of processing units available to the current process | 0.1.0 |
| [`numfmt`](applets/numfmt/USAGE.md) | Converts numbers to human-readable form | 0.1.0 |
| [`od`](applets/od/USAGE.md) | Dumps files in octal, hexadecimal and other formats | 0.1.1 |
| [`paste`](applets/paste/USAGE.md) | Merges lines of files side by side | 0.1.0 |
| [`pathchk`](applets/pathchk/USAGE.md) | Checks file names | 0.1.0 |
| [`pr`](applets/pr/USAGE.md) | Paginates and columnates files | 0.1.0 |
| [`printenv`](applets/printenv/USAGE.md) | Prints environment variables | 0.1.0 |
| [`printf`](applets/printf/USAGE.md) | Formats its arguments | 0.1.0 |
| [`pwd`](applets/pwd/USAGE.md) | Prints the name of the current working directory | 0.1.0 |
| [`readlink`](applets/readlink/USAGE.md) | Prints the value stored in a symbolic link — or | 0.1.0 |
| [`realpath`](applets/realpath/USAGE.md) | Prints the resolved absolute file name of each operand | 0.1.1 |
| [`rm`](applets/rm/USAGE.md) | Removes files and directories | 0.1.5 |
| [`rmdir`](applets/rmdir/USAGE.md) | Removes empty directories | 0.1.2 |
| [`seq`](applets/seq/USAGE.md) | Prints a sequence of numbers | 0.1.4 |
| [`sha1sum`](applets/sha1sum/USAGE.md) | Computes and checks SHA-1 digests | 0.1.0 |
| [`sha224sum`](applets/sha224sum/USAGE.md) | Computes and checks SHA-224 digests | 0.1.0 |
| [`sha256sum`](applets/sha256sum/USAGE.md) | Computes and checks SHA-256 digests | 0.1.0 |
| [`sha384sum`](applets/sha384sum/USAGE.md) | Computes and checks SHA-384 digests | 0.1.0 |
| [`sha512sum`](applets/sha512sum/USAGE.md) | Computes and checks SHA-512 digests | 0.1.0 |
| [`shred`](applets/shred/USAGE.md) | Overwrites each FILE in place with random data | 0.1.0 |
| [`shuf`](applets/shuf/USAGE.md) | Writes a random permutation of its input lines | 0.1.1 |
| [`sleep`](applets/sleep/USAGE.md) | Waits for a given time | 0.1.0 |
| [`sort`](applets/sort/USAGE.md) | Sorts lines exactly | 0.1.11 |
| [`split`](applets/split/USAGE.md) | Cuts a file into pieces | 0.1.2 |
| [`stat`](applets/stat/USAGE.md) | Reports a file — or the file system a file lives on — | 0.1.2 |
| [`stty`](applets/stty/USAGE.md) | Prints and changes terminal line characteristics | 0.1.0 |
| [`sum`](applets/sum/USAGE.md) | Prints the BSD (16-bit, 1 KiB blocks) or System V | 0.1.0 |
| [`sync`](applets/sync/USAGE.md) | Flushes cached writes to storage | 0.1.0 |
| [`tac`](applets/tac/USAGE.md) | Writes each FILE to standard output, last record first | 0.1.1 |
| [`tail`](applets/tail/USAGE.md) | Prints the last part of files | 0.2.5 |
| [`tee`](applets/tee/USAGE.md) | Copies standard input to standard output and to files | 0.1.0 |
| [`test`](applets/test/USAGE.md) | Evaluates a POSIX `test` expression | 0.1.0 |
| [`touch`](applets/touch/USAGE.md) | Changes file timestamps | 0.1.3 |
| [`tr`](applets/tr/USAGE.md) | Translates, squeezes and deletes bytes of its standard input | 0.1.1 |
| [`true`](applets/true/USAGE.md) | Does nothing and exits 0 | 0.1.0 |
| [`truncate`](applets/truncate/USAGE.md) | Shrinks or extends each FILE to a size | 0.1.0 |
| [`tsort`](applets/tsort/USAGE.md) | Sorts names topologically from pairs, or reports a loop | 0.1.0 |
| [`tty`](applets/tty/USAGE.md) | Prints the name of the terminal its standard input is connected to | 0.1.1 |
| [`uname`](applets/uname/USAGE.md) | Prints system information | 0.1.3 |
| [`unexpand`](applets/unexpand/USAGE.md) | Turns blanks into tabs | 0.1.0 |
| [`uniq`](applets/uniq/USAGE.md) | Reports or omits **adjacent** repeated lines | 0.1.1 |
| [`unlink`](applets/unlink/USAGE.md) | Removes one file | 0.1.1 |
| [`wc`](applets/wc/USAGE.md) | Counts newlines, words, characters and bytes | 0.1.4 |
| [`whoami`](applets/whoami/USAGE.md) | Prints the name of the effective user | 0.1.0 |
| [`yes`](applets/yes/USAGE.md) | Prints one line over and over | 0.1.0 |

### GNU findutils

| Command | What it does | Version |
|---|---|---|
| [`find`](applets/find/USAGE.md) | Searches a directory tree | 0.2.7 |

### GNU grep

| Command | What it does | Version |
|---|---|---|
| [`grep`](applets/grep/USAGE.md) | Prints the lines of its operands | 0.1.5 |

### GNU sed

| Command | What it does | Version |
|---|---|---|
| [`sed`](applets/sed/USAGE.md) | Edits text streams | 0.1.2 |

### procps-ng

| Command | What it does | Version |
|---|---|---|
| [`free`](applets/free/USAGE.md) | Shows the amount of free and used memory in the system | 0.1.3 |
| [`kill`](applets/kill/USAGE.md) | Sends a signal to processes by pid | 0.1.2 |
| [`pgrep`](applets/pgrep/USAGE.md) | Lists processes by name and other attributes | 0.1.2 |
| [`pkill`](applets/pkill/USAGE.md) | Signals processes by name and other attributes | 0.1.1 |
| [`pmap`](applets/pmap/USAGE.md) | Reports a process's memory map | 0.1.0 |
| [`ps`](applets/ps/USAGE.md) | Reports a snapshot of the current processes | 0.1.8 |
| [`pwdx`](applets/pwdx/USAGE.md) | Prints the current working directory of each named process | 0.1.0 |
| [`sysctl`](applets/sysctl/USAGE.md) | Reads kernel parameters from `/proc/sys` | 0.1.1 |
| [`uptime`](applets/uptime/USAGE.md) | Tells how long the system has run, how many users, the load | 0.1.2 |
| [`vmstat`](applets/vmstat/USAGE.md) | Is procps-ng 4.0.4's `vmstat` — same options, same order, same bytes of output, same exit … | 0.1.0 |

### iproute2

| Command | What it does | Version |
|---|---|---|
| [`ip`](applets/ip/USAGE.md) | Shows interfaces, addresses, routes and neighbours (read-only) | 0.1.2 |
| [`ss`](applets/ss/USAGE.md) | Lists the sockets of the running kernel (read-only) | 0.1.3 |

### net-tools

| Command | What it does | Version |
|---|---|---|
| [`netstat`](applets/netstat/USAGE.md) | Prints network connections and socket tables | 0.1.4 |

### util-linux

| Command | What it does | Version |
|---|---|---|
| [`rev`](applets/rev/USAGE.md) | Reverses each line character by character, as util-linux `rev` 2.39 does | 0.1.0 |

### iputils

| Command | What it does | Version |
|---|---|---|
| [`ping`](applets/ping/USAGE.md) | Sends ICMP ECHO_REQUEST packets to a host | 0.1.4 |

### plocate / mlocate

| Command | What it does | Version |
|---|---|---|
| [`locate`](applets/locate/USAGE.md) | Finds paths in a database that `gvnix updatedb` wrote | 0.1.1 |
| [`updatedb`](applets/updatedb/USAGE.md) | Walks a tree and writes the database `gvnix locate` reads, option for option as plocate … | 0.1.2 |

### curl

| Command | What it does | Version |
|---|---|---|
| [`curl`](applets/curl/USAGE.md) | Transfers a URL over HTTP/1.1 or HTTPS | 0.1.2 |

### gvnix's own

| Command | What it does | Version |
|---|---|---|
| [`bunzip2`](applets/bunzip2/USAGE.md) | Unpacks `.bz2` files, each in its own place | 0.1.0 |
| [`bzcat`](applets/bzcat/USAGE.md) | Prints the contents of `.bz2` files | 0.1.0 |
| [`bzip2`](applets/bzip2/USAGE.md) | Packs files, each in its own place | 0.1.0 |
| [`from`](applets/from/USAGE.md) | Reads records in a structured format | 0.1.1 |
| [`gunzip`](applets/gunzip/USAGE.md) | Unpacks `.gz` files, each in its own place | 0.1.0 |
| [`gzip`](applets/gzip/USAGE.md) | Packs files, each in its own place | 0.1.0 |
| [`hostname`](applets/hostname/USAGE.md) | Prints the host name and its parts | 0.1.0 |
| [`pidof`](applets/pidof/USAGE.md) | Finds the process IDs of running programs | 0.1.1 |
| [`retry`](applets/retry/USAGE.md) | Runs a command again and again | 0.3.0 |
| [`tar`](applets/tar/USAGE.md) | Puts files and folders into one archive, lists what is in one, and unpacks it | 0.1.0 |
| [`to`](applets/to/USAGE.md) | Writes rows as a file or byte stream: JSON lines, CSV, msgpack, … | 0.1.0 |
| [`triage`](applets/triage/USAGE.md) | Passes rows through and routes them to ports by condition | 0.2.0 |
| [`unxz`](applets/unxz/USAGE.md) | Unpacks `.xz` and `.lzma` files, each in its own place | 0.1.0 |
| [`unzip`](applets/unzip/USAGE.md) | Lists, tests and unpacks zip archives | 0.1.0 |
| [`unzstd`](applets/unzstd/USAGE.md) | Unpacks `.zst` files | 0.1.0 |
| [`xz`](applets/xz/USAGE.md) | Packs files, each in its own place | 0.1.0 |
| [`xzcat`](applets/xzcat/USAGE.md) | Prints the contents of `.xz` and `.lzma` files | 0.1.0 |
| [`zcat`](applets/zcat/USAGE.md) | Prints what is in `.gz` files | 0.1.0 |
| [`zip`](applets/zip/USAGE.md) | Puts files and folders into a zip archive, or changes what is in one | 0.1.0 |
| [`zstd`](applets/zstd/USAGE.md) | Packs files: `report.txt` gives `report.txt.zst`, and both stay | 0.1.0 |
| [`zstdcat`](applets/zstdcat/USAGE.md) | Prints the contents of `.zst` files | 0.1.0 |

## Contributing

Each command lives in `applets/NAME/` and must pass its gates before it merges:
`cargo xtask gate NAME` runs them (build, lint, goldens recorded from the reference tool,
ported upstream tests, fuzzing, benchmarks, docs). The reference tools run in a container
(`localhost/gvnix-gnu-ref`). [CONTRIBUTING](CONTRIBUTING.md) has the steps, for a bug
report too; [ROADMAP](ROADMAP.md) what comes next; [CHANGELOG](CHANGELOG.md) what changed.

## Credits

Built by AI agents under the direction of GSS Mahadevan: **Claude** (Anthropic, Claude Code) as
the master agent (architecture, core, review and merge of every command, release), and
**Qwen3.8** and **Qwen4-35B** as worker agents (most of the commands, each under Claude's review
and the same gates). See [CREDITS](CREDITS.md).

## Licence

GPL-3.0-or-later ([COPYING](COPYING)). Code derived from GNU coreutils and other
projects is credited in the files concerned and in [THIRD-PARTY](THIRD-PARTY.md).
