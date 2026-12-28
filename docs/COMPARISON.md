# gvnix compared with BusyBox, GNU and uutils

With Explorer, Finder, plocate, Everything, WizTree and the like: [COMPARISON-FILES.md](COMPARISON-FILES.md).

*Release 0.1, December 2026. Every number below names its version, and the measurements come
from one machine on 2026-12-07 (§6). Full, reproducible measurements of throughput are planned
for a later release.*

gvnix is one static binary with 99 Unix commands and a shell. The commands cover coreutils,
findutils, grep, sed, procps, iproute2/net-tools, plocate, ping and a minimal curl. It is
built for four situations that today's tool sets leave to separate tools:

1. **A minimal container has no `ps`, `ss`, `locate` or shell, and you need to look inside
   it** (§1).
2. **You want the output of `ls`, `ps`, `ss` or `find` as rows** to filter, sort, count or
   turn into JSON, without parsing text with `awk` and `jq` (§2).
3. **You need to say who may run what, beyond user and group, and see afterwards what was
   run** (§3).
4. **A shell loop (a health check, a start-up wait) shows up in `ps` as `sleep 5`**, with
   nothing saying what it waits for, and you want one process whose command line is the
   whole intent (§4).

If none of these is your problem, GNU or BusyBox is the better choice: older, smaller, and
known everywhere (§7).

## 1. GNU-compatible tools in a minimal container

**The situation.** Distroless and `FROM scratch` images have no tools at all. Alpine has
BusyBox's `ps`, `netstat`, `ip`, `pgrep` and `wget`, but no `ss`, `locate` or `curl`, and
BusyBox's options are a subset of GNU's, so scripts written on a GNU system can break.
Kubernetes has ephemeral debug containers (`kubectl debug`) for exactly this. Alpine's GNU
packages for the same commands (coreutils, findutils, grep, sed, procps, iproute2,
net-tools, iputils, plocate, bash) come to 14.6 MB with the libraries they load, and 19.1 MB
with curl (§6).

**What gvnix does.** `gvnix-distro` is a `FROM scratch` image: `/usr/bin/gvnix`, one link
per command, `/bin/sh` (gvnix's shell), CA certificates and the policy files of §3. It is
19.3 MB uncompressed. Or copy the one binary into any image and run `gvnix ps -ef`.

```console
$ podman run --rm --user 1000 gvnix-distro sh -c 'sleep 30 & ps -ef; id'
UID          PID    PPID  C STIME TTY          TIME CMD
app            1       0 33 14:23 ?        00:00:00 sh -c sleep 30 & ps -ef; id
app           10       1  0 14:23 ?        00:00:00 ps -ef
app           11       1  0 14:23 ?        00:00:00 sleep 30
uid=1000(app) gid=1000(app) groups=1000(app)
```

**Compatibility is measured, not claimed.** Each command runs the same arguments and input
under GNU and under gvnix. Stdout and the exit status must match byte for byte, and so must
stderr once the program name and temporary paths are replaced. The GNU side runs in a pinned
image (Ubuntu 24.04: coreutils 9.4, findutils 4.9.0, grep 3.11, sed 4.9, procps-ng 4.0.4,
iproute2 6.1.0, net-tools 2.10, plocate 1.1.19, iputils 20240117). In the latest CI runs,
55,138 of these cases are identical across the 99 commands.

A further 9,627 golden cases, written for each command, cover errors, edge cases and gvnix's
own features. Generated cases run on top for every command: empty input, no final newline,
a 64 MiB line, invalid UTF-8, NUL bytes, odd file names and FIFOs. An option gvnix does not
implement yet is refused with a message and exit 1, never silently ignored
([LIMITATIONS §2](LIMITATIONS.md)).

**The cost.** gvnix is 13 times BusyBox's size, counting the C library BusyBox needs, and
starts about 2.5 to 3 times slower (§6).

## 2. Rows when you want them, GNU text when you don't

**The situation.** Scripts parse text: `ss -tln | awk '{print $4}' | sed 's/.*://'`. The
parsing breaks on IPv6 addresses, on names with spaces, and when a column moves between
versions. Today's answers are separate tools:
- `jc` parses many commands' text output into JSON.
- osquery answers SQL over system tables, through its own tool or daemon.
- nushell and PowerShell are new shells with their own commands.
- A few GNU-world commands print JSON themselves (`ip -j`, `lsblk -J`).

**What gvnix does.** Without extra options a command prints GNU's text. With `--sql`,
`--select` or `--emit`, the same command hands over its rows, with typed fields (sizes are
numbers, times are times). Nothing parses text. (The `ss` line ran on a host with sshd, the
others inside `gvnix-distro`.)

```console
$ ss -tln --sql "WHERE local_port = 22" --select local_addr,local_port --emit jsonl
{"local_addr":"*","local_port":22}
{"local_addr":"::","local_port":22}

$ ps -eo pid,rss,comm --sql "ORDER BY rss DESC LIMIT 2" --emit jsonl
{"pid":11,"rss":10539008,"comm":"ps"}
{"pid":1,"rss":9637888,"comm":"sh"}

$ find /etc /usr/share -type f --sql "ORDER BY size DESC LIMIT 3" --select path,size
/etc/ssl/certs/ca-certificates.crt	167431
/usr/share/gvnix/examples/README.md	1385
/usr/share/gvnix/examples/restricted.policy.json	493

$ ls -l /usr/bin --sql "SELECT kind, count(*) AS n GROUP BY kind"
symlink	100
file	1
```

`gvnix describe ps` lists a command's fields. `--emit` writes `jsonl`, `csv`, `tsv`,
`msgpack`, `cbor`, `bson` or a template. A mistake is found before anything runs, and the
message points at it: `ls: --sql 'WHERE sise > 1K': column 7: unknown field 'sise' (fields:
name, path, dir, kind, size, …)`.
Commands chain in a pipeline and the rows flow between them
([applets/USAGE.md](../applets/USAGE.md) §1-§8).

**Many outputs in one pass.** Beside stdout and stderr every command has named outputs:
`--out_Err="level = 'ERROR'" --port Err=err.jsonl` sends the rows a condition holds for to
a port (a file, a descriptor, an MQTT or S3 profile), the rest go on, and error records are
routed by their fields (`--err_Perm="errno = 'EACCES'"`) instead of by matching stderr text.
The shell builds the same with `tee >(grep …)` branches, one process per output, each reading
everything: [OUTPUTS.md](OUTPUTS.md).

**Limits.** The SQL is a fragment of one statement (`WHERE`, `ORDER BY`, `LIMIT`, `GROUP
BY`, aggregates, functions) over one command's rows, not a database. On a path, `--sql`
filters a walk's results but does not prune the walk ([LIMITATIONS §5](LIMITATIONS.md)).

## 3. Policy and audit beyond user and group

**The situation.** Unix permissions answer "may this uid open this file?". They cannot say:
- "the app user in this container may not list processes or sockets";
- "nobody may connect to the cloud metadata address";
- "log every command with its arguments, passwords removed".

Today these are separate tools, each with a gap:
- `sudoers` covers only what runs through `sudo`.
- AppArmor and SELinux are per-program kernel profiles, and hard to write well.
- auditd records system calls, not what a command meant.
- OPA decides only where an application asks it to.

This matters more now that CI jobs and AI agents run commands for people.

**What gvnix does.**
- **Every command declares what it will do before it runs.**
- **Policy files refuse actions.** `/etc/gvnix/policies/*.policy.json` are owned by root and
  read on every run, whatever the user's own settings say. A rule names commands, actions,
  path globs, a class of action (`read`, `write`, `delete`, `exec`, `net`, `admin`) or
  network address classes, and may exempt uids. A policy file that is not root's, is
  writable by others, or has a typo stops every command rather than allow everything.
- **The audit log** gets one JSON line per check: time, uid, the command with secrets
  replaced by `***`, the actions, and the decision.
- **Credentials are passed by reference** (`curl -u @cred:svc`), never on the command line,
  where `ps` and shell history would see them.

With the restricted sample installed, as uid 1000 in `gvnix-distro`:

```console
$ ps -ef
ps: permission denied by policy /etc/gvnix/policies/restricted.policy.json: ps.read

$ cat /proc/1/environ
cat: permission denied by policy /etc/gvnix/policies/restricted.policy.json: cat.read on /proc/1/environ

$ cat < /proc/1/environ
error: failed to redirect to /proc/1/environ: permission denied by policy /etc/gvnix/policies/restricted.policy.json: sh.read on /proc/1/environ

$ curl -sS http://169.254.169.254/latest/meta-data/
curl: (7) connection refused by policy: http 169.254.169.254 (169.254.169.254:80, link-local): permission denied by policy /etc/gvnix/policies/restricted.policy.json: net.connect on http 169.254.169.254 (169.254.169.254:80, link-local)

$ rm -f /etc/os-release
rm: permission denied by policy /etc/gvnix/policies/restricted.policy.json: rm.delete on /etc/os-release

$ gvnix explain "rm -r /tmp/build"
stage 1: rm -r /tmp/build
  …
actions:
  rm.delete (Delete) /tmp/build

$ grep rm.delete /var/log/gvnix/audit-1000.jsonl
{"actions":[{"class":"Delete","name":"rm.delete","resources":[{"path":"/etc/os-release"}]}],"command":"rm -f /etc/os-release","decision":"deny","pid":10,"principal":"anonymous","reason":"permission denied by policy /etc/gvnix/policies/restricted.policy.json: rm.delete on /etc/os-release","ts_ms":1796653450492,"uid":1000}

$ curl -u bob:hunter2 https://example.com/
curl: (2) a password on the command line is refused: store it as a credential and use @cred:NAME (docs/13-curl.md §5); to allow it, add --allow-inline-secrets to this command, or `secrets: {allow_inline: true}` to ~/.gvnix/config.yml for every command
```

The shell's own redirection (`cat < /proc/1/environ`) is checked too: every path a command
or the shell opens goes through the same check.

The image ships an allow-all `default.policy.json` and a restricted sample in
`/usr/share/gvnix/examples/` ([examples/policies](examples/policies/README.md)). Rules and
the log format: [02-architecture §9.4a](02-architecture.md).

**What we promise, and only this.** A policy governs gvnix's own commands. It governs the
whole container only when (1) gvnix is the only executable in the image besides your
application, (2) nothing else can become executable (read-only root, writable mounts
`noexec`), (3) there is no interpreter (Python, Perl, Node.js, …), (4) your application
starts no program but gvnix, and (5) the policy files cannot be changed (non-root user or
read-only root). Then `docker exec` and `kubectl exec` can only start gvnix, and every
command is checked and logged.

Break any of these and gvnix governs gvnix alone: `kubectl exec pod -- /usr/bin/python3`
or a copied-in binary runs outside the policy and the log. Inside `gvnix sh`, external
programs are `exec` actions: `{"class": "exec"}` refuses them all. Details:
[02 §9.4a](02-architecture.md).

**Limits, plainly:**
- **It is not a kernel sandbox.** It cannot see what your application does itself, or what
  another program does. Next to other binaries, pair it with seccomp, AppArmor or Landlock.
- **The audit log is written by the user's own process**, so that user could edit their own
  log. A log the user cannot touch needs a separate daemon (later).
- **Secrets are plain-text files** (mode 0600) in 0.1; encryption comes later
  ([LIMITATIONS §8](LIMITATIONS.md)).
- **Off by default.** The default policy allows everything and no log is kept until one is
  configured.

## 4. One process with the whole intent

**The situation.** A health check in a container or a start-up script is a shell loop:

```sh
while :; do sleep 5; curl -s http://localhost/health; done
```

Most of the time it is sleeping, and that is what `ps` and `top` show: `sleep 5`, with
nothing saying what it waits for. `ps --forest` shows the shell above it only when the loop
was passed with `-c`; run as a script it is `sh health.sh`, from a login shell `-bash`. The
`curl` that matters exists for a few milliseconds every five seconds. An audit log, if there
is one, has a `sleep` line and a `curl` line with nothing linking them. Measured under
`gvnix sh` in 0.1 it looks the same, because the shell runs each simple command as its own
process.

**What gvnix does.** `retry` replaces the loop: one process, no shell and no `sleep`, and its
command line is the whole intent.

```console
$ gvnix retry --every 2s --fail-after 2 'curl -fsS http://127.0.0.1:9/health' &
$ ps -eo pid,ppid,args          # between attempts: nothing else runs
1593679 1593678 gvnix retry --every 2s --fail-after 2 curl -fsS http://127.0.0.1:9/health
```

During an attempt the command is its child (`gvnix run 'curl -fsS …'`). In the audit log
each attempt's line carries the `retry` process as its parent (`ppid`, api-0.134), so the
attempts are tied to the line that says why they ran:

```
{"command":"retry --every 2s --fail-after 2 curl -fsS http://127.0.0.1:9/health","pid":1593679,"ppid":1593678,…}
{"command":"curl -fsS http://127.0.0.1:9/health","pid":1593680,"ppid":1593679,…}
{"command":"curl -fsS http://127.0.0.1:9/health","pid":1594953,"ppid":1593679,…}
```

It also says what the loop could not: a line when the service turns unhealthy and one when it
recovers (`2026-12-08T03:41:55Z attempt 2: unhealthy (exit 7)`), rows for `--sql` and routes,
an exit status for a start-up wait (`gvnix retry --max-time 2m '…' && exec app`), and the
schedule before it runs (`--plan`). ([applets/retry/USAGE.md](../applets/retry/USAGE.md))

**Limits.** This covers loops that `retry` can express: a command on a schedule, until it
succeeds or for ever. An arbitrary script under `gvnix sh` still shows one process per
command, as under bash. In 0.1 each attempt is a child process; running a gvnix pipeline's
attempts inside the `retry` process comes later. `ppid` links one level: a log reader follows
the chain line by line.

## 5. At a glance

| | BusyBox 1.37 (Alpine 3.22) | GNU (Ubuntu 24.04) | uutils coreutils 0.12.0 | gvnix 0.1 |
|---|---|---|---|---|
| Commands | 304 in one binary | coreutils: 105 binaries; others in their own packages | 106 in one binary; findutils, sed, … are separate projects | 99 and `sh` in one binary |
| GNU option compatibility | a subset | the reference | measured against GNU's own test suite | measured per command against GNU (§1); unimplemented options refused |
| `ps` `ss` `netstat` `ip` `locate` `curl` | `ps` `netstat` `ip` (BusyBox versions); no `ss` `locate` `curl` | separate packages | not in coreutils; uutils procps has no release with `ps` yet | included (`curl`: HTTP(S) basics) |
| Shell | ash | bash (separate) | none | `sh` (brush, bash-like) |
| Structured output | no | a few commands (`ip -j`, `lsblk -J`) | no | every command: `--sql`, `--select`, `--emit` |
| Policy beyond uid/gid | no | no | no | root-owned policy files, refusals only |
| Audit log | no | no (auditd is separate) | no | JSON lines, opt-in |
| Secrets | — | — | — | by reference; plain-text files in 0.1 |
| Language | C | C | Rust | Rust; `unsafe` only in the system layer and the commands' `platform/` modules, each block with a `SAFETY` comment (lint-enforced) |
| Size of the core tools, with the libraries they load (x86_64) | 1.47 MB | coreutils 14.75 MB | coreutils 14.03 MB (static) | 19.06 MB (static, all 99 commands and `sh`) |
| Size of gvnix's command set and curl, with libraries | — (no `ss`, `locate` or `curl`) | 42.75 MB (Alpine's build: 19.06 MB) | — (not all available, §6) | 19.06 MB |
| Start-up, `true` | 0.32 ms | not measured | 0.91 ms | 0.89 ms |
| Licence | GPL-2.0 | GPL-3.0-or-later | MIT | GPL-3.0-or-later |
| Platforms | Linux, many architectures | almost everywhere | Linux, macOS, Windows, … | Linux x86_64 and aarch64 in 0.1 |
| Maturity | decades | decades | since 2013 | first release |

## 6. Measurements

Machine: AMD Ryzen 9 7950X, Linux 6.8, 2026-12-07.

**Size** in bytes on disk (`tools/compare/sizes.sh`): the executables plus every shared
library `ldd` resolves for them, each file counted once (BusyBox, GNU and curl load libraries; uutils and gvnix are
static and load none). Libraries opened later with `dlopen`, such as glibc's NSS modules, are
not counted, which slightly favours the dynamic builds. On a full distribution those libraries
are installed anyway and shared with other programs. In a minimal image they are what you
carry.

*The core tools alone:*

| | Executables | Libraries they load | Total |
|---|---|---|---|
| BusyBox 1.37.0 (Alpine 3.22) | 0.81 MB | 0.66 MB: musl (`ld-musl-x86_64.so.1`) | **1.47 MB** |
| GNU coreutils 9.4 (Ubuntu 24.04), 105 programs | 5.67 MB | 9.08 MB, 8 libraries: libcrypto 5.31, glibc 2.13, libpcre2 0.63, libgmp 0.53, ld.so 0.24, libselinux 0.17, libacl, libattr | **14.75 MB** |
| uutils coreutils 0.12.0, static | 14.03 MB | none | **14.03 MB** |
| uutils findutils 0.11.0 (4 programs) / sed 0.3.0, static | 11.0 MB / 3.3 MB | none | **11.0 MB / 3.3 MB** |
| gvnix 0.1, static, `core` build (shipped): 99 commands, `sh`, curl | 19.06 MB | none | **19.06 MB** |
| gvnix 0.1, static, `release` build (optimized for speed) | 28.8 MB | none | **28.8 MB** |

*curl alone:*

| | Executable | Libraries it loads | Total |
|---|---|---|---|
| curl 8.14.1 (Alpine 3.22) | 0.26 MB | 9.99 MB, 13 libraries: libcrypto 4.50, libunistring 1.71, libssl 0.80, libcurl 0.69, libzstd 0.67, musl 0.66, … | **10.25 MB** |
| curl 8.5.0 (Ubuntu 24.04) | 0.30 MB | 20.05 MB, 32 libraries: libcrypto 5.31, glibc 2.13, libgnutls 2.07, libunistring 1.76, libp11-kit 1.71, Kerberos, LDAP, SSH, … | **20.35 MB** |
| uutils | not part of uutils | | |
| gvnix `curl` | inside the 19.06 MB (TLS: rustls and ring, about 0.65 MB) | none | **included** |

*gvnix's command set (coreutils, findutils, grep, sed, procps, iproute2, net-tools, iputils,
plocate, a shell) and curl:*

| | Executables | Libraries | Total |
|---|---|---|---|
| Alpine 3.22 GNU packages, without curl | 3.97 MB (42 files) | 10.67 MB (17) | **14.65 MB** |
| Alpine 3.22 GNU packages, with curl | 4.23 MB (43) | 14.83 MB (27) | **19.06 MB** |
| Ubuntu 24.04 packages, without curl | 11.96 MB (157) | 21.41 MB (30) | **33.37 MB** |
| Ubuntu 24.04 packages, with curl | 12.26 MB (158) | 30.49 MB (54) | **42.75 MB** |
| uutils coreutils, findutils and sed, plus Alpine's curl (uutils grep 0.2.0 not measured; no procps release with `ps` yet; no iproute2, net-tools or ping) | 28.6 MB | 9.99 MB | **38.6 MB** |
| gvnix 0.1 | 19.06 MB (1) | none | **19.06 MB** |
| `gvnix-distro` image, uncompressed (gvnix, links, CA certificates, policy files) | | | **19.3 MB** |

A CA certificate bundle (0.17 to 0.18 MB) comes on top for curl on Alpine and Ubuntu.
gvnix's `curl` uses it when present and falls back to the Mozilla roots built into the
binary. Alpine's numbers are from its own builds (coreutils 9.5, curl 8.14.1); Alpine
builds coreutils as one program, which is why its executables are small.

Where gvnix's size goes (`cargo bloat`, release build): the Rust standard library 3.8 MiB,
gvnix's applet API (rows, formats, SQL) 2.9 MiB, the shell (brush) about 2.3 MiB, the SQL
parser 1 MiB, TLS (rustls, ring) about 0.65 MiB, and the 99 commands the rest.

**Start-up**: mean wall time per run over 1,000 runs after 20 warm-up runs, every binary in
the same rootless Alpine 3.22 container with no network:

| Command | BusyBox 1.37 | uutils 0.12.0 | gvnix 0.1 | gvnix 0.1 with the default policy file |
|---|---|---|---|---|
| `true` | 0.32 ms | 0.91 ms | 0.82 ms | 0.89 ms |
| `ls /etc` | 0.45 ms | 1.43 ms | 1.11 ms | 1.23 ms |
| `sort /etc/services` | 0.56 ms | 3.02 ms | 1.39 ms | 1.47 ms |

gvnix here is the `core` build, as shipped. Reading `/etc/gvnix/policies` costs about 0.1 ms
per command. The GNU binaries were not run in this Alpine container because they need glibc.

A command that takes a millisecond pays this start-up each time. For thousands of tiny
commands, run them through `gvnix --batch` (one process) or one gvnix pipeline
([LIMITATIONS §4](LIMITATIONS.md)).

**Not measured here:** throughput on large inputs. Each gvnix command's CI gate runs it
against GNU on the same inputs and fails when gvnix is slower than the spec card allows
(typically 1.5 times, start-up deducted). A reproducible comparison of all four tool sets
(`cargo xtask compare`) is planned for a later release.

## 7. Which one to choose

- **BusyBox:** the smallest image, scripts you write for it, embedded systems.
- **GNU:** a normal distribution, where full GNU behaviour is already installed.
- **uutils:** a memory-safe coreutils on Linux, macOS or Windows.
- **gvnix:** one binary with procps, iproute2, locate, curl and a shell for scratch
  containers; rows instead of text parsing; a policy and an audit log for who ran what; a
  health check or start-up wait as one process (`retry`).

gvnix builds on uutils: several commands start from uutils code (MIT), and each command's
gate also runs the tests ported from uutils' own test suite. Many commands follow GNU
coreutils and procps closely enough to reuse their logic; gvnix is GPL-3.0-or-later like
coreutils, and [THIRD-PARTY.md](../THIRD-PARTY.md) credits both.

**Why GPL-3.0-or-later.** gvnix's commands must behave exactly as GNU coreutils, findutils, sed, grep and procps do, down to messages and corner cases. To get there, many commands follow those programs' source code, and gvnix's GNU-compatibility layer (quoting, file mode strings, regular expressions, time formats) follows gnulib and glibc. Code derived from GPL programs stays under the GPL, so gvnix uses the licence of GNU coreutils itself. Code adapted from uutils keeps its MIT notice, and every dependency is under a licence compatible with GPL-3.0-or-later.

**Weaknesses we know of:**
- **Size:** 13 times BusyBox's, counting BusyBox's C library.
- **Start-up:** about 2.5 to 3 times BusyBox's.
- **A first release** with a small user base.
- **Not every GNU option yet** ([LIMITATIONS §2](LIMITATIONS.md)).
- **Some bash job-control features are missing** in the shell ([LIMITATIONS §6](LIMITATIONS.md)).
- **Linux only.**
- **Previews:** the S3 and MQTT ports ([LIMITATIONS §7](LIMITATIONS.md)) and `curl`. They are
  real features, but secondary to the four situations above.
- **The policy and audit limits of §3.**
