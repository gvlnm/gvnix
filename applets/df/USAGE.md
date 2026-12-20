# `df` usage

`gvnix df` reports the space and inode usage of file systems exactly as GNU `df` 9.4 does,
and gives every file system typed fields you can filter, sort, aggregate, route and
reformat. The options every command shares (`--sql`, `--emit`, routing, ports, `explain`)
are explained once in [../USAGE.md](../USAGE.md); this page shows them on `df`.

`df` reads no input: it is a source. Its rows are the machine's mount table, or the file
systems of the FILE operands you name.

## 1. As GNU `df`

```sh
gvnix df                         # every real mounted file system, 1K blocks
gvnix df -h                      # sizes as 4.0K 1.5G  (--H: powers of 1000)
gvnix df -T                      # add the file system type
gvnix df -i                      # inodes instead of blocks
gvnix df -a                      # pseudo, duplicate and inaccessible file systems too
                                 # (the dummy types: proc, sysfs, devpts, autofs, … and
                                 # on this reference build devtmpfs and squashfs)
gvnix df -l                      # local file systems only (remote ones hidden)
gvnix df -t ext4 -t tmpfs        # only these types            (-x nfs: not these)
gvnix df /home /dev/sda1         # the file system holding a path, or a device
gvnix df --total                 # a grand total row
gvnix df -B 1M                   # any block size: -B 1MB, -k, -m, DF_BLOCK_SIZE, …
gvnix df -P                      # POSIX output: 1024-blocks, Capacity
gvnix df --output=source,target,pcent   # exactly these columns, in this order
```

Two things worth knowing before you reach for them:

* `--output` takes **GNU's** field names (`pcent`, `ipcent`, `source`, …). The structured
  options below take the schema's names (`use_pct`, `iuse_pct`, …). They are the same
  columns.
* `-` is a file named `-`, not the stage's input: `df -` reports the file system of a file
  called `-` in the working directory, because `df` never reads input.
* The plain table has no **dummy** file system: the types of `ME_DUMMY_0` — `proc`, `sysfs`,
  `devpts`, `autofs`, `debugfs`, `fusectl`, `mqueue`, `rpc_pipefs`, `subfs`, `devfs`,
  `kernfs`, `ignore`, `none` — and, on the build every golden here is recorded from
  (Ubuntu's `coreutils 9.4-3ubuntu6.3`, which carries
  `treat-devtmpfs-and-squashfs-as-dummy-filesystems.patch`), also `devtmpfs` and `squashfs`.
  So on a machine whose `/dev` is devtmpfs, plain `df` prints no `udev /dev` row and
  `df -t devtmpfs` says `no file systems processed`. Two ways to see one: `-a` (`df.c:1623-1625`),
  or naming a file that is on it — `df /dev` prints that row, dummy though it is (`df.c:70`).
  `-l`, `-t other`, `-x` never bring one back.

Not supported, refused with a message: `--sync`, `--no-sync` (GNU's `--sync` calls
`sync(2)`, and the core has no call for a system-wide sync). Everything else in `df --help` works.

## 2. Fields

`gvnix help df --schema` lists them, and shows which your arguments leave out; every one can
be used in `--sql`, `--select`, routes and templates whatever the arguments are.

| Field | Type | |
|---|---|---|
| `source` | text | file system source — a device name, `server:/export`, or `-` when unknown |
| `fstype` | text | `ext4`, `tmpfs`, `nfs4`, … (`-`; `-T` shows the column) |
| `size` | u64 | total size **in bytes** |
| `used` | u64 | bytes used |
| `avail` | u64 | bytes available to non-privileged users |
| `use_pct` | u64 | `Use%`: the percentage of `used + avail`, rounded **up** |
| `itotal`, `iused`, `iavail` | u64 | inodes: total, used, free (`-i` shows them) |
| `iuse_pct` | u64 | `IUse%`, rounded up |
| `target` | path | mount point |
| `file` | path | the operand whose file system this row reports (NULL for a table row) |

A row is one file system, so all of it comes from one `statvfs`: `size`, `used` and
`avail` are always consistent with each other, and the bytes are never rounded to the
printed block size. The two `-` cases of GNU's table (`-` for a source it cannot name, `-`
in `Use%` for a file system that reports nothing) are `NULL` fields, not zero.

## 3. Filter, sort, aggregate

```sh
gvnix df --sql "WHERE use_pct > 80"                       # still df's own table
# Filesystem     1K-blocks      Used Available Use% Mounted on
# /dev/nvme0n1p4 441099624 397372604  21246944  95% /home
# /dev/nvme0n1p3 514937088 431073632  57632672  89% /
gvnix df --sql "ORDER BY size DESC LIMIT 3"               # the biggest three
gvnix df --sql "WHERE target LIKE '/mnt/%'"               # only the mounts under /mnt
gvnix df -T --sql "SELECT fstype, count(*) AS n, sum(size) AS bytes GROUP BY fstype ORDER BY bytes DESC"  # bytes per type, biggest first
# ext4     4    4917840773120
# tmpfs    5     241996345344
gvnix df -aT --sql "SELECT fstype, count(*) AS n, sum(size) AS bytes GROUP BY fstype ORDER BY bytes DESC"  # with -a, the dummy types join
# … and the dummy types appear: devtmpfs 1 100715991040 (that host's /dev)
gvnix df --sql "WHERE avail < 100G" --select target,avail  # bytes, not printed blocks
gvnix df --sql @almost-full                                # .gvnix/filters/almost-full.sql
```

`-t`/`-x` stay `df`'s own selection (they decide which rows exist at all). A **single**
`-t` is also pushed into the plan, so a stage behind `df` sees fewer rows; two `-t` or any
`-x` is not (`gvnix explain` says which).

## 4. Other formats

```sh
gvnix df --select source,target,size,use_pct --emit jsonl /dev  # rows as JSON; /dev shows because it is named
# {"source":"udev","target":"/dev","size":100715991040,"use_pct":0}
#         ↑ a dummy file system, printed because a FILE operand names it (see §1)
gvnix df --select target,size,used,avail --emit csv > fs.csv  # rows as CSV, to a file
gvnix df --select target,use_pct --emit 'fmt:{use_pct}% of {target}'  # any template over the fields
# 1% of /run
# 49% of /sys/firmware/efi/efivars
# (no `/dev` line: that host's /dev is devtmpfs, a dummy type — add `/dev` to the
# command or `-a` to get it, see §1)
gvnix df --emit 'fmt:{target} {size|human}'      # 94G, 1.5M: the core's own human form
gvnix df --emit jsonl | gvnix from jsonl --sql "WHERE use_pct > 50" --emit jsonl  # decode, filter, re-emit
```

`--emit` changes the *representation*; it never changes the numbers. Text keeps GNU's
table, including its column widths and its unit header.

## 5. Route in one pass

```sh
# nearly full file systems to a file, the whole table to stdout, in one read
gvnix df -T --out_NearlyFull='use_pct >= 40' --port NearlyFull=file:full.txt  # over 40% full to full.txt, the rest on stdout
# full.txt: a table of its own, with its own header

# the errors of a script of operands, as records you can act on
gvnix df /home nope --err_Missing='errno = "ENOENT"' --port Missing=file:missing.txt  # the error record goes to missing.txt
# missing.txt holds: df: nope: No such file or directory
gvnix df nope --err_Err='TRUE' --port 'Err=file:errors.jsonl?format=jsonl'  # every error record as JSON
# {"applet":"df","path":"nope","errno":"ENOENT","code":2,
#  "message":"nope: No such file or directory","lineno":null}

gvnix df --out_Big='use_pct >= 40' --port Big=fd:3 3>big.txt   # a shell descriptor
```

A file system that is not there any more, or a mount point you may not read, is reported as
a soft error with `path` set and does not end the run; exit status 1.

## 6. In pipelines

```sh
gvnix run 'df | wc -l'                              # how many file systems: 5
gvnix run 'df -T --sql "WHERE fstype = '"'"'ext4'"'"'" | cat'   # one stage's filter
gvnix df | sort -k5 -n                             # in a shell pipe: GNU sees GNU's text
```

`df` has no input port, so in a pipeline it is always a first stage.

## 7. Look before running

```sh
gvnix explain 'df --sql "WHERE use_pct > 80"'   # fields, what lowers, actions
gvnix actions df /home /data                    # one df.read, with the operands as resources
gvnix help df --schema -T -i                    # which fields those arguments show
```

## 8. Snapshots: mounts and filling disks

`df` rows are keyed by the mount point (`target`). See the shared guide's §13 (`../USAGE.md`) for where snapshots live (`u:`/`s:`) and the diff rows' fields.

```sh
gvnix df --snapshot mounts                                    # today's mounts and their use
gvnix df --diff mounts --sql "WHERE change <> 'changed'"      # a file system mounted or unmounted since
gvnix df --diff mounts --sql "WHERE field = 'use_pct' AND delta >= 10"   # 10 points fuller than then
```

## 9. Planned

- `--sync`/`--no-sync`: they need a system-wide `sync(2)` in the linkage contract; until
  then `df` refuses them rather than ignoring them.
- `FROM df()` in the full `gvnix sql` (M6).
