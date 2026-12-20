# `find` usage

`gvnix find` searches a directory tree exactly as GNU `find` 4.9 does, and gives every
entry it prints typed fields you can filter, sort, aggregate, route and reformat. The
options every command shares (`--sql`, `--select`, `--emit`, routing, ports, `explain`)
are explained once in [../USAGE.md](../USAGE.md); this page shows them on `find`.

## 1. As GNU `find`

```sh
gvnix find                              # everything under ., one path per line
gvnix find src -name '*.rs'             # -iname: ignoring case; -path/-ipath: the whole path
gvnix find . -type f,l                  # f d l p s b c, comma-separated; -xtype: after links
gvnix find . -size +1M -size -1G        # c w b k M G; rounded up to the unit
gvnix find . -mtime -1                  # changed in the last day; -mmin, -atime, -ctime, -amin, -cmin
gvnix find . -daystart -mtime 0         # today, from its start in the run's zone
gvnix find . -newer stamp               # -anewer, -cnewer, -newerXY (X,Y in a B c m; Y=t: a date)
gvnix find . -newermt '2025-12-31 12:00'      # read in the run's zone (`TZ`, `TZDIR`)
gvnix find . -newermt 'TZ="UTC" 2025-12-31 12:00'   # a zone named in the string wins
gvnix find . -user alice -perm -u=x     # -group, -uid, -gid, -nouser, -nogroup; -perm MODE, -MODE, /MODE
gvnix find . -links +1 -samefile a      # -inum; -readable, -writable, -executable; -empty
gvnix find . -regex '.*\.\(c\|h\)'      # emacs syntax; -regextype posix-extended|posix-basic|…; -iregex
gvnix find . -maxdepth 2 -mindepth 1    # -depth (children first), -xdev (one file system)
gvnix find . -path ./target -prune -o -name '*.rs' -print  # skip target/; -o is the other branch
gvnix find . \( -name a -o -name b \) ! -type d    # -a -and -o -or ! -not ( ) ,
gvnix find . -name core -quit           # stop at the first match
gvnix find -L . -type l                 # follow every link (-H: only the start points; -P: none)
gvnix find . -print0                    # NUL after each path
gvnix find . -printf '%p %s %TY-%Tm-%Td\n'   # most GNU directives; -fprintf FILE FMT
                                        # %TY %Tm %Td %TH %TM %TS %T@ %Tz %TZ: the run's zone
gvnix find . -ls                        # ls -dils style lines; -fls FILE
gvnix find . -name '*.tmp' -delete      # implies -depth
gvnix find . -name '*.c' -exec wc -l {} +       # {} ; runs once per file; -execdir in its directory
gvnix find . -fprint list.txt           # -fprint0 FILE
```

Not supported yet, refused with a message: `-ok`, `-okdir` (they ask on the terminal),
`-fstype`, `-context`, `-D`, `-files0-from`, `-printf %F` and `%Z`.

## 2. Fields

`gvnix help find --schema` shows them. When the expression's only output is `-print` (or
only `-print0`), each printed entry is a row of `gvnix.find@1`:

| Field | Type | |
|---|---|---|
| `path` | Path | the path as printed |
| `name` | Path | the base name (`-name` matches it) |
| `depth` | U64 | levels below the start point |
| `kind` | Str | file, dir, symlink, fifo, socket, block, char, other |
| `size` | U64 | bytes |
| `mode` | Mode | permission bits (Unix) |
| `uid`, `gid` | U64 | owner and group ids (Unix) |
| `owner`, `group` | Str | their names, Null when the id has none |
| `mtime`, `atime`, `ctime`, `btime` | Time | btime: Null where the file system has none |
| `inode`, `nlink` | U64 | (Unix) |
| `target` | Path | a symlink's target, Null otherwise |

Without `--sql` or `--select` the text is GNU's. With `-printf`, `-ls` or `-exec` the
output is text lines (fields `line`, `lineno`), as for any text producer.

## 3. gvnix features on `find`

```sh
gvnix find src --sql "SELECT path, size WHERE size > 10K ORDER BY size DESC LIMIT 10"  # the ten biggest files under src
gvnix find . -type f --sql "SELECT kind, count(*), sum(size) GROUP BY kind"  # totals per file kind
gvnix find . --select "name, mtime" --emit jsonl  # rows as JSON lines
gvnix find . -type f --out_Big="size > 1M" --port Big=file:big.txt   # the rest on stdout
gvnix find . -printf '%s %p\n' --sql "WHERE line LIKE '%.log'"          # text lines
```

A `WHERE` on `path`, `name` or `depth` is tested before the entry is `stat`ed, so entries
it rejects cost no `stat` (spec card §4.3). It never prunes the walk: a directory the
query drops is still searched. When the expression has side effects (`-prune`, `-delete`,
`-exec`, `-fprint`…) every entry is still evaluated, and the query only filters the rows.

## 4. Snapshots: what changed, set-uid files

`--snapshot NAME` stores the rows (keyed by `path`); `--diff NAME` later prints what was added,
removed or changed, field by field. See the shared guide's §13 (`../USAGE.md`) for where snapshots live (`u:`/`s:`) and the diff rows' fields.

```sh
gvnix find /usr/bin -type f --snapshot bins                  # every program: path, mode, owner, size, mtime, inode
gvnix find /usr/bin -type f --diff bins --diff-ignore atime   # added, removed, changed since then
gvnix find /usr/bin -type f --diff bins --sql "WHERE field IN ('mode', 'uid', 'gid')"   # permission or owner changes only
gvnix find /usr/bin -type f --sql "SELECT path, owner, octal(mode) AS mode WHERE has_mode(mode, '/6000')"   # set-uid/set-gid programs, bits as 4755
gvnix find /usr/bin -type f --diff bins --sql "WHERE field = 'mode' AND has_mode(new, '/6000') AND NOT has_mode(old, '/6000')"   # one that gained set-uid/set-gid
sudo gvnix find / -xdev -type f -perm /6000 --snapshot s:suid   # root: the set-uid/set-gid files, system baseline
sudo gvnix find / -xdev -type f -perm /6000 --diff s:suid --fail-on-change   # exit 1 when one appears or changes
sudo gvnix find /etc /usr -xdev -perm -o+w ! -type l --diff s:world-writable --fail-on-change   # newly writable by anyone
```

`has_mode(mode, BITS)` tests bits as `-perm` does (`'4000'` or `'u+s'`, `'o+w'`, `'/6000'` for
any) and reads a diff row's octal `old`/`new` too; `octal(mode)` prints `4755`. A file that
gains set-uid is `added` among the `-perm /6000` rows; a replaced one keeps its path
and changes `size`, `mtime` or `inode` (`sha256sum --diff` compares the bytes). Run the `/`
checks as root: an unreadable directory also makes `find` exit 1.

## 5. Planned

- `-ok`/`-okdir` once gvnix has a terminal prompt service; `-files0-from`; `-fstype`
  and `%F` (the mount table); quoting of unusual names when the output is a terminal.
- `stat` through an open directory (`fstatat`, as GNU's fts), a little faster on trees.
