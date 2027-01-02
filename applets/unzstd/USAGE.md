# `unzstd`

Unpacks `.zst` files: `report.txt.zst` gives `report.txt`, and both stay.

```console
$ gvnix unzstd report.txt.zst        # makes report.txt
$ gvnix unzstd --rm report.txt.zst   # report.txt takes its place
$ gvnix unzstd backup.tzst           # backup.tar
$ gvnix unzstd data.zst -o out       # another name
$ gvnix unzstd -c a.zst | head       # print it
```

It is `zstd -d`, with all its options. If the output exists, it asks; `-f` overwrites.

The output is made beside the file, readable only by you until it is complete; then it gets the mode,
owner and times of the source. With `--rm` the source goes only after that. When something fails, or
you press Ctrl-C, the unfinished file goes and the source stays.

## Status

| | |
|---|---|
| 0 | done |
| 1 | an error: a file that is missing, damaged, not packed, or not overwritten; the other files are still worked on |

What differs from the original: [NOTES.md](NOTES.md).
