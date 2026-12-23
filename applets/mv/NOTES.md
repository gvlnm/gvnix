# `mv` notes

What surprised me while implementing this, and what the reference actually does. Every
claim below was measured with `cargo xtask gnu-run mv -- …` (GNU 9.4 inside
`gvnix-gnu-ref:02f2fcaa4b95`) or by running both binaries side by side in that
container against the same fixture; the case ids point at `tests/golden/*`, and the line
numbers at `coreutils-9.4`. They were re-checked line by line against the reference
GNU tree's `src` in review round 3 (the tree under `~/cache/gnu-src/`
is byte-identical to it, so any anchor that disagreed with one disagreed with both): every
`copy.c`/`mv.c` anchor below and in `src/` is the reference's own line, verified with `awk
'NR>=a && NR<=b'` on that source.

## Scope decisions

* The card's §2 is `-f -n -u -t -T -v --strip-trailing-slashes`; `-i`, `-b/--backup`,
  `-Z`, `--exchange` are refused (08 §2: listed in `--help`, refused in `parse()`).
  Three more of GNU 9.4's options are neither in §2 nor in §3 — `--debug`,
  `--no-copy`, `-S/--suffix` (`mv.c:63-81` lists them). They are treated like the §3
  ones: kept in `--help` with GNU's own text, refused with
  `option '--debug' is not supported by gvnix yet` (golden `mv-err-debug-refused`,
  `mv-err-no-copy-refused`, `mv-err-suffix-refused`). Refusing them is the safer
  reading of "implement only the flags listed as In scope"; the flag itself is accepted
  by `mv --help`, so nothing suggests we implement it.
* `--exchange` is not a GNU option at all, only uutils'. It stays in `--help` because
  that is where a user meets it, with the text marked `(not a GNU option)` (golden
  `mv-err-exchange-refused` — where the reference's answer, `unrecognized option`, is
  *not* what we print, deliberately: 08 §2 wants the refusal, not an unknown-option).

## Known differences from GNU

1. **A FIFO cannot be moved across devices.** `copy.c:3111-3123` re-creates it with
   `mknodat`, which needs no privilege, so the reference succeeds. `AuthFs` has no
   call that creates a special file, so we print `cannot create fifo '…': Operation
   not permitted` and exit 1. Character and block devices behave the same in both,
   because there the reference's `mknodat` fails too — `mv -v /dev/null
   /dev/shm/probe/` prints the same two lines in both binaries (see
   `CONTRACT_REQUEST.md` §1 for both measurements). Two upstream tests are `#[ignore]`
   for this: `test_special_file_different_filesystem`,
   `test_mv_dir_with_fifo_across_partitions`.
2. **A tree deeper than about 2 000 directories cannot be *copied* across devices.**
   The copy walks it by absolute paths (`AuthFs` takes a path, and `copy_dir` builds
   `src/join(dst, name)` per entry), so it reaches `PATH_MAX` (4 096 bytes) and answers
   `File name too long` where the reference, which walks with `mkdirat`/`openat`
   relative to a parent descriptor (`copy.c:2917-3030`), keeps going. Measured on a
   32 771-level tree under `/` of this host (`find / -xdev -type d -printf '%d\n' | sort -n | tail -1`).
   The *stack* is no longer the limit — see "A deep tree costs heap, not stack".
   **This is the copy phase only.** The removal phase walks by handle since the review
   round 1 (`DirHandle`, api-0.53) and is not limited by `PATH_MAX` — see
   "Removing the source is a walk by handle". The copy was left path-based on purpose:
   the reference's `copy_dir` is path-based too (`copy.c:822-880`, one
   `file_name_concat` per entry), and moving our copy to
   `DirHandle::create_dir_at`/`open_dir_at` (`crates/gvnix-applet-api/src/fs.rs:162`,
   `:129`) would be a second change of the same shape that no finding asks for. If it
   is ever done, this difference disappears rather than moving.
3. **Extended attributes are not carried across the copy.** 9.4 copies them
   (`copy.c:3280`); we cannot, because there is no xattr call in the contract
   (`CONTRACT_REQUEST.md` §2, with the measurement). The move succeeds either way.
   No option of §2 or §3 concerns attributes, so no gate sees the difference.
4. **Where a name is replaced while the removal walks, we leave the new thing alone
   and the reference may empty it.** `rm_open` refuses to descend into a directory that
   is not the one the parent described, and answers the `ENOENT` that `fts_safe_changedir`
   calls "disinformation" (lib/fts.c:2039-2098). The reference makes that comparison
   only for a logical walk, for `..`, or where `O_NOFOLLOW` is missing (the comment at
   lib/fts.c:2079-2085), so it walks into the swapped-in directory and removes its
   files — files this move never copied. The window is between the description of an
   entry and the `openat`: microseconds unless another stage races with the move, so no
   `golden` case shows it, and the race the review measured
   (`mv-review/race.sh`: the source renamed and replaced by a link a quarter of the way
   through) answers identically in both — `cannot remove 't/a': Not a directory` and
   `victim` complete.

Everything else is identical where it can be measured: `cargo xtask gnu-diff mv` is
177 cases, all byte-identical, and the five golden suites are recorded from the
reference (case ids in §8 of the card included). The review's own differentials
agree with that: the review's `cases.sh` (not shipped) is 61 cases with one
difference — the FIFO of §1 — and its `xerr.sh` (not shipped) is 35
cross-device error cases with **0** differences since review round 2 fixed the two
wordings of FINDING 5a/5b; `prompts.py` (540 runs, stdin a pty and a pipe) differs
only in the six `--help` runs, which are upstream's help text, not behaviour.
Since the review round 1 fixed the mode-000 case (§4 here is a
*race*, not a difference any harness can reach).

## A deep tree costs heap, not stack

`copy_dir` and `remove_tree` walk a tree the way GNU's `copy_dir` and `rm` do —
depth-first, in the same per-directory order, announcing the same lines — but with an
explicit frame stack (`Mover::dirs`, `Mover::rms`, `pump_dirs`) instead of recursion.
The first version recursed, as C does, and a 1 500-level tree copied to another device
aborted with a stack overflow while the reference copied it (measured: GNU `rc=0`, ours
SIGABRT at `run.rs` in `copy_dir`). The order of the `-v` lines is unchanged — a frame
is finished only after its children were, exactly as the recursion did — and it is
pinned by `run::tests::a_deep_tree_is_copied_and_removed_without_recursing` (1 500
levels, both directions).

Two other things the same comparison showed, both fixed in this applet and pinned by
`run::tests::an_unwritable_source_directory_is_left_where_it_is` (a source tree with a
555 directory, copied to another device, measured against the reference line by line):

* a directory created as a copy of a source that denies its owner a write (mode 555, or
  a mode the umask took bits from) must be widened to `mode | S_IRWXU` while its
  contents are written, and put back afterwards (`copy.c:2950-2972`) — otherwise the
  copy of a file inside it fails with EACCES where the reference copies it and only the
  *removal* of the source fails. The put-back belongs to **every** exit from the
  directory, including the one where its contents could not be listed at all
  (`copy.c:3246`, `delayed_ok`, and the comment at 3236-3245: "Don't just return if
  this fails -- otherwise, the failure to read a single file in a source directory
  would cause the containing destination directory not to have owner/perms set properly"
  ): `mv -v u X/` with `u` at mode 000 leaves `X/u` at 000, and this applet left it at
  the widened 700 until the review round 1 (FINDING 4, `mv-review/cases.sh`). Pinned
  by `run::tests::an_unreadable_source_directory_keeps_its_mode`;
* `rm` does not "stop at the first failure" and does not keep trying either: a failed
  unlink marks every ancestor of that entry (`src/remove.c:373-384`) and a marked
  directory is then neither attempted nor mentioned (`src/remove.c:206`), so the
  follow-up `Directory not empty` errors that a naive post-order produces are *not*
  in the reference's output. A directory that could not be listed is still attempted,
  with the listing's errno if the `rmdir`'s is meaningless (`src/remove.c:420-431`),
  and an entry whose `stat` failed is attempted as a file (`src/remove.c:545-575`).

One more reason not to look at a name twice: the layout code used to call `as_dir` (the
last operand) twice — once to test it, once to get the errno for the message — and in
the forked fuzz run another worker changed that name in between, so `unwrap_err()` saw
an `Ok`. The reference keeps the one `stat` it did (`mv.c:468-495`) and switches on it;
so do we, and the fuzz target's fixture is deliberately shared between workers so this
kind of race stays reachable.

## Removing the source is a walk by handle (api-0.53)

The removal phase of a cross-device move is `rm` over the source, and `rm` is a walk
by descriptor: `fts` opens a directory, reads it with `readdir`, and unlinks
through the descriptor it holds (`src/remove.c` and `lib/fts.c`). Until the review
round 1 this applet resolved every name by path again — `read_dir(p)`, then
`remove_file(join(p, name))` — so the second resolution is a question about a name
that another stage may already have changed. Rename `t/a` and put a link to
`victim` in its place while the removal is running and every later removal of
`t/a`'s entries goes through that link: the files deleted are `victim`'s, and no
amount of post-order logic or ancestor marking makes that visible.

Measured with the reviewer's race script, not shipped (`mv t /dev/shm
/…`, `t/a` 20 000 files, `victim` 20 000 files of the same names, the swap placed
when a quarter of `t/a` is gone):

```
gnu  run 1: rc=1 victim left 20000/20000      gnu  run 2: rc=1 victim left 20000/20000
gvnix run 1: rc=1 victim left  7023/20000      gvnix run 2: rc=1 victim left  6360/20000
```

After the change, `victim left 20000/20000` in all three runs, as GNU, and the same
line on the reference's side of the script (`PR.md` carries the output).

What the code does now (`src/run.rs`, `remove_tree`/`RmFrame`/`rm_open`):

* every `RmFrame` owns the `DirHandle` of its directory; the source directory itself
  is opened with `ctx.fs().open_dir(p, false)` and removed by path, as `fts` does for
  its root (`src/remove.c:391-403`);
* entries come from `DirHandle::entries` (no second resolution, `.`/`..` already
  excluded); an entry the listing cannot describe (`d_type` unknown) is stated with
  `metadata_at(name, false)`; a directory is *also* stated, because that is what
  `fts_build` does — "If it *is* a directory, then (currently) we stat it regardless,
  in order to get device and inode numbers" (lib/fts.c:1528-1544) — and the number is
  what the next rule needs;
* a subdirectory is entered with `open_dir_at(name)`, never by path, and a symbolic
  link there is refused by the API rather than followed;
* every entry is removed with its parent frame's `remove_at(name, is_dir)` — `unlink
  at`, and for the source itself `remove_dir(p)`;
* the display path stays as fts' `fts_path` (`RmFrame.p`), so every message and
  every `-v` line is spelled exactly as before; the listing order and `mark_ancestor
  dirs` are untouched. `mv-review/cases.sh` and the 177-row `gnu-diff` matrix both
  stayed byte-identical, which is the proof that none of that changed.

The identity check the review asked for: after opening, `rm_open` compares
`handle.metadata().identity()` with the identity of the directory the copy walked
(`Mover::moved_src`, recorded in `copy_entry` from the source's `FileMeta` for the
operand, `None` for a non-directory source) or, for a subdirectory, with the `fstatat`
it just made through the parent. On a difference the walk does not descend and reports
the errno `fts_safe_changedir` answers in that case: `__set_errno (ENOENT)` under the
comment `/* disinformation */` (lib/fts.c:2039-2098, reached from the descend at
1399), which arrives at `rm` as an `FTS_DNR` and is printed by the `rmdir`'s report
(`src/remove.c:420-431`). Note that `fts` itself makes that comparison only for a
logical walk, for `..`, or where `O_NOFOLLOW` is unavailable (2079-2085) — it does
not need it for a physical walk, because `openat` with `O_NOFOLLOW` cannot land on a
link; a *directory* swapped in after the description is exactly the case where the
two differ, and there we leave the new directory's files alone while the reference
would remove them. That is stated under "Known differences from GNU" 4 rather than
hidden: the window is between the `fstatat`/listing and the `openat`, and no
`golden` case or `cases.sh` row reaches it — I could not arrange one, and the
measured races (link, and directory, `target/scratch/swap.sh`, `swapdir2.sh`) come
out identical to the reference.

The api-0.66 descriptor budget (`crates/gvnix-applet-api/src/dirfd.rs`) is what lets
a tree deeper than `RLIMIT_NOFILE` keep this walk: at most [`dirfd.limit`] handles
hold a descriptor at once and a closed one is opened again by name with the same
`(dev, ino)` check. Nothing in the applet has to do anything for it; the 1 500-level
test passes through it with `GVNIX_TEST_DIR_FDS` at its default.

## The option walk could not be a clap parse

`parse()` walks the raw `argv` in `getopt_long` order (`src/args.rs::events`), with
the core's `OptTable` for the spellings. Not out of taste — these are observable, and
clap's `ArgMatches` has no order:

* The last of `-f`, `-n`, `--update=all`, `--update=none` wins, and `--update=all`
  additionally *undoes* a previous `-n` unless `-n` came last
  (`mv.c:395-409`; golden `mv-last-flag-wins`, `mv-f-after-n`).
* A second `-t` is diagnosed while the options are read, before any operand check
  (`mv.c:370-376`, `multiple target directories specified`; golden
  `mv-err-multiple-targets`).
* `-t` with `-T` is GNU's own sentence, `cannot combine --target-directory (-t) and
  --no-target-directory (-T)` (`mv.c:377-385`; golden `mv-err-t-and-T`).
* `--update=PARAMETER` goes through `xargmatch`: an unambiguous prefix is accepted
  (`--update=non` is `none`), an ambiguous one names the possibilities in the table's
  order (`mv.c:400-409`, `lib/xmatch.c`); golden `mv-err-usage-update-*`.
* `--update` with no `=value` is `-u`'s meaning (`x.update = true`, `mv.c:391-393`),
  which is a different thing from `--update=all`.
* `-h` and `-V` are invalid options: GNU's optstring is `"bfint:uvS:TZ"` (golden
  `mv-err-usage-h`). A long option abbreviation resolves against GNU's table order,
  so `--s` is ambiguous between `--strip-trailing-slashes` and `--suffix` (golden
  `mv-err-usage-ambiguous`).
* Usage errors exit 1: `mv.c:281` calls `usage (EXIT_FAILURE)`. The applet states it
  (`const USAGE_EXIT: u8 = 1` in `src/lib.rs:71`, asserted at `:143`) even though 1 is
  also the core's default, because other applets override it to GNU's 2 (`ls`, `sort`)
  and a reader must not have to look that up.

`command()` is still upstream's `uu_app()` in shape, and it is what renders `--help`
(UPSTREAM.md, "Approach per function").

## Where GNU's order of operations shows through the text

* With exactly two operands, `main` attempts the rename **before** deciding whether the
  last operand is a directory (`mv.c:464-467`), and keeps its errno in
  `x.rename_errno` for the copy path to reuse (`copy.c:2404-2410`) instead of calling
  `rename` a second time. `--strip-trailing-slashes` is applied only *after* that
  probe (`mv.c:505-507`). The order is measurable: `mv -v l/ e` where `l` stands for a
  directory fails with `cannot move 'l/' to 'e/l': Not a directory`, because the
  trailing slash reaches the kernel, while
  `mv --strip-trailing-slashes -v l/ e` renames the link itself
  (`renamed 'l' -> 'e/l'`). Pinned by golden `mv-err-source-symlink-slash`,
  `mv-err-source-symlink-slash-t` and `mv-symlink-source-slash-stripped`, and measured
  side by side in the reference container.
* The destination of `-t DIR`/an implicit target is
  `file_name_concat (DIR, last_component (SOURCE))`, and `last_component` keeps the
  source's trailing slashes while `strip_trailing_slashes (dest_relname)` cuts them
  *inside the result* (`mv.c:540-545`, `lib/filenamecat-lgpl.c:39-83`). Measured:
  `mv -v dd/ e` announces `renamed 'dd/' -> 'e/dd'` — the source name keeps its
  slash, the destination never does.
* A cross-device **directory** copy announces every copy before any removal, because
  `mv.c:229-241` runs `rm` once over the source after `copy` returned. And the copy
  phase walks a directory's entries sorted by `d_ino` (`copy.c:834` +
  `lib/savedir.h:34-41` + `lib/savedir.c:153`), while the removal phase uses listing
  order — so a tree of `s/f`, `s/sub/g`, `s/sub/deep/h` comes out as three
  `created directory` lines, then two `copied`, then the `removed` sequence in a
  different order. Both are asserted in
  `run::tests::cross_device_directory_copy_announces_like_gnu` and measured with
  `mv -v s /tmp/x` in the container. uutils interleaves the removals and says `'src' ->
  'dst'` for directories: UPSTREAM.md, "Upstream bugs found" 4.
* `-n` and `--update=none` both leave the destination alone; only `-n` says so
  (`not replacing` as an *error*, and the exit status is 1) and only
  `--update=none` is silent with status 0 (`copy.c:2485-2495`, measured; golden
  `mv-n`, `mv-err-no-clobber-dir`, `mv-err-update-none-dir`).
* `--update` (older) compares *times*: the destination is kept if it is not older, and
  across devices the comparison is rounded to the destination's own timestamp
  granularity, so a source written in the same whole second as the destination does
  not replace it (`copy.c:2985-3010`; `dst_not_older`, unit-tested in
  `the_update_comparison_uses_times`).
* `-f` never prompts: it sets `interactive = I_ALWAYS_YES` (`mv.c:349-351`) and unlinks
  an existing destination first (`copy.c:2875-2892`). It is the only case that needs the
  card's third action, `mv.overwrite` (`mv-err-permission` and the `mv-actions-3` case
  both cover it). The one question `mv` asks with **no** option — an unwritable
  destination on a terminal — is not `-f`'s to skip by silence: `-f` skips it by setting
  `I_ALWAYS_YES`, and that difference is what `mv-review/prompts.py` runs (round 2,
  FINDING 4).

## Two tables, not one

* `dest_info`: with two or more sources into one directory, the identities of the
  destinations already written are kept, and a source that would land on one is
  refused in its own words: `mv -v p1/f p2/f d` says
  `will not overwrite just-created 'd/f' with 'p2/f'` (`copy.c:2295-2310`,
  `mv.c:505-510`, golden `mv-err-just-created`). Two hard links of one inode are
  refused earlier, as the same file (`same_file_ok`, `copy.c:1885-1893`).
  The table exists only when there are two or more sources (`mv.c:532-533`).
* `dcbr` (`remember_copied`, `copy.c:2663-2667` + `1146-1163`): while copying a tree,
  a source inode already copied is *linked* at the new name instead of copied again —
  that is what makes a cross-device move of two hard links leave two links
  (`test_mv_preserves_hardlinks_across_partitions`,
  `test_mv_preserves_complex_hardlinks_across_nested_directories`). uutils reaches the
  same result by pre-scanning directories (`hardlink.rs`), which behaves differently
  when a link is reachable through a symlink (`mv-err-same-file-link`,
  `test_mv_symlink_to_hardlinked_sibling_across_partitions`).

## Empty names, and the core's `AuthFs`

`AuthFs` resolves every path against the working directory, and an *empty* path
becomes the working directory (`crates/gvnix-sys/src/lib.rs:431`, `absolutize`). GNU
does not: `mv "" x` is `cannot stat '': No such file or directory`, because `""` goes
to `stat` as an empty name and answers `ENOENT`. So `lstat`/`stat2` answer `ENOENT`
themselves for an empty operand instead of asking the file system
(`src/run.rs:822-834`, golden `mv-err-empty-source`). An empty *destination* is
different again: `copy.c:2225` substitutes `.` for the syscalls and keeps the empty
string in the messages, which is why `mv f ''` says
`cannot overwrite directory '' with non-directory` while unlinking and writing to `.`
(golden `mv-err-empty-dest`, `mv-err-target-empty`).

## Output

* `-v` lines carry no `mv:` prefix — GNU writes them with `printf`, not `error()`
  (`copy.c:2540-2560`, `mv.c:243-249`); error records do carry it. Quoting is gnulib's
  `quoteaf`: a name is quoted with `'…'` only where a bare name would be ambiguous —
  which is why `mv- quote-name newline-name` cases exist in the text suite.
* The same three fields (`src`, `dst`, `op`) are written as rows on the structured
  path, and the two paths must agree byte for byte (G4's `[rows path]` pass);
  `mv-jsonl`, `mv-sql-1`, `mv-select`, `mv-route` in `tests/golden/structured.yaml`
  hold the row side.
* Not every `-v` line is a row. The card's schema has three fields and one `op` per
  *move*; the steps inside a cross-device copy — `created directory '…'`,
  `removed '…'`, `removed directory '…'` — have no place in it. They are written as
  the same bytes on both output paths (`run::out`, `text::created_directory/removed`),
  which is what 04 §9.1 asks for (the text of the two paths is equal) and what G4's
  `[rows path]` pass checks. `copied 'src' -> 'dst'` *is* a row: it is the move of one
  file, with `op = copy+remove`. If the reviewer wants those steps as rows too, the
  schema needs a fourth field or another `op` value — a schema decision, not an
  applet one, so it is not in this card. **Accepted for `coreutils.mv@1`** (review
  round 1, open question 5): the three fields stand, the steps are plain bytes on
  both paths, and turning them into rows would be a change of the card and of
  `API_VERSION`, not of this applet — recorded here so the next reader does not
  re-open it.
* The copy reads in 64 KiB chunks and never holds a file (`bounded_memory: true`,
  card §1). G7's `mv-bounded-mem` runs `mv -v f d` as the middle stage of a pipeline
  with 1 GiB offered to the process and requires the peak RSS to grow by less than
  64 MiB; G10 measures the real work — 10k files — against GNU.

## Performance (G10)

The card's row is "mv on 10k files (script)". The G10 harness cannot repeat it:
hyperfine runs one command 13 times with the same arguments, and a move is
destructive — the first run moves the files away and the other twelve measure
`cannot stat` (and the generated corpus is gone for the rest of the suite); hyperfine
1.18 also executes simple commands without a shell, so a glob in the arguments is not
expanded. `benches/bench.yaml` says so where the row would be, and runs the two rows
that *are* repeatable — `mv --update=none -t DIR file000…file199` over 200 existing
files (silent, exit 0, and the file system is unchanged, so every run does the same
work), and the same with one file so the difference between them is the per-operand
cost. `cargo xtask gate mv` at 14:54 (load average 9.7):

```
mv-skip-200: wall 1.88 ms vs GNU 1.87 ms (x1.00, max x1.5); RSS 5888 KiB vs GNU 2048 KiB (limit 12288 KiB)
mv-skip-1:   wall 0.68 ms vs GNU 0.76 ms (x0.90, max x1.5); RSS 5632 KiB vs GNU 2048 KiB (limit 12288 KiB)
```

The card's own workload, measured once with the fixture rebuilt before every timed
run (`/tmp/s` of 10 000 empty files moved to `/tmp/d` by `mv /tmp/s/* /tmp/d/`, in
the reference container, the same binary G10 builds —
`target/x86_64-unknown-linux-gnu/release/gvnix-dev`, static and stripped):

| Command | mean wall | peak RSS |
|---|---|---|
| `mv /tmp/s/* /tmp/d/` (GNU 9.4) | 309.8 ms ± 1.0 | 2 560 KiB |
| `gvnix mv /tmp/s/* /tmp/d/` | 355.7 ms ± 1.7 (**x1.15**, limit x1.5) | 10 464 KiB (limit 2·2 560 + 8 192 = 13 312 KiB) |

Both numbers are inside the thresholds. The 46 ms of difference is 4.6 µs per file, in
`lstat`-ing the destination name and building the two `PathBuf`s around it; the RSS
difference is the size of the binary (11 MiB mapped), not of anything the move holds —
the copy path reads in 64 KiB chunks, and the argument list is the only per-file
memory. If the reviewer wants the 10k-file row inside G10, the harness needs a
`--prepare` hook per row (a tooling change, outside this applet).

## The fuzz targets name paths, so they run in a fixture of their own

`mv`'s arguments are file names, and libFuzzer mutates them freely: `mv / x` is a valid
mutation, and on this machine `~/.cache` (where the fuzz scratch lives) is on another
device than `/`, so that single case copies everything below `/` — over 100 000
directories — and libFuzzer reports it as a 5-second timeout, not as a bug. The fuzz
targets therefore do what `applets/find/fuzz/fuzz_targets/fuzz_args.rs` does: create a
small fixture under the stage's own working directory (`GVNIX_TEST_CWD`, restored before
every run because a move consumes its source) and replace an argument that is absolute
or contains `..` with a name inside that fixture. Without that, `mv` would also have
been *moving real files out of the host's file system* between iterations, which makes
the run non-reproducible: the first `timeout-…` artifacts were exactly that (`mv / …`).
`fuzz_input` puts the fuzzed bytes where `mv` parses data — a name — since the applet
reads no input (card §1).

One environment note for whoever reruns G9: the fuzz corpus is shared between applets
(`~/.cache/ubox-fuzz/<name>`), and another applet's fuzzing had left a *dangling
symlink named `mv`* at its root, which made `create_dir_all` for our corpus fail with
`File exists (os error 17)` before any target ran. That is fixed and closed: the
dangling link was one of the 6,621 junk links an *unconfined* `ln` gate left on
2026-11-16 between 11:00 and 11:19 (327 in `$HOME`, 572 in `~/.cache`, 5,722 in
`~/.cache/ubox-fuzz` — `docs/CHANGELOG.md`, api-0.54, with the manifest of names and
targets in the review's escape manifest), all of which have been
removed, and api-0.52's sandbox plus api-0.54's resolution of symbolic links is what
keeps a fuzzed applet inside its scratch directory. Nothing is asked of this applet
(open question 7 of the review). **Never run a fuzz target or an experiment by hand
outside a scratch directory**: `target/scratch/` under this worktree, or a
`mktemp -d` that the same command removes.

## Review round 1 — the answers

The review (of `0.1.0`, tip `25a433b`) confirmed the option walk, the frame stacks,
the ancestor marking and 59 of its 61 differential cases. Its findings are addressed
in `src/run.rs` (see "Removing the source is a walk by handle", and the test-hygiene
change `test: mv unit tests clean their scratch dirs with a guard`); the open questions
are answered here so the record is complete.

1. **`mknod` (CONTRACT_REQUEST §1) and xattrs (§2): accepted as known differences for
   0.1.0.** The two `#[ignore]`d upstream tests stay, the two rows in "Known
   differences from GNU" stay, and §1/§2 of `CONTRACT_REQUEST.md` stay open: the core
   will add a FIFO call later — nothing to do here until it exists, and nothing in
   the card's flag scope touches attributes. `mv-review/cases.sh` ends at "61 cases, 1 differ" for exactly this
   reason — the FIFO row.
2. **`--debug`, `--no-copy`, `-S/--suffix`: refused, as they are.** Kept in `--help`
   with GNU's text, refused with `option '…' is not supported by gvnix yet`
   (golden `mv-err-debug-refused`, `mv-err-no-copy-refused`, `mv-err-suffix-refused`).
3. **`--exchange`'s "(not a GNU option)" stays.** It is accurate — uutils' option,
   not GNU 9.4's — and the card keeps the flag in `--help`.
4. **`mv-err-exchange-refused` with `skip_gnu: true` is right.** 08 §2 asks for the
   refusal, so GNU's `unrecognized option` is deliberately not what we print; the case
   records that the two differ.
5. The copy's `created directory` / `copied` / `removed` lines as plain bytes: see
   "Output" above — accepted for @1.
6. **Merged `api-0.54` and `origin/main`, and re-ran the gates** (the question was
   whether to move the branch up: yes). The branch now carries api-0.50…0.54 (the
   `DirHandle` walk of api-0.53 is what FINDING 1's fix is written with) and main's
   `316866c`, `gvnix-test: a scenario with read-only directories is removed`, which is
   the core's half of the leftover-directory finding: the ported suite's
   `TestScenario` fixtures that hold a mode-555 directory are now cleaned by the
   harness. Its half of the leftovers was mine (the guards in `dir()`, `other_fs()`
   and `OtherFs`).
7. The shared fuzz cache: closed by the cleanup and api-0.54 (see the fuzz section).
   Nothing in the applet.

**G10.** The `mv-skip-*` rows and the hand-measured 10 000-file row are accepted
as they are recorded here. An `xtask bench` that re-prepares the corpus for a
destructive benchmark is a core/tooling follow-up (Claude's), not this applet's; the
thresholds are unchanged.

## Review round 2 — the answers

Round 2 reviewed `0.1.0` at `920c6f1` (round 1's tip, CI green) on top of
`api-0.78`, and its five findings are answered below; the card's §2 last row,
§7 item 4 and `Input ports: in` came with `api-0.79`. Nothing here changed a
version: the branch stays at 0.1.0 until it is merged.

1. **The copy of a file to another device resolved `src` and `dst` twice**
   (FINDINGS 1 and 2). Measured on this host with the reviewer's two race
   programs, before the change and after — `/usr/bin/mv` and this applet on the
   same fixture, `/tmp` and `/dev/shm` are different devices:

   ```console
   $ python3 -I dstrace.py target/debug/gvnix-dev 300  # the scripts are not shipped
   gnu:  runs 300, rc0 7, rc!=0 293, victim's contents overwritten 0, victim's mode changed 0
   gvnix: runs 300, rc0 0, rc!=0 300, victim's contents overwritten 0, victim's mode changed 0
   ```

   (Before: `gvnix: … victim's contents overwritten 299, rc0 300` — the
   `O_TRUNC` open followed the planted link; `rc0 3` for GNU because a plant
   usually stands when its `O_EXCL` open runs, which is the same answer we give.)

   ```console
   $ python3 -I srcrace.py target/debug/gvnix-dev 400
   gnu:  runs 400, secret's contents delivered 0, link moved as a link 40
   gvnix: runs 400, secret's contents delivered 0, link moved as a link 64
   ```

   (Before: `gvnix: … secret's contents delivered 84` — `open_read` followed the
   exchanged link.) `copy_reg` now opens the source `O_NOFOLLOW` and compares
   `ReadHandle::metadata().identity()` with the `lstat` the caller made, which is
   `SAME_INODE` (copy.c:1274-1283); on a difference the entry fails with
   GNU's `skipping file %s, as it was replaced while being copied` and no errno (copy
   .c:1278-1280). The destination is created with `O_CREAT | O_EXCL` at `dst_mode &
   ~omitted_permissions` (`OMIT_FOR_OWNER`, copy.c:2899-2904 and 1450-1457):
   the file belongs to its owner alone until the owner is set. Times, owner and
   mode then go to the `WriteHandle` (`set_times`, `set_owner`, `set_mode` —
   `futimens`, `fchown`, `fchmod`), in copy.c's order: after the bytes there is
   no second lookup of `dst`, and no `fstat` of the destination is skipped either,
   because `SAME_OWNER_AND_GROUP` (copy.c:1645, of the `sb` filled at 1529-1536) is
   what decides whether the chown is attempted at all. Pinned in-suite by the two
   `run::tests` of the same shapes (a large file, a thread; not a strict interleaving
   test — the invariant is what both interleavings share, as `rm`'s in-suite race
   test states) — except the source half, which review round 3 replaced with two
   deterministic tests of `copy_reg` itself: a race whose answer depends on where the
   exchange lands cannot pin `O_NOFOLLOW` or `SAME_INODE`, and neither of those
   functions needs a second file system or a thread.

2. **A refused chown left the special bits on** (FINDING 3). `mv-review/setuid.sh`
   runs in the reference container, because the case needs a file owned by another
   user; a container, `--tmpfs /x`, and `setpriv --reuid 1234`:

   ```console
   $ setuid.sh target/debug/gvnix-dev
   gnu src 4755 rc=0 -> 755 1234:1234      gvnix src 4755 rc=0 -> 755 1234:1234
   gnu src 2755 rc=0 -> 755 1234:1234      gvnix src 2755 rc=0 -> 755 1234:1234
   gnu src 6755 rc=0 -> 755 755 1234:1234  gvnix src 6755 rc=0 -> 755 1234:1234
   gnu dir src 6777 rc=0 -> 777 1234:1234  gvnix dir src 6777 rc=0 -> 777 1234:1234
   ```

   (Before: `gvnix … -> 4755/2755/6755 1234:1234` and `6777` — the file became
   setuid the *mover*.) The lines carrying `gvnix:` also print
   `gvnix: /root/.gvnix/config.yml: Permission denied`, which is the CLI reading
   its config as uid 1234 in that container, not the applet. One function
   decides what a failed chown means and whether the owner was set
   (`set_owner`, `chown_failure_ok`, copy.c:3456-3464 and the `return 0` of
   copy.c:965), and `mode_after_owner` is pure, which is why the decision has a
   unit test of its own. That it is *used* at both call sites is pinned without the
   container (review round 3): a refused chown needs no other user's file, only a
   group this process may not give a file to — group 0 for an ordinary user — and
   `mv-review/setuid.sh` remains the measurement with a root-owned file.

3. **An unwritable destination was replaced without asking on a terminal**
   (FINDING 4). Measured side by side (`mv a ro`, `ro` at 0444, stdin a tty):
   GNU prints `mv: replace 'ro', overriding mode 0444 (r--r--r--)? `, answers
   `n`, keeps `ro`, exits 1; before, nothing was printed and `ro` was gone with
   exit 0. `mv-review/prompts.py` covers the interplay with `-f`, `-n`,
   `--update=…`, `-v`, several operands and `-t`, with stdin both a pty and a
   pipe, on same-device and cross-device moves: `runs=540 differ=6`, and the six
   are the `--help` rows (upstream's help text — see "Open questions" 3). The
   three upstream tests of this shape are ported (they use no option, and
   `gvnix-test` gives a stage a real pty: `crates/gvnix-test/src/util.rs:2066-2085`
   is `openpty`, which `crates/gvnix-applet-api/src/registry.rs:295` then sees);
   the same path is pinned in a unit test through `ParseCtx::stdin_tty`, as
   `applets/rm` does, because a unit test cannot replace the process's stdin.
   `META.inputs` gained `IN` and `input: Bytes`, which is what the card's
   `Input ports: in` row asks for.

4. **Wording** (FINDING 5): `cannot open '%s' for reading` (copy.c:1263),
   `EISDIR`→`ENOTDIR` for a name ending in a slash that cannot be created
   (copy.c:1491-1495), and the `--update` refusal quoted by the run's locale
   (`quote_arg`, as `applets/du/src/args.rs:340-368`). `mv-review/xerr.sh` is
   35 cross-device cases with `differ=0`; the unreadable-file wording, alone and
   in a tree, has an in-repo unit test — a golden case cannot hold it, since no
   golden case may name a path outside its own directory
   (`tests/golden/text.yaml`'s header) and the cross-device half is the only
   path that opens the file at all.

5. **Not blocking, done:** the test guards' `chmod_rwx` changes only
   directories, so a link to a file outside the scratch keeps its mode.

## Review round 3 — the answers

Round 3 reviewed round 2's tip (`92a5961`, CI green) and accepted all five fixes in the
code. What it asked for is two tests that actually protect the security fixes, one message,
and documents. Nothing here changed a version: the branch stays at 0.1.0.

1. **The message `failed to preserve ownership for` quotes the name** (FINDING 4). The
   block is written twice in the reference and the two copies differ in exactly one place:
   `set_owner`'s own (copy.c:957-963) passes `quoteaf (dst_name)` — and that is what a
   file's chown (copy.c:1645-1658, through the open handle) and a directory's (copy.c:3264-3277,
   by path) both reach — while the symbolic-link block's inline `lchownat` (copy.c:3179-3189)
   passes `dst_name` raw (copy.c:3185-3186). Measured as root without `CAP_CHOWN` in the
   reference image, with the sources in a setgid `tmpfs` whose group is not one of the
   mover's (so the `chown` is refused by the kernel, not by a missing file of another
   user), and the same files for both binaries: see `PR.md` for the three lines and their
   `gvnix` copies. So `src/run.rs` carries a `ChownSite` on `set_owner`/`preserve_owner`:
   quoted where the reference quotes, the raw name where it prints one. The round-1
   review accepted the unquoted form for every case and cited copy.c:3185 — that was the
   reviewer's mistake, and the applet now matches all three call sites.
   The same measurement showed that a refused chown makes GNU print the line and still
   exit 0; 0.1.1 does the same (below).

2. **A test that cannot fail protects nothing** (items 1 and 2 of the review). Round 2's
   source-exchange test was threaded like `srcrace.py`, and a thread cannot pin either half
   of the check: with `open_read_nofollow` replaced by `open_read` *and* the identity
   comparison removed, it still passed 20 of 20 runs, and on correct code it failed 1 of
   20 for an unrelated reason (a *relative* link moved to another directory dangles, and
   the test asserted that it does not). It is replaced by two deterministic calls of
   `copy_reg` — a source that became a symlink (`ELOOP`, the open's own message) and a
   source that became a different regular file (`skipping file …, as it was replaced
   while being copied`, copy.c:1274-1283) — each in its own `Scratch`, with no thread and
   no second file system, since `copy_reg` needs neither. `mode_after_owner` is tested
   purely and, now, at both of its call sites: a refused `chown` to group 0 needs no
   second user (an ordinary process may not give a file to group 0 — asked by trying it
   on a scratch file, because a container without `CAP_CHOWN` is exactly the case the
   uid would get wrong), so `copy_reg` with `gid 0` and `2755` must land at `755` and
   `restore_dir_attrs` with `gid 0` and `1777` at `777`, each paired with a case that
   keeps the bit when the group is our own. Only setgid and sticky are used, never
   `setuid`, whose clearing would depend on the file system.

3. **Citations** (item 5): every `copy.c`/`mv.c` line number this branch added was re-
   verified against the reference GNU tree's `src` (`awk 'NR>=a&&NR<=b'`); the
   corrected ones are in the code and the documents above. The pattern of the errors was
   a constant few lines (a `mv.c:150` written for `require_preserve = false`, which is
   `mv.c:143`; `mv.c:232` for `stdin_tty`, which is `mv.c:152`; `copy.c:1264` for
   `cannot open %s for reading`, which is `copy.c:1263`), which is why a whole pass, not
   a spot check, was needed. `mv-review/prompts.py` and `mv-review/multiprompt.py` are
   unchanged and still pass; nothing about the prompt behaviour moved in this round.

## 0.1.1 — attributes the destination cannot keep

Measured across `/tmp` and `/dev/shm` with a file, a directory and a link, and system calls
made to fail with strace (no privilege needed): 8 of 12 probes differed from GNU in 0.1.0,
none does now.

1. **None of the three attribute lines fails the move.** A copy asks three things of
   the destination, and the reference reports a refusal of any of them and goes on:
   `preserving times for %s` at `src/copy.c:1632-1640` (a file, on the open
   destination) and `src/copy.c:3256-3261` (a directory, by path); `failed to
   preserve ownership for %s` at `src/copy.c:957-963`, which is what a file's chown
   (`copy.c:1645-1658`) and a directory's (`copy.c:3264-3277`) reach, and at the
   symbolic link's own inline `lchownat` (`copy.c:3179-3189`); and — the line this
   applet never printed — `preserving permissions for %s`, which is not in `copy.c`
   at all but in gnulib: `lib/copy-acl.c:42-61` turns `qcopy_acl`'s `-1` into the
   line at `:54`, `qcopy_acl` (`lib/qcopy-acl.c:52-85`) gets it from `chmod_or_fchmod`
   (`lib/set-permissions.c:760-766`, called at `:806` and `:837`) or from the ACL
   setters, and `lib/acl-errno-valid.c:29-51` decides which errno is *not* a report
   (`EBUSY`, `EINVAL`, `ENOSYS`, `ENOTSUP`, `EOPNOTSUPP`, and `ENOENT` on Apple
   only — `EPERM` is reported). The sites a move reaches are `copy.c:1672-1677`
   (`x->move_mode` takes the `copy_acl` branch for a file) and `copy.c:3290-3295`
   (a directory); both read `if (copy_acl (…) != 0 && x->require_preserve)`, and
   `mv.c:143` sets `require_preserve` false, so the line is printed, the entry
   succeeds, and `mv.c:555` exits 0. The comment in `copy_reg` and the one in
   `restore_dir_attrs` that called the mode failure "silent" were wrong, and are
   corrected in the code.

   The applet's half is one helper, `Mover::warn`: such a line goes to the error
   port *directly*, not through `StageIo::err_record`, which sets the stage status
   to 1 by contract (`crates/gvnix-applet-api/src/stage.rs:393-413`) — that alone was
   8 of the 12 differing probes. The output port is flushed first, as glibc's
   `error()` does (the same reason `err_record` flushes it), so the line follows the
   `-v` output it belongs after. Every other `err_record` stays: each belongs to an
   entry that does fail, and `ok` still decides the status of those (`src/run.rs`,
   `Mover::run`).

2. **The mode's name is quoted by `quote()`, not `quoteaf()`.** `lib/copy-acl.c:54`
   passes `quote (dst_name)`, which is `QuoteStyle::Locale` in the core
   (`crates/gvnix-applet-api/src/quote.rs:19-21`, `:39`): `‘x’` in a UTF-8 locale,
   `'x'` in the C locale, and unquoted where the shell needs nothing. Measured on
   this host (`LANG=en_US.UTF-8`) and with `LC_ALL=C`, the two binaries side by
   side on the same fixture:

   ```console
   $ strace -e inject=fchmod,fchmodat,chmod,fchmodat2:error=EPERM /usr/bin/mv s/o "$S/o"
   /usr/bin/mv: preserving permissions for ‘$S/o’: Operation not permitted   rc=0
   $ … gvnix mv s/o "$S/o"
   mv: preserving permissions for ‘$S/o’: Operation not permitted            rc=0
   $ LC_ALL=C … same probe
   /usr/bin/mv: preserving permissions for '$S/o': Operation not permitted   rc=0
   ```

   The other two lines keep `quoteaf` (`copy.c:1634`, `copy.c:3257`, `copy.c:960`)
   and, for the symbolic link, the raw name (`copy.c:3186`) — what round 3 settled.

3. **What the tests reach.** `restore_dir_attrs` asks by path (`crates/gvnix-applet-api/src/fs.rs:580-588`,
   `:590-592`, `:594-602`), so a name that is not there when the attributes are put
   on answers `ENOENT`, which `acl_errno_valid` does not excuse on Linux: that needs
   no root, no other user and no capability, and `src/run.rs`'s
   `a_destination_that_is_not_there_answers_the_three_attribute_lines` pins the three
   lines in both codesets and the status that stays 0 (`io.status()` is what
   `Mover::run` returns). The handle form inside `copy_reg` (`fs.rs:304-320`,
   `crates/gvnix-sys/src/unix.rs:818-831`) has no such trigger for an ordinary
   process — measured: `chmod`/`utime` on a file of one's own in `/tmp` and in
   `/dev/shm` succeed, `chattr +i` is `Operation not permitted` here, and a `chown`
   this process may not perform answers `EPERM`, which `chown_failure_ok`
   (`copy.c:3456-3464`) excuses *without* a line — so that half is covered
   by the strace probes only.

## Open questions for review

The list above replaces this one: every item of the original list is answered, and
the answers are recorded here rather than in a file this applet does not own.
