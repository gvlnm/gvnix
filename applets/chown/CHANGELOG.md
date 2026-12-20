# `chown` changelog

## 0.1.0 — unreleased

- Initial implementation: the `[OWNER][:[GROUP]]` spec (names, numbers, a leading `+`,
  `.` as `:` with GNU's warning, `:` alone, `OWNER:` taking the login group),
  `--reference=RFILE`, `--from=CURRENT_OWNER:CURRENT_GROUP`, `-R` with `-H`/`-L`/`-P` and
  `--dereference`/`--no-dereference`/`-h`, `--preserve-root`/`--no-preserve-root`,
  `-c`/`-v`/`-f`. All of spec card §2; card §3 excludes nothing.
- One action, `chown.set_owner` (`Admin`), with every operand as a `Path` resource and the
  `recursive` attribute under `-R`; `uid`/`gid` attributes when the arguments give the ids
  as numbers (spec card §5, and the reason names do not is in NOTES.md).
- Four fields (`coreutils.chown@1`): `path`, `old_owner`, `new_owner`, `changed`, present
  with `-v`/`-c` only. The two owner fields are the strings GNU builds for its own report
  (`chown-core.c:120-137`) byte for byte — `new_owner` is `4` for `chown :4 f`, as GNU
  prints it — and the text is GNU's `describe_change` line, rendered from the row and from
  the **request** (04 §9; the wording follows `chown-core.c:176-196`, which tests what the
  request touched, not the file), including the six wording variants the reference picks
  between (`ownership of`, `group of`, `changed`/`failed to change`, with and without
  `from …`).
- The owner/group parser follows GNU's `lib/userspec.c` and the walk follows
  `src/chown-core.c` + `fts`: post-order directories, `-R` implying `-h` for links inside
  the tree, `FTS_SLNONE` for a dangling link, `FTS_DNR` leaving a directory unchanged,
  `FTS_NOSTAT` skipping the `stat` when nothing is asked of an entry, and `FTS_DC` not
  descending into a directory already on the path. The argument table is uutils'
  `uu_app()` ids and GNU's order (see `UPSTREAM.md`).
- Nothing the `-R` walk found is reached by path: the listing, each entry's `stat`, the
  descent and the `chown` itself go through the descriptor of the directory that listed it
  (`DirHandle::entries`, `metadata_at`, `open_dir_at`/`open_dir_at_following`,
  `set_owner_at` — api-0.53 and api-0.56, the latter answered from this applet's
  `CONTRACT_REQUEST.md`). Only an operand named on the command line is resolved by path,
  which is where the reference's `FTS_COMFOLLOW` follows a link; a directory swapped for a
  symbolic link mid-walk therefore cannot move the changes out of the tree.
- Errors are `gvnix.err@1` records carrying `errno`/`code` (`cannot access`, `cannot
  dereference`, `cannot read directory`, `changing ownership of`, `changing group of`,
  `failed to get attributes of`, the two `invalid …` spec errors, `invalid spec`, the
  `-R --dereference` refusal, `it is dangerous to operate recursively on '/'`), so
  `--err_…` can route them. `USAGE_EXIT` is 1, because GNU's usage errors —
  `missing operand`, `missing operand after ‘x’`, `invalid option`, `option ‘--x’ is
  ambiguous`, `option ‘--from’ requires an argument` — exit 1 like every other failure.
- Golden suites: 54 text, 41 errors, 27 structured, 11 pipeline and 86 edge cases, plus
  the generated edge rows; every expectation recorded from the reference except the
  gvnix-only ones. Any case that prints a user or group name pins `GVNIX_TEST_PASSWD`/
  `GVNIX_TEST_GROUP`, because the host's databases and the container's are not the same.
- `cargo xtask gnu-diff chown`: 300 cases, 0 differences. `cargo xtask uutils-tests
  chown`: 33 upstream tests, 33 ported, 0 excluded.
- Known differences: `--help`/`--version` text (as in every applet); `--from` with an
  unresolvable name and no operands; the `-v` line where the reference reads an
  uninitialized `struct stat`; the unreachable cycle warning. NOTES.md has each one
  measured. Of the two deliberate deviations this entry used to carry — a `:` marker in
  `new_owner`, and the `chown` of a walked entry performed by path — neither is a
  deviation now: api-0.56 gave `DirHandle::set_owner_at` and `open_dir_at_following`, and
  the marker is gone with the wording taken from the request instead of the row. What
  remains documented is `restricted_chown`'s `SAME_INODE` window
  (`chown-core.c:229-275, 462-466`) and the ids of a named spec staying out of the action
  attributes.
