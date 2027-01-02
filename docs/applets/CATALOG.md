# Applet Catalog (78)

Total: **78** applets. Qwen: **66**, Claude: **12** (reference, hard, and gvnix-native).

`cargo xtask catalog-check` verifies that the registered applets match this table (name, owner, milestone).

Recommended order for Qwen (simple → complex; each one exercises more of the API than the last):

- **M2**: `echo` → `basename` → `dirname` → `sleep` → `seq` → `uname` → `rev` → `fold` → `base64` → `nl` → `head` → `tee` → `wc` → `cut` → `tr` → `printf` → `tail`
- **M5.5**: `pgrep` → `pkill` (one matcher; `ps` is Claude's) → `pidof`, `kill` (stretch)
- **M5.6**: `ss` (`ip` is Claude's)
- **M5.8** (owner, 2026-12-01: simple coreutils, in batches): `true`/`false` → `yes` → `printenv` → `tac`; next batches `pwd`, `readlink`, `nproc`, `whoami`, `truncate`, `expand`/`unexpand`, `tsort`, then the checksum family (`md5sum`, `sha1sum`, `sha512sum`, `b2sum`, `cksum`); batch 5 (owner 2026-12-05): `basenc` (with extras), `base32`, `sha224sum`, `sha384sum`, `rmdir`, then `unlink`, `link`, `mkfifo`, `sum`, `logname`, `tty`, `arch`, `hostid`, `groups`; batch 6 (owner 2026-12-06): `chgrp`, `pathchk`, `mknod`, `sync`; batch 7: `factor`, `expr`, `numfmt`, `fmt`; batch 8 (owner 2026-12-07): `test`, `od`, `pr`, `csplit`, `dircolors`, `install`, `shred`, `hostname`, then procps-style `uptime`, `free`, `vmstat`, `sysctl`, `pwdx`, `pmap`
- **M5**: `realpath` → `mkdir` → `touch` → `mktemp` → `ln` → `rm` → `mv` → `cp` → `chmod` → `chown` → `id` → `date` → `env` → `stat` → `du` → `df` → `sha256sum` → `uniq` → `comm` → `paste` → `join` → `split` → `shuf` → `grep`

| # | Applet | Owner | Milestone | Kind | Compatible with | Platform scope |
|---|---|---|---|---|---|---|
| 1 | [`cat`](cat.md) | Claude | M1 | Transform | GNU coreutils 9.4 | portable |
| 2 | [`ls`](ls.md) | Claude | M3 | Source | GNU coreutils 9.4 | portable |
| 3 | [`head`](head.md) | Qwen | M2 | Transform | GNU coreutils 9.4 | portable |
| 4 | [`tail`](tail.md) | Qwen | M2 (follow mode in M5) | Transform | GNU coreutils 9.4 | portable (follow: inotify on Linux) |
| 5 | [`wc`](wc.md) | Qwen | M2 | Transform | GNU coreutils 9.4 | portable |
| 6 | [`tr`](tr.md) | Qwen | M2 | Transform | GNU coreutils 9.4 | portable |
| 7 | [`cut`](cut.md) | Qwen | M2 | Transform | GNU coreutils 9.4 | portable |
| 8 | [`rev`](rev.md) | Qwen | M2 | Transform | util-linux 2.39 | portable |
| 9 | [`nl`](nl.md) | Qwen | M2 | Transform | GNU coreutils 9.4 | portable |
| 10 | [`seq`](seq.md) | Qwen | M2 | Source | GNU coreutils 9.4 | portable |
| 11 | [`tee`](tee.md) | Qwen | M2 | Transform | GNU coreutils 9.4 | portable |
| 12 | [`fold`](fold.md) | Qwen | M2 | Transform | GNU coreutils 9.4 | portable |
| 13 | [`base64`](base64.md) | Qwen | M2 | Transform | GNU coreutils 9.4 | portable |
| 14 | [`echo`](echo.md) | Qwen | M2 | Source | GNU coreutils 9.4 | portable |
| 15 | [`printf`](printf.md) | Qwen | M2 | Source | GNU coreutils 9.4 | portable |
| 16 | [`sleep`](sleep.md) | Qwen | M2 | Effect | GNU coreutils 9.4 | portable |
| 17 | [`basename`](basename.md) | Qwen | M2 | Source | GNU coreutils 9.4 | portable |
| 18 | [`dirname`](dirname.md) | Qwen | M2 | Source | GNU coreutils 9.4 | portable |
| 19 | [`uname`](uname.md) | Qwen | M2 | Source | GNU coreutils 9.4 | Linux-only (pilot) |
| 20 | [`uniq`](uniq.md) | Qwen | M5 | Transform | GNU coreutils 9.4 | portable |
| 21 | [`paste`](paste.md) | Qwen | M5 | Transform | GNU coreutils 9.4 | portable |
| 22 | [`join`](join.md) | Qwen | M5 | Transform | GNU coreutils 9.4 | portable |
| 23 | [`comm`](comm.md) | Qwen | M5 | Transform | GNU coreutils 9.4 | portable |
| 24 | [`split`](split.md) | Qwen | M5 | Sink | GNU coreutils 9.4 | portable |
| 25 | [`grep`](grep.md) | Qwen | M5 | Transform | GNU grep 3.11 | portable |
| 26 | [`cp`](cp.md) | Qwen | M5 | Effect | GNU coreutils 9.4 | portable |
| 27 | [`mv`](mv.md) | Qwen | M5 | Effect | GNU coreutils 9.4 | portable |
| 28 | [`rm`](rm.md) | Qwen | M5 | Effect | GNU coreutils 9.4 | portable |
| 29 | [`mkdir`](mkdir.md) | Qwen | M5 | Effect | GNU coreutils 9.4 | portable |
| 30 | [`ln`](ln.md) | Qwen | M5 | Effect | GNU coreutils 9.4 | portable |
| 31 | [`touch`](touch.md) | Qwen | M5 | Effect | GNU coreutils 9.4 | portable |
| 32 | [`stat`](stat.md) | Qwen | M5 | Source | GNU coreutils 9.4 | portable (-f Linux-only) |
| 33 | [`du`](du.md) | Qwen | M5 | Source | GNU coreutils 9.4 | portable |
| 34 | [`df`](df.md) | Qwen | M5 | Source | GNU coreutils 9.4 | Linux-only (pilot) |
| 35 | [`chmod`](chmod.md) | Qwen | M5 | Effect | GNU coreutils 9.4 | UNIX (Windows: read-only bit) |
| 36 | [`chown`](chown.md) | Qwen | M5 | Effect | GNU coreutils 9.4 | UNIX-only |
| 37 | [`realpath`](realpath.md) | Qwen | M5 | Source | GNU coreutils 9.4 | portable |
| 38 | [`mktemp`](mktemp.md) | Qwen | M5 | Effect | GNU coreutils 9.4 | portable |
| 39 | [`sha256sum`](sha256sum.md) | Qwen | M5 | Transform | GNU coreutils 9.4 | portable |
| 40 | [`date`](date.md) | Qwen | M5 | Source | GNU coreutils 9.4 | portable (-s Linux-only) |
| 41 | [`env`](env.md) | Qwen | M5 | Effect | GNU coreutils 9.4 | portable |
| 42 | [`id`](id.md) | Qwen | M5 | Source | GNU coreutils 9.4 | UNIX-only |
| 43 | [`sort`](sort.md) | Claude | M5 | Transform | GNU coreutils 9.4 | portable |
| 44 | [`find`](find.md) | Claude | M5 | Source | GNU findutils 4.9.0 | portable |
| 45 | [`sed`](sed.md) | Claude | M5 | Transform | GNU sed 4.9 | portable |
| 46 | [`from`](from.md) | Claude | M4 | Source/Transform | n/a (gvnix-native) | portable |
| 47 | [`to`](to.md) | Qwen | M6 | Sink | n/a (gvnix-native) | portable |
| 48 | [`sql`](sql.md) | Claude | M6 | Source | n/a (gvnix-native) | portable |
| 49 | [`map`](map.md) | Claude | M6 | Transform | n/a (gvnix-native) | portable |
| 50 | [`triage`](triage.md) (was `route`) | Qwen | M6 | Transform | n/a (gvnix-native) | portable |
| 51 | [`shuf`](shuf.md) | Qwen | M5 | Transform | GNU coreutils 9.4 | portable |
| 52 | [`ps`](ps.md) | Claude | M5.5 | Source | procps-ng 4.0.4 | Linux, Android (others build) |
| 53 | [`pgrep`](pgrep.md) | Qwen | M5.5 | Source | procps-ng 4.0.4 | Linux, Android (others build) |
| 54 | [`pkill`](pkill.md) | Qwen | M5.5 | Effect | procps-ng 4.0.4 | Linux, Android (others build) |
| 55 | [`ss`](ss.md) | Qwen | M5.6 | Source | iproute2 6.1.0 | Linux, Android (others build) |
| 56 | [`ip`](ip.md) | Claude | M5.6 | Source | iproute2 6.1.0 | Linux, Android (others build) |
| 57 | [`pidof`](pidof.md) | Qwen | M5.5 | Source | sysvinit-utils 3.08 | Linux, Android (others build) |
| 58 | [`kill`](kill.md) | Qwen | M5.5 | Effect | procps-ng 4.0.4 | Linux, Android (others build) |
| 59 | [`updatedb`](updatedb.md) | Qwen | M5.7 | Effect | plocate 1.1.19 | Linux (others build) |
| 60 | [`locate`](locate.md) | Qwen | M5.7 | Source | plocate 1.1.19 | Linux (others build) |
| 61 | [`tac`](tac.md) | Qwen | M5.8 | Transform | GNU coreutils 9.4 | portable |
| 62 | [`yes`](yes.md) | Qwen | M5.8 | Source | GNU coreutils 9.4 | portable |
| 63 | [`true`](true.md) | Qwen | M5.8 | Effect | GNU coreutils 9.4 | portable |
| 64 | [`false`](false.md) | Qwen | M5.8 | Effect | GNU coreutils 9.4 | portable |
| 65 | [`printenv`](printenv.md) | Qwen | M5.8 | Source | GNU coreutils 9.4 | portable |
| 66 | [`pwd`](pwd.md) | Qwen | M5.8 | Source | GNU coreutils 9.4 | portable |
| 67 | [`readlink`](readlink.md) | Qwen | M5.8 | Source | GNU coreutils 9.4 | portable |
| 68 | [`nproc`](nproc.md) | Qwen | M5.8 | Source | GNU coreutils 9.4 | portable |
| 69 | [`whoami`](whoami.md) | Qwen | M5.8 | Source | GNU coreutils 9.4 | portable |
| 70 | [`truncate`](truncate.md) | Qwen | M5.8 | Effect | GNU coreutils 9.4 | portable |
| 71 | [`expand`](expand.md) | Qwen | M5.8 | Transform | GNU coreutils 9.4 | portable |
| 72 | [`unexpand`](unexpand.md) | Qwen | M5.8 | Transform | GNU coreutils 9.4 | portable |
| 73 | [`tsort`](tsort.md) | Qwen | M5.8 | Transform | GNU coreutils 9.4 | portable |
| 74 | [`md5sum`](md5sum.md) | Qwen | M5.8 | Transform | GNU coreutils 9.4 | portable |
| 75 | [`sha1sum`](sha1sum.md) | Qwen | M5.8 | Transform | GNU coreutils 9.4 | portable |
| 76 | [`sha512sum`](sha512sum.md) | Qwen | M5.8 | Transform | GNU coreutils 9.4 | portable |
| 77 | [`b2sum`](b2sum.md) | Qwen | M5.8 | Transform | GNU coreutils 9.4 | portable |
| 78 | [`cksum`](cksum.md) | Qwen | M5.8 | Transform | GNU coreutils 9.4 | portable |
| 79 | [`netstat`](netstat.md) | Qwen | M5.6 | Source | net-tools 2.10 | Linux, Android (others build) |
| 80 | [`ping`](ping.md) | Qwen | M6 | Source | iputils 20240117 | Linux, Android (others build) |
| 81 | [`basenc`](basenc.md) | Qwen | M5.8 | Transform | GNU coreutils 9.4 (the GNU encodings); gvnix-native extras (§2.1, owner 2026-12-05) | portable |
| 82 | [`base32`](base32.md) | Qwen | M5.8 | Transform | GNU coreutils 9.4 | portable |
| 83 | [`sha224sum`](sha224sum.md) | Qwen | M5.8 | Transform | GNU coreutils 9.4 | portable |
| 84 | [`sha384sum`](sha384sum.md) | Qwen | M5.8 | Transform | GNU coreutils 9.4 | portable |
| 85 | [`rmdir`](rmdir.md) | Qwen | M5.8 | Effect | GNU coreutils 9.4 | portable |
| 86 | [`unlink`](unlink.md) | Qwen | M5.8 | Effect | GNU coreutils 9.4 | portable |
| 87 | [`link`](link.md) | Qwen | M5.8 | Effect | GNU coreutils 9.4 | portable |
| 88 | [`sum`](sum.md) | Qwen | M5.8 | Transform | GNU coreutils 9.4 | portable |
| 89 | [`arch`](arch.md) | Qwen | M5.8 | Source | GNU coreutils 9.4 | portable |
| 90 | [`groups`](groups.md) | Qwen | M5.8 | Source | GNU coreutils 9.4 | Unix |
| 91 | [`mkfifo`](mkfifo.md) | Qwen | M5.8 | Effect | GNU coreutils 9.4 | Unix |
| 92 | [`tty`](tty.md) | Qwen | M5.8 | Source | GNU coreutils 9.4 | portable |
| 93 | [`hostid`](hostid.md) | Qwen | M5.8 | Source | GNU coreutils 9.4 | portable |
| 94 | [`logname`](logname.md) | Qwen | M5.8 | Source | GNU coreutils 9.4 | Unix |
| 95 | [`chgrp`](chgrp.md) | Qwen | M5.8 | Effect | GNU coreutils 9.4 | Unix |
| 96 | [`pathchk`](pathchk.md) | Qwen | M5.8 | Source | GNU coreutils 9.4 | portable |
| 97 | [`mknod`](mknod.md) | Qwen | M5.8 | Effect | GNU coreutils 9.4 | Unix |
| 98 | [`sync`](sync.md) | Qwen | M5.8 | Effect | GNU coreutils 9.4 | portable |
| 99 | [`factor`](factor.md) | Qwen | M5.8 | Transform | GNU coreutils 9.4 | portable |
| 100 | [`expr`](expr.md) | Qwen | M5.8 | Source | GNU coreutils 9.4 | portable |
| 101 | [`numfmt`](numfmt.md) | Qwen | M5.8 | Transform | GNU coreutils 9.4 | portable |
| 102 | [`fmt`](fmt.md) | Qwen | M5.8 | Transform | GNU coreutils 9.4 | portable |
| 103 | [`test`](test.md) | Qwen | M5.8 | Source | GNU coreutils 9.4 | portable |
| 104 | [`od`](od.md) | Qwen | M5.8 | Transform | GNU coreutils 9.4 | portable |
| 105 | [`pr`](pr.md) | Qwen | M5.8 | Transform | GNU coreutils 9.4 | portable |
| 106 | [`csplit`](csplit.md) | Qwen | M5.8 | Effect | GNU coreutils 9.4 | portable |
| 107 | [`dircolors`](dircolors.md) | Qwen | M5.8 | Source | GNU coreutils 9.4 | portable |
| 108 | [`install`](install.md) | Qwen | M5.8 | Effect | GNU coreutils 9.4 | Unix |
| 109 | [`shred`](shred.md) | Qwen | M5.8 | Effect | GNU coreutils 9.4 | portable |
| 110 | [`hostname`](hostname.md) | Qwen | M5.8 | Source | hostname 3.23 (Debian/Ubuntu `hostname` package) | portable |
| 111 | [`uptime`](uptime.md) | Qwen | M5.8 | Source | procps-ng 4.0.4 (`uptime`) | Linux |
| 112 | [`free`](free.md) | Qwen | M5.8 | Source | procps-ng 4.0.4 (`free`) | Linux |
| 113 | [`vmstat`](vmstat.md) | Qwen | M5.8 | Source | procps-ng 4.0.4 (`vmstat`) | Linux |
| 114 | [`sysctl`](sysctl.md) | Qwen | M5.8 | Source | procps-ng 4.0.4 (`sysctl`) | Linux |
| 115 | [`pwdx`](pwdx.md) | Qwen | M5.8 | Source | procps-ng 4.0.4 (`pwdx`) | Linux |
| 116 | [`pmap`](pmap.md) | Qwen | M5.8 | Source | procps-ng 4.0.4 (`pmap`) | Linux |
| 117 | [`curl`](curl.md) | Claude | M6 | Source | n/a in the reference image: curl 8.5.0 (Ubuntu 24.04, the host's), compared by hand | Linux |
| 118 | [`retry`](retry.md) | Claude | M6 | Effect | n/a (gvnix-native) | portable |
| 119 | [`stty`](stty.md) | Qwen | M5.8 | Effect | GNU coreutils 9.4 | Linux |
| 120 | [`gzip`](gzip.md) | Claude | M6 | Transform | GNU gzip 1.12 | portable |
| 121 | [`gunzip`](gunzip.md) | Claude | M6 | Transform | GNU gzip 1.12 | portable |
| 122 | [`zcat`](zcat.md) | Claude | M6 | Transform | GNU gzip 1.12 | portable |
| 123 | [`bzip2`](bzip2.md) | Claude | M6 | Transform | n/a in the reference image: bzip2 1.0.8 (Ubuntu 24.04, the host's), compared by hand | portable |
| 124 | [`bunzip2`](bunzip2.md) | Claude | M6 | Transform | n/a in the reference image: bzip2 1.0.8 (Ubuntu 24.04, the host's), compared by hand | portable |
| 125 | [`bzcat`](bzcat.md) | Claude | M6 | Transform | n/a in the reference image: bzip2 1.0.8 (Ubuntu 24.04, the host's), compared by hand | portable |
| 126 | [`xz`](xz.md) | Claude | M6 | Transform | n/a in the reference image: xz 5.4.5 (Ubuntu 24.04, the host's), compared by hand | portable |
| 127 | [`unxz`](unxz.md) | Claude | M6 | Transform | n/a in the reference image: xz 5.4.5 (Ubuntu 24.04, the host's), compared by hand | portable |
| 128 | [`xzcat`](xzcat.md) | Claude | M6 | Transform | n/a in the reference image: xz 5.4.5 (Ubuntu 24.04, the host's), compared by hand | portable |
| 129 | [`zstd`](zstd.md) | Claude | M6 | Transform | n/a in the reference image: zstd 1.5.5 (Ubuntu 24.04, the host's), compared by hand | portable |
| 130 | [`unzstd`](unzstd.md) | Claude | M6 | Transform | n/a in the reference image: zstd 1.5.5 (Ubuntu 24.04, the host's), compared by hand | portable |
| 131 | [`zstdcat`](zstdcat.md) | Claude | M6 | Transform | n/a in the reference image: zstd 1.5.5 (Ubuntu 24.04, the host's), compared by hand | portable |
| 132 | [`tar`](tar.md) | Claude | M6 | Transform | GNU tar 1.35 | portable |
| 133 | [`zip`](zip.md) | Claude | M6 | Transform | n/a in the reference image: Info-ZIP zip 3.0 (Ubuntu 24.04, the host's), compared by hand | portable |
| 134 | [`unzip`](unzip.md) | Claude | M6 | Transform | n/a in the reference image: Info-ZIP unzip 6.0 (Ubuntu 24.04, the host's), compared by hand | portable |

## By milestone

- **M1**: `cat` (Claude)
- **M2**: `head` (Qwen), `tail` (Qwen), `wc` (Qwen), `tr` (Qwen), `cut` (Qwen), `rev` (Qwen), `nl` (Qwen), `seq` (Qwen), `tee` (Qwen), `fold` (Qwen), `base64` (Qwen), `echo` (Qwen), `printf` (Qwen), `sleep` (Qwen), `basename` (Qwen), `dirname` (Qwen), `uname` (Qwen)
- **M3**: `ls` (Claude)
- **M5**: `uniq` (Qwen), `paste` (Qwen), `join` (Qwen), `comm` (Qwen), `split` (Qwen), `grep` (Qwen), `cp` (Qwen), `mv` (Qwen), `rm` (Qwen), `mkdir` (Qwen), `ln` (Qwen), `touch` (Qwen), `stat` (Qwen), `du` (Qwen), `df` (Qwen), `chmod` (Qwen), `chown` (Qwen), `realpath` (Qwen), `mktemp` (Qwen), `sha256sum` (Qwen), `date` (Qwen), `env` (Qwen), `id` (Qwen), `shuf` (Qwen), `sort` (Claude), `find` (Claude), `sed` (Claude)
- **M4**: `from` (Claude; minimal, owner's request 2026-11-14 — the rest of its card in M6)
- **M6**: `to` (Claude), `sql` (Claude), `map` (Claude), `triage` (Claude; was `route`), `retry` (Claude, 0.1 subset), `gzip`, `gunzip`, `zcat`, `bzip2`, `bunzip2`, `bzcat`, `xz`, `unxz`, `xzcat`, `zstd`, `unzstd`, `zstdcat`, `tar`, `zip`, `unzip` (Claude)

## Tooling fixtures (not counted)

- [`demo`](demo.md): the M0 scaffold fixture (Claude). `catalog-check` knows it is not a catalog applet.

## Deliberately deferred (not in the 51)

`awk` (consider a fork of a Rust awk such as frawk later), `xargs` (Exec-heavy; `find -exec … +` covers most uses), `ps`/`top` (Linux `/proc`), `tar` (next), `hexdump`, `timeout`, `nohup`, `nice` (need core support for running a command with a time limit, priority or SIGHUP ignored: next batch), `[` (a second applet name for `test`).
