# `zip`

Puts files and folders into a zip archive, or changes what is in one. Compatible with Info-ZIP's zip. To unpack: [`unzip`](../unzip/USAGE.md).

```console
$ gvnix zip -r site.zip site/                     # a folder and everything in it
$ gvnix zip -r site.zip . -x '*.tmp' '.git/*'     # without some of it
$ gvnix zip site.zip site/index.html              # add a file, or replace it
$ gvnix zip -u site.zip site/*.html               # only what is newer
$ gvnix zip -f site.zip                           # replace what is in it by newer files
$ gvnix zip -d site.zip 'site/old/*'              # delete
$ gvnix find . -name '*.log' | gvnix zip logs.zip -@
$ gvnix zip -r - site/ | ssh host 'cat >site.zip'
```

`.zip` is added to the name of an archive that has no dot. Patterns are compared with the whole name in the archive, `*` matches
slashes, too; put them in quotes, or the shell reads them first.

## Your archive is safe

An archive that is there is never changed in place. gvnix writes the new one beside it and puts it there when it is complete. When
something fails, the disk is full or you press Ctrl-C, you have the old one. Members that are not replaced are taken over byte for
byte. `-T` also reads all of the new archive back first.

`-m` removes your files only after that, and only those that were not changed meanwhile.

## What is stored

- Names without a leading `/`, and without what leads up (`../a` is stored as `a`; a message says so).
- Modes, times (in UTC and, for old programs, in local time) and the numbers of owner and group. `-X` leaves the owners out.
- A link as what it leads to, a folder with everything in it; with `-y` as a link.
- What is in a folder is sorted by name: the same files give the same archive.
- `-0` only stores, `-1` is fast, `-9` small. `-Z bzip2` packs better, but not every program can read it.

There is no encryption: what zip 3.0 has was broken in 1994. Encrypt the archive as a whole, with another tool.

## Status

| | |
|---|---|
| 0 | done |
| 3 | the archive is damaged; nothing was changed |
| 8 | `-T`: the new archive could not be read; nothing was changed |
| 12 | nothing to do |
| 14, 15 | the archive could not be written, or not created |
| 16 | a mistake on the command line |
| 18 | a file could not be read; the others are in the archive |
