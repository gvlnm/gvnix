# `xzcat`

Prints the contents of `.xz` and `.lzma` files.

```console
$ gvnix xzcat log.xz | gvnix grep error
$ gvnix xzcat part1.xz part2.xz    # one after the other
$ gvnix xzcat -f maybe-packed      # what is not packed is copied
```

It is `xz -cd`, with all its options. The files stay as they are.

## Status

| | |
|---|---|
| 0 | done |
| 1 | an error: a file that is missing, damaged, not packed; the other files are still worked on |
| 2 | a warning: a file was passed over (a link, a directory, a name with the wrong ending) |

What differs from the original: [NOTES.md](NOTES.md).
