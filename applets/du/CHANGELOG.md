# `du` changelog

## 0.1.4 — one separator in a path on Windows

- On Windows, a path that is written with `\` goes on with `\` (`C:\a\b`); it was a mix (`C:\a/b`).
- No change on Linux and macOS.

## 0.1.3 — M5: `TZ` names a zone (api-0.92, `ParseCtx::tz`)

- **`du --time` shows the run's zone.** `args.rs:728` reads the zone with
  `ParseCtx::tz` — the core's glibc 2.39 reading of `TZ`, `TZDIR` and `/etc/localtime`
  (api-0.92, `docs/CHANGELOG.md` "api-0.92", 04 §Helpers `Tz`/`parse_gnu_date`): zone
  files under `TZDIR`, POSIX strings with DST rules, and glibc's fallbacks. Before this it
  read `TZ` through `Tz::parse`, the pilot's fixed-offset subset, which returns `None` for a
  zone name, so `TZ=America/New_York` — and every machine whose `/etc/localtime` is not
  UTC — printed UTC times where GNU 9.4 prints the zone's. `format_gnu_time*` already
  asked the zone about every instant, so the offset and abbreviation in the output are the
  ones in effect at each mtime. NOTES.md known difference 1 is closed.
- **The unit test pins GNU's answers now, not the fallback.**
  `args::tests::the_time_zone_comes_from_the_environment` runs against the pinned zone files
  (`vendor/tzdata/2026f`, the `TZDIR` of every test run) and asserts `Europe/Berlin` is
  `+0200 CEST` in July and `+0100 CET` in January, `Asia/Kolkata` is `+0530 IST`, a POSIX
  string with rules (`EST5EDT,M3.2.0,M11.1.0`) needs no file, `Asia/Nowhere` is glibc's
  fallback (`+0000` named `Asia`), and a `ParseCtx` whose `localtime` names a zone file
  gets that zone with no `TZ` set. A test `ParseCtx` without `TZ` stays UTC. That is not a
  weakening: api-0.92 changed the core's answer.
- **6 goldens, recorded from GNU** (`golden du --record-from-gnu`, never `--update`):
  `du --time` and `du --time --time-style=+%F_%T_%z` on one tree whose mtimes are a July
  and a January instant, for `TZ=America/New_York` (`-0400 EDT` / `-0500 EST`),
  `TZ=Asia/Kolkata` (`+0530 IST`, never DST) and `TZ=Europe/Dublin` (`+0100 IST` /
  `+0000 GMT`); the instants are chosen so the local DATE differs from the UTC one in New
  York. The text suite 44 → 50 cases. 4 more `tests/gnu-diff.yaml` rows cover the format
  path (`+%F_%T_%z`, `%Y-%m-%d %H:%M:%S %Z`, `+%z %Z`, and them under `-a`); a gnu-diff row
  carries no environment of its own (`xtask/src/diff.rs:132` builds the `Job` with
  `env: Vec::new()`), so the zone-NAME comparisons can only be goldens — recorded in
  CONTRACT_REQUEST §5.

## 0.1.2 — M5: every message the option loop prints (api-0.81, `GETOPT_CONTINUES`)

- `AppletImpl::GETOPT_CONTINUES` is set next to `OPTIONS_IN_ORDER`: the switch's
  `default:` is `ok = false` (`src-ref/gnu94/coreutils-9.4/src/du.c:921-922`), not
  `usage (EXIT_FAILURE)`, so glibc reports EVERY bad option in order and one `usage
  (EXIT_FAILURE)` after the loop (du.c:926-927) closes the run. On a cut `parse()` now
  returns the WHOLE chain of what the loop printed for the arguments it was given
  (`UsageError::deferred`/`UsageError::chain`, 04 §2 "Errors GNU prints and reads on"):
  `-d` is deferred (du.c:818-820) and the walk continues; `-t`'s `xstrtol_fatal`
  (du.c:843-844 → xstrtol-error.c:75), its `-0` `error (EXIT_FAILURE, …)` (du.c:845-849)
  and `-B`'s `xstrtol_fatal` (du.c:861-862) end the chain without a `Try`; `--time=WORD`'s
  `XARGMATCH` (du.c:907-908) ends it WITH one. The chain is re-returned in full for every
  longer prefix, which is what the core's counting needs (`registry.rs:296-300`); what GNU
  checks after its loop stays skipped under a cut. NOTES.md, "Deferred and fatal checks
  on a cut", lists each with its `du.c` line. 11 goldens added (11 recorded from GNU),
  4 hand-written ones (`du-order-depth-*`, `du-order-getopt-wins-threshold`) recorded from
  GNU again — they match byte for byte now; the errors suite 67 → 78 cases, all recorded
  except the `-X` one and the stdout of the two `--help` cases (that text is gvnix's own,
  known difference 2, so it is checked by a pattern).
- **`-B`/`-t`'s message names the occurrence getopt REACHED.** `xstrtol-error.c:66-77`
  prints the short name when `oi` stays `-1` and the long one when a long option matched;
  counting the tokens said `-t` for `du -d -t -a -S --threshold=x`, where `-t` is `-d`'s
  value, not an occurrence of `-t` — GNU says `invalid --threshold argument 'x'`. The walk
  of the arguments is the core's own option model (`OptTable::short`/`lookup_long`): a value
  is not an occurrence, a cluster ends at its first value-taking character (`-dBx` is `-d`
  with `Bx`), and an abbreviation resolves to the long name (`--thresh=x`). 2 goldens
  recorded from GNU (with and without a getopt error in the middle) and 2 unit tests.
- Differential: `tests/tools/order-diff.sh` no longer marks the `-d` rows `known` — they
  are enforced; a second group runs the multi-error shapes and the `--help`/`--version`
  behind an error (their text compared by stderr + exit code, since it is difference 2),
  a third group the naming shapes: `order runs=150 differ=0`, `known-deferred rows=11`
  (only `-X`, NOTES.md known difference 7, the ask is CONTRACT_REQUEST §4). The reviewer's
  random walk over the task's token set prints nothing at all except those two documented
  categories; over the same set without `-X`/`--help`/`--version` three seeds of 3000
  runs print NOTHING.

## 0.1.1 — M5: option errors in GNU's order (api-0.80, `OPTIONS_IN_ORDER`)

- `AppletImpl::OPTIONS_IN_ORDER` is set and `parse()` splits its checks where `du.c`
  runs them (the option loop is du.c:754-924; see NOTES.md, "In-loop and post-loop
  checks"): on a cut (`ctx.options_cut`), a value the reference refuses *inside* the
  loop comes back as the `Err` the core prints before its getopt error — `-t`/`-B` as
  `xstrtol_fatal`'s line with no `Try` (du.c:843-844, 861-862), `--time=WORD` as
  the argmatch block with the `Try` line (du.c:907-908), `-d` as its line with the
  `Try` line of du.c:926-927 — while everything the reference checks after its loop
  (`-a`/`-s`, `-s`/`--max-depth`, the `--inodes` warning, the time-style argmatch
  du.c:962-1000, the operand comparisons at 1013-1042) is skipped, so getopt's own
  error wins there (`du -d x -B` now says `du: invalid maximum depth ‘x’` first,
  not `option requires an argument -- 'B'`). 20 goldens added (15 recorded from
  GNU; 5 carry our measured text where GNU's loop prints a second line the
  single-message contract cannot carry — NOTES.md known differences 7-9, the ask is
  CONTRACT_REQUEST §3), three `args.rs` unit tests plus one through the core in
  `lib.rs`, and `tests/tools/order-diff.sh`: 88 differential rows byte-identical
  (`order runs=88 differ=0`), 44 `ok = false` rows printed as `known`.
- **Review round 2 — `-t`'s `-0` refusal names `--threshold` and says '-0' whatever
  was typed.** `du.c:845-849` is `if (opt_threshold == 0 && *optarg == '-') error
  (EXIT_FAILURE, 0, _("invalid --threshold argument '-0'"));` — the message is one
  literal string (848), not an `xstrtol-error.c` line: `-t -0`, `-t -0K`, `-t -00`,
  `-t -0x0`, `--threshold=-0` and `--threshold -0` all print
  `du: invalid --threshold argument '-0'`, exit 1, no `Try` line, nothing walked; we
  printed `invalid -t argument '-0'` for the short spelling, and two unit tests
  asserted that wrong text. 7 goldens added, all recorded from GNU (the errors suite
  60 → 67): the six spellings on the normal pass and `-t -0 -Q` on the
  `options_cut` pass (GNU stops at the `-0` check, so `-Q` is never reported);
  `threshold()` returns the literal, the unit tests for both passes now carry it, and
  NOTES.md's "In-loop and post-loop checks" row says this is the one value line that
  is not `xstrtol-error.c`'s.

## 0.1.0 — M5: estimate file space usage

- GNU coreutils 9.4 `du`: every option of the spec card §2 — `-a`, `-s`, `-c`, `-h`,
  `--si`, `-k`, `-m`, `-B`/`--block-size`, `-b`, `--apparent-size`, `-d`/`--max-depth`,
  `-x`, `-L`/`-P`/`-H`/`-D`, `--exclude`/`-X`, `-t`/`--threshold`, `--time[=WORD]`,
  `--time-style`, `-0`, `--inodes`, `-l`, `--files0-from`, and `-S` — with the reference's
  messages, their wording for each of the three number options (`-d` takes no suffix, `-t`
  has a shorter suffix list than `-B`, an error names the option as it was written), and
  `USAGE_EXIT = 1` for every usage error. No out-of-scope option exists for this command
  (card §3); upstream's `-A` and `-v` are not declared because GNU's `du` has neither.
- The walk is `du.c:500-656` line for line, done iteratively so memory is the tree's depth
  and one directory rather than the tree: children print before their parent (card §7.1); a
  directory's own size joins its parent when the directory is *left*, which is what makes
  `-S` answer differently while `-c`'s grand total stays the sum of every counted entry; an
  entry is stat'ed after the exclusion test that needs no stat; `(dev, inode)` is remembered
  only for entries that could repeat (card §7.2), so a single-operand walk keeps a small
  table; `FTS_TIGHT_CYCLE_CHECK` and its three-line warning; `FTS_DNR`/`FTS_ERR` print the
  reference's messages and leave the partial size (card §7.4).
- Size formatting is gnulib's: `xstrtol` base 0 — `-B 010` is 8, `-B 0x10` is 16,
  `-B 0b10100` is 20, and a prefix with no digit after it is not a number — with the value
  kept when only the suffix was wrong, `humblock`'s rule that a zero block size is an
  invalid argument whatever the suffix said, `human_options`' environment chain
  (`DU_BLOCK_SIZE`, `BLOCK_SIZE`, `BLOCKSIZE`, then `POSIXLY_CORRECT ? 512 : 1024`), and
  `human.c` for output: ceiling rounding (card §7.3), `-h`/`--si`, and the suffix a block
  size of its own implies (`-B K` prints `48K`, `-B KiB` prints `48KiB`).
- `--exclude`/`-X` are `lib/exclude.c` and `lib/fnmatch_loop.c`, written from the C:
  patterns are unanchored, matched against the whole path and every suffix after a `/`,
  `*` and `?` cross a `/`, `[…]` with POSIX classes, `\` escapes, and a pattern without
  wildcards is compared literally after unescaping. The `glob` crate is not a dependency
  (card §11) and would not answer the same way anyway.
- `argmatch` for `--time=WORD` and `--time-style=STYLE` — unambiguous prefixes accepted,
  the possible values listed on failure, `TIME_STYLE` read with GNU's `posix-` prefix,
  newline cut and `locale` fallback.
- Rows: `coreutils.du@1` = the card's ten fields in its order, with the field-activation
  mask of §4.1 and `btime` present only when a downstream consumer asks for it — the card's
  routing showcase runs (`--out_Max='size > 1M AND btime >= now() - 7d'`). `-t` is the
  applet's, not the plan's, and no `depth`/`path`/`kind`/`size` term is pushed into the
  walk, because every `size` is a sum over the entries below it (§4.3; `CONTRACT_REQUEST.md`
  asks for the numeric fragment that would let `-t` be published).
- `--files0-from=F` and `-X -` read the *stage input*, in stream order: `du` is a source and
  drops what is in front of it, but those two argument forms consume it (`du.c:881`,
  `1013`), which `tests/golden/pipeline.yaml` pins.
- Upstream: `mod options` verbatim, `command()` from `uu_app()` (adapted: option order is
  GNU's `long_options` order, `-A`/`-v` removed), the rest fresh — recorded per function in
  `UPSTREAM.md`, with ten places where the pinned upstream differs from GNU 9.4 listed as
  upstream bugs found. 109 of its 120 tests are ported under their own names; the 11 that
  are not are listed with reasons.
- Gates G0–G11 pass (`GATES.md`, the run on the tree this branch now carries): 80 text,
  40 error, 14 structured, 22 pipeline (each text/pipeline case run on both output paths)
  and 186 edge golden cases; 300 `gnu-diff` cases identical; 49 unit tests plus the 109
  ported upstream tests and 28 in-process walk tests, at 90.6% line coverage; 600 s of
  fuzzing on both targets with no findings; `du -s`/`du -a` on the 10 000-file tree at
  1.19×/1.08× GNU's wall time and 5.9 MiB peak RSS.
