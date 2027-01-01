# `bzip2`

Packs files, each in its own place: `report.txt` becomes `report.txt.bz2`. Compatible with bzip2 1.0.8.

```console
$ gvnix bzip2 report.txt            # report.txt.bz2 takes its place
$ gvnix bzip2 -k report.txt         # both stay
$ gvnix bzip2 -d report.txt.bz2     # and back; also: gvnix bunzip2 report.txt.bz2
$ gvnix bzip2 -c log > log.bz2      # to standard output
$ gvnix bzip2 -t *.bz2              # are they whole?
```

The files are often smaller than gzip's, and take longer to pack and to unpack.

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
