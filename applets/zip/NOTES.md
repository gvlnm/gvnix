# `zip` notes

Compared by hand with Info-ZIP zip 3.0 of Ubuntu 24.04; the reference image has no zip. More than 50 command lines went through both; the output was the same, apart from
what is listed here.

## Known differences from the original

- **Refused options** are in [LIMITATIONS](../../docs/LIMITATIONS.md) and the card, §3.
- **Messages.** Warnings and errors go to standard error; zip 3.0 writes them among the other lines. There is no empty line before an error.
- **The time of access** is not stored, so archives are a few bytes smaller. The modification time is there, in UTC.
- **Packed sizes** differ by about one percent from zip 3.0's, in both directions.
- **What does not get smaller is stored**, also when the archive goes to a pipe. zip 3.0 packs there in any case, and small files grow.
- **The order in a folder** is that of the names. zip 3.0 takes them as the disk has them.
- **A pattern that is no file** (`zip a.zip '*.txt'`, in quotes) selects nothing; zip 3.0 looks for members of that name to replace.
- **`-g`** has no effect: the archive is always written anew.
- **Files with holes, hard links, devices and FIFOs**: the format has nothing for them. Holes are stored as zeros, each name of a file as a
  file of its own, devices and FIFOs are left out with a message.

## Deliberate deviations (approved by Claude)

- **`../` is cut off** from names, with a message. zip 3.0 stores it.
- **A link that leads to a folder above it** is not followed. Other links are, as in zip 3.0: without `-y` a link out of the folder brings
  in all that it leads to, which may be much. `-y` stores links as links.
- **A damaged archive** is never changed: each member that is taken over must have the header that the index describes, with
  the same name, and members must not lie in each other. zip 3.0 only warns about another name. `-F` and `-FF` of zip 3.0 can repair one.
- **`-m`** removes a file only if it is what was stored. It gets another name first and is looked at again, so that a file that was put
  in its place meanwhile is not removed. The new archive is on the disk before that.
- **`-T`** reads the new archive with gvnix's own reader; zip 3.0 starts another program.
- **An archive that is a symbolic link**: the file it leads to is replaced, the link stays.

## How it writes

A file up to 1 MiB is packed in memory, so its header is complete from the beginning. A larger one is written as it comes; then its
header is filled in, or, to a pipe, its sizes follow the data. Fields for more than 4 GiB are used when the file may need them. If a
file grows above 4 GiB while it is read, it is done again with them; to a pipe that is an error.

## Speed

Best of four, static release build:

| | zip 3.0 | gvnix |
|---|---|---|
| 6000 small files | 0.76 s, 6 MiB | 0.77 s, 18 MiB |
| 169 MB of text | 2.33 s, 2 MiB | 2.75 s, 12 MiB |
| the same with `-1` | 0.79 s, 44.7 MB packed | 0.34 s, 39.6 MB packed |
| the same with `-9` | 4.36 s | 4.07 s |
| 200 MB of random bytes | 2.80 s | 4.56 s |
| add a small file to an archive of 200 MB | 0.17 s | 1.70 s |

What cannot be packed is read twice: once to find that out. Name such endings with `-n`, or use `-0`. Changing an archive takes as long as
the disk needs to have all of the new one, since the old one goes then. An archive with 70,000 members takes 33 MiB.

## Open questions for review

None.
