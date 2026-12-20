# `install` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/install` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/install`, vendored 2026-12-07)

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| Option parsing | `uu/install/src/install.rs` | fresh | uucore parses with clap; GNU 9.4 uses getopt — error texts (`option requires an argument -- 't'`, `extra operand`, last-wins `-o`/`-g`/`-m` resolved once in `get_ids()`), check order and the `Try 'install --help'` suffix all differ; measured against the pinned reference (NOTES.md §1) |
| Backup suffixes and methods | `uucore/src/lib/features/backup_control.rs` | adapted | the simple/numbered/existing suffix scheme and its `~` fallbacks are reused; the refusal when the backup would land on the source follows GNU's `source_is_dst_backup` (src/copy.c:2160: basename gate, then compare the *backup* path with the source by inode) rather than uucore's `backup_would_destroy_source` |
| Copy loop, `-v`/`removed` rows, `-C` | `uu/install/src/install.rs` (`copy_with_specs`) | fresh | GNU's src/copy.c semantics: the copy row precedes the copy, the just-created guard (`will not overwrite just-created`), the directory-destination refusal (`cannot overwrite directory … with non-directory`, copy.c:2483), the EISDIR→ENOTDIR rewrite (copy.c:1493) and `need_copy`/`have_same_content` for `-C`; all measured (NOTES.md §2) |
| Directory creation (`-d`, `-D`) | `uu/install/src/install.rs` (`create_dir`) | fresh | GNU splits this into `mkancesdirs` (lib/mkancesdirs.c: leading components, announces the operand's raw text, explicit 0755) and `make_dir_parents` (lib/mkdir-p.c: the final component, locale-quoted errors); the two halves name and quote their errors differently, measured (NOTES.md §3) |
| Strip (`-s`, `--strip-program`) | `uu/install/src/install.rs` | fresh | GNU's `strip()` (src/install.c:491): `cannot run '<prog>': <strerror>` then `strip process terminated abnormally`, the destination removed on abnormal termination; uucore's `strip program failed` wording and exit-code suffixes are uucore-only |
| Tests | `tests/by-util/test_install.rs` | adapted | verbatim except imports (`uutests` → `gvnix_test`, rustix's `geteuid`/`getegid` via `gvnix_test::nix`, `regex`/`libc` re-exported) and the expectations that disagree with GNU 9.4, each marked `// gvnix:` with the measurement |

## Excluded upstream tests

**Nothing was dropped silently.** `xtask uutils-tests install` reports
`120 upstream tests, 112 ported, 8 excluded, 0 unaccounted` for this branch: every
upstream name is ported and run or listed below, and `cargo xtask uutils-tests install`
fails unless every upstream name is either ported or listed here. Each reason is one of
the three kinds 05 §G5 allows — an out-of-scope flag (card §3), an environment this
host/container does not offer, or a difference proven against the reference — and points
at the note it belongs to.

| Test | Reason |
|---|---|
| `test_selinux` | SELinux is out of scope (card §3): `-Z`/`--context`/`--preserve-context` are refused with `SELinux is not supported`, and the reference image has no SELinux policy to compare against. NOTES.md §4 |
| `test_selinux_default_context` | SELinux is out of scope (card §3), as above |
| `test_selinux_invalid_args` | SELinux is out of scope (card §3), as above |
| `test_install_unprivileged_option_u_skips_chown` | `-U` is a uucore-only extension: GNU 9.4 does not know it (`install: invalid option -- 'U'`, measured), so there is no reference behaviour to port against |
| `test_install_basic_try_reflink` | needs `strace` and a btrfs/XFS reflink-capable filesystem; the reference image offers neither (measured: `--debug` reports `reflink: unsupported`). NOTES.md §4 |
| `test_install_target_without_splice_support` | needs `strace` to observe the splice syscalls; the reference image does not offer it |
| `test_snippet_points_at_the_bad_operator` | unavailable environment: uucore's `feat_diagnostics` terminal report (caret on the bad operator); gvnix has no diagnostics feature and no terminal simulation |
| `test_plain_message_when_stderr_is_a_pipe` | unavailable environment: the same `feat_diagnostics` report; gvnix always prints the plain `install: …` line |

## Deviations from uucore behaviour (GNU 9.4 wins, all measured)

These are the places where the ported tests were adapted rather than kept verbatim;
each site carries a `// gvnix:` comment in `tests/uutils.rs`:

1. **`-C` with `-p` or `-s`**: GNU 9.4 refuses both combinations (mutually exclusive,
   with the `Try` line); uucore had relaxed `-C`+`-p`. (`test_install_compare_option`,
   `test_install_compare_preserve_timestamps`.)
2. **Ancestor modes under `-d`/`-D`**: GNU's `make_ancestor` creates every ancestor with
   an explicit 0755, not the umask default uucore's ancestors got.
   (`test_install_ancestors_mode_directories*`.)
3. **`-m`/`-o`/`-g` given twice**: GNU keeps the last value and resolves it once at the
   end (`get_ids()`), so `--mode=999 --mode=200` succeeds; a single argv such as
   `"-m 999"` keeps its space and is refused (`invalid mode ‘ 999’`) — uucore's clap
   split it. (`test_install_mode_numeric`,
   `test_multiple_mode_arguments_override_not_error`.)
4. **`--suffix` without `--backup`**: GNU makes no backup file; uucore did.
   (`test_install_suffix_without_backup_option`.)
5. **`invalid user`/`invalid group`**: GNU has no colon after those words.
   (`test_install_chown_file_invalid`, `test_install_chown_directory_invalid`.)
6. **Directory-destination refusals**: GNU says `target '<dest>': No such file or
   directory` / `target '<dest>': Not a directory` / `cannot overwrite directory
   '<dest>' with non-directory` where uucore said `… is not a directory` / omitted the
   directory source. (`test_install_failing_not_dir`,
   `test_install_failing_omitting_directory`,
   `test_install_no_target_directory_failing_omitting_directory`,
   `test_install_creating_leading_dirs_with_*_target_dir`.)
7. **`-d` on an existing file**: GNU's `make_dir_parents` error uses locale quotes
   (`‘…’`), unlike the straight `quoteaf` of the `creating directory` announcements;
   both are reproduced. (`test_install_dir_with_existing_file(s)`.)
8. **`-p` atime**: GNU copies the source's timestamps as of opening the source for
   reading; the read then advances the source's own atime (relatime), so source and copy
   differ by the read — identically on both. The ported test asserts only the mtime.
   (`test_install_preserve_timestamps`.)
9. **Strip failures**: GNU prints the program's own stderr plus `cannot run '<prog>':
   <strerror>` and `strip process terminated abnormally`, not uucore's `strip program
   failed`. (`test_install_and_strip_with_invalid_program`,
   `test_install_and_strip_with_non_existent_program`.)
10. **Usage errors**: GNU uses getopt, not clap — `option requires an argument -- 't'`,
    `extra operand '<x>'`, `cannot combine --target-directory (-t) and --no-target-directory
    (-T)`, each with the `Try 'install --help' for more information.` line.
    (`test_install_no_target_directory_failing_*`.)
11. **A dangling symlink at the destination is replaced**: install sets
    `unlink_dest_before_opening` (src/install.c:264), so GNU lstats the destination and
    unlinks whatever exists there — a dangling symlink included (measured: `removed 'c'`,
    then the copy line, and `c` becomes a regular file). The first port followed the link
    and failed with `cannot create regular file …: No such file or directory`; the
    existence check now consults the no-follow stat too.
    (`test_install_on_invalid_link_at_destination`,
    `test_install_on_invalid_link_at_destination_and_dev_null_at_source`.)
    Note: the harness's `symlink_file` resolves its target through `plus()`, so the
    upstream `src/test.sh -> "test.sh"` link points at the fixture-root file, not at
    itself.
12. **Strip-script tests retry on ETXTBSY**: the hub's CI filesystem answered execve
    with `Text file busy` for a script the test had just written, synced and closed
    (observed 2026-12-08 on the fast gate; the same code passed the run before it).
    The write+sync upstream added for ARM64 runners did not remove it here, so the
    three tests that write-and-exec a script (`test_install_and_strip`,
    `test_install_and_strip_with_program`, `test_install_and_strip_with_program_hyphen`)
    rewrite the script and run again on that one error (`retry_on_txtbsy`). The applet
    itself is unchanged: it reports what execve returned, as GNU does.

## Upstream bugs found

None. The deviations above are differences between uucore's clap-based behaviour and
GNU 9.4's getopt-based behaviour, not upstream bugs; the reference wins on every one of
them (card §1.1). The three tests upstream gates behind
`#[cfg(all(unix, feature = "chmod"))]` run unconditionally here: the cargo feature does
not exist in this crate and the system `chmod` they invoke via `ccmd` is present on the
host.