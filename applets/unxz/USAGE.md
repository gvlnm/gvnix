# `unxz`

Unpacks `.xz` and `.lzma` files, each in its own place.

```console
$ gvnix unxz report.txt.xz          # report.txt takes its place
$ gvnix unxz backup.txz             # backup.tar
$ gvnix unxz -k report.txt.xz       # both stay
$ gvnix unxz -c a.xz | head         # print it, keep the file
$ gvnix unxz -M 100MiB download.xz  # use no more memory than this
```

It is `xz -d`, with all its options.

The output is made beside the file, readable only by you until it is complete; then it gets the mode,
owner and times of the source, and only then the source is removed. When something fails, or you
press Ctrl-C, the unfinished file goes and the source stays.

## Status

| | |
|---|---|
| 0 | done |
| 1 | an error: a file that is missing, damaged, not packed; the other files are still worked on |
| 2 | a warning: a file was passed over (a link, a directory, a name with the wrong ending) |

What differs from the original: [NOTES.md](NOTES.md).
