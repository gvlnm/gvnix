# `locate` notes

Everything below was measured against Ubuntu 24.04's `plocate 1.1.19` in the pinned
reference image (`cargo xtask gnu-run locate`, the 62-row command-line matrix of
`tests/gnu-diff.yaml`, and the 113-case matrix of `tests/locatediff.yaml`), not read out of a
manual. The locatediff matrix is 113 cases - the run says 119, because it compares the six
databases it builds as well; two more were measured and taken back out because the formats
differ too deeply to compare byte for byte (Known differences 1 and 3).

## Known differences from GNU

1. **The database is gvnix's.** Every `-d` element and every default database is a core
   snapshot file holding `gvnix.locate@1` rows (`gvnix_applet_api::snapshot`), not a plocate
   file. A real plocate database therefore reads as corrupt:
   `<path>: database is corrupt or not a plocate database; please rebuild it.` — the store's
   wording, kept because it is what a caller holding a plocate file needs to hear.
   plocate's trigram and bigram indexes have no gvnix equivalent, so every pattern is a scan
   of the stored rows: the same paths in the same order, at a cost that does not fall with a
   selective pattern (§10's benchmark is about that scan, and it is the reason `locate` is
   not yet held to a GNU wall ratio).
2. **`--help`, `--version`.** plocate's option block is kept line for line — including the
   two-space indent of every option row, `-0`'s and `-N`'s places in the sort, and `--regex`
   listed without a short form — but the `-d` default line describes gvnix's rule (the newest
   weekly database `updatedb` wrote in the caller's place, not `/var/lib/plocate/plocate.db`),
   two `gvnix:` note lines follow, `Usage:` names `locate`, and `--version` is
   `locate (gvnix 0.1.0) (plocate 1.1.19)`, which is what `updatedb` and `ps` print.
3. **`-d` of a file that opens and is not a database of either kind.** plocate's own file is
   SQLite it reads with `pread(2)`, so what a bad `-d` prints is that call's `perror`, with no
   path in it. For a directory the two sides meet: SQLite answers the read with `disk I/O
   error`, plocate prints `pread: Is a directory`, and `run.rs::database_error` works the shape
   out from the path and prints the same line - so `-d adir` is a row of
   `tests/gnu-diff.yaml` and locatediff compares it (`err-dir`, `err-dir-then-file`), with the
   wording pinned as `locate-d-dir` in `tests/golden/edge.yaml`. For a plain file of the wrong
   shape they cannot: `-d plain.txt x`, measured on both sides, is plocate's
   `pread: Inappropriate ioctl for device` against our `<path>: database is corrupt or not a
   plocate database; please rebuild it.` (difference 1's wording, kept for the same reason).
   Not a row in either differential; pinned as `locate-err-db-notadb`.
4. **Regex diagnostics.** `Error when compiling regex '<p>': <reason>` is plocate's line; the
   `<reason>` is ICU's for the cases we measured (`Unmatched [, [^, [:, [., or [=`,
   `Invalid regular expression`) and the core's `PosixRegex` wording for the rest. plocate's
   second regex line, `Error compiling regex for <n>: Invalid regular expression`, appears
   when the *first* compile succeeded, which is what the core's regex library answers for
   `[a-[`.
5. **Accepted, undocumented options.** `-e/--existing` (plocate `lstat()`s each match and
   drops the ones that fail, `stat_if_needed`; a dangling symlink is printed), `-n <N>`
   (plocate's second spelling of `-l`) and `-A`/`--all` (AND is the default, so `-A` is a
   no-op that plocate accepts) are accepted and behave as measured. plocate's `-D` — which is
   `--debug`, with no argument (`Abcd:ehil:n:N0rwVD`: the `D` takes none, and `-D nope` is a
   plain search for `nope`) — and `--flush-cache` are refused with
   `option '<flag>' is not supported by gvnix yet`, because there is no cache to drop and no
   debug output to give. `--ignore-spaces` is refused the same way (0.1.1): plocate has it,
   keeps it out of its `--help` and refuses it with `-r` (`ignore-spaces is not supported
   when using regexp`), and it is in the table only so `--i` and `--ignore` stay ambiguous
   as measured. None of the six is in plocate's `--help`, so none is in the option
   block here either; `-e` and `-n` are named in the `gvnix:` note.
6. **A `-r` pattern that is a long run of `.` takes seconds to compile.** plocate's `regcomp`
   hands back a program and does its work per haystack, so 40 `.` in a pattern cost nothing.
   Our `-r` patterns go to the shared `crates/gvnix-applet-api/src/gnu/posix_regex.rs`, which
   compiles three `regex_automata::meta` engines per pattern with the dense DFA's budget
   raised to `dfa_size_limit(Some(64 << 20))`; a run of any-byte atoms then adds dense-DFA
   states until it hits that budget, and the budget is where the time goes. Release build,
   one engine: `a` + 30 dots + `*` takes 891 ms at 64 MB, 204 ms at 16 MB, 10 ms at 1 MB and
   1.6 ms at 64 KB, and `dfa(false)` takes 0.17 ms — with the same automaton kept (40 KB) and
   20 000 path-shaped haystacks scanning in the same 2-7 ms at every budget, so the budget
   buys build time and nothing else. Every `-r` pattern on the command line pays it again.
   That is G9's deep-stage `fuzz_args` timeout
   (`timeout-2f8087ecd29d5fe45a28441b9184d9a417734346`: `-rrr`, then a pattern of two U+FFFD,
   53 dots, `*` and a U+FFFD — the fuzz target decodes its bytes as UTF-8, so what the fuzzer
   found as raw bytes reaches `locate` as replacement characters). Over libFuzzer's 5 s as
   the core stands; 96 ms at 64 KB. `locate` cannot settle it here: the knob is in the shared
   core, every applet that compiles a user regex pays the same cost, and of the three engines
   the core builds `locate` uses one (`src/needle.rs` calls `is_match` and nothing else).
   Measured for whoever turns it: the 33 patterns of `mandelbrot.sed` — the reason the limit
   is 64 MB — all build at 64 KB just as fast and the script's own output is byte-identical,
   and this applet's 62 `gnu-diff` rows and its `locatediff` matrix are identical either way.

## Deliberate deviations (approved by Claude)

1. **No system database.** plocate's default run reads `/var/lib/plocate/plocate.db` as well
   as `./.locate.db`; gvnix reads the newest week of the caller's place and nothing else,
   because card §1 says the system database "is served only by the core's root-run query
   service (later, 01 M5.7 'System `locate`'): until it exists, `locate` uses the user's
   database and does not read `/var/lib/gvnix/locate`". `src/run.rs::database_list` is the
   user's place alone, and `src/actions.rs` names only `$GVNIX_HOME/locate`. Consequence: a
   caller with no database of their own gets `locate: no database: run 'gvnix updatedb' first`
   (exit 1) where plocate would print the system database's contents. The same is true inside
   the reference container, which is why `tests/gnu-diff.yaml` holds nothing but rows that
   answer before a database is opened; its header lists what that keeps out.
2. **A stale database warns.** plocate has no such warning. Card §1 and 01 M5.7 ask for one:
   `warning: <path>: the database is <N> days old` on stderr, once per database older than
   eight days, and the run goes on to use it. The wording is ours and needs the owner's
   sign-off.

## Memory

The scan reads the database through the core's streamed reader
(`gvnix_applet_api::snapshot::read_filtered_each`, api-0.116): the file's header goes to the
schema check and the stale warning, and the rows are matched one at a time as they stream —
`-l` filling, a closed consumer, or a cancellation stops the read itself. What the run holds
is one row, the column indexes, and the store's directory tables; the paths of the database
are never all in memory, so a `-l 1` over a 20.6 M-file database reads the first rows and no
more (review round 2, job 189; before it, `read_filtered` held every row).

Measured on the host over the `locate-200k` corpus database (the 202 200 fixed paths,
`~30 MB` snapshot, `xtask/src/corpus.rs`), a full scan that matches nothing
(`locate -d db.sqlite nomatch-zzz`), release build, `/usr/bin/time -v`, 2026-12-05:

| | peak RSS | wall |
|---|---|---|
| whole-file read (`read_filtered`, before) | 134 MiB | 0.19 s |
| streamed read (api-0.116, now) | 11 MiB | 0.08 s |

What is left of the 11 MiB is SQLite's page cache and the snapshot's directory tables
(the file's own structure, not its rows). `AppletMeta::bounded_memory` stays `false`: the
spec card's table says so, and the card is the owner's to change — the applet side of the
question is settled by this section.

A database that breaks partway through (corrupt page, truncation) is read as a stream: the
matches before the break are printed, then the corruption line, exit 1 (`-c`: no count).
The build before api-0.116 read the whole database first and printed nothing. plocate
streams the same way.

## Open questions for review

1. **The 8-day clock and the file's unit.** `snapshot::Meta::created` is nanoseconds; the age
   is now divided out of seconds on both sides (`src/run.rs`). The test databases used to
   store seconds, which is why the unit test passed while no real database ever warned.
   Nothing else in the workspace reads `Meta::created`, but the two spellings are a trap for
   the next reader.
2. **`-c` and `--sql` do not mix.** The count row's schema is `gvnix.locate.count@1` and has
   one field, so `locate -c --sql "WHERE size > 0" x` is a plan-time
   `unknown field 'size' (fields: count)`. That follows §4's "its own schema, not as this one
   with `present: false`", but plocate has no `--sql` to compare with, so the answer is
   ours to accept.
