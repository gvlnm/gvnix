# `stat` notes

What is hard here, where the hardness lives, and what was decided and why. Two rules of
proof are used throughout: a source line is quoted only from a file that was read (GNU 9.4 =
the unpacked reference tree, uutils = `vendor/uutils-coreutils`, the core =
`crates/…`), and anything else is marked *measured* with the command that showed it —
`cargo xtask gnu-run stat -- …` (the pinned GNU in the reference container) or the same
`stat` on the host, which is the same version (9.4).

## The hard parts, and where each one is

1. **The format engine.** `%`-directives with printf flags, widths and precisions, the two
   `\`-escape dialects of `--printf`, and the two built-in file formats. This is a private
   engine (`src/upstream/format.rs`, from uutils' `Stater` — see UPSTREAM.md), not a core
   helper: the core has no format engine, and 04 §5 forbids depending on `uucore`. Where
   upstream and printf disagree, the engine follows printf/GNU; the differences it had to
   learn are listed in UPSTREAM.md ("Upstream differences with GNU"), all nine measured.
2. **The values that belong to a file's creation** — inode, access/change/birth time —
   cannot be compared between two copies of one tree, which is what `gnu-diff` builds. They
   are compared where both tools see the *same* file: the ported upstream tests run the
   `stat` in `$PATH` next to ours (`expected_result`, as upstream's do). The matrix says so
   in its header, case by case.
3. **Quoting for `%N`** is gnulib's `quotearg_buffer_restyled`, not the API's message
   quoting: ten styles, `$'\n'` splitting, the clumping of contiguous escapes, and
   `QUOTING_STYLE`'s `ARGMATCH` prefix matching. Copied from `applets/ls/src/quote.rs`
   (CONTRACT_REQUEST.md §5 asks for one shared home), with the locale-dependent marks.
4. **The rows and the text must be the same bytes.** `run()` fills fields; `text.rs` renders
   them through the same token list the directives were parsed into, so a query and a format
   cannot disagree — which is what G6 tests.
5. **What the API does not carry** was §1–§3 and §6 of CONTRACT_REQUEST.md: `st_blksize`,
   the file-system id/name limit/magic and its name, and the split of a packed `dev_t`.
   Review round 1 answered all four from `api-0.65`, so the values come from the core now
   (`FileMeta::blksize`, `FsStats.fsid`/`name_max`/`fs_type`, `fs_type_name`,
   `dev_major`/`dev_minor`) and no `statfs` stands in for a file's own attribute. What the
   core still does not give is in CONTRACT_REQUEST.md §4, §5 and §7, and the differences
   they leave are under "Deliberate deviations", not hidden.
6. **The zone a human time is printed in.** `human_time` (stat.c:660) is `strftime` in the
   run's zone, so `%x %y %z %w` and the default format's four time lines are the only part
   of `stat` that is not a property of the file. Since 0.1.1 the zone is the core's:
   `args::parse` takes `ctx.tz()` (`ParseCtx::tz`, api-0.92, docs/04 §Helpers), which reads
   `TZ` — a zone file under `TZDIR`, which is `/usr/share/zoneinfo` unless `TZDIR` says
   otherwise; an absolute path; or a POSIX string such as `EST5EDT,M3.2.0,M11.1.0` or
   `<+0530>-5:30` — with glibc 2.39's fallbacks when the name is unusable, and
   `/etc/localtime` when `TZ` is not set. `text.rs` then asks `format_gnu_time` for the
   offset and abbreviation *in effect at that instant*: the applet keeps no zone code, and
   needed none — the pilot's fixed-offset `Tz::parse` was the whole bug (measured: with it,
   `TZ=America/New_York` prints `+0000`, and it never read `/etc/localtime` at all, so an
   unset `TZ` on a machine whose local time is not UTC printed `+0000` there too).
   What is hard is testing it. A zone name means the same zone on both sides only when both
   read the same files: every golden and gnu-diff run sets `TZDIR` to the pinned
   `vendor/tzdata/2026f` (`xtask/src/exec.rs:129-137`) and the reference container mounts those
   files at `/usr/share/zoneinfo`, so `env: { TZ: "America/New_York" }` is one zone here
   and there; a POSIX string needs no files at all. And a zone answers once per side of its
   DST rule, so every zone is tested twice, at a July and a January mtime: `TZ=Europe/Dublin`
   at a January noon is `+0000`, which is exactly what the fixed-offset bug printed, so a
   winter-only case would have passed unchanged (measured: 18 of the 20 new golden cases fail
   on the pre-fix `args.rs`; the two that do not are the Dublin-January pair). A third shape
   of the same check ran outside the suite, against the host's GNU 9.4 on two files with the
   pinned `TZDIR`: 65 zone settings — 30 spellings of a zone (`America/St_Johns`,
   `Asia/Kathmandu`, `Antarctica/Troll`, `Etc/GMT-14`, `posixrules`, `CET`, and
   `<+0530>-5:30`, `<UTC+3>-3:00,M3.5.0/1,M10.5.0`, `UTC+5`) at a July and a January mtime,
   an absolute zone path as `TZ`, `TZ=/etc/localtime`, `TZ` empty, a name with no file, and
   `TZ` unset — 0 differ. It is a check, not a test: it needs a host with a zone of its own,
   and this one's `/etc/localtime` is `Etc/UTC`, so its `TZ`-unset line only compares UTC
   with UTC.

## Known differences from GNU

**None** for the in-scope options of spec card §2 in *file* mode. The evidence:

- `cargo xtask gnu-diff stat`: **4235 cases, 4235 identical** (stdout, normalized stderr, exit
  code) — every directive alone through `-c`, `-L` with each, flags/widths/precisions, the
  escape dialects, invalid directives, empty formats, `-f`'s stable fields *and* its id,
  name limit, type magic and type name, the usage-error
  paths (`-l`, `-h`, `-V`, `--help=x`, `-c` with no value, no operand), against seven corpus
  inputs (a tree with a name containing a space, a newline and invalid UTF-8, a FIFO, a
  dangling link, a mode-000 file; plus bytes on stdin), and each of those under five
  environments (`envs:`: the base `TZ=UTC`, `America/New_York`, `Asia/Kolkata`,
  `Australia/Lord_Howe`, `EST5EDT,M3.2.0,M11.1.0`) — the four `%y %Y` time rows are what
  reads the zone there, and 56 of the cases differ on the pre-fix `args.rs`. What the two-copy design cannot
  compare is listed in the file's header with the test that does compare it.
- `cargo xtask uutils-tests stat`: 43 upstream tests ported, all pass, each comparing with
  the host's GNU 9.4 on the same files — and every field of that comparison is compared
  now, `%o` of `/dev/pts/ptmx` and `-f`'s `%i %l %t %T` among them: those two tests used
  to leave the fields the API could not supply out, and do not any more.
- the golden suites as written in `tests/golden/`: 66 text + 24 errors + 24 structured + 11
  pipeline cases, recorded from the pinned GNU (`--record-from-gnu`) except the gvnix-only
  ones, plus the cases the gate generates itself (G4 reports 132 text, G6 24 structured, G7 22 pipeline, G8 24 errors, G9 86
  edge — all pass). The new cases are the twenty `stat-tz-*` ones: a named zone or a POSIX
  string in `TZ`, a July and a January mtime, `-c '%x|%y|%z'` and the built-in format. The
  earlier ones pin `st_blksize` (the pseudo files
  and `-`, where the old workaround was wrong) and the four `-f` rows and queries.

There is **no** in-scope difference from GNU in file mode or in `-f` mode, except the
one in "Deliberate deviations" 1 (where a `--printf` warning is written). Out of scope (§3)
differs by design, and the difference is one message, not a parsing behaviour: `--cached=never f` is refused (`option '--cached' is not supported by gvnix yet`,
exit 1) where GNU accepts the mode and stats the file, and `--cached --help` gets our
refusal where GNU answers `invalid argument ‘--help’ for ‘--cached’` with its list of valid
modes (measured). The *option parsing* is GNU's shape: `--cached` takes the next word as its
value, so no help is printed and the exit code is 1 either way; `stat -c --help f` prints
`--help` as the format, identically (a matrix row and an error case). `%C` is refused where
GNU prints `?` and reports that it cannot get the security context (`out_file_context`,
stat.c:831-849). All three are pinned: `stat-err-cached`, `stat-err-cached-help`,
`stat-err-percent-c`, `stat-err-help-as-format-value`.

## Deliberate deviations (round 1: three of the five are gone)

CONTRACT_REQUEST.md §1, §2, §3 and §6 were answered by `api-0.65`, so the workarounds
they caused are not deviations any more: `%o`/`io_block` is the file's `st_blksize`, `-f`
prints the file system's id, name limit and type magic and GNU's name for that magic
(`ext2/ext3` for an ext4 file system, not the mount table's `ext4`), `-f` is a row stage,
and `rdev`/`mount` are card §4 rows 20-21. What is left:

1. **A `--printf` escape warning is written *before* the record it belongs to, not inside
   it.** GNU reads the format while it writes, so it splits the record at the escape
   (`print_esc_char`, stat.c:1092-1109, is called from inside the escape loop of
   `print_it`, stat.c:1178-1250, so the diagnostic lands between the literal bytes). gvnix renders a record as one row, so the record comes out in one
   piece; what the core guarantees is that the warning follows the output that came
   before it, which is glibc's `error ()` flushing stdout (`err_record` does the same,
   stage.rs:395-399). Measured on the host, `stat --printf 'a\qb\n' f f 2>&1` with GNU 9.4 and with gvnix:

   ```
   astat: warning: unrecognized escape '\q'      # GNU: 'a', the warning, then 'qb'
   qb
   astat: warning: unrecognized escape '\q'
   qb
   ──────────────────────────────────────────────
   stat: warning: unrecognized escape '\q'       # gvnix: the warning, then the whole
   aqb                                         # record: one row, one write
   stat: warning: unrecognized escape '\q'
   aqb
   ```


   Pinned by `run::tests::a_warning_follows_the_output_that_came_before_it` (one buffer
   for both ports, which is what `2>&1` does); the golden format records stdout and
   stderr separately, so it has no case for a merged stream.
2. **`-f`'s `%t`/`%T` print `?` where the platform gives no type magic** (`statvfs`, off
   Linux: `crates/gvnix-sys/src/unix.rs:932-951` answers `fs_type: None`). GNU's `%t` does
   the same in that case (`stat.c:899-905`, the `# else` branch of
   `HAVE_STRUCT_STATXFS_F_TYPE`); its `%T` would use the platform's own name table, which
   this applet does not have. Unobservable on Linux, which is where the suites run (§6).
3. **Card §4.0's field 4 is spelled `fs_type`** in `src/schema.rs`: `define_schema!` takes
   a Rust identifier, and `type` is a keyword (CONTRACT_REQUEST.md §7 asks the macro for
   it). The name is the API's own (`FsStats::fs_type`), so a query reads the same thing;
   `schema::tests::the_fs_card_order` pins the other eleven names and the order.
4. **`--help`/`--version` print gvnix's text**, not GNU's (as in `uname`, `cat`, `echo`):
   the option rows are GNU's wording, the usage line is GNU's
   (`stat [OPTION]... FILE...`), and every in-scope option including the out-of-scope
   `--cached` is listed (G11). Their *recognition* is GNU's: answered inside option parsing,
   before the operand check (stat.c:1944-1956), so `stat f --help` exits 0 and reads no
   file, `-h`/`-V` are GNU's `invalid option`, and `--help=x` is GNU's
   `option '--help' doesn't allow an argument`. Pinned by `stat-err-help-short`,
   `stat-err-version-short` and the unit tests; the two calls are not differential rows.

## Answers received (review round 1)

The six open questions of round 0, as the reviewer answered them:

1. **`%o`** — neither option: the row carries the file's own `st_blksize` (api-0.65).
   The workaround and the deviation are gone; `test_char` compares the field with GNU.
2. **`-f` as rows or text** — rows, with the second schema `coreutils.stat.fs@1` (card
   §4.0). Not an extension of `coreutils.stat@1`: a file system is a different shape.
3. **`rdev`/`mount`** — accepted: the card lists them now, as §4 rows 20-21.
4. **The ext4 name** — answered by `fs_type_name` (GNU 9.4's table). Not a bug to
   document: the difference is gone.
5. **Whose quoting port stays** — this copy stays for now; `ls`'s is the original, and
   the core takes the gnulib port as one shared helper later (a core follow-up). No
   shared test meanwhile; CONTRACT_REQUEST.md §5 stays open for the core.
6. **The locale decision** — accepted as it is: it matches GNU in `C` and `C.UTF-8`,
   which is what the reference image has. CONTRACT_REQUEST.md §4 (a locale query an applet
   may use) stays open for the core.

## Measurements (G10)

From `cargo xtask gate stat` (the release build, measured on this host against the
reference container's GNU). The line below is one run; `GATES.md` carries the one its own
tree records. The
host is shared (Strata, the other agent, VS Code), so the times move by ±10 % between
runs: across the runs of this round the ratio moved between x1.17 and x1.35 (wall
3.88-4.16 ms against GNU's 2.92-3.52 ms), and round 0's between x1.30 and x1.35 — all
inside the 1.5× threshold of the card §10.

```
G10 | PASS | stat-1: wall 3.89 ms vs GNU 2.97 ms (x1.31, max x1.5); RSS 6144 KiB vs GNU 2304 KiB (limit 12800 KiB)
```

G3 reports line coverage 91.6%. Peak RSS was 5632 KiB in round 0 and is 5888-6144 KiB
in this round's runs, 3.6-3.8 MiB above GNU's 2304 KiB and under the 12800 KiB limit:
it is the core's process floor, which `gvnix --version` measures at 5.7-6.0 MiB for
every applet on this host, not a `stat`-side allocation.

The benchmark is the card's `stat tree-10k/*` spelled out as the 100 directories the glob
names, because `cargo xtask bench` times with `hyperfine -N` (`--shell=none`) and a glob
would reach `stat` as one literal path (explained in `benches/bench.yaml`). Peak RSS is the
core's process floor (5.8 MiB for every applet, `gvnix --version` included), not a
`stat`-side allocation: the applet holds nothing per operand (card §8, `bounded_memory:
true`) — G7's `stat-bounded-mem` case offers a 1 GiB input to a stage that reads nothing and
checks the RSS stays flat, and the padding of a two-billion-wide directive is written in
blocks rather than allocated (see the `write_repeat` note in UPSTREAM.md).
