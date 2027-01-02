# `zstdcat`

Prints the contents of `.zst` files. What is not packed is printed as it is.

```console
$ gvnix zstdcat log.zst | gvnix grep error
$ gvnix zstdcat part1.zst part2.zst          # one after the other
$ gvnix zstdcat --no-pass-through log.zst    # an error if it is not packed
```

It is `zstd -dcf`, with all its options. The files stay as they are.

## Status

| | |
|---|---|
| 0 | done |
| 1 | an error: a file that is missing, damaged, not packed, or not overwritten; the other files are still worked on |

What differs from the original: [NOTES.md](NOTES.md).
