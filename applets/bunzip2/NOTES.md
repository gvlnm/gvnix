# `bunzip2` notes

Compared by hand with bzip2 1.0.8 of Ubuntu 24.04; the reference image has no bzip2.

## Known differences from the original

- **An unknown option** has gvnix's message, `bunzip2: invalid option -- 'x'`, before the help; the original
  says ``Bad flag `-x'``. Long names can be shortened (`--decomp`); the original wants all of them.
- **`-h`, `-V` and `-L`** print to standard output, the original to stderr. `-V` and `-L` print gvnix's version text.
- **`-vv`** is `-v`: the original lists its blocks and their checksums.
- **`*Possible* reason follows`** and the line after it are not there for data that ends early: the original
  prints the system's last error, which has nothing to do with it (`No such file or directory`).
- **A failed write to standard output** has gvnix's message, `bunzip2: write error: …`.
- **Signals** remove the unfinished output without a message; the status is 128 + the signal, where the
  original has 1. One that is ignored (`nohup`) stays ignored.

## Deliberate deviations (approved by Claude)

- **`-f` with something that is not packed** copies all of it, also from a pipe, where the original prints
  nothing. For a packed file with something after its end it prints the contents only; the original
  prints the packed file after them.
- **A device, a pipe or a socket** is never replaced by a packed file, not even with `-f`.
- **Set-user-ID and set-group-ID bits** do not go over to the new file.
- **The source is removed only if it still is the file that was read.** When another file got its name
  meanwhile, it stays: `bunzip2: Input file a was replaced meanwhile: not removed.`, status 1.
- **The group.** When the new file cannot get the group of its source, its own group gets no more rights
  than everybody had.
- **A link as the output** counts as an existing file also when it leads nowhere.
- **With something after the end** the unpacked file still gets its source's mode and times; the original
  leaves it with 0600.
- **`-f` does not remove an empty directory** that has the name of the output: it counts as an existing file.

## Open questions for review

None.
