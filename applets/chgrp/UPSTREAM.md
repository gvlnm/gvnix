# `chgrp` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/chgrp` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/chgrp`, vendored 2026-12-06)

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `ChgrpArgs` / option parsing | `src/uu/chgrp/src/chgrp.rs` `ChGrpOptions` | adapted → `src/args.rs` | GNU's option loop, not clap's derive model: the optstring has `-h` = `--no-dereference` (clap's automatic `-h` disabled), `--quiet`/`--silent` are two ids (not an alias), `LONG_OPTIONS` declares in GNU's `long_options` order so glibc's ambiguity list matches, GROUP and FILE are one positional (`operands`) split as GNU does. |
| group spec resolution | `src/uu/chgrp/src/chgrp.rs` `ChGrpOptions::group_from_str` (upstream's `parse_gid_from_str`) | adapted → `src/upstream/parse_group.rs` | Upstream's order is GNU's and is kept: a name is looked up first — a GROUP of digits included — and only then a number (GNU `chgrp.c:83-93`, `getgrnam` before the id). Two deviations remain, both about the *values*, documented in the file's header: no `:` stripping (chgrp has no user part) and the values (`strtoumax`'s spellings and the gid range) GNU's check refuses are refused here too. Seven unit tests keep the adapted behaviour. |
| the walk, `-R`/`-H`/`-L`/`-P`, `-h`, postorder, `--reference`, `--preserve-root`, `-v`/`-c`/`-f` | none (uutils has no port of `chgrp-core.c`) | fresh, following the `chown` applet's `src/run.rs` | uutils' `chgrp` is a thin clap front end; the traversal semantics of GNU's `chgrp.c`/`chown-core.c` are what the card requires, and `chown`'s walk is the template the card names. |
| `describe_change` report lines | `src/uu/chgrp/src/chgrp.rs` `ChGrpError` strings | fresh → `src/text.rs` | uutils words its own errors; GNU's `chown-core.c:151-199` wording is what the goldens record. `Parts` reduces to `Group`/`Nothing` (chgrp never touches the owner). |
| schema / actions / plan | none | fresh → `src/schema.rs`, `src/actions.rs`, `src/plan.rs` | The spec card §4/§5; the two Action rows are `chgrp.set_group` (Admin) and `chgrp.read_reference` (Read). |

## Excluded upstream tests

| Test | Reason |
|---|---|
| `test_from_option` | `--from` is a uutils extension GNU's chgrp does not have; ours refuses it like GNU (`chgrp: unrecognized option '--from=x'`, measured; golden `chgrp-from`). |
| `test_from_with_invalid_group` | as above. |
| `test_from_with_reference` | as above. |
| `test_numeric_group_formats` | as above: every row drives `--from` (including its `:gid` form). |

`cargo xtask uutils-tests chgrp` counts 32 upstream test functions (the two `cfg` variants
of `test_reference` share a name): 28 are ported under their upstream names in
`tests/uutils.rs`, 4 are the `--from` family above, and all pass.

## Rows of a ported test that are not kept

| Test | Row | Reason |
|---|---|---|
| `test_reference` | the `is_wsl_1()` guard | `uucore::os::is_wsl_1` is a `uucore` function (04 §1 forbids it) and a Microsoft-WSL-only concern; gvnix's reference is Linux, so the guard is `euid` only. The `target_vendor = "apple"` variant of the same test is folded in (gvnix builds for UNIX with Linux as reference, card §6). |
| `test_big_p`, `test_big_h`, `test_error_1`, `test_fail_silently`, `basic_succeeds`, `test_permission_denied`, `test_subdir_permission_denied`, `test_traverse_symlinks`, `test_chgrp_non_utf8_paths`, `test_chgrp_recursive_on_file`, `test_chgrp_exit_code_not_being_overwritten_by_last_file`, `verbose_missing_file_write_error_is_reported_not_panic` | the `rustix::process::getegid`/`getgroups` helpers | `rustix` is not a dependency (04 §1); the guards are `id -u` and the groups are `id -g`/`id -G`. The rows themselves are ported. |
| `test_traverse_symlinks` | reusing one `UCommand` across the four flag rows | `gvnix_test` allows one run per command (`ALREADY_RUN`), so each row builds its own; and because GNU's `-H` follows the *command-line* symlink (measured on a clean tree: `-RH dir3_ln` descends into the referent), the second row would leave `dir3/file` on the second group, so each row first resets the two asserted files. Upstream's rows pass in that order only because its `-H` does not follow. |

## Upstream bugs found

Differences between upstream's `chgrp` and the pinned GNU 9.4 that we do not copy. Each
was measured with `cargo xtask gnu-run chgrp -- …` or on the host with the same
coreutils 9.4 unless it is marked *from source*; the ported tests carry the reference's
expectation with an `// gvnix:` marker.

1. **The report line of a failed change is expected on stderr.** Upstream asserts
   `stderr_contains("…\nfailed to change group of …")` (`test_reference`). The reference
   prints that line with `printf` to **stdout** (`chown-core.c:197`, the code chgrp
   shares) and only the `changing group of …: <errno>` diagnostic to stderr. Measured:
   `chgrp: changing group of '/etc': Operation not permitted` on stderr,
   `failed to change group of '/etc' from …` on stdout.
2. **ASCII quotes in the `invalid group` message.** Upstream asserts
   `invalid group: '__nosuchgroup__'`; the reference uses the typographic pair
   `invalid group: ‘__nosuchgroup__’` (measured).
3. **uutils' own wording for an unreadable directory.** Upstream asserts
   `cannot access 'dir': Permission denied` (`test_permission_denied`,
   `test_subdir_permission_denied`); the reference says
   `cannot read directory 'dir': Permission denied` for a directory it cannot open,
   operand or not (measured).
4. **clap-style usage message for missing operands.** Upstream expects
   `error: the following required arguments were not provided:\n  <FILE>...`
   (`test_missing_files`); the reference says
   `missing operand after ‘groupname’` with the Try line (measured).
5. **`--reference` of a file the test never creates.** `test_reference_multi_no_equal`
   and `test_reference_last` never touch `ref_file`, so on the reference they fail with
   `failed to get attributes of 'ref_file': No such file or directory` (measured); the
   ports create it, which is what the tests mean.
6. **Group spec values the reference refuses.** Not a test row but the same divergence
   the resolver avoids: uutils accepts `:1000`, `1e3`, `1000.` and out-of-range values
   where the reference answers `invalid group: ‘…’` (measured; the deviations are
   documented in `src/upstream/parse_group.rs`).