# `ln` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/ln` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/ln`)
Tests: `vendor/uutils-coreutils/tests/by-util/test_ln.rs` (60 test functions).

`ln` is a small but stateful utility: everything interesting is an interaction with the
file system, so there is very little pure code to copy, and the parts that are pure are in
`uucore`, not in `src/uu/ln`. The approach per item below says which is which. The
overall decision: **the behaviour follows GNU `ln.c`**, because upstream's `ln.rs` differs
from it in the messages, in the destination-name rules, and in which errors are fatal (see
"Upstream bugs found"); the code we copy verbatim is the pure helpers upstream also uses.

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `command()` (the option table) | `src/uu/ln/src/ln.rs:158-256` (`uu_app`) | **adapted** (08 §1.1 approach 3) | Kept: the option ids, `infer_long_args(true)`, `--backup`'s `require_equals(true).num_args(0..=1)`, `-S`'s `allow_hyphen_values(true)`, `-b` as a separate short-only flag, the `ValueHint`s, `-d`/`-F`/`--directory` (commented out upstream, a GNU option). Changed: declared in GNU's `long_options` order (`ln.c:91-109`) instead of upstream's, because the core lists ambiguous possibilities in declaration order (04 §2); help strings, usage lines and `after_help` are GNU's (`ln.c:402-463`); no `overrides_with`/`requires` (option conflicts follow the command-line order and GNU's own messages, so `parse()` decides them); operands are not `required(true)`, because zero operands is GNU's `missing file operand`, not clap's error; `--help`/`--version` are `SetTrue` flags with the ids the core recognises (04 §2). |
| `parse()` (the option loop) | `src/uu/ln/src/ln.rs:123-156` (`uumain`) | **adapted** | Reads the flags as glibc's loop applies them, in argument order (`-L`/`-P`: the last one wins, `ln.c:514-516, 520-522`) using clap's occurrence indices, the shape `applets/realpath/src/args.rs` established. Upstream asks clap for `-r`'s dependency on `-s` (`.requires(SYMBOLIC)`, `ln.rs:238`); GNU answers with its own message and status 1 (`ln.c:571-572`), so the port produces that. The operand-count rules of `-T` (`ln.c:580-596`) and the second `-t` (`ln.c:530-531`) are GNU's, absent upstream. |
| `make_path_relative_to` (`-r`) | `src/uucore/src/lib/features/fs.rs:766-788` | **verbatim** → `src/upstream/relpath.rs` | Pure. It is uutils' port of GNU `src/relpath.c:87-133`; the two agree on every pair `ln -r` can reach (the notes on the copy say why). The same copy is in `applets/realpath/src/upstream/relpath.rs`; the ENAMETOOLONG report GNU adds for a result that does not fit its `PATH_MAX` buffer (`relpath.c:129-130`) is not in it, so `run.rs::convert_abs_rel` adds that check. |
| `dir_name` (for `-r`) | `src/uu/dirname/src/dirname.rs` (`dirname_string_manipulation`) | **verbatim** → `src/upstream/dirname.rs` | Pure byte function; it is what upstream's `dirname` derives from gnulib's `mdir_name`, and `ln.c:126-131` calls `dir_name`. Verified case by case against the gnulib behaviour in `src/pathsplit.rs`'s tests. |
| `last_component`, `base_len`, `strip_trailing_slashes`, `file_name_concat`, `collapse_dots` | — | **fresh** → `src/pathsplit.rs` | No upstream equivalent: `uucore::fs` has `dir_strip_dot_for_creation` (mkdir's) and `path_ends_with_terminator`, neither of which is these, and `ln.c` builds every destination name and every message from them (`ln.c:669-672`). Ported from coreutils-9.4 `lib/basename-lgpl.c:29-70`, `lib/stripslash.c:31-44`, `lib/filenamecat-lgpl.c:48-90` (all three read from the pinned tarball). `std::path` would not do: `Path::new("d/").file_name()` is `Some("d")` where gnulib's `last_component("d/")` is `"b/"`-style with the separators kept and cut by `base_len`. `collapse_dots` is the component loop of `lib/canonicalize.c:272-302` without the link following, which `run.rs::canon_missing` needs for the part of a name the kernel does not reach (NOTES.md); the core's canonicalizer does the whole walk and cannot be asked for that part alone. |
| `link_files_in_dir`, `link`, `do_link`, `main`'s operand rules | `src/uu/ln/src/ln.rs:258-531` | **not used**; `run.rs` is a fresh port of `ln.c:177-399, 441-681` | Upstream's structure differs from GNU's in ways that are all visible: it decides "is the last operand a directory" with `Path::is_dir()` before attempting anything (GNU attempts the link first and only falls back to the directory on `EEXIST`/`ENOTDIR`/`EINVAL`, `ln.c:604-617` — different messages and different exit statuses), it has no `dest_set`/"just-created" table at all, its `same file` test is `paths_refer_to_same_file`+`is_same_entry` rather than `ln.c:242-271`'s same-directory-entry test, and its messages are uucore's (no `strerror`, different wording, `->` instead of `=>` for hard links). The card says GNU wins; `run.rs` is therefore the C, and the upstream bugs are listed below. |
| `replace_link` (the atomic `-f` replace) | `src/uucore/src/lib/features/fs.rs:1148-1186` | **adapted** (I/O only) → `run.rs::force_link` | Same algorithm as GNU `src/force-link.c:94-126, 151-186`: create the link under a temporary `CuXXXXXX` name in the destination's directory, `rename` it over the destination, unlink the temporary. Adapted because upstream opens the destination directory with `openat(…, O_NOFOLLOW)` and links through that descriptor, which fails where GNU succeeds (`ln -sf a dl` with `dl` a symlink to a directory), and because the file-system calls here must go through `ctx.fs()` (04 §7). The random suffix comes from `ctx.rng()` (api-0.37) instead of `/dev/urandom`, so a `--seed` makes it reproducible. |
| `symlink` (the file/dir distinction) | `src/uu/ln/src/ln.rs:518-526` (`#[cfg(windows)]`) | **adapted** → `src/platform/windows.rs::symlink_kind` | The card's §6 asks for the file/dir distinction on Windows and says the rest may be a stub; the kind is what `AuthFs::symlink` takes. On Linux `symlink(2)` has no such distinction, so `linux.rs`/`unix.rs` answer `File` without the extra `stat` upstream would do. |
| `relative_path` (`-r` fallback when canonicalization fails) | `src/uu/ln/src/ln.rs:425-441` | **adapted** | GNU's `convert_abs_rel` (`ln.c:123-151`) falls back to the operand as given when either canonicalization fails, with no message; upstream logs nothing there either. Ported in `run.rs` against `AuthFs::canonicalize(_, CanonMode::Missing)` = `canonicalize_filename_mode(p, CAN_MISSING)` (api-0.47), which is what `ln.c:130-131` calls. |
| `canonicalize`, `paths_refer_to_same_file`, `MissingHandling`, `ResolveMode` (uucore) | `src/uucore/src/lib/features/fs.rs` | **not used** | The core provides GNU's own resolver since api-0.47 (`AuthFs::canonicalize`, `docs/CHANGELOG.md`), which is what `ln.c` uses; uucore's is a Rust reimplementation with different edge behaviour. |
| `is_same_entry`, `seen_file`/`record_file` (uutils' `linked_destinations`) | `src/uu/ln/src/ln.rs:349-360, 271-290` | **fresh** → `run.rs::{same_name, DestSet}` | Upstream's table has no `-f` condition and no `(dev, ino, name)` triple; GNU's is `lib/file-set.c:29-74` + `lib/hash-triple.c:39-44` + `lib/same.c:69-148`, all three read from the pinned tarball, and the behaviour is pinned by `tests/golden/text.yaml:ln-just-created` and `ln-just-created-no-f`. |
| `LnError` and its messages | `src/uu/ln/src/ln.rs:39-70` | **not used** | uucore's fluent messages are not GNU's text and carry no errno; the port builds GNU's strings in `run.rs::report` and attaches the errno with `ErrRecordExt::io` (api-0.32). |

## Excluded upstream tests

Every excluded test exercises an option that the spec card (§3) puts out of scope for the
pilot — `-i`/`--interactive`, `-b`/`--backup`, `-S`/`--suffix` — so the behaviour it
describes cannot be reached. None is excluded for a locale or a platform reason.

| Test | Reason |
|---|---|
| `test_symlink_interactive` | `-i` (spec card §3: out of scope, refused by `parse()`) |
| `test_symlink_interactive_overrides_force` | `-i` |
| `test_symlink_overwrite_force_overrides_interactive` | `-i` |
| `test_symlink_simple_backup` | `-b` |
| `test_symlink_custom_backup_suffix` | `-b`, `-S` |
| `test_symlink_suffix_without_backup_option` | `-S` |
| `test_symlink_custom_backup_suffix_hyphen_value` | `-b`, `-S` |
| `test_symlink_backup_numbering` | `--backup=t` |
| `test_symlink_existing_backup` | `--backup=nil` |
| `test_backup_same_file` | `--backup` |
| `test_backup_existing_hard_linked_under_different_name` | `--backup` |
| `test_backup_existing_hard_linked_target_is_fifo` | `--backup` |
| `test_backup_force` | `--b=simple` |
| `test_ln_backup_no_path_traversal` | `-S` |
| `test_ln_backup_nonexistent_rollback` | `--backup` |

## In-scope tests adapted to GNU

These are ported under their upstream names, with an assertion changed because upstream's
expectation is not GNU's; each carries a `// gvnix:` comment at the change.

| Test | What the port changes |
|---|---|
| `test_symlink_verbose` | the second half uses `-b` and its `(backup: '…~')` suffix (§3 out of scope) |
| `test_symlink_missing_destination` | upstream asserts its message as the whole of stderr; GNU follows it with the usage footer and exits 1, so the port matches that line as a substring and the golden case pins the whole |
| `test_hard_logical` | upstream's second command asserts `-P -L -s` makes a **hard** link; GNU ignores `-L`/`-P` under `-s` (`ln.c:457-459`) — dropped, and pinned by `ln-s-ignores-L` |
| `test_hard_logical_dir_fail` | upstream expects `failed to create hard link '…'`; GNU refuses the directory first (`ln.c:203-208`) |
| `test_ln_seen_file` | upstream reports `will not overwrite just-created` without `-f`; GNU only builds that table with `-f` (`ln.c:644-663`) — the port asserts GNU's answer and adds `test_ln_seen_file_force` for the `-f` case, which both agree on |
| `test_ln_no_dereference_symbolic` | upstream's text is uucore's `Already exists`; GNU's is `File exists`. The second half uses `-b` and is dropped |

## Upstream bugs found

For Claude to report upstream (uutils/coreutils at `dc1efd89`); each was checked against
the pinned GNU with `cargo xtask gnu-run ln -- …`.

1. `test_hard_logical`: `ucmd.args(&["-P", "-L", "-s", link, target2]); assert!(!at.is_symlink(target2))`. GNU documents the opposite (`ln.c:457-459`, "Using -s ignores -L and -P"); `ln -sL a l` makes a symbolic link.
2. `test_hard_logical_dir_fail`: expects `failed to create hard link 'hard-to-dir-link'` for `ln -L <link-to-dir> hard-to-dir-link`; GNU says `ln: link-to-dir: hard link not allowed for directory` (`ln.c:203-208`), because the source `stat` with `-L` already resolved it to a directory.
3. `test_ln_seen_file` (`ln a/f b/f c`, no `-f`): expects `will not overwrite just-created 'c/f' with 'b/f'`. GNU's `dest_set` exists only when a clobber is possible — `remove_existing_files` among the conditions (`ln.c:644-663`) — so GNU says `failed to create hard link 'c/f': File exists`.
4. `src/uu/ln/src/ln.rs:283-290` (`link_files_in_dir`, the `-n` + directory-symlink case) calls `fs::remove_dir(target_dir)` for `Force` on Windows only and otherwise leaves the destination alone; GNU removes the *name* through the atomic replace (`force_symlinkat`), which is what `ln -sfn a dl` does on Linux. The port follows GNU on every platform.
5. `uucore::fs::replace_link` opens the destination's parent with `O_NOFOLLOW` before creating the temporary, so `ln -sf a d/l` with `d` a symbolic link to a directory fails there; GNU never opens that parent and succeeds.
