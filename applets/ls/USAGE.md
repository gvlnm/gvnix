# `ls` usage

`gvnix ls` lists directory contents exactly as GNU `ls` 9.4 does, and gives every entry
typed fields you can filter, sort, aggregate, route and reformat. The options every
command shares (`--sql`, `--emit`, routing, ports, `explain`) are explained once in
[../USAGE.md](../USAGE.md); this page shows them on `ls`.

## 1. As GNU `ls`

```sh
gvnix ls                         # names, in columns on a terminal, one per line otherwise
gvnix ls -la                     # long format, hidden entries too (-A: without . and ..)
gvnix ls -lh /var/log            # sizes as 4.0K 1.5M  (--si: powers of 1000)
gvnix ls -lS                     # largest first        (-t newest first, -X by extension,
                                #                        -v version order, -U unsorted, -r reverse)
gvnix ls -R src                  # recursive, one block per directory
gvnix ls -d */                   # directories themselves, not their contents
gvnix ls -F                      # / * @ | = after names  (-p: / after directories only)
gvnix ls -1i                     # one per line with inode numbers  (-s: allocated blocks)
gvnix ls -ln                     # numeric uid/gid  (-g without owner, -o without group, -G no group)
gvnix ls -l --time=birth         # show birth time (atime/-u, ctime/-c, mtime)
gvnix ls -l --time-style=long-iso    # full-iso, long-iso, iso, locale, +%Y-%m-%d
gvnix ls --full-time                # the same, to the nanosecond, as +FORMAT allows
gvnix ls --group-directories-first  # directories listed before files
gvnix ls -Q                      # "quoted"; --quoting-style=literal|shell|shell-always|shell-escape|c|escape
gvnix ls -w 60                   # output width (COLUMNS is read too)
gvnix ls --color=auto            # colours on a terminal, from LS_COLORS; --color=always also into a pipe
gvnix ls --icons=auto            # an icon before each name, on a terminal with a Nerd Font; GVNIX_ICONS=emoji: emoji
gvnix ls -L                      # follow symlinks  (-H: only those on the command line)
```

Sorting follows the locale (`LC_ALL=en_US.UTF-8` sorts like GNU, ignoring case and
punctuation at first); `C`, `POSIX` and `C.UTF-8` sort by bytes. Not supported yet, refused
with a message: `-x`, `-m`, `--format`, `--hyperlink`, `-Z`, `-k`, `--block-size`,
`-D`, `--indicator-style`, `--hide`, `-I`, `-B`, `--zero`, `--author`.

## 2. Fields

`gvnix help ls --schema -l` shows them; every one can be used in `--sql`, `--select`, routes
and templates, with or without the option that normally shows it.

| Field | Type | |
|---|---|---|
| `name` | path | entry name as listed |
| `path` | path | path relative to the operand (`./logs/app.log` with `-R`) |
| `dir` | path | the directory being listed (empty for file operands) |
| `kind` | text | `file`, `dir`, `symlink`, `fifo`, `socket`, `block`, `char`, `other` |
| `size` | u64 | bytes |
| `blocks` | u64 | allocated 1K blocks |
| `mode`, `mode_str` | mode, text | permission bits, `-rw-r--r--` |
| `nlink`, `inode` | u64 | |
| `uid`, `gid`, `owner`, `group` | u64, text | |
| `mtime`, `atime`, `ctime`, `btime` | time | `btime` is NULL where the file system has none |
| `target` | path | a symlink's target (NULL otherwise) |
| `indicator`, `target_indicator` | text | what `-F` appends |
| `major`, `minor` | u64 | device numbers (NULL unless a device) |
| `color_key`, `target_color_key` | text | the `LS_COLORS` key of the entry and of a link's target: `di`, `ln`, `ex`, `fi`, … |

## 3. Filter, sort, aggregate

```sh
gvnix ls -l --sql "SELECT name, size WHERE size > 1M ORDER BY size DESC LIMIT 5"  # the five largest files
gvnix ls -l --sql "WHERE kind = 'dir'"                     # still ls -l text
gvnix ls -l --sql "WHERE mtime < now() - 7d" logs          # older than a week
gvnix ls -lh --sql "WHERE mtime >= now() - 7d AND name LIKE '%.log'" logs  # recent .log files, ls -lh text
gvnix ls --sql "WHERE size > 1M"                           # no -l needed: size is computed
gvnix ls -A --sql "WHERE name LIKE '.%'" --select name     # dot files only
gvnix ls -l --sql "WHERE owner <> 'root' AND mode_str LIKE '%w%'"  # world-writable, not root's
gvnix ls -R --sql "WHERE kind = 'file' AND regexp_expr(name, '/\.(rs|toml)$/ and not /^test/')" --select path  # regexp_expr: /re/, and, not
gvnix ls --sql "SELECT kind, count(*) AS n GROUP BY kind"  # how many entries of each kind
# file   11
# dir    2
gvnix ls -R --sql "SELECT ext(name) AS ext, count(*) AS n, sum(size) AS bytes
                  WHERE kind = 'file' GROUP BY ext(name) ORDER BY bytes DESC"  # bytes per extension
# log    2   3148228
# bin    1   1200000
# …
gvnix ls -l --sql @big                # .gvnix/filters/big.sql holds: WHERE size > 100M
```

**With `-R`, a `--sql ORDER BY` sorts across directories.** The text keeps the first
header; a row from another directory is shown by its path, and no empty headers follow
(ls's own `-S` / `-t` sort inside each directory instead):

```sh
gvnix ls -R --sql "WHERE kind = 'file' ORDER BY size DESC LIMIT 3"  # ORDER BY sorts across directories
# .:
# ./logs/app.log
# data.bin
# ./logs/old.log
gvnix ls -R --sql "WHERE kind = 'file' ORDER BY size DESC LIMIT 10" --select path,size  # the ten biggest, as columns
gvnix ls -R --emit 'fmt:{size|human:>6}  {path}' --sql "WHERE kind = 'file' ORDER BY size DESC"  # a template over the same rows
#   3.0M  ./logs/app.log
#   1.2M  ./data.bin
#   2.5K  ./logs/old.log
```

## 4. Other formats

```sh
gvnix ls -l --emit jsonl --select name,size,mtime src  # rows as JSON lines
# {"name":"lib.rs","size":11,"mtime":1794658853268983431}     (times: nanoseconds)
gvnix ls --select name,mode_str,owner,size --emit tsv src  # rows as TSV
gvnix ls -R --emit csv --sql "WHERE kind = 'file'" --select path,size > files.csv  # every file, as a CSV file
gvnix ls --emit 'fmt:{mode_str} {owner:<6} {mtime|iso} {name}' src  # any template over the fields
# -rw-rw-r-- alice   2026-11-14T12:20:53.268983431Z lib.rs
gvnix ls -l --emit msgpack | gvnix from msgpack --sql "WHERE size > 0" --emit jsonl  # decode, filter, re-emit
```

## 5. Route in one pass

```sh
# big files to stdout, logs to logs.txt, unreadable directories to perm.txt
gvnix ls -R --sql "WHERE kind = 'file' AND size > 1M AND mtime >= now() - 7d" \
  --emit 'fmt:{path}' \
  --out_Logs='name LIKE "%.log"' --port Logs=file:logs.txt \
  --err_Perm='errno = "EACCES"'  --port Perm=file:perm.txt > big.txt  # three destinations, one walk

gvnix ls -R --out_Big='size > 1M' --port Big=fd:3 3>big.txt      # a shell descriptor
gvnix ls -l --out_All+=TRUE --port 'All=file:listing.jsonl?format=jsonl' # a JSONL copy, text on stdout
gvnix ls --port 'out=file:list.jsonl?format=jsonl'                      # stdout itself as a file
gvnix ls -R --routes @tidy                                             # rules kept in .gvnix/routes/tidy.yml
```

Error records carry `applet`, `path`, `errno` (`ENOENT`, `EACCES`, …), `code`, `message`.

## 6. In pipelines

```sh
gvnix run 'ls -l | cut -f name,size --sql "WHERE size > 1M"'   # cut reads ls's fields by name
gvnix run 'ls -R --sql "WHERE kind = '"'"'file'"'"'" --select path | wc -l'   # count files
gvnix ls -l --sql "WHERE size > 1M" | sort -k5n                # in a shell pipe: GNU text
```

## 7. Look before running

```sh
gvnix explain 'ls -l --sql "WHERE size > 1M" | wc -l'    # fields, pushdown, actions
gvnix ls -R /data --dry-run --stats                       # authorized, not run
gvnix actions ls -lR /data                                # ls.read on /data, recursive
```

## 8. Snapshots: what changed in a directory

`ls -l` rows are keyed by `path`. See the shared guide's §13 (`../USAGE.md`) for where snapshots live (`u:`/`s:`) and the diff rows' fields.

```sh
gvnix ls -la ~/.ssh --snapshot ssh                            # the keys and their modes today
gvnix ls -la ~/.ssh --diff ssh --diff-ignore atime --fail-on-change   # authorized_keys grew? exit 1
gvnix ls -l /etc --diff etc --sql "WHERE change <> 'changed'" --select change,key   # names added or removed
gvnix ls -l /etc --diff etc --sql "WHERE field = 'mode_str'"  # permission changes, as -rw-r--r-- text
gvnix ls -l /usr/bin --sql "WHERE has_mode(mode, '/6000')" --select name,mode_str,owner   # set-uid/set-gid programs here
```

## 9. Planned

- Per-directory `ORDER BY` for `-R` text (to be decided; today it sorts across directories).
- The refused GNU options above.
- `FROM ls('/data')` in the full `gvnix sql` (M6).
