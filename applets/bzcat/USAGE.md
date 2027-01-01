# `bzcat`

Prints the contents of `.bz2` files.

```console
$ gvnix bzcat log.bz2 | gvnix grep error
$ gvnix bzcat part1.bz2 part2.bz2   # one after the other
$ gvnix bzcat -f maybe-packed       # what is not packed is copied
```

It is `bzip2 -cd`, with all its options. The files stay as they are.

## Status

| | |
|---|---|
| 0 | done; also when something after the end of the packed data was ignored |
| 1 | an error with a file: missing, not readable, an output that exists |
| 2 | packed data that is damaged, or a file that is not packed by bzip2 |

What differs from the original: [NOTES.md](NOTES.md).
