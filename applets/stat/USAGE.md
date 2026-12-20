# `stat` usage

`gvnix stat` reports a file — or the file system a file lives on — exactly as GNU `stat` 9.4
does, and gives the same information as a row with one typed field per attribute. The options
every command shares (`--sql`, `--select`, `--emit`, routing, ports, `explain`) are explained
once in [../USAGE.md](../USAGE.md); this page shows them on `stat`.

Every example below was run, in this directory (the times are pinned so the output can be
reproduced; `TZ=UTC`):

```sh
mkdir -p demo/docs && cd demo
printf 'first line\nsecond line\n' > notes.txt
printf 'tiny\n' > docs/todo.md
touch -d '2026-11-20 09:00:00' notes.txt docs/todo.md
ln -s notes.txt link
```

The owner and group names, the inode numbers and the file-system counters come from the
machine, so they are this machine's values.

## 1. As GNU `stat`

```sh
$ gvnix stat notes.txt                       # every attribute, in GNU's block form
  File: notes.txt
  Size: 23        	Blocks: 8          IO Block: 4096   regular file
Device: 259,5	Inode: 3673887     Links: 1
Access: (0664/-rw-rw-r--)  Uid: ( 1000/   alice)   Gid: ( 1000/   staff)
Access: 2026-11-20 09:00:00.000000000 +0000
Modify: 2026-11-20 09:00:00.000000000 +0000
Change: 2026-11-20 14:37:37.272116941 +0000
 Birth: 2026-11-20 14:37:37.271116939 +0000
```

A file that has no birth time prints ` Birth: -`, and a user or group id with no name prints
`UNKNOWN` — both are GNU's, not a gap. For a block or character device the `Device:` line
gains `Device type:`. The terse form is the fields in one line, in GNU's fixed order:

```sh
$ gvnix stat -t notes.txt                    # -t: the same fields on one terse line
notes.txt 23 8 81b4 1000 1000 10305 3673887 1 0 0 1795165200 1795165200 1795185457 1795185457 4096
```

`-c FORMAT` prints the format instead, with a newline after it; `--printf FORMAT` interprets
backslashes and adds no newline. Every directive of GNU 9.4 is there — `%n %N %s %b %B %f %F
%a %A %u %U %g %G %h %i %d %D %x %X %y %Y %z %Z %w %W %o %t %T %m %r %R %Hd %Ld %Hr %Lr` —
with printf's flags, widths and precisions (`%-10n`, `%06d`, `%.3Y`):

```sh
$ gvnix stat -c '%n %s %a %A %F' notes.txt   # -c: print only these directives, in order
notes.txt 23 664 -rw-rw-r-- regular file
$ gvnix stat --printf '%n|%i|%s\n' notes.txt link  # --printf: escapes, no trailing newline
notes.txt|3673887|23
link|3673889|9
$ gvnix stat -c '%N' link                 # %N quotes, and shows where the link goes
'link' -> 'notes.txt'
$ gvnix stat -c '%Y %.3Y %04a %m' notes.txt  # -c: seconds, seconds.nanos, mode, mount
1795165200 1795165200.000 0664 /
```

`QUOTING_STYLE` selects how `%N` quotes (`literal`, `shell`, `shell-always`, `shell-escape`,
`shell-escape-always`, `c`, `c-maybe`, `escape`, `locale`, `clocale`), and the marks of
`locale`/`clocale` are the run's locale's own, as gnulib's are.

`-L` reports the file the name reaches instead of the name itself:

```sh
$ gvnix stat -L -c '%n %F %s' link           # -L: the file the link reaches, not the link
link regular file 23
```

`-f` reports the file system: the same information as rows of a second schema,
`coreutils.stat.fs@1`, whose text form is GNU's block. The id, the name limit, the type
magic and GNU's name for that magic are the file system's own (an ext4 file system is
`ext2/ext3`, as GNU's table of the magic says):

```sh
$ gvnix stat -f .                            # -f: the file system the file lives on
  File: "."
    ID: 31688aee26cfc58 Namelen: 255     Type: ext2/ext3
Block size: 4096       Fundamental block size: 4096
Blocks: Total: 961137404  Free: 634043447  Available: 585201643
Inodes: Total: 244195328  Free: 229125100
```

Because those are rows, a query can read them, and `-f -c` computes only the fields its
directives name:

```sh
$ gvnix stat -f --sql 'SELECT path,type_name,name_max' .  # -f rows can be queried too
.	ext2/ext3	255
```

`-` is the stage's input, not a file named `-`. Errors are GNU's words and exit 1; a file
that cannot be reported does not stop the others:

```sh
$ gvnix stat nope notes.txt                  # a missing file errors; the rest still print
stat: cannot statx 'nope': No such file or directory
  File: notes.txt
  …
$ gvnix stat -c '%9' notes.txt               # an unknown directive is a usage error, exit 1
stat: ‘%9’: invalid directive
$ gvnix stat --cached=never notes.txt     # out of scope (spec card §3)
stat: option '--cached' is not supported by gvnix yet
$ gvnix stat -c '%C' notes.txt            # SELinux: no API for the label
stat: option '%C' is not supported by gvnix yet
```

## 2. Fields

One row per operand, in the order the operands were given. `gvnix help stat --schema ARGS…`
prints the schema *for those arguments*, marking the fields the arguments leave out; with no
arguments it describes a plain `stat`. (That page's third column names the platform set each
field is available on; it is left out of this copy.)

```
coreutils.stat@1
  path             Path       Free      the operand as given
  kind             Str        Stat      file/dir/symlink/fifo/socket/block/char/other
  size             U64        Stat      size in bytes
  blocks           U64        Stat      allocated blocks, in 512-byte units (st_blocks)
  io_block         U64        Stat      optimal I/O transfer size (st_blksize)
  dev              U64        Stat      device number (st_dev)
  inode            U64        Stat      inode number
  nlink            U64        Stat      number of hard links
  mode             Mode       Stat      permission bits
  mode_str         Str        Stat      `-rw-r--r--` rendering: the file type letter and the bits
  uid              U64        Stat      owner user id
  gid              U64        Stat      owner group id
  owner            Str        Lookup    owner user name (Null when the id has none)
  group            Str        Lookup    owner group name (Null when the id has none)
  atime            Time       Stat      time of last access
  mtime            Time       Stat      time of last data modification
  ctime            Time       Stat      time of last status change
  btime            Time       Stat      time of file birth; Null when the file system has none
  target           Path       Stat      symlink target (Null for anything else)
  rdev             U64        Stat      the device the file stands for (st_rdev); Null unless it is a block or character device
  mount            Path       Lookup    the mount point the file lives on (`%m`)
```

`rdev` and `mount` are spec card §4's rows 20-21 (they carry `%t %T %r %R` and `%m`;
this branch asked for them in CONTRACT_REQUEST.md §3 and the card took them).

With `-f` the rows are a different shape, card §4.0's. `gvnix help stat --schema -f` prints
it; that is where its text comes from too, so a query and a format cannot disagree:

```
coreutils.stat.fs@1
  path             Path       Free      the operand, as given (`%n`)
  fsid             U64        Stat      file system id (GNU prints `%i` in hex)
  name_max         U64        Stat      longest file name on this file system (`%l`, `f_namelen`)
  fs_type          U64        Stat      the file system type's magic (`%t`, `f_type`); Null where `statvfs` has no `f_type` (off Linux)
  type_name        Str        Stat      GNU's name for that magic (`%T`); `UNKNOWN (0x…)` for a magic its table does not know
  io_size          U64        Stat      optimal transfer size of the file system (`%s`, `f_bsize`)
  block_size       U64        Stat      fundamental block size (`%S`, `f_frsize`, or `f_bsize` when that is 0)
  blocks           U64        Stat      total allocated blocks (`%b`, `f_blocks`)
  blocks_free      U64        Stat      free blocks (`%f`, `f_bfree`)
  blocks_avail     U64        Stat      blocks available to an unprivileged user (`%a`, `f_bavail`)
  files            U64        Stat      total inodes/file entries (`%c`, `f_files`)
  files_free       U64        Stat      free inodes (`%d`, `f_ffree`)
```

Field 4 is named `fs_type` where the card's table writes `type`: a schema field is a Rust
identifier and `type` is a keyword — CONTRACT_REQUEST.md §7 asks the macro for it. The
name is the API's own for the value (`FsStats::fs_type`), so `--sql "SELECT fs_type,
type_name"` reads the same thing either way.

Which fields exist depends on the **arguments**, not on the query: no options → all of them;
`-t` → the fields of the terse format; `-c`/`--printf` → exactly the fields its directives
name. `--select`/`--sql`/a route/`--emit 'fmt:…'` naming a field adds it back
(*pushdown*, [../USAGE.md](../USAGE.md) §1) only for a name the schema has — `stat`'s name
is `path`, and `name` is not a field:

```sh
$ gvnix stat notes.txt --select name,size --emit jsonl  # 'name' is not a field: the error lists them
stat: --select 'name,size': column 8: unknown field 'name' (fields: path, kind, size, blocks, io_block, dev, inode, nlink, mode, mode_str, uid, gid, owner, group, atime, mtime, ctime, btime, target, rdev, mount)
```

The text is rendered **from these rows** by the applet's own formatter, so `gvnix stat -c …`
and the row path cannot disagree: the directives read the same fields a query reads.

## 3. Filter, sort, aggregate

A fragment always reads the applet's output — write the columns, not `FROM stat`:

```sh
$ gvnix stat notes.txt docs --sql "SELECT path, size ORDER BY size DESC"  # sort rows by size
docs	4096
notes.txt	23
$ gvnix stat notes.txt docs --sql "SELECT path WHERE size >= 5"  # keep rows by size
docs
$ gvnix stat . docs notes.txt link --sql "SELECT COUNT(*) AS entries"  # count the operands
4
```

`WHERE` is evaluated after the rows exist (`stat` reports a `filter_pushdown: None`): every
value comes from one `statx` call per operand, so there is no work before a row to skip. A
sort on a field a query names still computes that field for every operand.

## 4. Other formats

```sh
$ gvnix stat notes.txt link --select path,size --emit jsonl  # rows as JSON lines
{"path":"notes.txt","size":23}
{"path":"link","size":9}
$ gvnix stat notes.txt docs --select path,size,mode_str --emit csv  # rows as CSV
path,size,mode_str
notes.txt,23,-rw-rw-r--
docs/todo.md,5,-rw-rw-r--
$ gvnix stat notes.txt docs --emit 'fmt:{path} {size}'  # any template over the row's fields
notes.txt 23
docs 4096
```

Times are the instant as nanoseconds since the epoch in JSON, and GNU's `%Y`-style seconds
when `stat`'s own text renders them. `btime` is `null` where the file system has no birth
time; `rdev` is `null` unless the file is a device.

A time in its *human* form — `%x %y %z %w`, and the default format's `Access:`, `Modify:`,
`Change:` and `Birth:` lines — is printed in the run's zone, found the way glibc finds one:
`TZ` as a zone file under `TZDIR` (which is `/usr/share/zoneinfo` when `TZDIR` is unset),
as an absolute path, or as a POSIX string such as `EST5EDT,M3.2.0,M11.1.0`; and
`/etc/localtime` when `TZ` is not set. The epoch forms — `%X %Y %Z %W`, `-t`, and the
`Time` fields of `--select` — are the instant itself and read the same in every zone.

```sh
$ TZ=America/New_York gvnix stat -c '%y' notes.txt   # one file, another zone
2026-11-20 04:00:00.000000000 -0500
$ TZ=Asia/Kolkata gvnix stat -c '%y' notes.txt  # +0530 in Kolkata
2026-11-20 14:30:00.000000000 +0530
$ TZ=America/New_York gvnix stat notes.txt --select mtime --emit jsonl  # a Time field: epoch ns
{"mtime":1795165200000000000}
```

Both human forms are what the machine's GNU `stat` 9.4 prints for the same file: the zone
comes from the core (`ParseCtx::tz`, api-0.92), which is the same rule GNU's `localtime_r`
follows. `TZ=UTC` is what the examples at the top of this page run under.

## 5. Route in one pass

```sh
$ gvnix stat -c '%n %s' --out_Big='size > 100' --port Big=file:big.txt notes.txt docs  # rows over 100 bytes go to big.txt
$ cat big.txt
notes.txt 23
docs 4096
$ gvnix stat --err_Missing="errno = 'ENOENT'" --port Missing=file:missing.txt nope notes.txt  # the ENOENT record goes to missing.txt
  File: notes.txt
  …                                    # only the rows that were not routed
$ cat missing.txt
stat: cannot statx 'nope': No such file or directory
```

The error records carry their errno and exit code, which is what makes `--err_…` possible
(`errno = 'ENOENT'`, `'EACCES'`). `stat` reads; nothing is written by it.

## 6. In pipelines

`stat` reads no input port — its rows come from its operands — so in a pipeline it is a
source, and it drops the bytes in front of it:

```sh
$ gvnix stat notes.txt docs link --printf '%n\n' | gvnix wc -l  # text output pipes into the next stage
3
$ gvnix stat notes.txt docs --select path,size | gvnix cut -f2  # rows pipe as tab-separated fields
23
4096
```

With a file on its input edge, use the operand `-` only where GNU does (`stat -` describes
the stage's own input — a pipe, a terminal, a redirected file — not a file named `-`).
Stopping the next stage stops `stat` at once: `stat notes.txt docs link | head -n 1` reads
one file's attributes and exits.

## 7. Look before running

```sh
$ gvnix stat . --select path,size --explain  # show the plan and actions, run nothing
stage 1: stat . --select path,size --explain
  runs: in process
  input: bytes
  output: rows coreutils.stat {path, size}
  lowering: opaque
  + query: --select 'path,size'
    plan: Applet > Project
    output: gvnix.query {path, size} as fields separated by tabs
actions:
  stat.read (Read) .
```

One action, `stat.read` (`Read`), whose resources are the operand paths — that is what an
auth policy and any "what would this do?" question sees. `-` is not a path, and
`--help`/`--version` read nothing, so they carry no resources. The lowering is `opaque`: the
core plans around `stat` as one unit. `gvnix help stat --schema ARGS…` and
`gvnix help stat --actions` print the two tables.

## 8. Snapshots: watch a few important files

`stat` rows are keyed by `path`; `stat` needs no read permission on the file. See the shared guide's §13 (`../USAGE.md`) for where snapshots live (`u:`/`s:`) and the diff rows' fields.

```sh
gvnix stat /etc/passwd /etc/shadow /etc/sudoers --snapshot s:auth   # as root: the baseline of the auth files
gvnix stat /etc/passwd /etc/shadow /etc/sudoers --diff s:auth --diff-ignore atime,ctime   # mode, owner, size, mtime changes
gvnix stat /etc/passwd /etc/shadow /etc/sudoers --diff s:auth --sql "WHERE field IN ('mode', 'uid', 'gid')" --fail-on-change   # exit 1 on a permission change
gvnix stat /etc/shadow /etc/sudoers --sql "SELECT path, octal(mode) AS mode, owner WHERE has_mode(mode, '/o+rw')"   # readable or writable by others: should print nothing
```

## 9. Planned

Asked in [CONTRACT_REQUEST.md](CONTRACT_REQUEST.md); each row says what is missing today and
what the applet does meanwhile.

| What | Today | Blocked on |
|---|---|---|
| `-f`'s type named `type` (card §4.0) | the field is `fs_type`: `define_schema!` takes a Rust identifier and `type` is a keyword | a schema macro that can spell a keyword field (§7) |
| `%t`/`%T` off Linux | `?`: the platform's `statvfs` has no type magic, and GNU's `%t` answers `?` in the same case | — (unobservable on Linux, where the suites run) |
| `%C` (the SELinux label), `--cached` | refused: `option '%C' is not supported by gvnix yet` (spec card §3) | out of scope for this milestone |
| A `%N` that quotes with the run's locale's marks | the codeset decides, by reading `LC_ALL`/`LC_CTYPE`/`LANG` in the applet (§4) | a locale query the core offers applet stages |
| `%t %T %r %R %m` on a non-Linux platform | the fields exist and the directives are implemented; the values are what that platform's `statx`/mount table gives — the golden and differential suites run on Linux | — |
