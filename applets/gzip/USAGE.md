# `gzip`

Packs files, each in its own place: `report.txt` becomes `report.txt.gz`. Compatible with GNU gzip.

```console
$ gvnix gzip report.txt            # report.txt.gz takes its place
$ gvnix gzip -k report.txt         # both stay
$ gvnix gzip -d report.txt.gz      # and back; also: gvnix gunzip report.txt.gz
$ gvnix gzip -9 -c log > log.gz    # to standard output, as small as it gets
$ gvnix gzip -t *.gz               # are they whole?
```

The output is made beside the file, readable only by you until it is complete; then it gets the mode,
owner and times of the source, and only then the source is removed. When something fails, or you
press Ctrl-C, the unfinished file goes and the source stays.

## The contents as rows

`gzip -l` prints gzip's table. Asked for data, it gives one row for each file:

```console
$ gvnix gzip -l *.gz --sql "SELECT name, size, packed_size WHERE size > 1e6 ORDER BY size DESC"
$ gvnix gzip -l *.gz --emit jsonl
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
