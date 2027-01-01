# `gunzip` notes

## Known differences from GNU

- **The name in the core's own messages.** GNU's `gunzip` is a script around gzip, so gzip's messages start
  with `gzip:` and so do ours. An unknown option or a refused query is the core's message and
  starts with `gunzip:`.
- **`--help`** says `gunzip` where the script prints the path it was found at.
- **Packed bytes.** Another deflate than GNU's: the packed file is valid and about the same size (see
  the card), not the same bytes.
- **`--rsyncable`** is refused.
- **Old formats.** GNU gzip also unpacks `compress`'s `.Z`, `pack`'s `.z`, `compress -H` and a zip archive
  with one file. gvnix names the format and refuses it.
- **A failed write to standard output** has gvnix's message, `gzip: write error: …`, without the empty
  line before it.
- **`-r` goes in the order of the names**, GNU in the order of the disk. It never enters a link to a
  directory it finds on the way.
- **A name that gets too long** with its suffix is reported; GNU shortens it.
- `---presume-input-tty`, which GNU has for its own tests, is not there.

## Deliberate deviations (approved by Claude)

- **A damaged later member.** With a complete first member and a damaged second one the output is removed
  and the source stays, as for any damaged file.
- **The source is removed only if it still is the file that was read.** When another file got its name
  meanwhile, it stays: `gzip: a: replaced meanwhile -- not removed`, status 2.
- **A stored name (`-N`)** that is empty, `.` or `..` is refused. Directories in it are cut off, as in GNU.
- **`-l`.** The text shows the unpacked size of the last member, as gzip does; the rows (`size`, `members`)
  count all of them. A file with something after its last member still gets its row, and status 2.
- **The group.** When the new file cannot get the group of its source, its own group gets no more rights than everybody had
  (as xz does); GNU gzip gives that other group the rights of the old one.
- **Signals.** SIGINT, SIGTERM and SIGHUP remove the unfinished output, status 128 + the signal.
  One that is ignored (`nohup`) stays ignored. Until the output is complete only its owner can read it.

## Open questions for review

None.
