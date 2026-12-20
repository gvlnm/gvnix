# `cp` notes

Scope is `docs/applets/cp.md`; the API is `docs/04-linkage-contract.md`. Everything below
was checked against the pinned reference with `cargo xtask gnu-run cp -- …` (GNU coreutils
9.4 as built by the Ubuntu image: it prints `-n`'s non-portability warning, which pristine
9.4 does not) or read in the reference's own source
(`src-ref/gnu94/coreutils-9.4/src/cp.c`, cited below as `cp.c:…`).

## Known differences from GNU

1. **Only the `user.*` attribute namespace crosses.** `--preserve=xattr`, `--preserve=all`
   and `-a` copy the source's extended attributes, in the order the file system lists them,
   through the contract's two calls (api-0.90, the answer to `CONTRACT_REQUEST.md` §2).
   The reference hands the whole set to libattr's `attr_copy_fd`/`attr_copy_file`
   (copy.c:765-796), which takes every namespace it can reach and skips only
   `security.selinux` when a security context is being preserved (`check_selinux_attr`,
   copy.c:751-757); POSIX ACLs are not part of this path at all — they are `copy_acl`'s,
   under *mode* preservation (copy.c:1671-1676). We copy `user.*` and nothing else, because
   no other namespace can be written on the gate host by an ordinary user (measured
   2026-11-28, uid 1001, `CapEff` 0: `trusted.t`, `security.ima` and `security.selinux`
   answer EPERM, `security.capability` EINVAL, and `system.posix_acl_access`/
   `system.posix_acl_default` ENOTSUP on both file systems the host mounts — its ext4 has
   no ACL support). So the reference's treatment of those namespaces cannot be measured on
   any machine this project runs on, and a source carrying a file capability or an ACL loses
   it here while the reference keeps it. That is the one open half of the item; it is asked
   again under "Open questions for review".

   What the copy does when an attribute cannot be set, measured with the pinned reference
   and reproduced exactly (the strings are libattr's, not coreutils': `grep` finds neither
   `setting attribute` nor `setting attributes` in the reference's own source):

   * `ENOTSUP` or `ENODATA` — the file system has no attributes at all
     (`errno_unsupported`, copy.c:700-703): **one** line, naming the *destination*,
     `setting attributes for 'D': Operation not supported`, and no further name is tried.
     `--preserve=xattr` prints it and exits 1; `--preserve=all` and `-a` are silent and
     exit 0 (`all_errors`/`some_errors`/`reduce_diagnostics`, copy.c:769-793).
   * any other errno (an area full: `ENOSPC`) — a **per-name** failure, one line per name
     that did not fit, `setting attribute 'N' for 'N': No space left on device`, and the
     attributes that do fit still cross. `--preserve=xattr` exits 1; `--preserve=all`
     prints the same lines and exits 0; `-a` prints nothing and exits 0. In every case the
     data is already in the destination: the attributes are copied after it (copy.c:1660).
   * A new destination is created with `u+w` whenever its attributes are about to be set —
     "To allow copying xattrs on read-only files, create with u+w. This satisfies an inode
     permission check done by xattr_permission in fs/xattr.c of the GNU/Linux kernel"
     (copy.c:1444-1453) — and that bit is taken back by the same tail that puts back
     `omitted_permissions` (copy.c:1686-1700). A `444` source therefore leaves a `444`
     destination that holds the attribute, and on a file system with no attributes a `444`
     destination holding only the data with exit 1: `copy_attr`'s failure under
     `require_preserve_xattr` only sets `return_val = false` (copy.c:1665-1667) and the
     mode tail still runs.
   Pinned by `run.rs`'s `an_attribute_crosses_with_the_three_flags_that_ask_for_it`,
   `an_attribute_that_does_not_fit_says_so_the_three_ways`,
   `a_file_system_with_no_attributes_names_the_destination_once` and
   `a_read_only_source_is_given_the_write_bit_only_while_it_is_filled`, and by upstream's
   `test_cp_preserve_xattr_readonly_source` and `test_cp_xattr_enotsup_handling`.
2. **The `-n` warning is the reference's, not pristine GNU's.** The pinned build prints
   `cp: warning: behavior of -n is non-portable and may change in future; use --update=none
   instead` from its option loop, once per `-n` (measured: `cp -n -n a b` prints it twice),
   and `-n` then behaves as `--update=none` but wins over `-u` in either order. We carry a
   count (`args.rs`: `no_clobber_warnings`) and print it that many times, before anything
   the copy writes. Pristine 9.4 (`cp.c:1069-1071`, `case 'n':`) sets no such warning.
   One case cannot be printed from `run()`: when the reference's option loop dies at a
   bad value *after* the `-n` (`cp -n --update=bogus …`), the warning must come first
   and `parse()` is pure (04 §3), so `args.rs`'s `in_loop` queues the line in
   `UsageError::earlier` (api-0.81) — the lines the reference printed before its usage
   error, which the core prefixes with `cp: ` and prints in order (goldens
   `cp-order-update-after-n` and `cp-err-n-update-bad`, both recorded from the
   reference; the request was CONTRACT_REQUEST.md §3, answered by api-0.81).
3. **`--update=<VALUE>` is checked even after `-n`.** Pristine 9.4 guards the case body
   with `else if (x.interactive != I_ALWAYS_NO)` (cp.c:1136), which would skip the
   `XARGMATCH`; the reference reads the value anyway — measured, `cp -n --update=bogus -Q`
   says `invalid argument ‘bogus’ for ‘--update’`, and it is golden `cp-order-update-after-n`.
   `-n` still wins afterwards, as cp.c:1217-1218 does.
4. **A security context cannot be set or preserved.** `--preserve=context` is refused with
   the reference's own words (`cannot preserve security context without an SELinux-enabled
   kernel`, cp.c:1255-1258 — the reference is not SELinux-enabled, measured), which is what
   the reference does; `-Z`/`--context` themselves are out of scope (card §3).
5. **A deep tree costs more than the reference, and the difference grows with the depth.**
   The result is the same; only the price differs. The reference walks a directory by
   descriptor: it holds the parent's descriptor open and asks for each entry by name
   (`openat`/`fstatat`, `savedir` at copy.c:834), so a chain `n` levels deep costs `n` of
   those. The contract reaches an entry either by a path from the root or through a
   `DirHandle`'s `*_at` calls, and the second kind covers listing, `stat`, ownership and
   access but not opening a file's bytes — and the core resolves a path it is handed, because
   an opened directory's scope is exact only once canonicalized
   (`crates/gvnix-applet-api/src/fs.rs:553-556`). So a chain `n` levels deep costs us a
   resolution of every prefix per entry, `n²/2` of those. Measured on a 950-level chain:
   454 589 `readlink` calls and 17.9 s for us against 0.46 s for the reference. The first number is
   the shape, not the machine — a few hundred levels is already hundreds of thousands of
   calls — while real trees are far shallower than that (the 500- and 1200-level fixtures
   in `src/run.rs` sit inside a unit suite that runs in under a second). A `DirHandle`
   cannot carry the data path today; whether the core gives one is the owner's call, not a
   difference this branch can close.

None of these is a difference for an in-scope flag on an attribute the reference can set
here, except the first half of (1): the namespaces no ordinary user can write. (5) is not a
difference in what a copy produces.

## In-loop and post-loop checks (api-0.80, `OPTIONS_IN_ORDER`)

glibc reports a getopt error when its loop *reaches* the option, and `cp.c` checks several
option values *inside* that same loop — the `while ((c = getopt_long (…))` of
cp.c:992-1204. The applet opts in (`src/lib.rs`: `const OPTIONS_IN_ORDER: bool = true;`),
so when the core's option-table check fails at argument *k*, `parse()` is first run on
the arguments before *k* with `ctx.options_cut` set
(`crates/gvnix-applet-api/src/registry.rs:217-234`); an `Err` from there is what the user
sees, an `Ok` leaves the core's message (04 §2). `args::parse` splits its checks exactly
where `cp.c` does — the loop above the `if c.options_cut { return Ok(a) }` gate, everything
else after it:

| Where | Check | In `args::parse` |
|---|---|---|
| in the loop, ends the run **with** the Try line | `--no-preserve=ATTRS` (cp.c:1078) and `--preserve=ATTRS` (cp.c:1088) → `decode_preserve_arg` (876-963), whose `XARGMATCH` is at 915; `--update=VALUE` (cp.c:1139); `--sparse=WHEN` (cp.c:999-1000); `--reflink=WHEN` (cp.c:1006-1008) | the `Spec` replay over `order(c)`: `Spec::Preserve`/`NoPreserve`/`Update` call `xargmatch`, which builds the reference's message and the "Valid arguments are:" list in its table order (`PRESERVE_NAMES`, `UPDATE_NAMES`, `SPARSE_NAMES` = cp.c:84-86, `REFLINK_NAMES` = cp.c:94-96). The value errors of `--sparse`/`--reflink` are raised **only** under a cut: without one, the flag itself is refused after the loop (card §3). Goldens `cp-order-preserve-*`, `cp-order-update-*`, `cp-order-sparse-unknown-short`, `cp-order-reflink-unknown-short`. |
| in the loop, ends the run with **no** Try line | the second `-t`/`--target-directory` (cp.c:1123-1125, `error (EXIT_FAILURE, 0, "multiple target directories specified")`) | `Spec::TargetDir` counts the occurrences seen in argv order and returns `UsageError::fatal(msg, 1)`. Golden `cp-order-two-target-directories`. |
| in the loop, getopt's own | cp.c:992-993 (`getopt_long`) and the switch's `default: usage (EXIT_FAILURE)` at 1198-1200 | the core: `OptTable::check_at` (`crates/gvnix-applet-api/src/getopt.rs:276-363`) produces the message and the cut index; the applet never does. |
| after the loop | `-l` with `-s` (cp.c:1213-1214) | kept as `UsageError::new("cannot make both hard and symbolic links")`, below the cut gate. Golden `cp-order-post-links-conflict` shows the same arguments with a getopt error after them: the core's message stands. |
| after the loop | `--backup` with `-n` (1220-1224), `--reflink` with `--sparse` (1229-1230), `xget_version` for the backup type (1234-1236) | nothing to skip: those flags are refused after the cut gate (card §3). Goldens `cp-order-post-unsupported-flag` (`-i`, `-b`, `--backup`). |
| after the loop | the `DEREF_UNDEFINED` default (1240-1246), `-Z` overriding `-a` (1250-1252) | no message: the dereference default is computed after the gate; the `-Z` refusal is above it. |
| after the loop | `require_preserve_context && !selinux_enabled` (1255-1258) | `UsageError::fatal(...)` below the gate → golden `cp-order-post-preserve-context` proves a getopt error comes first. |
| after the loop | `do_copy`'s argument checks (615-641): the operand count, `-t` against `-T` (629-633), the extra operand (634-636) | all below the gate, in `do_copy`'s order. A `-T` cut (`-T a b c -Q`) returns `Ok`. |
| after the loop, needs the file system | `target_directory_operand` (643-645, "target directory" with the errno) | not a `parse()` check at all: `run()`'s `pairs()` does it through `ctx.fs().open_dir` (04 §4). |

Both halves are load-bearing: with the constant dropped the `cp-order-*` value goldens fail
(the core's `invalid option -- 'Q'` stands where the reference printed the value's error),
and with the gate removed the `cp-order-post-*` goldens fail. The `args.rs` tests build the
cut by hand (`cut_parse`, mirroring `registry.rs:217-234`); `lib.rs` runs the same pairs
through the core so the constant itself is covered.

## The copy engine

* **Chunks, never whole files.** A regular file is copied through `ctx.fs().open_read`
  and `open_write` with the core's chunk size (`run.rs`: `copy_file`), which is what
  `bounded_memory: true` in the card means; the 1 GiB and 16 MiB cases in `run.rs`'s
  tests and `cp-bounded-mem` in the pipeline suite pin it.
* **Attributes after the bytes** (pitfall 5): times, then ownership, then mode —
  `copy.c`'s `copy_reg` (1235-1700) does `preserve_timestamps` at 1626,
  `preserve_ownership` at 1645 and `preserve_mode` at 1672, the `chmod` last "because
  chown turns off set[ug]id bits" (copy.c:3242-3247 says so). The contract's
  `set_times`/`set_owner`/`set_mode` take the same `follow` flag GNU's `utimensat`
  (`AT_SYMLINK_NOFOLLOW`) does, which is what `dest_is_symlink` is for.
* **The destination inside the source is not descended into** (pitfall 6), and the walk
  is iterative (one frame per level, `DirHandle` handles from api-0.53/§66):
  `a_tree_500_levels_deep_is_copied_without_recursion`.
* **A directory being filled gets `u+rwx` and its mode is restored at the end**
  (copy.c:1050-1075's `restore_dst_mode`), which is why a mode-0500 source tree
  still yields a readable copy while its destination keeps 0500.
* **Inode order.** `savedir (…, SAVEDIR_SORT_FASTREAD)` (copy.c:834) means
  `direntry_cmp_inode` (lib/savedir.c:59-67), not `readdir` order, so a copy of a
  tree and the reference's copy of it agree. `run.rs`'s `entries()` sorts by `d_ino`
  where the platform gives one; `the_walk_follows_inode_order` pins it, and the
  gnu-diff matrix's recursive rows are deliberately without `-v` for that reason.

## Message order

Every diagnostic goes out through `io.soft_error`/`io.err_record`, never collected for
the end: those calls flush the stage's output first and write the error port after, which
is api-0.14's record of what glibc's `error()` does. A merged run shows the order:

```sh
$ gvnix cp -v -t d a.txt dir 2>&1      # dir has no -r
'a.txt' -> 'd/a.txt'
cp: -r not specified; omitting directory 'dir'
```

The goldens and the gnu-diff matrix compare the two streams separately (normalized), as
06 §4 defines them; the same message and status are pinned there by `cp-dir-no-r`.

## What the port found in the copy engine

Three fixes below were found by upstream's own tests, and both directions of each are
measured against the reference (`cargo xtask gnu-run cp -- …` plus the same fixture in a
scratch tree: `cp -d l f`, `cp -f --no-dereference l c`, `cp a ./a d/`,
`cp -av h1 h2 out/`, `cp --preserve=xattr a /dev/shm/m1`):

* `same_file_ok` under `-P`/`-d`/`-a` compares the two **`lstat`s**, but GNU still
  follows one level from a *source* link when it decides whether the pair is one file.
  Both halves are in the code and pinned by `run.rs`'s
  `a_link_is_not_the_file_it_points_at`.
* `x->src_info` is hashed by inode and compared with `same_nameat`
  (lib/hash-triple.c:29-45; `src_info_init`'s comment at copy.c:2039-2045 names
  `cp a a d/` and `cp a ./a d/` as the two cases), so a differently spelled source
  gets "warning: source file ./a specified more than once" (rc 0, nothing copied twice)
  while a hard-linked pair is still copied twice and keeps its link. `seen_src`
  keys by `(dev,ino)` → the names recorded under it;
  `the_same_source_under_another_name_is_the_warning_too` pins it.
* A read-only source made `--preserve=xattr` fail. The new destination was created with the
  source's mode, `444`, and the kernel asks that file for write permission before it lets
  `setxattr` through — so the copy reported `setting attribute 'user.t' for 'user.t':
  Permission denied` where the reference succeeds. `extra_permissions` (copy.c:1246,
  1449-1453, 1539-1545, 1686-1700) is the reference's answer: create with `u+w`, put the
  mode back at the end. Its own `test_cp_preserve_xattr_readonly_source` is what found it;
  `a_read_only_source_is_given_the_write_bit_only_while_it_is_filled` pins it here. The same
  test showed a second thing: a refused attribute copy under `--preserve=xattr` must not
  return out of the preservation tail — the C sets `return_val = false` and goes on to the
  mode (copy.c:1665-1667), which is what leaves the destination at `444` rather than at the
  `644` the `u+w` made it.

Both kinds of test put an attribute on a fixture through the contract, not through a
test-only binding: an `AuthFs` is built with `RunCtx::new` — the harness constructor, with
the allow-all grant the in-process tests use — and its `set_xattr`/`xattrs` are the same two
calls the copy makes. (`gvnix-test` carries the `xattr` crate for `util::compare_xattrs`, and
re-exporting it was asked first; 10 §4 keeps an `applet/*` branch inside `applets/<name>/`,
and the contract answers the need without it.) The upstream ports keep the names
`setfattr`/`getfattr` for the two fixture calls, which is what upstream runs — neither tool
is installed on the gate host or in the reference image, so the ports would have skipped
without this.

## Open questions for review

1. **Attributes outside the `user.*` namespace, and POSIX ACLs.** With the xattr calls in
   the contract (api-0.90) the `user.*` half of `--preserve=xattr`/`all`/`-a` is done and
   measured. The reference copies whatever else `listxattr` reports (minus `security.selinux`
   when a context is preserved) and takes ACLs through `copy_acl` under mode preservation.
   Neither can be measured on any machine this project runs on: as an ordinary user no
   `security.*`/`trusted.*` name can be set here, and no file system the host mounts holds
   a POSIX ACL (measured, difference 1 above). Copying the other names blind would be an
   unmeasured change — in particular `security.capability`, which the reference deliberately
   copies *after* ownership (copy.c:3279-3283) and which would then need the ACL question
   settled with it. Should the gate host gain an ACL-capable file system (or a root run),
   `test_cp_p_preserves_posix_acls` and `test_acl_preserve` are the two upstream tests to
   port against it.
6. **POSIXLY-CORRECT corner of `-t`/`-T` with a trailing-slash operand**: not read
   (`POSIXLY_CORRECT` is not in the card); the reference changes one refusal into a
   copy in that mode (upstream's `test_copy_through_dangling_symlink_posixly_correct`,
   which is excluded with that reason).
7. **`--parents` with a source ending in `/..`** (`cp --parents -r src/sub/.. d`):
   the reference concatenates the source path literally and reports
   `cannot create directory 'd/src/sub/..': File exists`; we stop after `d/src`. That
   is the one in-scope difference the ported suite still does not pin:
   `test_cp_parents_recursive_source_ending_in_parent_dir` is excluded with this note.

2. **The `-n` warning's second half** — whether `--update=all` *after* `-n` should undo
   the no-clobber state (pristine 9.4: no, the case body is guarded at cp.c:1136; the
   patched reference: it re-reads `x.interactive`, so arguably yes). We keep `-n`
   winning, as cp.c:1217-1218 does, and no test of ours or of the reference's suite
   covers the pair. If a `--update=all -n` matrix row is added later, measure it.
3. **A read-only destination directory**: `cp -t nodir` and the "target directory"
   errno (cp.c:643-645) come from `open_dir`; the reference opens it with
   `O_SEARCH | O_DIRECTORY` (lib/targetdir.c). We use the contract's `open_dir(p, true)`
   and report the errno it gives. The goldens pin the messages for the cases the corpus
   reaches (`cp-err-target-not-dir`, `cp-err-dest-is-dir`); a directory that exists but
   cannot be searched is the same call, and no gate exercises it.
