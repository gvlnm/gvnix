# `tar` notes

## Known differences from GNU

- **Refused options** are in [LIMITATIONS](../../docs/LIMITATIONS.md) and the card, §3. `-c -S` is among them: files with holes are
  read from archives, but stored whole.
- **`--diff`** is gvnix's own: a list against a snapshot. GNU tar's `-d, --diff, --compare` is refused.
- **Names from a list (`-T`)** may have only the options `-C`, `--exclude` and `--add-file` on their lines.
- **Times outside of the years 1678 to 2262** are stored as the nearest of these.
- **Packed archives** are packed and unpacked by gvnix itself. So a damaged one gives `NAME: Cannot read: gzip: …`, not the
  message of a second program, and the packed bytes are others than GNU tar's.
- **`--sort=inode`** and the formats `v7` and `oldgnu` are only read, not written.
- **An archive that ends within the last block of a file**: the file is complete, so it stays, and there is one message.

## Deliberate deviations (approved by Claude)

Unpacking:

- **Links on the way.** GNU tar goes through a symbolic link to a folder that was there before. gvnix refuses the member:
  `l/f: Cannot open: 'l' is a symbolic link, …`. With `-P` links are followed. The folder of `-C` may be a link.
- **Links are made at once.** GNU tar makes those that lead out at the end. Since no member goes through a link, there is no
  need to, and a hard link to one of them is the link.
- **An unfinished file is removed**, after an error and after a signal. GNU tar leaves what it has.
- **Set-ID bits.** Root gets them only if the owner is set, too. So `--no-same-owner` makes no set-user-ID file of root.
- **`-U`** leaves a folder that is not empty and unpacks into it; GNU tar complains about each of them.
- **Limits**: a name of 1 MiB, a pax header of 16 MiB, a map of holes with 1 Mi pieces; 1 GiB of memory for `.xz`, 128 MiB for
  `.zst`. Above that the archive is refused.

Storing:

- **A new archive is removed** when the command cannot finish it or is stopped. GNU tar leaves it.
- **`-r` and `-u` to a file that is no archive** are refused; GNU tar writes over the file. When they fail in the middle, the
  archive gets its old end back.
- **`-r` and `-u` cut the archive after its new end**; GNU tar leaves what was behind it.
- **`--mtime` with a text that is no date** is an error; GNU tar goes on with a random time.
- **A link target that the format cannot hold** is an error and the link is not stored; GNU tar stores a part of it.

Reading:

- **Names of owners and groups in `-tv`**: control characters in them are escaped as in names of files (`\033[31m`). GNU tar prints
  them as they are, so an archive can send commands to the terminal. Other names look the same.
- **A text in a global pax header** (an owner, a name) counts only up to 4096 bytes, since it is used for every member after it.
- **A packed archive from a pipe is recognised**; GNU tar stops and names the option.
- **`HOST:FILE`** is refused instead of trying to reach a computer of that name. `--force-local` takes the name as a file.

## Where others failed

Checked against published holes of GNU tar, node-tar, Python's tarfile and the Rust crates:

| What | Test |
|---|---|
| a link of the archive, then a member through it (also after the folder was known) | `link-in-the-archive`, `folder-then-link-then-file`, `empty-folder-then-link-then-file` |
| links that lead out only together (CVE-2025-4517) | `chain-of-links` |
| a hard link to a link, or through one (CVE-2026-11940, CVE-2026-18508) | `hard-link-to-a-link`, `hard-link-through-a-link` |
| a hard link to an absolute name (CVE-2026-23745) | `hard-link-out` |
| `..` and absolute names | `dots`, `absolute`, golden `tar-dotdot` |
| names of Windows (CVE-2026-29786) | unit test `names_on_windows` |
| mode, owner and time set through a link | `folder-turns-into-a-link`, `link-planted-at-the-name` |
| the size in a pax header (CVE-2025-62518, CVE-2026-0810) | `members_do_not_hide_in_a_file` |
| sizes that are only claimed | `claimed_sizes_take_no_memory` |
| control characters in names, owners and groups | golden `tar-odd`, `terminal-codes-in-owners` |
| a small archive that makes work without end | unit test `a_global_header_costs_each_member_little` |
| a set-user-ID file by accident | `no-set-user-id-of-root`, `set-user-id-of-a-user` |

## Open questions for review

None.
