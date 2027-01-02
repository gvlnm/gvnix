# `tar`

Puts files and folders into one archive, lists what is in one, and unpacks it. Compatible with GNU tar.

```console
$ gvnix tar czf site.tar.gz site/          # pack a folder
$ gvnix tar tf site.tar.gz                 # what is in it?
$ gvnix tar xf site.tar.gz                 # unpack it here
$ gvnix tar xf site.tar.gz -C /srv         # or there
$ gvnix tar xf site.tar.gz site/index.html # only this
$ gvnix tar -caf logs.tar.zst --exclude='*.tmp' logs/
```

`-z` is gzip, `-j` bzip2, `-J` xz and `--zstd` zstd. With `-a` the ending of the archive's name decides. For reading you need none of
them: the kind is recognised, from a pipe, too. No other program is needed for any of this.

## Unpacking is safe

An archive from somewhere else can hold names like `../../etc/passwd`, or a link that leads out of the folder and then a file that
goes through it. gvnix writes nothing outside of the folder you unpack into:

- a leading `/` is cut off, and a member with `..` in its name is not unpacked;
- links in the folder are replaced, never followed, whether they came with the archive or were there before;
- a file is readable only by you until it is complete; when something fails or you press Ctrl-C, the unfinished one goes;
- set-user-ID bits come only with `-p`, or for root together with the owner.

`-P` switches the first two off. Use it only for archives you made yourself.

Files that are there already are replaced. `-k` keeps them and says so, `--skip-old-files` keeps them silently, and
`--keep-newer-files` replaces only older ones.

## The list as rows

`tar -t` prints names, `tar -tv` long lines. Asked for data, it gives one row for each member:

```console
$ gvnix tar -tf site.tar.gz --sql "SELECT path, size WHERE kind = 'file' ORDER BY size DESC LIMIT 10"
$ gvnix tar -tf site.tar.gz --sql "SELECT owner, count(*) AS files, sum(size) AS bytes GROUP BY owner"
$ gvnix tar -tf release.tar --emit jsonl
$ gvnix tar -tf backup.tar --snapshot monday
$ gvnix tar -tf backup.tar --diff monday   # what is new, gone or changed in it
```

| Field | |
|---|---|
| `archive`, `path` | the archive, and the member's name in it |
| `kind` | `file`, `dir`, `symlink`, `hardlink`, `fifo`, `char`, `block` and others |
| `size`, `stored` | bytes of the file, and how many of them are in the archive (less for a file with holes) |
| `mode`, `uid`, `gid`, `owner`, `group`, `mtime` | as stored |
| `target` | where a link leads |
| `format`, `flag`, `offset` | `gnu`, `ustar`, `pax` or `v7`; the letter of the kind; where the member starts |
| `major`, `minor` | numbers of a device |

To find what would be dangerous in an archive before you unpack it:

```console
$ gvnix tar -tf strange.tar --sql "SELECT path, kind, target WHERE path LIKE '/%' OR path LIKE '%..%' OR target LIKE '/%' OR target LIKE '%..%'"
```

## The same archive from the same files

```console
$ gvnix tar --sort=name --mtime=@0 --owner=:0 --group=:0 --numeric-owner -cf same.tar src/
```

## Status

| | |
|---|---|
| 0 | done |
| 1 | a file changed while it was stored |
| 2 | an error: a file or member that is missing or could not be stored or made, a damaged archive, options that do not fit together |
| 64 | an option that does not exist |

What differs from GNU tar: [NOTES.md](NOTES.md).
