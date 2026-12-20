# `chmod` changelog

## 0.1.0 — unreleased

- Initial implementation: `-R/--recursive`, `-c/--changes`, `-v/--verbose`,
  `-f/--quiet/--silent`, `--preserve-root`, `--no-preserve-root`, `--reference=RFILE`;
  octal and symbolic modes, comma-separated clauses, and the mode-as-option forms of GNU's
  optstring (`chmod -w f`, `chmod -vc755 f`, `chmod -u+x,-w f`). `-H`, `-L`, `-P`,
  `--dereference`, `--no-dereference`, `-Z` and `-k` are not GNU `chmod` options and get
  glibc's `invalid option -- 'H'`. Spec card §2–§3.
- Three actions, exactly spec card §5: `chmod.set_mode` (Write, one path per operand, the
  `recursive` attribute with `-R`), `chmod.set_special` (Admin, when the specification can
  add setuid/setgid/sticky), `chmod.recursive_root` (Admin, `/`, with `-R` and the default
  `--no-preserve-root`).
- Schema `coreutils.chmod@1`: `path` (Path), `old_mode`/`new_mode` (Mode), `changed` (Bool);
  no field is present without `-v`/`-c` (card §4.1), so `--select`/`--sql` on them is a plan
  error there. The `-v`/`-c` text is GNU's, row-rendered through the applet's
  `TextFormatter` (04 §9).
- The mode for every file comes from the core's `gnu::parse_gnu_mode(spec, st_mode, umask)`
  — with that file's own `st_mode`, type bits included, which is what `X` and the directory
  setgid rule need, and with the run's umask from `RunCtx::sys().umask()`. `run()` never
  re-implements mode arithmetic; the "new permissions are …" diagnosis is gnulib's
  comparison of the obtained and naively-expected modes (`chmod.c:302-324`).
- `-R` is a walk in the shape of `fts` opened `FTS_COMFOLLOW | FTS_PHYSICAL`
  (`chmod.c:571-573`): an operand link is followed, an in-tree link is left alone, the
  entries come in `readdir` order, names are spelled from the operand, and the failure
  messages are the `FTS_NS`/`FTS_DNR`/`FTS_ERR`/`FTS_SLNONE` ones. `--preserve-root`
  compares `(dev, ino)` with `/`'s (`ROOT_DEV_INO_CHECK`).
- Nothing the walk found is reached by path: the listing is `DirHandle::entries`, an entry's
  mode is set with its parent's `DirHandle::set_mode_at` and read back with `metadata_at`
  (api-0.55), so a directory swapped for a symbolic link mid-walk cannot redirect a later
  `chmod` out of the tree. Only an operand is changed by path (`set_mode(p, new, true)`),
  as `FTS_COMFOLLOW` does.
- The argument layer follows glibc, not clap, wherever the two differ: `parse()` reads the
  raw argument list for what the optstring decided (04 §2 item 3), `INLINE_SHORT_VALUES`
  (api-0.45) passes a mode cluster to clap as one option value, and the long-option
  ambiguity list comes out in GNU's `long_options` order (`--r`, `--v` measured identical).
- Upstream: `display_permissions_unix` verbatim from uucore, `extract_negative_modes`
  adapted with GNU's option-string semantics, `command()` started from `uu_app()`; the walk,
  the mode application and the reporting are fresh because the reference's shape differs —
  every item and every excluded upstream test is recorded in `UPSTREAM.md`. No `uucore`/`uu_*`
  dependency.
- 42 of the 63 upstream tests ported under their names (four with their in-scope rows only,
  none with a mode form left out); the rest listed with reasons.
- Golden suites: 37 text, 17 errors, 21 structured, 10 pipeline, 82 edge cases (16 written
  here plus the rows xtask generates for that suite); every expectation recorded from the
  reference except the actions/auth/gvnix-only ones. `tests/gnu-diff.yaml`: 104 argument
  vectors × the `tree` directory and a plain file = 208 cases, all identical in stdout,
  normalized stderr and exit status.
- The mode forms, the umask words and the two directory-listing cases are the reference's,
  because the core and xtask grew (api-0.55: `[-+=][0-7]+` in `parse_gnu_mode`, a listing
  through the held descriptor; xtask: the host side of a golden or gnu-diff case runs with
  the reference's umask 022, and `bench.yaml` takes `writable: true`). The four entries of
  `CONTRACT_REQUEST.md` are answered and the applet uses all of them. The one known
  difference left is the one every applet has: `--help`/`--version` print gvnix's text, with
  GNU's option descriptions word for word and GNU's whole mode grammar in the trailing line.
