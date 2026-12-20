# `cp` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/cp` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69`
(tag 0.12.0; `vendor/uutils-coreutils/src/uu/cp`: `cp.rs` 3264 lines, `copydir.rs`
700 lines, `main.rs`, `platform/`). Read completely, as were the spec card, the
playbook, the linkage contract and the gate list.

## Summary of the approach

`cp` is the applet of this milestone whose upstream is **one I/O-bound file**: its
functions call `std::fs`, `uucore` helpers and `walkdir` (`copydir.rs:23-30` imports
`uucore::fs`, `uucore::show`, `walkdir::{DirEntry, WalkDir}`), or exit the process.
04 §1 forbids `uucore`/`uu_*` as dependencies ("they write to process stdout and
call exit"), and the card's §11 adds only `filetime` — which is not needed either:
the contract's `set_times` does it (and api-0.79's `WriteHandle::set_times`).
Therefore:

* **the tests carry the reuse**: every one of upstream's 396 test names is either ported (232
  names run here as 236 test functions — 4 of upstream's names are `#[case]` parameters of
  one)
  verbatim under their upstream names into `tests/uutils.rs`, with an `// gvnix:`
  note wherever upstream's expectation is not the pinned reference's (measured);
  the other 164 are listed one by one below with the reason;
* **one item is reused with adaptation** (approach 3): `command()` starts from
  upstream `uu_app()` (`cp.rs:541-806`) — the same option names, value kinds and
  help wording — reordered to the reference's `long_options` (`cp.c:117-147`), with
  upstream's `--path` alias of `--parents` dropped: the core builds its glibc-style
  option checks from this table (04 §2), so `cp --p` has to list `--parents` and
  `--preserve` as the reference does, and `cp -h` has to say `invalid option
  -- 'h'` (measured);
* everything else is **fresh, following the C**, one row per item below with the
  upstream line it replaces and the C line it follows.

## Approach per item

| Item | Upstream | Approach | Reason |
|---|---|---|---|
| `command()` / the option table | `cp.rs:541-806` (`uu_app`) | adapted (approach 3) | names, value kinds and help kept; ordered as GNU's `long_options` (cp.c:117-147) and its optstring `abdfHilLnprst:uvxPRS:TZ` (cp.c:985), because the core's usage checks and `--help` are generated from this table (04 §2); `--path` removed (the reference has no such alias) |
| `parse()` | `Options::from_matches` (`cp.rs:852-876`), `resolve_dereference` (`cp.rs:1038-1068`) | fresh | clap's `ArgMatches` cannot answer "which flag came last": the reference assigns `x.dereference`, `x.update`, `x.interactive` and `decode_preserve_arg` **in argv order** (cp.c:1012-1157), so `order()` replays the option tokens in order and applies the same table. The value checks (`XARGMATCH`, cp.c:915/999/1007/1139) are ours: the message text, the "Valid arguments are:" list order (cp.c:84-106) and the in-loop/post-loop split (api-0.80) are the core's contract with us (04 §2) |
| path text (`src/paths.rs`: `last_component`, `base_len`, `dir_len`, `dir_name`, `file_name_concat`, `strip_trailing_slashes`) | `parse_path_args` (`cp.rs:1342`), `aligned_ancestors` (`cp.rs:2322`), `adjust_canonicalization` (`copydir.rs:51`) | fresh (gnulib port) | upstream uses `Path::parent`/`file_name`/`ancestors` and `uucore::fs::canonicalize`. `std::path` disagrees with gnulib where `cp` cares: `Path::parent` keeps a trailing slash's empty component, `file_name` answers `None` for `a/..` where lib/dirname-lgpl.c answers `..`, `Path::join` pushes `..`. The C functions (`lib/dirname-lgpl.c`, `lib/filenamecat-lgpl.c`, `lib/xdpath-obj.c`) are what the reference calls, including the `arg_in_concat` index `--parents` measures from (cp.c:712, 738-741) |
| the copy engine (`run.rs`: `copy_internal`, `copy_reg`, `copy_link`, `force_symlink`, `create_hard_link`, `restore_with`) | `copy` (`cp.rs:1441`), `copy_helper` (2971), `copy_file` (2616), `copy_link` (3083), `handle_no_preserve_mode` (2922) | fresh | upstream's chain is `std::fs::copy`/`fs::open`/`fs::link` — unauthorized and unchunked — and reports through `uacore`/`show_error!`. Every file operation must go through `ctx.fs()` (04 §4) so the card's §5 actions (Read/Write/Delete/Admin) are checked, and the **order** of the attribute calls is the reference's: `copy_reg` preserves times (copy.c:1626), ownership (1645) and mode (1672), the `chmod` last because `chown` clears the setuid bits (copy.c:3242-3247 says so) |
| the recursive walk (`run.rs`: `Frame`, `push_frame`, `entries`, `copy_dir`) | `copydir.rs`: `copy_directory`, `build_dir` (655), `copy_direntry` (257) | fresh | `walkdir::WalkDir` + `HashSet` + `uucore::fs::canonicalize` + `indicatif`; `walkdir` is not in the card's §11, and canonicalizing is not what the reference does: `copy_dir` (copy.c:822-…) walks with `savedir`+`openat` in **inode order** (`SAVEDIR_SORT_FASTREAD`, `direntry_cmp_inode`, lib/savedir.c:59-77), tracks `ancestors` by `(dev,ino)`, and raises then restores the mode of a directory it is filling (copy.c:1050-1075). Ours is a `DirHandle` walk (api-0.53/§66), iterative |
| `-v` and diagnostics (`text.rs`) | `context_for` (`cp.rs:2092-2094`), `print_paths` (2365), `print_verbose_output` (2351) | fresh | `context_for` is `format!("{} -> {}", src.quote(), dest.quote())` with `uucore::display::Quotable` (imported at `cp.rs:33`; `uucore/src/lib/mods/display.rs:10-13` documents it as "wrap quotes around the filename and add the necessary escapes"). The reference emits `quoteaf`: quote only where needed, `"a'b"` for an apostrophe (measured: `cargo xtask gnu-run cp -- -v "a'b" "c'd"`), and it prints the `removed 'dst'` line and, for a directory made by `--parents`, the pair **unquoted** (cp.c:2991 `printf ("%s -> %s\n", …)`) |
| schema / `describe` / `actions` / `manifest` | — | fresh | gvnix-only (card §4/§5); no upstream counterpart |
| special files (FIFO, socket, device) | `copy_helper`'s `S_ISFIFO`/`S_ISSOCK` branch | fresh | `AuthFs::mknod` (api-0.87, the answer to CONTRACT_REQUEST.md §1) is the reference's `mknodat` (copy.c:3110-3132), so the type, the mode and the two messages are the reference's; the four ports that used to note the gap assert the type |
| tests (`tests/uutils.rs`) | `tests/by-util/test_cp.rs` @ the same commit | verbatim, harness adapted (approaches 1-2) | `uutests` → `gvnix_test`; `rustix` → the `nix` that `gvnix_test` re-exports; `rstest` `#[case]` lists unrolled (no `rstest`, card §11); `walkdir` walks replaced with `std` ones; `uucore::fs::display_permissions` and `uucore::perms::wrap_chown` inlined. Every difference is marked `// gvnix:` with what the reference was measured doing |

## Upstream bugs found (upstream ≠ the pinned reference)

For Claude to report upstream. Each was found by running the reference over the
same fixture (`cargo xtask gnu-run cp -- …`, and the same tree inside the
reference container).

| Upstream | The reference | Where |
|---|---|---|
| reports "not writing through a dangling symlink" for `cp f t` where `t` is a dangling link, whatever the mode | with `POSIXLY_CORRECT` set it writes through it | cp.c:1922-1936 and the mode check; upstream's `test_copy_through_dangling_symlink_posixly_correct` expects the other answer |
| `paths_are_same_entry` (cp.rs:2115) canonicalizes **both** names and compares | GNU's `same_file` follows **one level from a source link** and otherwise compares the two `lstat`s: `cp -d l f` with `l -> f` is `'l' and 'f' are the same file`, while `cp -f --no-dereference l c` copies the link (measured, rc 0) | `same_file_ok` follows copy.c:2196-2340 |
| copies a source named twice under different spellings | warns once and skips: `cp a ./a d/` → `warning: source file './a' specified more than once`, rc 0, while `cp -av h1 h2 out/` (two hard links) copies both and keeps the link | `src_info_init` (copy.c:2033-2050) hashes `triple_hash_no_name`, and `triple_compare` (lib/hash-triple.c:39-45) still needs `same_nameat` |
| `test_cp_r_symlink` chgroups the link with a following `chown` | the link is dangling on purpose: `lchown` is needed (measured: `chown` answers ENOENT) | upstream's call goes through `uucore::perms::wrap_chown` |

## Excluded upstream tests

**Nothing was dropped silently.** `xtask uutils-tests cp` reports
`396 upstream tests, 232 ported, 164 excluded, 0 unaccounted` for this branch: every
upstream name is ported and run (236 test functions here — 4 names of upstream's list
are `#[case]` parameters of a ported one) or listed below, and `cargo xtask uutils-tests cp` fails unless every
upstream name is either ported or listed here. Each reason is one of the three kinds
05 §G5 allows — an out-of-scope flag (card §3), an environment this host/container
does not offer, or a difference proven against the reference — and points at the note
it belongs to.

| Test | Reason |
|---|---|
| `test_acl_preserve` | POSIX ACLs, which the reference takes through `copy_acl` under mode preservation (copy.c:1671-1676), not through the attribute copy: no file system on the gate host holds one (measured 2026-11-28, `system.posix_acl_access` and `system.posix_acl_default` → ENOTSUP on both mounts). NOTES.md open question 1 |
| `test_closes_file_descriptors` | measures upstream's own `WalkDir` descriptor use, not a behaviour of the reference |
| `test_copy_contents_fifo` | `--copy-contents` is out of scope (card §3) |
| `test_copy_dir_with_symlinks` | runs the `ln` utility as a second scenario (`TestScenario::new("ln")`); that applet is not in the tree at this milestone |
| `test_copy_through_dangling_symlink_posixly_correct` | `POSIXLY_CORRECT` is not read (not in the card): the reference turns one refusal into a copy in that mode |
| `test_cp_a_preserves_context` | `-Z`/`--context` is out of scope (card §3); the port also needs an SELinux-enabled host |
| `test_cp_a_z_overrides_context` | `-Z`/`--context` is out of scope (card §3); the port also needs an SELinux-enabled host |
| `test_cp_arg_backup` | `-b`/`--backup`/`-S` is out of scope (card §3) |
| `test_cp_arg_backup_arg_first` | `-b`/`--backup`/`-S` is out of scope (card §3) |
| `test_cp_arg_backup_with_dest_a_symlink` | `-b`/`--backup`/`-S` is out of scope (card §3) |
| `test_cp_arg_backup_with_dest_a_symlink_to_source` | `-b`/`--backup`/`-S` is out of scope (card §3) |
| `test_cp_arg_backup_with_other_args` | `-b`/`--backup`/`-S` is out of scope (card §3) |
| `test_cp_arg_interactive` | the test drives `-b`/`--backup` or `-i`/`--interactive` (card §3) in its option list |
| `test_cp_arg_interactive_update_overwrite_newer` | the test drives `-b`/`--backup` or `-i`/`--interactive` (card §3) in its option list |
| `test_cp_arg_interactive_update_overwrite_older` | the test drives `-b`/`--backup` or `-i`/`--interactive` (card §3) in its option list |
| `test_cp_arg_interactive_verbose` | the test drives `-b`/`--backup` or `-i`/`--interactive` (card §3) in its option list |
| `test_cp_arg_interactive_verbose_clobber` | the test drives `-b`/`--backup` or `-i`/`--interactive` (card §3) in its option list |
| `test_cp_arg_no_clobber` | the test drives `-b`/`--backup` or `-i`/`--interactive` (card §3) in its option list |
| `test_cp_arg_no_clobber_inferred_arg` | the test drives `-b`/`--backup` or `-i`/`--interactive` (card §3) in its option list |
| `test_cp_arg_no_clobber_twice` | the test drives `-b`/`--backup` or `-i`/`--interactive` (card §3) in its option list |
| `test_cp_arg_suffix` | `-b`/`--backup`/`-S` is out of scope (card §3) |
| `test_cp_arg_suffix_hyphen_value` | `-b`/`--backup`/`-S` is out of scope (card §3) |
| `test_cp_arg_suffix_without_backup_option` | `-b`/`--backup`/`-S` is out of scope (card §3) |
| `test_cp_arg_update_interactive_error` | the test drives `-b`/`--backup` or `-i`/`--interactive` (card §3) in its option list |
| `test_cp_attributes_only` | `--attributes-only` is out of scope (card §3) |
| `test_cp_attributes_only_dest_open_error` | `--attributes-only` is out of scope (card §3) |
| `test_cp_attributes_only_fifo_keeps_type_and_returns` | `--attributes-only` is out of scope (card §3) |
| `test_cp_attributes_only_same_file` | `--attributes-only` is out of scope (card §3) |
| `test_cp_attributes_only_same_file_dot_path` | `--attributes-only` is out of scope (card §3) |
| `test_cp_backup_existing` | `-b`/`--backup`/`-S` is out of scope (card §3) |
| `test_cp_backup_existing_target_is_fifo` | `-b`/`--backup`/`-S` is out of scope (card §3) |
| `test_cp_backup_never` | `-b`/`--backup`/`-S` is out of scope (card §3) |
| `test_cp_backup_nil` | `-b`/`--backup`/`-S` is out of scope (card §3) |
| `test_cp_backup_no_clobber_conflicting_options` | the test drives `-b`/`--backup` or `-i`/`--interactive` (card §3) in its option list |
| `test_cp_backup_none` | `-b`/`--backup`/`-S` is out of scope (card §3) |
| `test_cp_backup_numbered` | `-b`/`--backup`/`-S` is out of scope (card §3) |
| `test_cp_backup_numbered_allows_source_named_like_backup` | `-b`/`--backup`/`-S` is out of scope (card §3) |
| `test_cp_backup_numbered_with_t` | `-b`/`--backup`/`-S` is out of scope (card §3) |
| `test_cp_backup_off` | `-b`/`--backup`/`-S` is out of scope (card §3) |
| `test_cp_backup_simple` | `-b`/`--backup`/`-S` is out of scope (card §3) |
| `test_cp_backup_simple_allows_hardlink_under_another_name` | `-b`/`--backup`/`-S` is out of scope (card §3) |
| `test_cp_backup_simple_protect_source` | `-b`/`--backup`/`-S` is out of scope (card §3) |
| `test_cp_backup_simple_protect_source_regardless_of_spelling` | `-b`/`--backup`/`-S` is out of scope (card §3) |
| `test_cp_cannot_create_regular_file_attributes_only` | `--attributes-only` is out of scope (card §3) |
| `test_cp_conflicting_update` | the test drives `-b`/`--backup` or `-i`/`--interactive` (card §3) in its option list |
| `test_cp_custom_backup_suffix_via_env` | `-b`/`--backup`/`-S` is out of scope (card §3) |
| `test_cp_debug_default` | the test passes `--debug`, which the card lists in neither §2 nor §3: we refuse it (NOTES.md) |
| `test_cp_debug_default_empty_file_with_hole` | `--sparse` (and the file-hole cases it drives) is out of scope (card §3) |
| `test_cp_debug_default_less_than_512_bytes` | the test passes `--debug`, which the card lists in neither §2 nor §3: we refuse it (NOTES.md) |
| `test_cp_debug_default_sparse_virtual_file` | `--sparse` (and the file-hole cases it drives) is out of scope (card §3) |
| `test_cp_debug_default_with_hole` | `--sparse` (and the file-hole cases it drives) is out of scope (card §3) |
| `test_cp_debug_default_without_hole` | `--sparse` (and the file-hole cases it drives) is out of scope (card §3) |
| `test_cp_debug_default_zero_sized_virtual_file` | `--sparse` (and the file-hole cases it drives) is out of scope (card §3) |
| `test_cp_debug_multiple_default` | the test passes `--debug`, which the card lists in neither §2 nor §3: we refuse it (NOTES.md) |
| `test_cp_debug_no_update` | the test passes `--debug`, which the card lists in neither §2 nor §3: we refuse it (NOTES.md) |
| `test_cp_debug_reflink_auto` | `--reflink` is out of scope (card §3) |
| `test_cp_debug_reflink_auto_sparse_always_non_sparse_file_with_long_zero_sequence` | `--reflink` is out of scope (card §3) |
| `test_cp_debug_reflink_never_empty_file_with_hole` | `--reflink` is out of scope (card §3) |
| `test_cp_debug_reflink_never_file_with_hole` | `--reflink` is out of scope (card §3) |
| `test_cp_debug_reflink_never_less_than_512_bytes` | `--reflink` is out of scope (card §3) |
| `test_cp_debug_reflink_never_sparse_always_empty_file_with_hole` | `--reflink` is out of scope (card §3) |
| `test_cp_debug_reflink_never_sparse_always_non_sparse_file_with_long_zero_sequence` | `--reflink` is out of scope (card §3) |
| `test_cp_debug_reflink_never_sparse_always_with_hole` | `--reflink` is out of scope (card §3) |
| `test_cp_debug_reflink_never_sparse_always_without_hole` | `--reflink` is out of scope (card §3) |
| `test_cp_debug_reflink_never_sparse_never_empty_file_with_hole` | `--reflink` is out of scope (card §3) |
| `test_cp_debug_reflink_never_with_hole` | `--reflink` is out of scope (card §3) |
| `test_cp_debug_reflink_never_without_hole` | `--reflink` is out of scope (card §3) |
| `test_cp_debug_sparse_always` | `--sparse` (and the file-hole cases it drives) is out of scope (card §3) |
| `test_cp_debug_sparse_always_reflink_auto` | `--reflink` is out of scope (card §3) |
| `test_cp_debug_sparse_always_sparse_virtual_file` | `--sparse` (and the file-hole cases it drives) is out of scope (card §3) |
| `test_cp_debug_sparse_always_windows` | `--sparse` (and the file-hole cases it drives) is out of scope (card §3) |
| `test_cp_debug_sparse_auto` | `--sparse` (and the file-hole cases it drives) is out of scope (card §3) |
| `test_cp_debug_sparse_never` | `--sparse` (and the file-hole cases it drives) is out of scope (card §3) |
| `test_cp_debug_sparse_never_empty_file_with_hole` | `--sparse` (and the file-hole cases it drives) is out of scope (card §3) |
| `test_cp_debug_sparse_never_empty_sparse_file` | `--sparse` (and the file-hole cases it drives) is out of scope (card §3) |
| `test_cp_debug_sparse_never_file_with_hole` | `--sparse` (and the file-hole cases it drives) is out of scope (card §3) |
| `test_cp_debug_sparse_never_less_than_512_bytes` | `--sparse` (and the file-hole cases it drives) is out of scope (card §3) |
| `test_cp_debug_sparse_never_without_hole` | `--sparse` (and the file-hole cases it drives) is out of scope (card §3) |
| `test_cp_debug_sparse_never_zero_sized_virtual_file` | `--sparse` (and the file-hole cases it drives) is out of scope (card §3) |
| `test_cp_debug_sparse_reflink` | `--reflink` is out of scope (card §3) |
| `test_cp_default_virtual_file` | `--sparse` (and the file-hole cases it drives) is out of scope (card §3) |
| `test_cp_duplicate_files_with_numbered_backup` | `-b`/`--backup`/`-S` is out of scope (card §3) |
| `test_cp_duplicate_files_with_plain_backup` | `-b`/`--backup`/`-S` is out of scope (card §3) |
| `test_cp_empty_backup_suffix_uses_default` | `-b`/`--backup`/`-S` is out of scope (card §3) |
| `test_cp_f_i_verbose_non_writeable_destination_empty` | the test drives `-i`/`--interactive` (card §3) |
| `test_cp_f_i_verbose_non_writeable_destination_y` | the test drives `-i`/`--interactive` (card §3) |
| `test_cp_force_remove_destination_attributes_only_with_symlink` | `--attributes-only` is out of scope (card §3) |
| `test_cp_link_backup` | `-b`/`--backup`/`-S` is out of scope (card §3) |
| `test_cp_no_dereference_attributes_only_with_symlink` | `--attributes-only` is out of scope (card §3) |
| `test_cp_no_file` | expects clap's own missing-operand text and drives `/dev/fd/0`, `/dev/zero`; the reference's text is pinned by the golden `cp-err-no-operand` |
| `test_cp_numbered_if_existing_backup_existing` | `-b`/`--backup`/`-S` is out of scope (card §3) |
| `test_cp_numbered_if_existing_backup_nil` | `-b`/`--backup`/`-S` is out of scope (card §3) |
| `test_cp_overriding_arguments` | the test drives `-b`/`--backup` or `-i`/`--interactive` (card §3) in its option list |
| `test_cp_p_preserves_posix_acls` | POSIX ACLs: the same reason as `test_acl_preserve` above (`-p` does not ask for them in the reference either — measured, `cp -p` leaves a `user.` attribute behind — so the port would assert only the ACL half) |
| `test_cp_parents_recursive_source_ending_in_parent_dir` | the one in-scope difference the port does not pin (NOTES.md §7: `--parents` with a source ending in `/..`) |
| `test_cp_preserve_all_context_fails_on_non_selinux` | `-Z`/`--context` is out of scope (card §3); the port also needs an SELinux-enabled host |
| `test_cp_preserve_context_root` | `-Z`/`--context` is out of scope (card §3); the port also needs an SELinux-enabled host |
| `test_cp_preserve_context_with_z_fails` | `-Z`/`--context` is out of scope (card §3); the port also needs an SELinux-enabled host |
| `test_cp_preserve_links_case_7` | the test drives `-b`/`--backup` or `-i`/`--interactive` (card §3) in its option list |
| `test_cp_preserve_selinux` | `-Z`/`--context` is out of scope (card §3); the port also needs an SELinux-enabled host |
| `test_cp_preserve_selinux_admin_context` | `-Z`/`--context` is out of scope (card §3); the port also needs an SELinux-enabled host |
| `test_cp_preserve_xattr_fails_on_android` | `#[cfg(target_os = "android")]` and `#[ignore = "disabled until fixed"]` upstream — it asserts Android's SELinux attributes making the copy fail; Android is not one of this project's targets (G1 builds Linux, Windows, macOS) |
| `test_cp_readonly_dest_with_reflink` | `--reflink` is out of scope (card §3) |
| `test_cp_recursive_char_device_copy_contents` | `--copy-contents` is out of scope (card §3) |
| `test_cp_reflink_always` | `--reflink` is out of scope (card §3) |
| `test_cp_reflink_always_failure` | `--reflink` is out of scope (card §3) |
| `test_cp_reflink_always_failure_dest_cleanup` | `--reflink` is out of scope (card §3) |
| `test_cp_reflink_always_override` | `--reflink` is out of scope (card §3) |
| `test_cp_reflink_always_wasi` | `--reflink` is out of scope (card §3) |
| `test_cp_reflink_always_windows` | `--reflink` is out of scope (card §3) |
| `test_cp_reflink_auto` | `--reflink` is out of scope (card §3) |
| `test_cp_reflink_auto_wasi` | `--reflink` is out of scope (card §3) |
| `test_cp_reflink_auto_windows` | `--reflink` is out of scope (card §3) |
| `test_cp_reflink_bad` | `--reflink` is out of scope (card §3) |
| `test_cp_reflink_insufficient_permission` | `--reflink` is out of scope (card §3) |
| `test_cp_reflink_never` | `--reflink` is out of scope (card §3) |
| `test_cp_reflink_never_does_not_clonefile` | `--reflink` is out of scope (card §3) |
| `test_cp_reflink_none` | `--reflink` is out of scope (card §3) |
| `test_cp_seen_file` | `-b`/`--backup`/`-S` is out of scope (card §3) |
| `test_cp_selinux` | `-Z`/`--context` is out of scope (card §3); the port also needs an SELinux-enabled host |
| `test_cp_selinux_context_priority` | `-Z`/`--context` is out of scope (card §3); the port also needs an SELinux-enabled host |
| `test_cp_selinux_default_context_relative_dest` | `-Z`/`--context` is out of scope (card §3); the port also needs an SELinux-enabled host |
| `test_cp_selinux_empty_context` | `-Z`/`--context` is out of scope (card §3); the port also needs an SELinux-enabled host |
| `test_cp_selinux_invalid` | `-Z`/`--context` is out of scope (card §3); the port also needs an SELinux-enabled host |
| `test_cp_selinux_recursive` | `-Z`/`--context` is out of scope (card §3); the port also needs an SELinux-enabled host |
| `test_cp_sparse_always_empty` | `--sparse` (and the file-hole cases it drives) is out of scope (card §3) |
| `test_cp_sparse_always_non_empty` | `--sparse` (and the file-hole cases it drives) is out of scope (card §3) |
| `test_cp_sparse_always_reflink_always` | `--reflink` is out of scope (card §3) |
| `test_cp_sparse_always_windows` | `--sparse` (and the file-hole cases it drives) is out of scope (card §3) |
| `test_cp_sparse_auto_preserves_sparse_source_windows` | `--sparse` (and the file-hole cases it drives) is out of scope (card §3) |
| `test_cp_sparse_invalid_option` | `--sparse` (and the file-hole cases it drives) is out of scope (card §3) |
| `test_cp_sparse_never_empty` | `--sparse` (and the file-hole cases it drives) is out of scope (card §3) |
| `test_cp_sparse_never_reflink_always` | `--reflink` is out of scope (card §3) |
| `test_cp_sparse_never_windows` | `--sparse` (and the file-hole cases it drives) is out of scope (card §3) |
| `test_cp_strip_trailing_slashes` | `--strip-trailing-slashes` is out of scope (card §3) |
| `test_cp_umask_stripping_owner_write_bit_reflink_never` | `--reflink` is out of scope (card §3) |
| `test_cp_update_none_interactive_prompt_no` | the test drives `-b`/`--backup` or `-i`/`--interactive` (card §3) in its option list |
| `test_cp_update_older_interactive_prompt_no` | the test drives `-b`/`--backup` or `-i`/`--interactive` (card §3) in its option list |
| `test_cp_update_older_interactive_prompt_yes` | the test drives `-b`/`--backup` or `-i`/`--interactive` (card §3) in its option list |
| `test_cp_with_options_backup_and_rem_when_dest_is_symlink` | `-b`/`--backup`/`-S` is out of scope (card §3) |
| `test_cp_zero_sized_virtual_file_contents` | `--sparse` (and the file-hole cases it drives) is out of scope (card §3) |
| `test_dir_perm_race_with_preserve_mode_and_ownership` | `--copy-contents` is out of scope (card §3) |
| `test_progressbar_inexistent_source` | upstream's own `--progress` option (not a GNU option, not in the card) |
| `test_reflink_never_sparse_always` | `--reflink` is out of scope (card §3) |
| `test_same_file_backup` | `-b`/`--backup`/`-S` is out of scope (card §3) |
| `test_same_file_force_backup` | `-b`/`--backup`/`-S` is out of scope (card §3) |
| `test_same_file_from_file_to_file_with_backup` | `-b`/`--backup`/`-S` is out of scope (card §3) |
| `test_same_file_from_file_to_file_with_options_backup_and_no_deref` | `-b`/`--backup`/`-S` is out of scope (card §3) |
| `test_same_file_from_file_to_file_with_options_link` | the test drives `-b`/`--backup` or `-i`/`--interactive` (card §3) in its option list |
| `test_same_file_from_file_to_file_with_options_link_and_backup_and_force` | the test drives `-b`/`--backup` or `-i`/`--interactive` (card §3) in its option list |
| `test_same_file_from_file_to_hardlink_with_option_backup` | `-b`/`--backup`/`-S` is out of scope (card §3) |
| `test_same_file_from_file_to_hardlink_with_option_link` | the test's option list contains `-bl`/`-b*` (`-b`, card §3) |
| `test_same_file_from_file_to_symlink_with_backup_option` | `-b`/`--backup`/`-S` is out of scope (card §3) |
| `test_same_file_from_file_to_symlink_with_options_backup_and_link` | `-b`/`--backup`/`-S` is out of scope (card §3) |
| `test_same_file_from_hard_link_of_symlink_to_symlink_with_option_backup` | `-b`/`--backup`/`-S` is out of scope (card §3) |
| `test_same_file_from_hard_link_of_symlink_to_symlink_with_option_backup_and_no_deref` | `-b`/`--backup`/`-S` is out of scope (card §3) |
| `test_same_file_from_hard_link_of_symlink_to_symlink_with_option_link_and_backup` | `-b`/`--backup`/`-S` is out of scope (card §3) |
| `test_same_file_from_hard_link_of_symlink_to_symlink_with_options_backup_link_no_deref` | `-b`/`--backup`/`-S` is out of scope (card §3) |
| `test_same_file_from_symlink_to_file_with_option_backup` | `-b`/`--backup`/`-S` is out of scope (card §3) |
| `test_same_file_from_symlink_to_file_with_option_backup_without_deref` | `-b`/`--backup`/`-S` is out of scope (card §3) |
| `test_same_file_from_symlink_to_file_with_options_link` | the test drives `-b`/`--backup` or `-i`/`--interactive` (card §3) in its option list |
| `test_same_file_from_symlink_to_symlink_with_option_backup` | `-b`/`--backup`/`-S` is out of scope (card §3) |
| `test_same_file_from_symlink_to_symlink_with_option_backup_and_link` | `-b`/`--backup`/`-S` is out of scope (card §3) |
| `test_same_file_from_symlink_to_symlink_with_option_backup_and_no_deref` | `-b`/`--backup`/`-S` is out of scope (card §3) |
