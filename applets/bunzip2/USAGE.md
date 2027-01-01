# `bunzip2`

Unpacks `.bz2` files, each in its own place.

```console
$ gvnix bunzip2 report.txt.bz2      # report.txt takes its place
$ gvnix bunzip2 backup.tbz2         # backup.tar
$ gvnix bunzip2 -k report.txt.bz2   # both stay
$ gvnix bunzip2 -c a.bz2 | head     # print it, keep the file
```

It is `bzip2 -d`, with all its options.

The output is made beside the file, readable only by you until it is complete; then it gets the mode,
owner and times of the source, and only then the source is removed. When something fails, or you
press Ctrl-C, the unfinished file goes and the source stays.

## Status

| | |
|---|---|
| 0 | done; also when something after the end of the packed data was ignored |
| 1 | an error with a file: missing, not readable, an output that exists |
| 2 | packed data that is damaged, or a file that is not packed by bzip2 |

What differs from the original: [NOTES.md](NOTES.md).
