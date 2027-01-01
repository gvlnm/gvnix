# `zcat`

Prints what is in `.gz` files.

```console
$ gvnix zcat log.1.gz | grep -c error
$ gvnix zcat -f log log.1.gz       # the first is not packed: -f copies it
```

It is `gzip -cd`: nothing is written to the disk, no file is changed.

## The contents as rows

`zcat -l` prints gzip's table. Asked for data, it gives one row for each file:

```console
$ gvnix zcat -l *.gz --sql "SELECT name, size, packed_size WHERE size > 1e6 ORDER BY size DESC"
$ gvnix zcat -l *.gz --emit jsonl
```

| Field | |
|---|---|
| `archive` | the packed file |
| `name` | what it is called unpacked; with `-N` the stored name |
| `packed_size`, `size` | bytes packed and unpacked, all pieces of the file counted |
| `ratio` | percent saved |
| `mtime` | the time of the packed file; with `-N` the stored one |
| `method`, `members`, `crc` | `deflate`; how many packed pieces; checksum of the last one |

The sizes are counted by unpacking the file, so a long list takes a while. For several gzip files put
together the rows count them all; the table shows the last one, as gzip's does.

## Status

| | |
|---|---|
| 0 | done |
| 1 | an error: a file that is missing, damaged, not packed |
| 2 | a warning: a file was passed over, or has something after its end |

What differs from GNU gzip: [NOTES.md](NOTES.md).
