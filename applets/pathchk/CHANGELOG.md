# `pathchk` changelog

## 0.1.0 — unreleased

- G12 review round 1 (job 222): file-system error messages name the operand GNU's
  `quotef` (quoted only when needed: `'/etc/passwd/a b': Not a directory`, not the bare
  name); `-p` quotes an invalid UTF-8 byte as the byte itself (`‘\377’`, GNU), not U+FFFD;
  the whole-name refusal against `PATH_MAX` refuses `len >= PATH_MAX` and reports
  `limit PATH_MAX-1`, GNU's `pathchk.c` wording.
- Initial implementation (spec card `docs/applets/pathchk.md`, M5.8 batch 6): every
  in-scope flag — `NAME…`, `-p`, `-P`, `--portability`, `--help`, `--version` — with GNU
  coreutils 9.4's messages, quoting and exit codes. The check order is GNU's
  (`validate_file_name`): the empty name in the portability modes, the character set and
  the 255/14 length limits under `-p`/`--portability`, the leading `-` under `-P`, and
  without them one `lstat` per name plus the file system's own limits for a name that
  does not exist (card §7). `--help` is GNU's bytes verbatim; `--version` names gvnix
  (NOTES.md).
- The file-system limits are asked once per directory per run (`FsLimits`): a `statfs`
  per name was x2.13 of GNU's run on the card §10 bench row.
- All nine upstream tests ported (`tests/uutils.rs`); five upstream bugs found and
  recorded in UPSTREAM.md (POSIX_PATH_MAX 256 vs 255, the `-p` dash check order, the
  length-before-char order, the length-before-lookup order, and an `lstat` GNU does not
  do).