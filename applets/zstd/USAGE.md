# `zstd`

Packs files: `report.txt` gives `report.txt.zst`, and both stay. Compatible with zstd 1.5.5.

```console
$ gvnix zstd report.txt             # makes report.txt.zst
$ gvnix zstd --rm report.txt        # report.txt.zst takes its place
$ gvnix zstd -d report.txt.zst      # and back; also: gvnix unzstd report.txt.zst
$ gvnix zstd -19 -T0 big.iso        # small, on all processors
$ gvnix zstd backup.tar -o b.zst    # another name
$ gvnix zstd -c log > log.zst       # to standard output
$ gvnix zstd -t *.zst               # are they whole?
$ gvnix zstd -r --rm logs           # everything in a directory
```

At the same size zstd is several times faster than gzip. `-1` to `-19` choose between time and size;
the default is `-3`. `--fast` is faster still, `--ultra -22` the smallest.

If the output exists, `zstd` asks; `-f` overwrites without asking.

The output is made beside the file, readable only by you until it is complete; then it gets the mode,
owner and times of the source. With `--rm` the source goes only after that. When something fails, or
you press Ctrl-C, the unfinished file goes and the source stays.

## The contents as rows

`zstd -l` prints zstd's table. Asked for data, it gives one row for each file. Nothing is unpacked:

```console
$ gvnix zstd -l *.zst --sql "SELECT name, size, packed_size WHERE size > 1e6 ORDER BY size DESC"
$ gvnix zstd -l *.zst --emit jsonl
```

| Field | |
|---|---|
| `archive`, `name` | the packed file, and what it is called unpacked |
| `packed_size`, `size`, `ratio` | bytes packed and unpacked, percent saved; `size` is empty for data that was packed from a pipe |
| `mtime` | the time of the packed file |
| `method` | `zstd` |
| `members`, `skips` | the frames in the file, and those that are not data |
| `check` | `XXH64` or `None` |

## Memory

Unpacking needs the window the file was packed with: 2 MiB for `-3`, 8 MiB for `-19`. Files that ask
for more than 128 MiB are refused; `--long=31` allows up to 2 GiB. For files from somebody else the
limit can be lower: `-M16M`.

## Status

| | |
|---|---|
| 0 | done |
| 1 | an error: a file that is missing, damaged, not packed, or not overwritten; the other files are still worked on |

What differs from the original: [NOTES.md](NOTES.md).
