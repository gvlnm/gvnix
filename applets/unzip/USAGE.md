# `unzip`

Lists, tests and unpacks zip archives. Compatible with Info-ZIP's unzip. To make one: [`zip`](../zip/USAGE.md).

```console
$ gvnix unzip -l site.zip                         # what is in it?
$ gvnix unzip site.zip -d site                    # unpack it into a folder
$ gvnix unzip site.zip '*.html' -x 'old/*'        # only some of it
$ gvnix unzip -p data.zip jan.csv | gvnix from csv --sql 'SELECT count(*)'
$ gvnix unzip -t site.zip                         # is it whole?
$ gvnix unzip -o site.zip                         # replace files without asking
$ gvnix unzip -n site.zip                         # never replace one
```

Without `-o` or `-n` it asks before it replaces a file. When nobody can answer, it replaces nothing.

## Unpacking is safe

An archive from somewhere else can hold names like `../../.bashrc`, a link that leads out of the folder and a file that goes through
it, or a few kilobytes that become terabytes. gvnix writes nothing outside of the folder you unpack into:

- a leading `/` and every `..` are cut out of the names, with a message;
- links in the folder are replaced, never followed, whether they came with the archive or were there before;
- a file is readable only by you until it is complete; a damaged or unfinished one goes, and the old one stays;
- members that share their data end the command before it starts, and so does more than 200 times the size of the archive (counted
  from 1 GiB on; `--max-ratio=N`);
- set-user-ID bits come only with `-K`, owners only with `-X`;
- control characters in names and comments are shown as `^X`, so an archive cannot send commands to your terminal.

## From a pipe, the web or S3

A zip archive has its index at the end, so one that comes as a stream is stored first: up to 8 MiB in memory, more in a temporary
file that has no name and is gone afterwards. `--max-input=SIZE` is the limit (8G).

```console
$ curl -sL https://example.org/a.zip | gvnix unzip -l -
$ gvnix unzip -p - data.jsonl --port in=s3://bucket/a.zip | gvnix from jsonl
```

## The list as rows

`-l`, `-v` and `-Z` print Info-ZIP's tables. Asked for data, they give one row for each member:

```console
$ gvnix unzip -l site.zip --sql "SELECT path, size WHERE kind = 'file' ORDER BY size DESC LIMIT 10"
$ gvnix unzip -l site.zip --sql "SELECT method, count(*) AS files, sum(packed) AS bytes GROUP BY method"
$ gvnix unzip -l release.zip --emit jsonl
$ gvnix unzip -l backup.zip --snapshot monday
$ gvnix unzip -l backup.zip --diff monday         # what is new, gone or changed in it
```

| Field | |
|---|---|
| `archive`, `path` | the archive, and the member's name in it (a folder's ends with a slash) |
| `kind` | `file`, `dir` or `symlink` |
| `size`, `packed` | bytes of the file, and of its data in the archive |
| `method`, `coded` | `deflate`, `stored`, `bzip2`, …; the same with the level (`Defl:N`) |
| `mode`, `uid`, `gid`, `mtime` | as stored; empty when the archive has none |
| `crc` | the checksum of the contents |
| `encrypted` | gvnix cannot read its contents |
| `comment`, `made`, `marks`, `offset` | what else there is |

To find what would be dangerous in an archive:

```console
$ gvnix unzip -l strange.zip --sql "SELECT path, kind WHERE path LIKE '/%' OR path LIKE '%..%' OR kind = 'symlink'"
```

## Status

| | |
|---|---|
| 0 | done |
| 1 | a warning: a name was mended, or nobody answered a question |
| 2 | a damaged member, or a file that could not be written |
| 3 | the archive is damaged, or too large for `--max-input` |
| 9 | there is no such archive |
| 10 | a mistake on the command line |
| 11 | no member has that name |
| 12 | it may be a bomb |
| 50 | the disk is full |
| 81 | a member is encrypted or packed in a way that gvnix does not read; the others are unpacked |
