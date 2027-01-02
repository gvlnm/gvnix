# `unzip` notes

Compared by hand with Info-ZIP unzip 6.0 of Ubuntu 24.04 (with that distribution's security fixes); the reference image has no unzip. Besides
ordinary archives, 21 odd ones in `tests/fixtures/zip` went through both, with `-l`, `-v`, `-Z`, `-t` and unpacked.

## Known differences from the original

- **Refused options** are in [LIMITATIONS](../../docs/LIMITATIONS.md) and the card, §3.
- **Messages.** Errors are `unzip: NAME: reason` in one line on standard error; unzip 6.0 has up to seven lines. The words of warnings,
  questions and the lines for each member are the original's.
- **Encrypted members** are skipped (status 81); unzip 6.0 asks for a password. Reading them takes the old cipher, which
  protects nothing, and AES, which needs PBKDF2, HMAC-SHA-1 and a way to give a password that is not on the command line.
- **`lzma`, `zstd` and `xz`** members are unpacked; unzip 6.0 skips them.
- **Names from MS-DOS and Windows**: code page 437, unless they are UTF-8; `\` becomes `/`, without a warning. The Ubuntu version guesses a code page from the
  language. Names with bytes that are no UTF-8 are kept as they are; unzip 6.0 cannot unpack them in a UTF-8 terminal.
- **`-Z` for members from MS-DOS** prints `-rw-rw-rw-`; zipinfo has its own letters for them (`-rw-a--`).
- **`finishing deferred symbolic links`** is not there: see below.
- **Access lists, extended attributes and resource forks** in an archive are passed over.

## Deliberate deviations (approved by Claude)

- **Links on the way.** unzip 6.0 goes through a symbolic link to a folder that was there before. gvnix refuses the member. The
  folder of `-d` may be a link.
- **Links are made at once**, since no member goes through one. A link whose target is empty, has a NUL or is longer than 64 KiB is an error.
- **A damaged or unfinished file is removed**, also after a signal. An old file is replaced when the new one is complete.
- **The size in the index counts**: a member with more or less data is damaged. unzip 6.0 does not look.
- **The header before the data must agree with the index** in method, sizes and checksum. Another name is only a warning, and the name
  in the index is used, as in unzip 6.0.
- **The end of the archive**: two end records that say different things, an index that is not as long as it says, and members outside of the
  file are errors (status 3).
- **The umask** applies. unzip 6.0 sets the modes as stored, so files can be writable for everybody.
- **Questions** are answered from the stage input. When that is the archive, the answer is no.
- **Limits**: 200 times the size of the archive, from 1 GiB on; an index of 1 GiB; 256 MiB of memory for `lzma` and `xz`, 128 MiB for `zstd`.

## Where others failed

| What | Test |
|---|---|
| `../`, absolute names (CVE-2018-1002200 and many more), also when a name is opened by itself (CVE-2021-27919) | golden `unzip-dotdot`, `dots-and-absolute` |
| a link of the archive, then a member through it (CVE-2025-29787) | golden `unzip-through-link`, `link-in-the-archive`, `folder-turns-into-a-link` |
| members that lie in each other (CVE-2019-13232, CVE-2024-0450) | golden `unzip-overlap` |
| contents without end (CVE-2019-9674) | `a_bomb_is_stopped` |
| sizes and numbers of members that are only claimed (CVE-2014-8140, CVE-2021-39293) | `claimed_sizes_take_no_memory` |
| a member longer than it says, or with a wrong checksum (CVE-2014-8139) | golden `unzip-crc`, `claimed_sizes_take_no_memory` |
| index and header that disagree, several ends (CVE-2024-24789, CVE-2025-8291) | golden `unzip-differs`, unit tests of `zip/format.rs` |
| the Unicode field and names that cannot be converted (CVE-2021-4217, CVE-2022-0529) | golden `unzip-dos-names`, `unzip-odd-names` |
| control characters in names and comments | golden `unzip-codes`, `unzip-list-comment` |
| set-user-ID files | `set-id-bits` |
| names of Windows: drives, `NUL`, streams | unit test `names_on_windows` |

## Speed

Best of four, static release build, with the archives that zip 3.0 made:

| | unzip 6.0 | gvnix |
|---|---|---|
| `-t`, 169 MB of text | 0.42 s, 3 MiB | 0.17 s, 10 MiB |
| unpack the same | 0.49 s, 3 MiB | 0.24 s, 10 MiB |
| unpack 6000 small files | 0.40 s, 3 MiB | 0.31 s, 12 MiB |
| `-t`, 200 MB of random bytes, stored | 0.57 s, 3 MiB | 0.06 s, 10 MiB |
| `-l`, 6000 members | 0.03 s, 3 MiB | 0.01 s, 11 MiB |

The index of an archive with 70,000 members takes about 5 MiB more.

## Open questions for review

None.
