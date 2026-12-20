# `link` notes

## Known differences from GNU

`link --help` and `--version` print gvnix's text, not GNU's bytes — the same project-wide
deviation `ln` records (see `applets/ln/NOTES.md`):

- `help_text()` renders `command()`, whose usage lines (`Usage: link FILE1 FILE2` /
  `or:  link OPTION`), description, option rows and help strings are GNU's (measured with
  `cargo xtask gnu-run link -- --help`), with the options declared in GNU's order. The
  exit status 0 and the streams are GNU's.
- `version_text()` names gvnix and its license (`link (gvnix 0.1.0)`) instead of
  `link (GNU coreutils) 9.4`; it keeps GNU's copyright, warranty and "Written to match
  GNU coreutils 9.4" lines.

Every other in-scope behaviour matches the pinned GNU coreutils 9.4, measured with
`cargo xtask gnu-run link`:

- The operand counts: none — `missing operand` + the Try line, exit 1; one —
  `missing operand after ‘a’` (GNU's `quote`, so `‘a’` in a UTF-8 locale); three or more —
  `extra operand ‘c’` (the third operand, whatever follows).
- `--help`/`--version` are answered wherever they appear — before, between or after the
  operands — and nothing is created (`link a b --help` exits 0). Which of the two comes
  first is the option loop's order, and an abbreviation counts (`--hel` prints the help),
  as glibc's getopt does.
- Every other option is refused by the core's clap pass in GNU's exact wording
  (`unrecognized option '--definitely-invalid'`, `invalid option -- 'x'`, each with the
  Try line and exit 1, measured).
- The failure of the call: `cannot create link 'FILE2' to 'FILE1': <errno text>`, the new
  name first and both quoted GNU `quoteaf`-style (always quoted), the run ends and the
  status is 1. `errno` texts observed: `No such file or directory`, `File exists`,
  `Operation not permitted` (a directory), `Permission denied`, `Not a directory`.
- `link(2)` does not follow the source: when FILE1 is a symbolic link the new name is a
  hard link to the link itself (same inode as `lk`, link count 2), not to its target
  (spec card §7 pitfall 7). `AuthFs::hard_link` is `linkat` without `AT_SYMLINK_FOLLOW`,
  which is exactly that — pinned by `src/run.rs`'s
  `a_symlink_source_is_linked_as_itself` and the golden `link-symlink`. The card asks to
  raise `CONTRACT_REQUEST.md` if `fs::hard_link` *did* follow it; it does not, so there is
  no request.
- An empty operand name is an empty pathname: the core's `check` answers it `ENOENT`
  (api-0.63), and the message keeps GNU's shape (`cannot create link '' to 'a'`).

## Platform notes (card §6)

The hard link goes through `AuthFs::hard_link` on every platform. On Windows that is the
core's `CreateHardLinkW` (the core wraps `std::fs::hard_link`'s platform implementation);
this applet adds nothing platform-specific and the five `src/platform/` files stay empty.
The two file-system-only unit tests and the `#[cfg(not(target_os = "android"))]` gate
upstream puts on them are kept: on every supported platform the behaviour is the same.

## Deliberate deviations (approved by Claude)

None.

## Open questions for review

None.