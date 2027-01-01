# `gunzip`

Unpacks `.gz` files, each in its own place.

```console
$ gvnix gunzip report.txt.gz       # report.txt takes its place
$ gvnix gunzip report.txt          # the same: the suffix is added
$ gvnix gunzip -c a.gz | head      # print it, keep the file
$ gvnix gunzip -N backup.gz        # under the name and time stored in the file
```

It is `gzip -d`, with all its options.

## The contents as rows

`gunzip -l` prints gzip's table. Asked for data, it gives one row for each file:

```console
$ gvnix gunzip -l *.gz --sql "SELECT name, size, packed_size WHERE size > 1e6 ORDER BY size DESC"
$ gvnix gunzip -l *.gz --emit jsonl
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
