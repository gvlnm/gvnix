# `locate` usage

`gvnix locate` finds paths in a database that `gvnix updatedb` wrote, with the same options
and the same answers as Ubuntu 24.04's `plocate 1.1.19`, and gives every match typed fields
you can filter, sort, aggregate, route and reformat. The options every command shares
(`--sql`, `--select`, `--emit`, routing, ports, `explain`) are explained once in
[../USAGE.md](../USAGE.md); this page shows them on `locate`.

`locate` reads no input: it is a source. Its rows are the paths in one database file, in
the order that file stores them.

## 1. As GNU `locate`

```sh
gvnix locate main.rs             # every stored path containing "main.rs"
gvnix locate src main            # both patterns must match the same path (AND)
gvnix locate -b README.md        # match the file name, not the whole path  (-w: the whole)
gvnix locate -i 'ünï'            # case-insensitively (bytes folded, not just ASCII)
gvnix locate '*.rs'              # a pattern with * ? [ is a glob over the whole path
gvnix locate -r '^/tmp/lfx/t/[A-Z]$'   # basic regexp (-r); --regex is the extended form
gvnix locate -c tmp              # count the matches instead of printing them
gvnix locate -l 5 tmp            # stop after five (also accepted: -n 5)
gvnix locate -0 tmp | xargs -0 less     # NUL-delimited, so names with newlines survive
gvnix locate -N tmp              # print the bytes, never shell-quoted
gvnix locate -e tmp              # print only the paths that still exist
gvnix locate -d ~/snap.db tmp    # a database of your own, or several: -d a.db:b.db
gvnix locate --help              # plocate's option block, with gvnix's database line
```

Nothing else is read: no config file, no `PRUNEPATHS`, no `updatedb.conf`. What is in the
database is what `updatedb` decided (see `applets/updatedb/USAGE.md`), and a name hidden
from it — `node_modules`, `/proc`, `/sys` by default — is not findable here either.

## 2. Which database

Without `-d`, `locate` searches the **newest weekly database in your own place**:
`$GVNIX_HOME/locate/<YYYY>-W<NN>.sqlite` (or `.sqlite.zst`), which is where `gvnix updatedb`
writes. The system-wide database is not read yet: the core's root-run query service is what
will serve it, and until then a database that exists only there is `no database: run 'gvnix
updatedb' first`. A database older than eight days is still searched, with

```
warning: /home/you/.gvnix/locate/2025-W49.sqlite: the database is 31 days old
```

on stderr first — plocate has no such warning, and `gvnix updatedb` is what refreshes it.

## 3. The rows are queryable

Every match is a row of `gvnix.locate@1`: `path`, `name`, `depth`, `kind`, `size`, `mode`,
`uid`, `gid`, `mtime`, `ctime`, `inode`, `nlink`, `target`. That is what makes the shared
options mean something on a filename search:

```sh
gvnix locate --emit jsonl --select name,size tmp        # fields as JSON, not paths
gvnix describe locate tmp                            # the schema of the rows, as JSON
gvnix locate --sql "WHERE size > 1G ORDER BY mtime DESC" --emit jsonl --select path,mtime ''  # biggest first; '' matches everything
gvnix locate --sql "SELECT count(*) AS deep_dirs WHERE kind = 'dir' AND depth > 4" ''  # how many deep directories there are
gvnix locate -l 1000 --out_Big="size > 100000000" --port Big=file:big-paths.txt tmp  # paths over 100 MB to big-paths.txt
gvnix locate --explain tmp                              # what would run, and on which file
```

An empty pattern searches the whole database, which is what a `--sql` query over it wants.
The `WHERE` terms on those ten fields reach the file read itself, so a query for one huge
file does not first build a row per path.

## 4. Not supported

`-S`/`--statistics` (mlocate's, not plocate's) and `-v`/`--verbose` are refused the way
plocate refuses them. Regex errors print plocate's line, `Error when compiling regex …`, and the
reason text is the core's regex library's. See `NOTES.md` for every difference measured.
