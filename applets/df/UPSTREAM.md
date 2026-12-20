# `df` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/df` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/df`)

The behaviour this applet implements is GNU coreutils 9.4's `src/df.c` — that is what the
spec card pins (docs/applets/df.md §1, §7), and it is what `cargo xtask gnu-diff df` and
the recorded golden cases compare against. Upstream's `df` was read first, as 08 §1.1 asks,
and three parts of it were used as the starting shape: `uu_app()` (the option table),
`Columns` (`columns.rs`, the field model), and `BlockSize`/`Table` (`blocks.rs`,
`table.rs`, the units and the column-width pass). Nothing was copied verbatim, for two
reasons that hold for the whole util:

* **The data model.** Upstream builds a `Vec<Filesystem>` of `PathBuf` + `nix::sys::statvfs`
  results and hands it to a `Table` it prints itself. The linkage contract gives the mount
  table and the counters only through `RunCtx::mounts()` and `RunCtx::statfs()` (04 §0 rows
  0.44-0.46) — which is also what makes the fixture-driven golden suite possible — paths are
  byte strings, not `String`, and the text is rendered by the applet's own formatter (04 §9).
* **Where upstream's behaviour is not the reference's.** Four such cases were found; each is
  under “Differences from the reference” below, measured with `cargo xtask gnu-run df -- …`.

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `uu_app()` | `df.rs:536-620` | adapted → `args::command` | started from upstream's option names and help text; the option *order* is GNU's `long_options` (`df.c:1536-1580`) so an ambiguous abbreviation lists the candidates in the reference's order, the short optstring `aB:iF:hHklmPTt:vx:` is declared so `-m`, `-v` and `-F` exist as GNU accepts them (the card does not list them; see `NOTES.md`), and `--sync`/`--no-sync` are declared so the core refuses them by name instead of ignoring them |
| `Options`, `Options::from_matches`, `OptionsError` | `df.rs:69-256` | adapted → `args::parse` (the replay in `args::events`) | upstream reads clap's `ArgMatches` once; GNU's result depends on the order the options were written in (`-hH` vs `-Hh`, the last `-B` wins, the environment is consulted only when no unit option appeared at all — `df.c:1730-1739`), so the arguments are replayed through the `OptTable` in order |
| `Options::requires_mount_table` | `df.rs:129` | not needed | `df` reads no port (card §2, `Input: None`); the question of whether the table is needed is asked of the plan, not of the stage's input |
| `block_size_error`, `DfError`, the `uucore::diagnostics` snippets | `df.rs:171-198, 439-455` | fresh → `args::UsageError` | the reference prints one line built by `xstrtol_fatal`/`error()`, with the option named as written and no code snippet; measured, see “Differences” below |
| `get_intersected_types` | `df.rs:257-269` | adapted → the `-t`/`-x` check in `args::parse` | the same intersection, but reported once per selected type in the order `add_fs_type` prepends them (`df.c:1490-1503, 1749-1770`), which is the reverse of the command line — upstream reports them sorted and its own test encodes that |
| `is_included` | `df.rs:271-288` | fresh → `run::filter_mount_list`, `run::is_dummy`, `run::is_remote` | upstream's idea of a pseudo file system is a different list, and it has no `-l` (local) rule. The reference's rules are `dummy_local_fs`/`remote_fstype_list` plus the `me_dummy`/`me_remote` flags of `mountlist.c`; those are what the fixture rows and the `-t`/`-x`/`-l` matrix rows check |
| `mount_info_lt`, `is_best` (the “pick the best mount for a device” sort) | `df.rs:290-329` | fresh → `run::filter_mount_list` + `run::me_for_dev` | upstream sorts the table and keeps one entry per device. GNU keeps kernel order and hides a later duplicate of an already-listed device only under the `dev_to_me`/`seen-device` conditions (`df.c:1370-1420`), and prints an over-mounted entry with placeholder values (`df.c:1065-1082`) |
| `get_all_filesystems`, `get_named_filesystems`, `filesystems` | `df.rs:330-483` | adapted (the split) → `run::get_all_entries`, `run::get_entry`, `run::get_point`, `run::get_device` | the same two paths (the table, or the operands), with GNU's `get_dev`/`get_fs_usage` algorithm and its placeholder, dummy and duplicate rules |
| `write_table`, `df`, `uumain` | `df.rs:485-535` | not needed | the core owns the stage, the exit code and the output buffer (04 §4) |
| `Columns`/`Column` | `columns.rs:1-200` | adapted → `schema.rs` (the fields) + `text.rs` (the order) | the field *names* are GNU's `fields[]` table; presence is the contract's `FieldMask` (that is what makes `describe`, `--select` and `--sql` see the same mask the table uses), and the column order/alignment/header are GNU's `fields[]`, not upstream's fixed list |
| `BlockSize`, `SuffixType`, `to_magnitude_and_suffix`, `Display for BlockSize` | `blocks.rs:26-207` | adapted → `args::size_spec`/`unit_from_spec` + `units::scaling`/`human` | the base-1024/1000 split and the `B`/`iB` reading are gnulib's `human.c`, which we port from the reference; the header text (`1K-blocks`, `512B-blocks`, `1.1MB-blocks`) is `df.c`'s `get_header`. Upstream's own unit tests (`blocks.rs:205-380`) are not ported: the same rows are covered as arguments in `tests/gnu-diff.yaml` and as the ported `test_block_size_*` tests, which is stronger because they run the real binary |
| `Row`, `BytesCell`, `Cell`, `print_rows`, `widths` | `table.rs:80-390` | fresh → `text.rs` | the reference's width pass is `get_header` + `mbswidth` + `replace_problematic_chars` + the `MBS_ALIGN_*` flags, including the `-P` header names and the `%`-with-a-space rules; upstream aligns by byte length. The fixture cases in `tests/golden/text.yaml` pin the reference's bytes |
| `get_usage`, `get_device_usage`, `canonicalize_path` | `df.rs:56-67, 372-438` | not needed → `ctx.statfs`, `ctx.mounts` | see the two contract rows in 04 §0. GNU canonicalises nothing except a `dev_name` that ends in a UUID (`df.c:1103-1115`, ported in `run::get_dev`); upstream canonicalises every mount path, which changes what `df` prints for a bind mount |
| `tests/by-util/test_df.rs` (65 tests) | same | ported (61) | the four others are listed below |

## Excluded upstream tests

| Test | Reason |
|---|---|
| `test_df_compatible_sync` | `--sync` is out of scope on the spec card §3 (it asks for a system-wide `sync(2)` — `df.c:1817-1818` — which the linkage contract has no call for), so the applet refuses it and the run does not succeed. The refusal is ported instead as `test_sync_and_no_sync_are_refused` and pinned by the `df-edge-sync`/`df-edge-no-sync` golden cases. |
| `test_inodes_not_supported_windows` | Upstream's own `#[cfg(windows)]` test: on Windows its `df` prints `df: doesn't support -i option` and exits 0. gvnix's `df` is built for the Linux/Unix contract (`src/platform/`), where `-i` works; there is no platform where that message is right. |
| `test_snippet_points_at_the_unknown_unit_of_block_size` | Upstream-only diagnostic: a code snippet with a caret under the unknown unit, behind uutils' `feat_diagnostics`. GNU coreutils 9.4 — the pinned reference — prints one plain line, and `test_plain_message_when_stderr_is_a_pipe` (ported) checks that line. |
| `test_snippet_underlines_a_zero_block_size` | same |

`test_df_masked_proc_fallback` is **ported**, and it no-ops here: its helper asks for a
mount namespace (`unshare -rm`), which this machine refuses (`unshare: write failed
/proc/self/uid_map: Operation not permitted`), exactly as it does upstream. The path it
covers — a mount table that cannot be read — is pinned without privileges by
`df-edge-table-paths`'s fixture and by `run::read_table`'s unit test.

## Adapted assertions in the ported tests

Five ported tests assert something the pinned upstream does not, because the reference
does not. All were measured with `cargo xtask gnu-run df -- …`; they are marked `// gvnix:`
in `tests/uutils.rs`.

| Test | What the reference does |
|---|---|
| `test_include_exclude_same_type` | `add_fs_type` prepends (`df.c:1490`), so `df -t ext4 -x ext4 -t ext3 -x ext3` reports `ext3` first. The quotes are `quote()`'s ‘…’, not `'…'`. |
| `test_output_field_no_more_than_once` | `option --output: field ‘target’ used more than once` — ‘…’ quoting (`df.c:463`). |
| `test_df_binary_edge_cases` | `df -B0b` and `df -B0B`: the message names the option **as it was written** (`xstrtol_fatal` gets both `oi` and `c`), so `-B0b` says `invalid -B argument '0b'`; and `0B` is refused as a whole (`invalid -B argument`), not as a bad suffix, because `B` alone is not in the suffix set `human.c` passes (`"eEgGkKmMpPtTyYzZ0"`). Both forms are asserted. |
| `test_plain_message_when_stderr_is_a_pipe` | same naming rule: `-B 1fb` gives `invalid suffix in -B argument '1fb'`. The long form is also asserted, where upstream's text is what the reference prints. |
| `test_df_arguments_override_themselves`, `test_df_conflicts_overriding` | the two `--sync`/`--no-sync` lines are left out (see the excluded tests above); everything else is kept. |

## Differences from the reference (candidate upstream fixes)

Found while porting, measured with `cargo xtask gnu-run df` against coreutils 9.4. Not
fixed here (the vendor tree is read-only); listed so Claude can report them.

1. **The option name in a block-size error.** uutils says `invalid suffix in --block-size
   argument '0B'`; GNU says `invalid -B argument '0B'` for `-B0B` and reserves
   `--block-size` for the long form, and it does not call `0B` a suffix. Two of upstream's
   tests encode its own wording.
2. **The order of the `-t`/`-x` conflict report.** Upstream reports the selected types in
   the order they were written; GNU's list is a prepend list, so it reports the reverse.
3. **`--sync`.** Upstream implements it (and tests it as working); GNU 9.4 has it too, so
   this is not an upstream bug — the spec card simply puts it out of scope for the pilot.
4. **A mount table read through `mountinfo` only.** Upstream's `get_all_filesystems` reads
   `/proc/self/mountinfo` and falls back to nothing; the reference falls back from
   `getmntinfo`/`statvfs` to reading `/etc/mtab`, and reports
   `cannot read table of mounted file systems` when both fail. Not comparable through the
   contract (the core owns the table), noted here because the upstream test that covers it
   no-ops without privileges.

## The reference build is patched: two types upstream does not call dummy

Nothing here is a difference between upstream and GNU either — it is a difference between
the **pinned** GNU and pristine 9.4, and we follow the pinned one (G4 and G5 compare that
binary, and so does the review differential). `tests/gnu-ref/Dockerfile:10`
installs `coreutils=9.4-3ubuntu6.3`, Ubuntu's build, which carries
`debian/patches/treat-devtmpfs-and-squashfs-as-dummy-filesystems.patch`. Read in the image:

```console
$ zcat /usr/share/doc/coreutils/changelog.Debian.gz | grep -A6 devtmpfs
  - d/p/treat-devtmpfs-and-squashfs-as-dummy-filesystems.patch:
    + Avoid displaying snaps in output from df and other tools, by
      excluding display of squashfs filesystems.
      (LP #1219529, #1756595)
    + Exclude devtmpfs filesystems in output from df and other tools
      since it is a dummy filesystem.
      (LP #1219529)
```

The patch extends `ME_DUMMY_0` (`lib/mountlist.c:171-188` in the source we read) with
`devtmpfs` and `squashfs`; the mount-entry filters at `df.c:743` and `df.c:1022` then
skip such a row unless `-a` (`df.c:1623-1625`) or a listed operand reaches it
(`show_listed_fs`, `df.c:70`). Vendored upstream has neither type — it reads the same
list from `src/uu/df/src/df.rs`'s port of the mount table — so `df -t devtmpfs` on a
host with a devtmpfs prints its row there and says `no file systems processed` here
(`df.c:1849`). `src/run.rs::is_dummy()` carries the two types with the changelog lines
in its doc comment; NOTES.md, "The reference build's dummy file systems" is the case table
and the fixture rows that pin it.

## Upstream bugs found

1 and 2 above. No defect in upstream's *code* was found beyond those two behavioural
differences; the two bugs our own port had (a block size read from the environment in POSIX
mode, and `u64::MAX` left behind by a specification with no digits at all) are ours and are
recorded in `NOTES.md`.
