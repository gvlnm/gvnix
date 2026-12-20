# `df` notes

## Known differences from GNU

| | |
|---|---|
| `--sync`, `--no-sync` | Refused: `option '--sync' is not supported by gvnix yet`. The spec card (§3) puts them out of scope — GNU's `--sync` calls `sync(2)` (`df.c:1817-1818`), a system-wide side effect; the contract has the action class for one (`ActionClass::Admin`) but no call for it, so `RunCtx` cannot reach `sync(2)` — and refusing is what `docs/08` asks for an out-of-scope option (`df` still prints no table, so silently ignoring it would change the output). Pinned by `df-edge-sync`/`df-edge-no-sync` and `test_sync_and_no_sync_are_refused`. Under `OPTIONS_IN_ORDER`
(api-0.80, src/lib.rs) the refusal is not reported for a command line that contains a
later option glibc rejects, because `df.c:1677-1682` accepts both and glibc's error is
what GNU prints there (`df-err-order-sync-then-getopt`, `cargo xtask gnu-run df -- --sync
-Q`). Every in-scope option behaves as GNU 9.4 does: `cargo xtask gnu-diff df` compares
170 argument vectors. |
| Where the mount table comes from | GNU reads `getmntinfo`/`/etc/proc/mounts` and falls back to `/etc/mtab`; `df` asks the core (`RunCtx::mounts`, 04 §0 row 0.44), which reads the kernel's table and nothing else. Same message when there is no table at all (`cannot read table of mounted file systems`), one fewer table that could be stale. On Linux the two agree; the difference shows up only where `/etc/mtab` is a real file with its own contents (older systems, `mount` wrappers), which is a platform the applet does not claim (`src/platform/`). |

## Deliberate deviations (approved by Claude)

| | |
|---|---|
| Character widths | GNU's `mbswidth`/`iswprint` depend on the C locale; the core's (`gvnix_applet_api::gnu::mbswidth`, used here exactly where `df.c` uses it: `get_header`, `print_table`, `replace_problematic_chars`) always decode UTF-8 and count a non-ASCII character as its display width. With `LC_ALL=C` and a mount point holding non-ASCII bytes, GNU counts bytes and `df` counts characters, so a table with such a name can be padded differently. `test_file_column_width_if_filename_contains_unicode_chars` pins the UTF-8 reading; it is what `ls` does too, so changing it is a core decision, not an applet one. |
| Fields the arguments do not show | `--select`/`--sql` may ask for a field the options left out (`df -i --select size`): it is computed, because in gvnix the schema, not the table, decides what a stage produces. GNU has no such option; for the fields it does have, `describe` reports the mask the options activate (spec card §4.1), which is what the `describe` golden cases pin. |
| `--output` names vs field names | Unchanged from GNU: `--output` takes GNU's names (`pcent`, `ipcent`), the structured options take the schema's (`use_pct`, `iuse_pct`). Documented in `USAGE.md` §1 because the two lists sit side by side on one command line. |

Accepted although the spec card's §3 table does not list them, because GNU accepts them and
refusing them would change the exit status of an existing script: `-m` (blocks of 1 MiB),
`-v` (ignored, "for SysV compatibility"), `-F` (a synonym of `-t`). Each carries a
`// gvnix:` comment in `args::command` and is covered by the option tests.

## What the reference taught us that upstream does not do

Four of uutils' own tests assert behaviour GNU 9.4 does not have, and our port follows the
reference. Measured with `cargo xtask gnu-run df`, recorded in `UPSTREAM.md`:

* A block-size error names the option **as it was written** (`invalid -B argument '0b'`,
  `invalid suffix in -B argument '1fb'`), because `xstrtol_fatal` is given both the long
  index and the short character. uutils always says `--block-size`, and calls `0B` a bad
  suffix, which it is not: `B` is not in the suffix set `human.c` passes for these options.
* `-t ext4 -x ext4 -t ext3 -x ext3` reports `ext3` **first**: `add_fs_type` prepends.
* The quoting in two messages is GNU's `quote()` (`field ‘target’ unknown`).
* `--sync` works there; it is out of scope here (above).

Two bugs the ported tests found in **our** code, both fixed:

* `df -P` with `DF_BLOCK_SIZE` set used it. `df.c:1730-1739` reads the environment only
  when no unit option was given *and* not in POSIX output format, where the size is 512 with
  `POSIXLY_CORRECT` and 1024 without.
* A size specification with no digit in it left `u64::MAX` behind, so `DF_BLOCK_SIZE=invalid`
  printed `16E-blocks`. `xstrtoumax` leaves the value alone; `human_options` then sees the
  0 it started with and substitutes the default.

## The reference build's dummy file systems (`devtmpfs`, `squashfs`)

The reference is not pristine GNU: `tests/gnu-ref/Dockerfile:10` pins
`coreutils=9.4-3ubuntu6.3`, the Ubuntu build, which carries
`debian/patches/treat-devtmpfs-and-squashfs-as-dummy-filesystems.patch`. In the image:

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

That patch adds the two types to `ME_DUMMY_0` (`lib/mountlist.c:171-188` in the source we
read; the patch says “`|| strcmp (Fs_type, "devtmpfs") == 0 || strcmp (Fs_type,
"squashfs") == 0`”). Every golden and every `gnu-diff` row comes from that binary, so
`src/run.rs::is_dummy()` carries both types, and this is what the applet must do:

| Case | The reference | The line |
|---|---|---|
| plain `df` | no `devtmpfs`/`squashfs` row | `df.c:743` — `(me->me_dummy && !show_all_fs && !show_listed_fs)` |
| `df -a` | both rows, in table order | `show_all_fs = true`, `df.c:1623-1625` |
| `df -t devtmpfs` | `df: no file systems processed`, exit 1, no `Try` line | the type filter does not undo the dummy filter (`df.c:1022`), and nothing is printed → `df.c:1849` |
| `df /run/udev` (a file on one) | the row is printed | `show_listed_fs`: “even if it's a dummy (automounter) entry”, `df.c:70` |
| `-l`, `-x`, `-t` of another type | the dummy rows are not in the run at all | the same two filters |

On a host whose `/dev` is devtmpfs — the review's differential host, and any Ubuntu with
udev — plain `df` prints no `udev /dev` row; that is where the difference was seen (REVIEW.md
round 1, item 2). Pristine 9.4 prints it. `snap` images (`/snap/*/current` on such a host,
type `squashfs`, source `/dev/loopN`) are hidden there and shown by `-a`.

The fixture (`tests/fixtures/df/mountinfo`, rows 18 and 19, with their `statfs` lines) is
the only table in this applet that contains one of each type, so the four cases above are
fixture goldens (`df-edge-dummy-*` in tests/golden/edge.yaml, written by hand and
`skip_gnu`: GNU cannot be shown a fixture table), the `df-a` case in text.yaml carries
both rows, and `df-default` shows neither. `run.rs`'s own test
`the_two_dummy_types_of_the_reference_build_are_dummy` runs all three shapes. USAGE.md §1
and the `-a` row of its option list say it in user words.

## In-loop and post-loop checks (api-0.80, `OPTIONS_IN_ORDER`)

The applet opts in (`src/lib.rs`: `const OPTIONS_IN_ORDER: bool = true;`) because `df.c`
reads its option values *inside* its option loop: `while (true) { int c = getopt_long
(argc, argv, "aB:iF:hHklmPTt:vx:", long_options, &oi); … switch (c) … }`, `df.c:1613-1728`
(the optstring at `df.c:1616`). glibc reports an option error when its loop *reaches* that
option, so a bad value written earlier is what the user sees and the later option is never
read. When the core's option check fails at argument *k* it calls `parse()` again on
the arguments before *k* with `ctx.options_cut` set
(`crates/gvnix-applet-api/src/registry.rs:217-234`, `crates/gvnix-applet-api/src/ctx.rs:47-57`);
`src/args.rs` replays the arguments through the option table in order, so its checks land
where the reference's are, and returns `Ok` at the cut (`parse`'s `if cut { return Ok (a)
}`) without any of the post-loop work. The contract's own fixture for the behaviour is the
`test-inorder` applet in `crates/gvnix-applet-api/tests/contract.rs:981-1050`.

| what | where in `df.c` | under a cut |
|---|---|---|
| `-B`/`--block-size` value | `df.c:1626-1633`: `human_options (optarg, …)` at 1628-1629, then `xstrtol_fatal (e, oi, c, long_options, optarg)` at 1630-1631 → `lib/xstrtol-error.c:86` reports it (`invalid [-B\|--block-size] argument '…'`, the option **as written**, suffix set from `human.c:439-440`), `:96-97` end the run | reported: `UsageError::fatal(msg, 1)` — one line, no `Try`, exit 1 (`df-err-order-block`, `df-err-order-block-long`) |
| `-i`, `-T`, `-P` vs `--output` | `df.c:1634-1641`, `df.c:1661-1676`, `df.c:1669-1676`; `--output`'s own checks `df.c:1697-1712`; the text is `msg_mut_excl` (`df.c:1611`), then `usage (EXIT_FAILURE)` (`df.c:1522-1582`, `exit (status)` at `df.c:1581`) | reported: `UsageError::new` (with the `Try` line), exit 1 (`df-err-order-mutual`) |
| `--output`'s field list | `df.c:1713-1715`: `header_mode = OUTPUT_MODE; if (optarg) decode_output_arg (optarg);` → `df.c:431-497`, unknown field at `df.c:456-457`, a field twice at `df.c:460-466`, both through `usage (EXIT_FAILURE)` | reported (`df-err-order-field`, `df-err-order-field-twice`, `df-err-order-both-values`: the first bad value in the command line wins) |
| the other value-taking options | `-t`/`-F`/`-x`: `df.c:1684-1688`, `df.c:1693-1695` → `add_fs_type`/`add_excluded_fs_type` (`df.c:1499-1507`, `df.c:1512-1520`) prepend and validate nothing; `-h`/`-H`/`-k`/`-m` (`df.c:1642-1660`) and `-v` (`df.c:1690-1692`) take no value | nothing to answer; the loop's own effects (the last unit option wins, the prepend order) are kept |
| `--sync`/`--no-sync` | `df.c:1677-1682`: accepted (`require_sync`), used at `df.c:1817-1818` | **not** answered here: the refusal of an out-of-scope option is ours, and `df.c` gives no error at that point, so `Ok` lets glibc's message through — which is what GNU prints (`df-err-order-sync-then-getopt`) |
| `--help`/`--version`, an unknown option | `df.c:1722-1723`, `default: usage (EXIT_FAILURE)` at `df.c:1725-1726` | the core's own: a display option ends the check and nothing follows it; an unknown option is glibc's message (`df-err-order-type-then-getopt`) |
| **after the loop**: the block size of the environment | `df.c:1730-1740` (`if (human_output_opts == -1)`, `DF_BLOCK_SIZE`/`BLOCK_SIZE`/`BLOCKSIZE`, 512 with `POSIXLY_CORRECT`) | not answered (a cut returns before it) — the value is dropped (`registry.rs:229-233`) |
| **after the loop**: the header mode | `df.c:1742-1747` (`human_autoscale` → `HUMAN_MODE`, else `posix_format` → `POSIX_MODE`) | not answered |
| **after the loop**: a type both selected and excluded | `df.c:1749-1770`: `error (0, 0, "file system type %s both selected and excluded", quote (…))` for each selected type in `fs_select_list` (`df.c:1753-1767`), then `return EXIT_FAILURE` at `df.c:1768-1769` | not answered: under no cut it is carried to `run` as `DfArgs::refuse` (`df-err-type-both`, `df-err-order-type-then-getopt` shows getopt's error winning under a cut) |
| **after the loop**: the operands, the table, the output | `df.c:1772-1788` (`automount_stat_err` per operand), `df.c:1790-1820` (the table, `get_field_list`, `get_header`), `df.c:1821-1852` (`print_table`, the exit status) | `run`'s own work; no stage runs at all when the core reports a usage error |

The unit tests for both halves are `args::tests::an_in_loop_value_error_is_reported_before_a
later_getopt_error`, `the_first_bad_value_in_the_command_line_wins` and
`a_cut_answers_nothing_for_the_checks_gnu_makes_after_its_loop` (they build the cut the way
the registry does, through `OptTable::check_at`); `tests::option_values_reach_the_user_in_gnus_order`
in `src/lib.rs` runs the opt-in itself through the core, so it fails if the constant is
dropped. One thing a cut cannot do: GNU prints its own getopt line *between* the message
of an in-loop check and the `Try` line when more options follow
(`df -B x -Q` prints `invalid -B argument 'x'`, no `Try` line — measured, and the
`df-err-order-*` goldens record exactly that), so one message is all the user gets, as
here.

## G10 (waived by the spec card §10): one timing, for information

`benches/bench.yaml` is not empty although the card waives G10: the gate tool has no
"waived" state and reports FAIL for an empty list (`xtask/src/tools.rs:307-310`), so the
rows are the three widest paths the applet has — the whole table, `-a -i -T` (every entry
kept, the other column family), and a dozen FILE operands — at the default thresholds. What
`df` does is one table read plus one `statvfs` per entry, so every row measures process
start-up plus a dozen syscalls. Measured once on this machine (2026-11-21) as 200
runs of each in a shell loop, release build as G10 builds it
(`--target x86_64-unknown-linux-gnu`, static, `-crt-static`), against the host's
GNU coreutils 9.4 `df`, 200 runs of each in a shell loop:

| | wall (200 ×) | peak RSS |
|---|---|---|
| `gvnix df` (this machine's 12 mounts) | 0.259 s | 7 936 KiB |
| `df` | 0.148 s | 2 304 KiB |
| `gvnix --version` (the same binary, doing nothing) | 0.174 s | — |

So ~⅔ of `gvnix df`'s time is the core starting, before any applet runs; the part that is
`df` is under GNU's own total, and the RSS is well inside the default threshold of 2× GNU
+ 8 MiB. `gvnix df` allocates one row per mount table entry and nothing in proportion to
their size. The rows themselves, from CI's G10 on `e706a9a` and from `cargo xtask bench
df` here (load average 1.2 at the time): `df-table` x1.27–x1.44, `df-all-inodes`
x1.34–x1.39, `df-operands` x1.24 — all inside the gate. `df-operands` with only four
operands measured x1.47: at that size both sides do so little work that the ratio is
pure start-up, which is why the row names twelve paths. The wall ratio is the core's
start-up, not `df`'s work — that is exactly what the card means by "waived", and it also
makes the rows load-sensitive: the hub measured x1.33-x1.43 for the three rows with the
host at load average 1.2 and x1.34-x1.52 with it at load average 11.7, where `df-all-inodes`
crossed its 1.5 edge and G10 reported FAIL (PR.md, "Gates and CI", records `uptime` for
both runs). The thresholds stay at 05 §G10's defaults: no row is relaxed to make a gate
pass; the gate is reported as it measured.

## Open questions for review

* The wording of the refusal for an out-of-scope option is the core's
  (`option '--sync' is not supported by gvnix yet`); GNU has no such message. Fine, or
  should an applet be able to name the reason (`sync(2)` is not in the contract)?
* `df` reads no port, so `--input`/an upstream edge is an error. The pipeline suite checks
  that a stage in front of `df` is simply dropped (as a shell drops it). Is that the
  documented behaviour for every source applet, or should `df` warn?
