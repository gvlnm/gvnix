# Known limitations (first public release)

The first release lists these limitations instead of fixing them (owner, 2026-11-26).
Each one gives an error or a fixed behaviour; none is a silent wrong answer, except time
zones in the applets not yet moved (§1) and the regex corner cases of §3, whose effects
are stated. Report anything else that differs from GNU as a bug.

## 1. Time zones

Real time zones are in the core since api-0.92: zone files, `/etc/localtime`, POSIX rules,
read as glibc reads them (docs/04, `Tz`). Applets move to it one by one; until an applet
has, it reads only UTC and fixed offsets (`UTC0`, `EST5`, `<+0530>-5:30`) and shows other
zones as UTC:

| Applet | Real zones |
|---|---|
| date | yes, since 0.1.1 (2026-11-27) |
| du | yes, since 0.1.3 (2026-11-27) |
| ls | yes, since 0.1.10 (2026-11-27) |
| stat | yes, since 0.1.1 (2026-11-28) |
| ps | yes, since 0.1.1 (2026-11-28) |
| find | yes, since 0.2.3 (2026-11-28) |
| touch | yes, from its first merge (0.1.2, 2026-11-28) |

Without zone files (api-0.120, owner 2026-12-05): on a host with no `/usr/share/zoneinfo`
at all (a scratch or gvnix-distro image) and `TZDIR` unset, `TZ=Area/City` uses the zones
compiled into gvnix (IANA 2026f via `jiff-tzdb`, the release `vendor/tzdata` pins). glibc
would show such a zone as UTC under its name. That data is IANA's "rearguard" form, so
`Europe/Dublin` (and the few zones with negative DST) flag winter, not summer, as DST; the
offsets and abbreviations are the same. `TZ` unset with no `/etc/localtime` is still UTC.

Known differences from glibc, also after the move: leap seconds (`right/` zones) are not
applied; and with a DST name but no rules (`TZ=CET-1CEST`), GNU `date` may place a DST
change up to the DST offset differently once it has parsed a date string (glibc re-reads
the rules with a value left from the first read; gvnix always uses the first).

## 2. Options not implemented yet

These options are listed by `--help` but are refused with `option '…' is not supported
by gvnix yet` and exit 1 (the spec cards' §3, docs/applets/). The list follows the cards; a
card is the authority if the two disagree.

| Applet | Not yet supported |
|---|---|
| bzip2, bunzip2, bzcat | the list of blocks of `-vv`; the program `bzip2recover` |
| xz, unxz, xzcat | `--format=raw` and `lzip`; the filters (`--lzma1`, `--lzma2`, `--x86`, `--delta` …; files made with one of them can be unpacked); `--files`, `--files0`; `--block-list`; `--flush-timeout`; `--ignore-check`; `--robot`; `--info-memory`; the details of `-lv`; unpacking on several threads; the names `lzma`, `unlzma` and `lzcat` (`xz --format=lzma`) |
| zstd, unzstd, zstdcat | Dictionaries (`-D`, `--train…`, `--maxdict`, `--dictID`, `--patch-from`); the benchmarks (`-b`, `-e`, `-i`, `-S`, `-s`, `-p`, `-P`); `--filelist`; `--output-dir-flat`, `--output-dir-mirror`; `--adapt`; `--zstd=`; `--stream-size`, `--size-hint`, `--target-compressed-block-size`; `--[no-]compress-literals`, `--[no-]row-match-finder`, `--rsyncable`; other formats (`--format=gzip`, `.gz`, `.xz` and `.lz4` files: use `gzip` and `xz`); `--priority`, `--progress`, `--trace`, `--show-default-cparams`; the details of `-lv`; the names `zstdmt` (`zstd -T0`), `zstdless` and `zstdgrep` |
| cp | `-i/--interactive`, `-b/--backup`, `-S/--suffix`, `--sparse`, `--reflink`, `--attributes-only`, `-x`, `-Z/--context`, `--copy-contents`, `--strip-trailing-slashes` |
| date | `--debug`; `-d` strings beyond the supported subset (month and weekday names, `next monday`, `1/2/2026`, comments) |
| env | `--block-signal`, `--default-signal`, `--ignore-signal`, `--list-signal-handling`, `-v/--debug` |
| find | `-fstype`, `-context`, `-ok`/`-okdir`, `-printf %Z` |
| grep | `-P` (PCRE), back-references (`\1`), `--color=always`, `-T`, `-U` |
| tar | `-A`, `-d`, `--delete`, `--test-label`; storing files with holes as such (`-S`; they can be read); incremental backups (`-g`, `-G`, `--level`); volumes, tapes and archives on other computers (`-M`, `-L`, `-F`, `-V`, `-W`, `HOST:FILE`); other compression (`-I`, `-Z`, `--lzip`, `--lzma`, `--lzop`); `--transform`, `--one-top-level`, `--remove-files`, `--to-command`, `--backup`, `-K`, `-N`, `--newer-mtime`, `--occurrence`, `--pax-option`, `--checkpoint`, `-w`, `-l`, `-R`; attributes (`--acls`, `--selinux`, `--xattrs`); `--owner-map`, `--group-map`; `--keep-directory-symlink`, `--no-overwrite-dir`, `--recursive-unlink`; `--exclude-caches`, `--exclude-tag`, `--exclude-ignore` and their relatives; `--quoting-style`; writing the formats `v7` and `oldgnu`; `--sort=inode`; in a list of names (`-T`) other options than `-C`, `--exclude` and `--add-file` |
| zip | Encryption (`-e`, `-P`); `-R`, `-FS`, `-DF`, `-U`, `-O`; dates (`-t`, `-tt`, `-o`); line ends (`-l`, `-ll`); comments (`-c`, `-z`); repairing and self-extracting archives (`-F`, `-FF`, `-A`, `-J`); archives in parts (`-s`); `-FI`, `-b`, `-MM`, `-TT`, `-k`, `-S`, `-AS`, `-AC`; previews and logs (`-sf`, `-su`, `-lf` and their relatives); `-X-` and other options taken back; the variables `ZIP` and `ZIPOPT`. Patterns select members only with `-d`, `-x` and `-i` |
| unzip | Encrypted members (`-P`): they are listed, and skipped with a message; the methods shrink, reduce, implode, deflate64, PPMd; changing contents or names (`-a`, `-L`, `-s`, `-U`, `-O`, `-I`); `-B`, `-M`, `-T`, `-W`; `-:` and `-^`, which allow dangerous names; of `zipinfo` only `-Z` with `-1`, `-2`, `-s`, `-h`, `-t`; several archives at once (`'*.zip'`); archives in parts; access lists and extended attributes; the variables `UNZIP`, `UNZIPOPT` and `ZIPINFO`. An archive from a pipe, a web address or S3 is stored first, in memory up to 8 MiB and then in a temporary file, up to 8 GiB (`--max-input`) |
| gzip, gunzip, zcat | `--rsyncable`; unpacking `.Z`, `pack`, `compress -H` and zip files, which GNU gzip also reads |
| hostname | setting the name (any operand, `-F`, `-b`), `-y/--nis` (NIS); `-A` prints an empty line and `-f` the nodename until the core resolver does reverse and canonical lookups |
| id | `-Z/--context` |
| install | `-Z/--context`, `--preserve-context` (no SELinux) |
| ln | `-i`, `-b/--backup`, `-S`, `-d`/`-F` |
| ls | `-x`, `-m`, `--format`, `--hyperlink`, `-Z`, `-k`, `--block-size`, `-D/--dired`, `--indicator-style`, `--hide`, `-I/--ignore`, `-B`, `--zero`, `--author`, `--sort=width`; no ACL/context marker after the mode |
| mkdir | `-Z/--context` |
| mv | `-i`, `-b/--backup`, `-S/--suffix`, `-Z`, `--exchange` |
| sed | `e` and `s///e`, `--follow-symlinks`, `--debug`, back-references inside a regex |
| sort | `--compress-program` |
| split | `--filter=COMMAND` |
| stat | `%C`, `--cached` |
| tail | `--max-unchanged-stats` |
| touch | `-d` strings beyond the supported subset (as date) |
| sql | subqueries, window functions, CTEs |

`df --sync/--no-sync` are accepted and do nothing, as on Linux GNU.

## 3. Regular expressions: quantified assertions, invalid bytes (owner, 2026-11-30: B1)

gvnix's regex translation (`gnu::posix_regex`, shared by grep, sed, find and nl) gives one
answer per pattern. GNU grep runs two engines (its DFA and glibc's regex) and picks one by locale, option
and pattern; in the cases below the two disagree with each other, so
no single rule reproduces GNU. gvnix does not copy either engine's choices here.

Measured with grep 0.1.3 (main d94b631a) against GNU grep 3.11 on 12,096 combinations
(every assertion `\b \< \> \B ^ $ \` \'` with every quantifier, alone, in a group, a
repeated group and an alternation; BRE and ERE; `-n`, `-on`, `-c -w`; C and C.UTF-8).
A planted difference was caught. Patterns with no quantified assertion matched GNU in
every case.

| Inputs | Cases that differ | What differs |
|---|---|---|
| valid text | 2,538 | Only patterns where a quantifier follows an assertion: `\b*`, `^*`, `\<{0}`, `$?`, `(c\>*)*a`. gvnix drops an assertion whose quantifier allows zero (`*`, `?`, `{0}`, `{,n}`) and keeps it once for `+`, `{n}`, `{n,}` (`repeat_anchor`, `gnu/posix_regex.rs`). GNU's answers depend on the engine: for the line `_a`, `grep -c '_\b*a'` counts it in the C locale while `grep -o` prints nothing for it, and in C.UTF-8 both skip it; gvnix counts and prints `_a` in both. In 432 cases GNU refuses an ERE such as `(^*)a` or `($*)a` with `Unmatched ( or \(` (exit 2), which gvnix accepts. |
| input with invalid UTF-8 lines added | 2,695, of which 76 have no quantified assertion (all C.UTF-8) | Those 76: an explicit `\b`, `\<`, `\>` or `\B` beside an invalid byte. GNU reads an invalid byte as the Latin-1 letter of the same value (`\xff` as `ÿ`), so `\<a` does not match `\xffab` in GNU; gvnix treats an invalid byte as a non-word character, so it does. `-w` is not affected (it agrees with GNU on such lines). |

Only grep was measured. sed, find and nl use the same translation, so they give gvnix's
answers above too; how far they differ from GNU sed, find and nl was not measured.
grep's NOTES.md (`b\<*a`) gives the DFA side of one case.

## 4. Start-up time of millisecond commands (M5 sweep, 2026-11-30)

A command that finishes in a millisecond or two is slower than coreutils' because gvnix
itself takes longer to start (a 16 MB program: measured 1.34 ms against 0.56 ms for a
trivial command, 01 N6). In the M5 exit-gate sweep (main d94b631a) this alone failed G10
(the 1.5× wall-time limit) for `mkdir -p one` (×4.2), `touch` of one file (×2.3), `mktemp
-d` (×1.9) and the `demo` fixture (×1.8); their larger cases pass, and so do every other
gate of the four. Memory is within its limit everywhere. For many small commands use
`gvnix --batch` (one process for all of them: 200 commands in 11 ms) or a gvnix pipeline;
the resident shell (M7) removes the start-up per command.
Since 2026-12-01 G10 compares the work and deducts gvnix's measured start-up of the same
command line (owner; 05 §G10); making the start-up itself shorter is far-future track F20
(01 §5).

## 5. `--sql` on a path does not prune a walk (owner, 2026-12-05: later)

`find / --sql "WHERE path NOT LIKE '/proc%'"` gives the rows of
`find / | grep -v '^/proc'`, but the walk still enters `/proc`: the condition filters rows
after they are read, so the time and the errors of the excluded tree remain
(`find: '/proc/tty/driver': Permission denied`). To skip a tree, prune it as GNU does:

```bash
find / \( -path /proc -o -path /sys \) -prune -o -print --sql "WHERE kind = 'file'"
```

Planned: the core turns a path-prefix condition (`path NOT LIKE 'P%'`,
`path NOT REGEXP '^P(/|$)'`, `NOT (path LIKE … OR …)`) into a prune for walking applets
(`find`, `du`, `ls -R`, `updatedb`), so the SQL form is as fast as `-prune`.

## 6. `gvnix sh` (the shell, M7 core; brush 0.5.0 forked at `c10a4238`)

`gvnix sh` runs bash scripts: pipelines, redirections, `$(…)`, `<(…)`, functions, loops,
`set -e`, `pipefail`, traps, `PIPESTATUS` and signals behave as in bash, and the golden
suites pass under it (B11). Checked against bash 5.2 on 2026-12-06 (docs/07). What differs:

- **Background jobs** (brush 0.5.0, B9 after the release): `cmd &` runs, and plain `jobs`
  and `wait` (all jobs) work, but `$!` is empty, so `kill $!` and `wait $!` cannot work
  (`wait $!` answers 0, not the job's status); `kill %1` fails (`failed to send signal`);
  `jobs -p` prints nothing and `jobs -l` is refused (`not yet implemented`).
- **Which program runs: ask `type`, not `which`.** `type netstat` says "netstat is a gvnix applet" when
  gvnix's runs, or the path of the system's program; `type -a netstat` lists both, the one that runs
  first. gvnix has no `which`: that of Linux or macOS is a program of its own, knows only `PATH`, and
  names the system's program though gvnix's runs. `command -v netstat` prints the
  bare name for gvnix's. `hash` lists only programs found on `PATH`. To run the
  system's program, give its path.
- **A stage cut off by a closed pipe** (`seq 100000 | head -1`): when the pipeline's applets
  run together in one worker (the usual case) the cut-off stage's status is 0, so `yes |
  head` succeeds under `pipefail` (on by default in gvnix); when its stages run as separate
  processes (an external command in the pipeline, or a redirection other than `<` first and
  `>` last) it is 141, as in bash. Kept as designed (owner, 2026-12-06: option A; docs/02 §8: a stage
  whose reader closed stops and succeeds, so `cmd | head` works under gvnix's default
  `pipefail`).
- **Messages are brush's:** `error: command not found: nosuchcmd` (bash: `bash: line 1:
  nosuchcmd: command not found`); the status (127) is bash's. `$0` is `gvnix sh`.
- An alias defined in a `-c` string takes effect in the same string (bash reads the whole
  line first).
- **No memory limit or watchdog per pipeline worker yet** (docs/07 §6.2): a runaway stage is
  bounded only by the limits the shell itself runs under. A worker that crashes or is killed
  is reported, and every stage gets its status (128 + N); the shell goes on.
- **Not in 0.1:** the pipe handshake between separate
  `gvnix` processes under plain bash, the schema cache; the `GVNIX_THREADS=0` golden run.
- **Completion:** `gvnix completion bash` needs bash 4 or newer (macOS has 3.2; its default shell is zsh). bash and fish
  close the quote after a single match in `--sql "…`, and fish adds a space after a field of `--select`.

## 7. Network ports are previews (s3, mqtt, nats; owner 2026-12-06, nats 2026-12-09)

`--port out=s3://…`, `--port in=s3://…` (02 §7.1), `--port out=mqtt[s]://…` (02 §7.1.2) and
`--port out|in=nats://…` (02 §7.1.3) are in 0.1 as **previews**: their URIs and profile keys may still change in 0.2.

- **TLS on macOS and Windows needs the build with `--features desktop`.** Another build refuses an
  `https://` endpoint or `mqtts://` broker
  (`http://`, `mqtt://`, a `nats://` server without TLS work). A private CA is given per endpoint with `ca=PATH`.
- **S3:** one object per out port, no anonymous reads, a fixed 8 MiB part
  size. A process killed by SIGKILL leaves an incomplete multipart upload behind (a bucket
  lifecycle rule removes those); Ctrl-C aborts it.
- **Web addresses** (`in=https://…`): reading with GET only, no proxy, no headers of your own, no `*`. HTTP/1.1. A server that
  answers with a page for people (a login form) in place of the data is noticed only by the decoder.
- **Packed ports** (`compress=`): not for error records (`--err_X`) and messages. Rows that are packed are on the disk
  only when the command ends or a block is full, so a packed file is not for following a log. Killed by SIGKILL, it has no end: `gunzip`
  gives what is there and reports an error. Bytes after the end of a packed input are an error.
- **MQTT:** publish only (no subscribing), MQTT 3.1.1, QoS 0 or 1 (no QoS 2), a will only on a
  topic without `{field}`s, no persistent session: messages not yet acknowledged when the process ends are lost, and after
  a reconnect some may arrive twice (at-least-once). Error records (`--err_X`) cannot go to an
  MQTT port.
- **NATS:** own client: user and password or a token only (no NKEY seeds or JWT `.creds` files),
  no JetStream consumers, KV reads or watches (the in-port is a core subscription: what is
  published while gvnix is not connected is lost), a reader does not notice a
  connection that died silently (the machine slept): bound it with `for=` and start it again, no request-reply, no WebSocket, no
  `handshake_first` TLS; only the server named is used (no cluster failover). Core publishes are
  at most once to the subscribers present; `js=true`/`kv=` are stored once (duplicate window).
  Error records cannot go to a NATS port. The bigger build with the official client is F37
  (gvnix-gw, after 0.1).
- **Telegram** (since 0.1.6): sending only. Telegram can read the messages (a bot's chats are not end-to-end
  encrypted), and is not reachable when your internet is not: do not make it the only alarm of a critical
  system. A computer that is off sends nothing. A message may arrive twice after a lost answer. Error records
  cannot go to a Telegram port.
- `gvnix ports test` reaches Telegram, not the others. Credentials come from `@cred:NAME` only.

## 8. Secrets are plain text unless you encrypt them (owner, 2026-12-07)

A credential is an environment variable (`GVNIX_CRED_<NAME>__<FIELD>`) or a field in a YAML file,
`~/.gvnix/creds/<name>.yml`. **What you write there yourself is plain text.** Its only protection is the
file's permissions: gvnix refuses to read it unless the directory is `0700`, the file is `0600`, both
are yours, and neither is a symbolic link. Anyone who can read your files as you (root, a backup, a
copied home directory, a disk taken out of the machine) can read it.

**`gvnix secret set` stores a value encrypted** (since 0.1.6; Linux with a TPM 2.0 and the package
`tpm2-tools`). A copy of the file is then of no use on another computer. What it does not do:

- **It does not stop a program that runs as you**, or root: they can ask the TPM as gvnix does. With
  `--pin` they also need the PIN, but could still watch you type it.
- **There is no way back without that TPM.** When it is cleared or the board is replaced, the values are
  lost. Keep the originals elsewhere.
- **Wrong PINs lock the TPM** for a while, for every program that uses it with a PIN. How many and how
  long is the TPM's own setting. A key without a PIN keeps working.
- In a virtual machine the TPM is a file on its host: who owns the host, or has a copy of the whole
  machine, can read the values.
- The plain value that a file held before may still be on the disk, in a backup or a file system's history.
- Not on Windows and macOS yet, and not in a container that has no TPM.

A command names a secret (`@cred:NAME`), never contains it; a secret bound to `hosts:` is sent to those
hosts only; every read is the action `secret.read`, which `gvnix explain` shows; values never appear in
output, errors or `-v`. A policy file can refuse it, and the audit log, when one is configured, records
it (02 §9.4a; neither is on by default).

From Vault and OpenBao gvnix reads the key-value stores (versions 1 and 2). Not yet: short-lived database
passwords, logins by certificate, Kubernetes or OIDC, and namespaces. A keyring comes later.

## 9. Smaller known differences

- **`tac -r` (regex separators) is refused in tac 0.1.0** with a clear error; it is planned for a later release, not 0.1.1 (owner, 2026-12-23). Plain separators (`-s`) and `-b` work as GNU's. (2026-12-03.)

- **`pwd` in a deleted working directory** prints `.`-relative results where GNU reports the error: when `getcwd` fails, the core hands the stage `.`, so the applet cannot tell the two apart (core-side; pwd 0.1.0, 2026-12-03).

- **`printenv` with no operand lists the environment sorted by name** (GNU: in `execve` order). A gvnix stage's environment is the session's map (04 §7), so the original order is not kept; every value is the same. (printenv 0.1.0, 2026-12-03.)

- **Two codesets only: UTF-8 and C.** gvnix reads the locale's codeset from `LC_ALL`,
  `LC_CTYPE` and `LANG`; a UTF-8 locale decodes UTF-8, and every other locale is treated as
  C/POSIX (each byte one character, only ASCII printable). A Latin-1 or other single-byte
  locale, where GNU would count `é` (0xE9) as a printable letter, gets the C rules
  (wc 0.1.3 review, 2026-12-10).

- **A short option written `-X=VALUE` drops the `=`** (the option parser, clap): `install -t=e a`
  and `cp -t=e a` copy into `e`, where GNU's getopt keeps `=e` as the value and fails. Applets
  with their own argument scan (ls, cut, head) agree with GNU. A core fix after 0.1
  (install round-3 review, 2026-12-09).

- **A closed standard output (`cmd >&-`) is not an error**: Rust's runtime reopens a closed
  standard descriptor on `/dev/null` before gvnix starts, so the output is discarded and the
  command succeeds, where GNU fails with "write error: Bad file descriptor" (exit 1; `ls` 2).
  Real write errors are reported as GNU does: `gvnix seq 3 > /dev/full` prints "seq: write
  error: No space left on device" and exits 1. A core fix (gvnix's own entry point) after 0.1
  (release sweep, 2026-12-09).

- **`POSIXLY_CORRECT` is not followed.** With it set, GNU stops reading options at the first
  operand (`cat file --show-all` opens a file named `--show-all`), `du`, `df` and `ls -s`
  count 512-byte blocks, and `echo` takes no options; gvnix keeps permuting options, 1024-byte
  blocks and echo's options. Without the variable nothing differs. A core feature after 0.1
  (release sweep 331, 2026-12-09).

- **An argument that is not valid UTF-8** is quoted with escapes in messages where GNU
  prints its bytes as they are: `stty $'\xff'` says `invalid argument '\377'`, and a file
  name prints in shell quoting (`''$'\377''dev'`). Some applets refuse such an argument
  outright (`sysctl $'a\xffb'`: "invalid UTF-8 was detected in one or more arguments", exit
  1) where GNU goes on with the bytes. Valid UTF-8 (any language) is unaffected. A core fix
  after 0.1 (release sweep 12a, 2026-12-11).

- **`sysctl --dry-run` is gvnix's `--dry-run`**: it prints the plan, as for every applet,
  and reads nothing; procps' `--dry-run` matters only when setting values, which gvnix 0.1
  does not do (release sweep 12a, 2026-12-11).

- **`ip --help` and `pidof --help` print the help on standard output and exit 0**, as every
  gvnix command does; iproute2's `ip` prints it on standard error with exit 255, and procps'
  `pidof` prints nothing and exits 1 (release sweep 324, 2026-12-09).

- **The arm64 image is a musl build** (x86-64: glibc, static). Its directory walks (`du`,
  `ls -R`, `find`) are 1.5-2 times slower than the x86-64 build's on the same disk (musl's
  allocator; a core fix after 0.1), and `uname -o` prints `Linux`, as GNU coreutils built on
  musl does (x86-64: `GNU/Linux`). Error messages use glibc's words on both (2026-12-10).

- **`test` nests `(` at most 256 levels**, then exits 2 with "expression nested more than 256
  levels deep" (GNU: a syntax error, exit 2, and a crash near 100,000 levels); `test -t FD` for
  FD 2 and up is not supported yet (test 0.1.0, 2026-12-09).

- **`od -tfL` (80-bit long double) is about 2.8 times slower than GNU's** (`-tfF`/`-tfD` are as
  fast or faster: a native float formatter, byte-identical on 48 whole dumps); and `od -w0` or a
  negative width is an error where GNU dumps core (od 0.1.0, 2026-12-09).
- **Shared options on a sink are checked against text fields.** `--sql`, `--select` and
  `--out_*` written on `to` see only `line` and `lineno`, even when a `gvnix sh` producer
  sends other fields: `gvnix sh -c 'find . --select path,size | to csv --sql "WHERE size > 9"'`
  is refused. Put them on the producer (release sweep 7, 2026-12-11).

Each applet's `NOTES.md` ("Known differences from GNU") lists the rest, with the command
that shows each one. Examples: SELinux contexts are never set or preserved, and `cp` walks
very deep trees (hundreds of levels) much more slowly than GNU.

## 10. Policies govern gvnix's commands, not the container (owner, 2026-12-08)

A policy file and the audit log cover gvnix's applets, `gvnix sh` and what the shell opens.
They cover everything run in a container only when gvnix is the only executable there besides
the application, nothing else can become executable (read-only root, writable mounts
`noexec`), no interpreter is installed, the application starts no other program, and the
policy files cannot be changed (02 §9.4a lists the five conditions and how to set them in
Docker and Kubernetes). Otherwise any other program — reached by `kubectl exec`, copied in,
or started by the application — runs outside the policy and the log. Not in 0.1:
- an allow-list of external programs ("only `/usr/bin/git`"; owner: after 0.1). An `exec`
  rule with `paths` refuses the file that runs, however it is named (api-0.133), but not a
  copy of it at another path;
- a script's `#!` interpreter (started by the kernel) is not checked;
- a log the user cannot edit (F15).
- a refusal found while running (a `/proc` file `free`, `vmstat`, `sysctl` or `df` reads
  after starting) is enforced, but the applet reports it in its own words with exit 1, not
  126 with the policy's message, and the audit log has only the applet's declared action,
  as `allow`. An applet refused by name logs `allow` too when it stops at a usage error
  before declaring anything (release sweep 10, 2026-12-11).

## 11. Snapshot diffs; `mode` is a number (owner, 2026-12-09)

- **A diff prints the key unless you name fields.** `ps -e --diff procs` says `added 3612469 1
  2026-12-09 10:58:53`. Name the fields you want: `--select change,pid,comm,args`. Lists such as
  `args` are kept as text.
- **`mode` is a number in rows** (`4755` octal prints as `2541` in text, CSV and JSON), while
  diff rows show it as octal text (`old 755, new 4755`). Use `octal(mode)` to print it as
  octal and `has_mode(mode, '4000')` (or `'u+s'`, `'o+w'`, `'/6000'`) to test bits; both read
  a diff row's octal text too (api-0.142, owner 2026-12-09: option B in 0.1).
- **Snapshots are not signed.** A snapshot is a plain sqlite file (mode 0600 in a 0700
  directory): whoever can write its place, root for `s:`, can change a baseline, and a later
  `--diff` against it reports nothing. For set-uid and checksum baselines that must survive a
  compromised root, keep a copy off the host. Signing with a TPM-held key is planned (01 F39).


## 12. The playground page (`gvnix serve`) is a first version (owner, 2026-12-12)

- **Linux and macOS.** On other systems `gvnix serve` says so and exits 1.
- **Read-only, one command at a time.** Every command runs under a policy that refuses writes,
  deletes, running other programs and signals. Two things are written, when you ask for them: a
  snapshot and a file index, in gvnix's own folder.
- **It deletes files, not folders,** and only those you tick in a list and confirm. There is no undo on
  the page: take files back from the Trash or Recycle Bin. On a Linux server without a desktop nothing
  empties the Trash (`~/.local/share/Trash`) for you. Effect applets (`rm`, `kill`, `chmod`, …) are
  not offered. Scripts (several commands) and actions with a confirmation come after 0.1.
- **Limits:** 5 minutes and 10 000 rows per run. A search over a whole home folder on a big
  disk can hit the time limit, and a sorted result (`ORDER BY`) appears only when the walk is
  done: choose a smaller folder. Three commands run at once on one server and
  ten more wait (Settings, Limits); a command stops when its page cancels, closes or reloads. The limit on processor use
  does not limit how much is read from a disk.
- **`locate` needs an index:** "File indexes" makes one of a folder, in your own gvnix folder, one at a
  time and within 3 hours. Updating it replaces it; to compare, make a second one with another name.
  A typed `locate` searches the weekly index of `gvnix updatedb`, not the named ones (`-d FILE` does).
- **A snapshot must be finished within the 5 minutes** of any run, and compares only what the same
  command shows: a snapshot of another folder gives only "added" and "removed".
- **Off this computer, use an SSH tunnel** (owner 2026-12-13, option C): `ssh -t -L
  8090:127.0.0.1:8090 you@server gvnix serve` (docs/TRY.md). `--address` with a password is
  for a closed network you trust (a home, a lab): **one password** for every user of a server,
  no accounts or per-user rights, and a self-signed certificate; sessions last 12 hours and
  end when the server stops. Client certificates per user (the connection is refused without
  one) with a password on top come in a later release; the multi-host console after that (F41).
- **In a container,** the loopback address is the container's: on Linux use `--network host`
  (docs/TRY.md). Docker Desktop (Windows, macOS) cannot share the host's loopback this way;
  there, use the binary, or a password and a certificate.

## 13. macOS is a preview (owner, 2026-12-12)

The macOS binary (universal: Apple silicon and Intel) runs the portable applets, `ps`, `pgrep`,
`pkill`, `pidof`, `uptime`, `df` (APFS volumes' own use, as macOS's `df`), snapshots and
`--diff`, `updatedb` and `locate`, `curl` and the S3, MQTT and NATS ports, and `gvnix serve`.
It is tested on one Mac (macOS 27, Apple silicon) for each release, not in CI.

- **Not on macOS yet:** `free`, `vmstat`, `sysctl`, `pmap`, `pwdx`, `ip`, `netstat -r` and `-i`,
  `ps -L`/`-T` (threads). They say "not supported on macOS yet" and exit 1. Planned for a later release.
- **Other users' processes** (without `sudo`): macOS gives their ids, state, start time and
  terminal, not their size, CPU time, threads or arguments; `ps` shows their program's path, as
  macOS's own `ps` does. A session id is not given at all (`sid` is 0).
- **`ss` and `netstat`:** macOS shows gvnix the TCP and UDP sockets of your own programs only (with
  `sudo`, everyone's); a note after the table says so. macOS's own `netstat` may see all of them. Unix
  sockets are everyone's, but for another user's `-p` names the last process that used it, without a
  descriptor. There is nothing for `ss -i`, `-m` and `-o`.
- **`tar`:** macOS's own `tar` stores a file's extended attributes (tags, for example) as another member, `._NAME`.
  gvnix unpacks that one as the file it is, and does not pack such attributes. `tar --no-mac-metadata` leaves them out.
- **Signals** (`pkill`, `kill`): macOS has no pidfds; gvnix checks the process's start time just
  before it sends, which leaves a very short window in which a reused pid could be hit.
- **Names and formats follow GNU and procps, not BSD:** `ps aux` prints procps's columns,
  `ls`, `du`, `stat` take GNU's options. That is gvnix's design (docs/COMPARISON.md); on a Mac
  it means `gvnix ps -A -o pid,comm` and not BSD-only options such as `ps -M`.
- **Trusted certificates** come from `/etc/ssl/cert.pem` (the roots macOS ships) or
  `SSL_CERT_FILE`, not from the Keychain: a company CA added only to the Keychain is not
  trusted. Give it to `curl --cacert`, or to an endpoint's `ca=`.
- **The binary is not notarized** by Apple: a copy downloaded in a browser is quarantined and
  macOS refuses to open it the first time (docs/TRY.md: download with `curl`, or remove the
  quarantine flag).

## 14. WSL is Linux, with Windows' gaps (owner, 2026-12-12)

The x86-64 Linux binary and image run in WSL (Windows Subsystem for Linux). WSL 2 is a real
Linux kernel in a small virtual machine, so gvnix behaves as on Linux there. WSL 1 translates
Linux calls to Windows and has less to read. Neither is tested in CI. A Windows tester checks
each release by hand.

- **Windows' own processes are not shown.** `ps`, `pgrep` and `uptime` see the Linux side
  only. A Windows program started from the WSL shell (`notepad.exe`, `code .`) does appear,
  as the Linux process that WSL starts to run it, because that process is a real Linux one.
  Programs started from Windows do not appear.
- **Users:** WSL has no login records in most setups, so `uptime` may report 0 users.
- **WSL 1:** parts of `/proc` are missing or empty, so `ss`, `netstat`, `ip`, `vmstat`,
  `pmap` and some `ps` columns can be empty or fail. Use WSL 2 (`wsl --set-version NAME 2`).
- **Windows drives** (`/mnt/c`, …) are reached through a file-sharing layer. Walks are slow
  (start with one folder), and owners and modes are made up by WSL; names, sizes and times are
  the real ones. A snapshot of `/mnt/c` can therefore report `mode` or owner changes after
  WSL's mount options change. Your Linux home (`~`) has none of these problems.
- **`gvnix serve` in WSL 2:** Windows' browser reaches `http://127.0.0.1:PORT` through WSL's
  localhost forwarding, which is on by default. If it is turned off, use the address that
  `hostname -I` prints, with a password and a certificate.

## 15. Not yet tested against the uutils coreutils security findings (owner, 2026-12-20)

In 2026 an outside audit of uutils (the Rust coreutils that Ubuntu ships since 25.10) led to
45 CVEs (oss-security 2026-05-01, Ubuntu USN-9041-1), 23 more security advisories and about
150 further reported bugs. 41 of the CVEs are in commands gvnix also has. gvnix is a separate
implementation, but the same mistakes are easy to make, so we treat every one of them as a test
gvnix must pass. Version 0.1.0 has no such tests; the first ones come with 0.1.1:

- **Checked by hand on 0.1.0, same as GNU 9.4, and regression tests since 0.1.1** (all but
  `printenv` and `du`, still by hand): the plain input/output cases (about 40):
  `cut -s`/`-z`/`-d ''`, `comm` and `sort --files0-from` with non-UTF-8 bytes, `mktemp` with
  an empty `TMPDIR`, `tr` classes, `expr` short-circuits, `printenv`, `env -S`, `ln -n`,
  `split` with non-UTF-8 names, `mkfifo` on an existing file, `rm -rf ./` and `.///` (refused),
  `rm --no` (not taken as `--no-preserve-root`), `install -b` onto its own backup (refused),
  `touch` (no truncation), files created with their final mode (`mkdir -m`, `mkfifo -m`, `cp`,
  `install`), `cp -R` of a device, `wc`, `uniq -w`, `tail -c`/`-0`, and `rm -r`/`du` on a tree
  2000 directories deep.
- **Races, tested at every step:** `cargo xtask security NAME` stops a command before each of its
  path look-ups, swaps a file or directory for a symbolic link there, and checks that nothing
  outside was touched: `mv`, `cp`, `install`, `rm`, `chmod`, `chown`, `chgrp`, `split`, `tail`,
  `sort`. It also covers `--preserve-root` through a link, setuid and setgid bits when the owner
  cannot be kept, owner and extended attributes of a move between file systems, and `id` and
  `whoami` under setuid and setgid.
- **Races that remain, in GNU's tools too:** since 0.1.2 `cp`, `install`, and `mv` to another file
  system act on what they made or opened, so a directory swapped for a link below what they were
  given redirects nothing. The path of an operand itself is looked up by name, and options that
  follow links (`cp -L`, `cp -rl`) follow one that was just put there: a directory swapped in the
  path of a source makes them copy, or link to, what is there instead. What is already at a name
  when they get there is used as it is: `cp` writes through a link that stands where a file is to
  go, as GNU's does. `install -s` gives the strip program a path, which a swapped directory can
  redirect. What they made is recognized by its owner and birth time. Network and FUSE file systems
  and those of other systems (NFS, SMB, vfat, NTFS) are not asked for these, and ext4 with small
  inodes and XFS version 4 have no birth time: there another directory put in its place at that very
  moment can be taken for it. On macOS part of this is a check just before the change; on Windows it
  goes by path. So do not run `cp -R`, `mv` or `install` as root in directories that other users can
  write to at that moment.
- **Not tested yet:** a bind mount of `/` for `--preserve-root`, `mknod` with SELinux, and the race
  protection on macOS.
- **Known difference:** `printf` with an absurd width (`%999999999999999999999999d`) fails with
  "write error" and exit 1; GNU 9.4 says "xvsnprintf failed" and exits 2. Neither crashes.

## 16. Windows is a preview (0.1.3)

The download for Windows (x86-64) is a `.zip`, and it is not signed: [DESKTOP.md](DESKTOP.md). The everyday
file and text commands work. It is tested by hand on one computer with Windows 11 Pro (25H2), not in CI, and not on
Windows Home or Windows 10, so do not use it on files you have no other copy of. For daily work on Windows, use the Linux binary in WSL (§14).

- **Not there yet:** `vmstat`, `pmap`, `chown`, extended attributes, and watching files
  (`tail -f` looks again and again instead). `updatedb` and `locate` run, but have hardly been
  tested. `stty`, `sysctl`, `pwdx`, `logname`, `mknod` and `mkfifo` have nothing alike on Windows.
- **`kill` and `pkill`:** Windows has no signals. `TERM`, `INT`, `HUP` and `KILL` all end the program at once,
  so it cannot save anything first. Processes that Windows cannot run without are refused.
- **`gvnix sh`** starts one process for each command of a pipeline, so a long one starts more slowly
  than on Linux. `\` is its escape character, so paths have `/` there (`pwd`, `~`, `*`); put a path with
  `\` in quotes: `cd 'C:\Users'`. Its prompt needs Windows 10 (1809) or later.
  A program with windows of its own (`notepad`) does not hold up the prompt, as in `cmd`; a script
  waits for it.
  `type` is the shell's own there (which program runs, §6), not the `type` of `cmd` that shows a file:
  use `cat`. In PowerShell and `cmd`, `where.exe netstat` says what your `PATH` finds.
- **Paths** go on with the separator they were typed with: `find C:\a` shows `C:\a\b`, `find C:/a` and
  `find a` show `/`.
- **`https:`** is in the download; your own build needs `--features desktop`. Windows checks the certificate. It refuses a
  revoked server certificate, but not when it cannot find out, and it does not ask about the
  authorities above it. To find out, and to get a root it does not have yet, Windows makes
  connections of its own, outside gvnix's policy, audit log and `curl -m`. `SSL_CERT_FILE` is not read; `curl --cacert` is.
- **`ss` and `netstat`** show everyone's TCP and UDP sockets, each with its process. Windows does not
  say how much waits in a queue (`-`), what a UDP socket is connected to, or anything for `ss -i`,
  `-m` and `-o`, and it lists no unix sockets. `ino:` is a number that gvnix makes up. As an ordinary
  user you do not see who owns the sockets of services.
- **`ping`** takes an error message of a router on the way for no answer, and shows no `ttl` for IPv6.
- **`gvnix serve`** is in the download; your own build needs `--features desktop`. It listens on this computer only
  (`127.0.0.1`), and as administrator it starts only with `--allow-root`. Files that another
  program has locked cannot be read; the page shows the message and the other results.
- **The icon** (`gvnix-tray.exe`) needs `gvnix.exe` in its folder.
  Windows may put a new icon behind the arrow (`^`) of the taskbar. It does not start the page as
  administrator, unless it was itself started with `--allow-root`.
- **`gvnix install-links`** writes hard links (`ls.exe`), for the commands that work on Windows. They
  must be on the same drive as `gvnix.exe`. Windows does not delete a program that runs, so
  `--remove` moves them to your temporary folder (`gvnix-removed-…`), where they take no space of
  their own. A new `gvnix.exe` does not change them: run the command
  again. `find`, `sort`, `expand`, `hostname`, `whoami`, `ping`, `netstat` and `curl` stay Windows' own programs, which come
  first on `PATH`; `gvnix find` or `gv-find` is ours.
- **`ps`, `df`, `uptime`:** Windows has no process groups, terminals, process states, nice values
  or load averages; they are shown as missing. Without administrator rights, the users of other
  people's processes are missing too, and with them some stay unknown (`-`) where Windows
  names only the administrators' group. A disk mounted in a folder is not in `df`'s list, only in
  the answer for a path on it.
- **Columns without values** stay in the tables (`TTY`, `STAT`, owner and group), so that a table looks
  the same everywhere. On a terminal a note after the table names them; `GVNIX_NOTES=off` turns
  notes off, `on` writes them always. The same holds on macOS (`psr`, `wchan`).
- **Snapshots** are in the download; your own build needs `--features desktop`. They are in `%LOCALAPPDATA%\gvnix`.
  There is no system-wide configuration, policy or snapshot folder on Windows.
- **Time zone:** the computer's rule for this year is used for all years, so an old time can be an
  hour off where the dates of summer time have changed.
- **Modes are made up.** Windows has access lists, which gvnix neither shows nor changes. A file
  is shown as 644, or 444 with its read-only flag set; a directory, and a program (`.exe`, `.com`,
  `.bat`, `.cmd`), as 755. `chmod` sets that flag. A mode that would hide a file from others, such
  as 600, is refused with an error, because the flag cannot do that. `cp -p` keeps the
  flag and the times, not the access list.
- **Listings:** `ls -l` shows `?` for owner and group, and `stat` shows 0 for them. `stat -f` has no
  numbers; use `df`.
- **Secrets** in files are plain text (no encryption with the TPM yet). gvnix refuses a file or folder that others than you,
  SYSTEM and Administrators have rights to. A right that Windows takes away by a denial still counts, so gvnix may refuse
  a file that is private in effect.
- **`tar` and names with accents:** the `tar.exe` of Windows reads them wrongly from an archive in the usual GNU format.
  Make the archive for it with `gvnix tar --format=posix`. Names outside the code page of that Windows (`中` on a western
  one) it cannot unpack or pack at all; `gvnix tar` can.
- **Links:** `ln -s` needs Developer Mode or an administrator, as every symbolic link on Windows.
- **Directories that change while a command runs:** paths are looked up by name at each step, so
  the protection of §15 against another user who swaps a directory for a link does not exist here.

## 17. Packages bring programs of their own

`gvnix pkg` ([guide 22](guides/22-packages.md)) installs commands that are separate programs.

- **Our own packages** are `file` and `file-rules` so far, for Linux. gvnix trusts two keys of its own from the start: the one that signs its releases, and a spare. Others' packages need their key on your computer.
- "One program, and a policy for all it does" holds only without command packages. A policy decides whether a package's command runs and which files it is given;
  what the program does then, it does by itself. gvnix's image has none. `{"actions": ["pkg.run"]}` in a policy refuses them all.
- They are programs of this system: a policy for `exec`, a `noexec` mount or a missing interpreter stops them.
- A package that a user installed can be changed by every program of that user. Changes are found at the next run or `verify`, not prevented.
- That a package has a missing command is said for `gvnix NAME` only, not in `gvnix run` and `gvnix sh`, and only after a list was fetched by `install`, `update` or
  `list --available`.
- `gvnix --list`, `install-links` and the page of `gvnix serve` do not show packages' commands.
- macOS and Windows: only in the builds of the releases, and tested with one small package by hand. On Windows the owners of folders are not checked.

**`gvnix file`**, compared with `file` 5.45 on 10,000 files of a system and of source trees: the same encoding for all, the same MIME type for 92 %, the
same description for 93 % apart from how times are written. The differences:

- Its rules are newer than those of 5.45. They know Rust, Typst, Python modules, PEM and others that 5.45 calls text, and some types have other names: `text/javascript`, `font/ttf`,
  `application/vnd.rar`. They also guess wrongly in other cases: a README full of Rust examples may be "Rust", a C header "C source".
- Times are `2026-06-16 …`, not `Tue Jun 16 …`. No page count for PDF, no font names for TrueType. Details of WebP, TIFF in JPEG, ZIP and PE are worded otherwise.
- Scripts are known by their first line: `Perl script, ASCII text executable`.
- Not there: `-z` (look into packed files), `-m`, `-k`, `-s`, `-f` and the other options of `file`. Names from `--files0-from` are not padded to one width, and
  `-` in such a list is a file of that name.
- At most 7 MiB of a file are looked at, at most 64 KiB for its encoding, and at most 1 MiB of standard input.
- A policy is asked about the files on the command line and the list, not about the names in a list, and not about what a link leads to with `-L`.
