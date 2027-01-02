# `xz`

Packs files, each in its own place: `report.txt` becomes `report.txt.xz`. Compatible with xz 5.4.5.

```console
$ gvnix xz report.txt              # report.txt.xz takes its place
$ gvnix xz -k report.txt           # both stay
$ gvnix xz -d report.txt.xz        # and back; also: gvnix unxz report.txt.xz
$ gvnix xz -T0 -9 -k big.iso       # all processors, the smallest file
$ gvnix xz -c log > log.xz         # to standard output
$ gvnix xz -t *.xz                 # are they whole?
```

The files are smaller than gzip's and bzip2's. Packing is slow, unpacking is fast. `-0` to `-9`
choose between time and size; the default is `-6`. `-T0` splits the file into blocks and packs them
at the same time.

The output is made beside the file, readable only by you until it is complete; then it gets the mode,
owner and times of the source, and only then the source is removed. When something fails, or you
press Ctrl-C, the unfinished file goes and the source stays.

## The contents as rows

`xz -l` prints xz's table. Asked for data, it gives one row for each file. Only the end of each file
is read, so this is fast for large ones too:

```console
$ gvnix xz -l *.xz --sql "SELECT name, size, packed_size WHERE size > 1e6 ORDER BY size DESC"
$ gvnix xz -l *.xz --emit jsonl
```

| Field | |
|---|---|
| `archive`, `name` | the packed file, and what it is called unpacked |
| `packed_size`, `size`, `ratio` | bytes packed and unpacked, percent saved |
| `mtime` | the time of the packed file |
| `method` | `lzma2` |
| `members`, `blocks` | the streams in the file, and their blocks |
| `check` | the kinds of checksum: `CRC64`, `None,CRC32` |

## Memory

Unpacking needs as much memory as the file was packed for: 9 MiB for `-6`, 65 MiB for `-9`, and up to
4 GiB for a file made so. For files from somebody else, set a limit:

```console
$ gvnix xz -d -M 100MiB download.xz
```

Packing with a limit uses fewer threads and a smaller dictionary, unless `--no-adjust` is given.

## Status

| | |
|---|---|
| 0 | done |
| 1 | an error: a file that is missing, damaged, not packed; the other files are still worked on |
| 2 | a warning: a file was passed over (a link, a directory, a name with the wrong ending) |

What differs from the original: [NOTES.md](NOTES.md).
