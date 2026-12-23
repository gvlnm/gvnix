# `split` changelog

## 0.1.2 — regression tests for the uutils CVEs (job 386)

- `docs/etc/cve1.md`'s split row becomes a permanent test, so the uutils behaviour cannot
  come back. CVE-2026-35375 (uutils built the output names from a lossy `String` of the
  prefix, so a prefix it could not round-trip came out with U+FFFD instead of its bytes):
  - golden case `cve-2026-35375-multibyte-prefix-names` (text), recorded from GNU split 9.4:
    a multi-byte prefix keeps every byte in the names it writes;
  - `tests/cve.rs` (Rust, because a byte operand cannot be written in a YAML case — 06 §6):
    `cve_2026_35375_non_utf8_prefix_keeps_its_bytes`,
    `cve_2026_35375_verbose_and_alphabet_keep_bytes` (the `--verbose` line names the piece
    through `quotef`, `$'\377'`, never U+FFFD) and `cve_2026_35375_prefix_of_only_invalid_bytes`.
- gvnix already behaved like GNU on this row: no fix, only the tests.
- Not covered here, and for a reason outside this applet: `gvnix sh` loses the byte before
  the applet sees it — `split ... "$(printf 'pre\377')"` fails with an i/o error and
  `$'pre\xff'` reaches the applet as U+FFFD. That is the shell's own conversion (core), not
  `split`'s: reported to the owner.

## 0.1.1 — review round 1

The seven findings of the review of 0.1.0 (`REVIEW.md`, round 1). Each was measured against
GNU coreutils 9.4 before and after; the measurements are in `PR.md` step by step and the
durable ones in `NOTES.md`. 0.1.0 was never released, so its entry below stays as the history
of what this release corrects — including the `MAX_FILES` bound, which the review did not
approve and finding 2b asked to be removed.

- **The line strategies, at the reference's grain (finding 1).** `Bytes` hands out the core's
  own piece instead of a second copy; `Lines` keeps the piece and an offset and finds
  separators with memchr, handing out spans; a chunk of `-n l/N` is cut by one search from
  `chunk_end - 1` as `lines_chunk_split` cuts one; `-C` is `line_bytes_split`'s `memrchr` over
  the room left in the file; `-l N` counts the separators between two file boundaries and
  writes the region between them in one call; `-n r/N` keeps its N files open and gives a
  descriptor back on EMFILE/ENFILE, reopening in append mode (`ofile_open`). Wall ratio to
  9.4 on the `numbers-1e6` corpus, before → after: `-C 10k` x15.85 → x1.04, `-n l/4` x43.55 →
  x1.13, `-n r/4` x359.27 → x0.82, `-n r/2/4` x94.68 → x1.02, `-l 10000` x1.30 → x1.05. All
  five rows are now in `benches/bench.yaml`; re-taken at this tip they are x0.94–x1.29, and
  the review's own nine-shape table measures x0.85–x1.33 — no strategy is over x2 again.
- **A `-l`/`-C` boundary bug found on the way.** A separator in the last byte of a read piece
  was treated as the end of the buffer (`bp == c.len()` standing for the reference's
  `bp == eob`, whose buffer holds a sentinel at `eob`), so the next line joined the file being
  filled: `seq 1 20000 | split -l 1` wrote 19 999 files where the reference writes 20 000, and
  six files held two lines in a 300 000-line run. A 60-combination differential (three inputs
  × twenty option sets, whole trees compared) is identical now.
- **An input `split` cannot size goes to a temporary file (finding 2a).** `-n` on a pipe had
  read the whole input into memory. It is copied to an unnamed mode-0600 file in `ctx.tmp_dir()`
  as `copy_to_tmpfile` does and read back in windows. 300 MB through `-n 4`: 299 MB of peak RSS
  before, 11 MB after (the reference 2.3 MB), with the same four pieces of 78 643 200 bytes.
  G7 case `split-n-bounded-mem` runs 1 GiB through `-n 4` under 64 MiB of growth. NOTES' "known
  difference 1" is gone.
- **No bound on the number of output files (finding 2b).** `MAX_FILES = 262 144` answered
  `output file suffixes exhausted` where the reference simply widens its names. `seq 300000 |
  split -l 1 -a 4` now writes 300 000 files and exits 0, first name `xaaaa`, last `xrbul`, as
  measured in the reference image. The fuzz target keeps its clamp and says why it is the
  harness that is bounded.
- **A standard input that has been read from (finding 3).** The reference sizes its input as
  `size + (end - cur)`, `cur` being where its own descriptor stands (`split.c:337-345`). The
  core gives an `Input` no position, so an inherited standard input is now sized the way the
  reference sizes an input it cannot size: copied, and the length of the copy is the size.
  With the descriptor 1, 3 and 5 bytes into a 30-byte file, 13 of 36 argument sets cut the
  pieces wrongly before and none does now. No golden case can cover it (NOTES open question 4).
- **The obsolete `-N` with an operand before it (finding 4).** The scan now carries glibc's
  `this_optind`/`digits_optind`, including argv permutation: `split in -12` is `-l 2`, `split
  -12 in` is `-l 12`, `split in -d -12` is one number while `split -d in -12` is two, and
  `split in -10` is the reference's `invalid number of lines: ‘0’`. 46 argument vectors placing
  digits around operands, long options and clusters: 13 wrong before, none after.
- **`-n r/N` names its files before it writes any (finding 5).** `lines_rr` generates all N
  names first, so a suffix sequence that runs out is answered with nothing written: `-e -n r/3
  -a 1 --numeric-suffixes=8` on a two-line input is `output file suffixes exhausted`, exit 1,
  no file. The names are asked for and not kept, and a fixed width is settled by arithmetic —
  `-e -a 9 -d -n r/1000000000` went from 4 min 20 s to 0.007 s, where walking them was. Over
  39 round-robin shapes 38 agree with 9.4 exactly; the 39th is the documented `NAME_CAP`
  shortening of a 100 000-character name.
- **The two approved deviations recorded and pinned (finding 6).** `--hex-suffixes=FROM` with a
  letter counts in the alphabet it validated (the reference reads the value as decimal and then
  subtracts `'0'` from the characters, `split.c:184`, `432`, and produces `pfe pf2 pf3 pf4
  pf5`); `-n l/N` with `N` above the input's byte count writes exactly N files, exit 0 (the
  reference's chunk loop cannot advance: 676 files and exit 1, or no exit at all with `-e`).
  Both measured on 9.4, both pinned by unit tests, both in NOTES as deliberate deviations.
- **A prefix that is not UTF-8 is granted by its own bytes (finding 7).** The write pattern was
  built through `to_str().unwrap_or("")`, so the grant was `Path("*")` — any file in the
  directory — for a run that writes `out.\xffaa`, `out.\xffab`, … It is built as an `OsString`
  now.
- Tests and gates as this release ships them: 26 text case ids (up from 16; G4 runs each in
  both modes, 52 rows), 8 structured, 11 pipeline, 7 errors; the GNU differential at 70
  argument vectors over 16 corpus inputs = 1120 cases, G5 reporting them identical (was 59 and
  944); G3 reports 79 unit tests passing at 90.9% line coverage (was 73 and 92.2%); all 131
  upstream tests still accounted for, 117 ported under their own names. Nothing was weakened.

## 0.1.0 — unreleased

Initial implementation (M5, spec card [docs/applets/split.md](../../docs/applets/split.md)).

- Every in-scope option, with GNU 9.4's option loop replayed in command-line order and its
  values checked where `split.c` checks them: `-l`, `-b`, `-C`, `-n` with all six `CHUNKS`
  shapes (`N`, `K/N`, `l/N`, `l/K/N`, `r/N`, `r/K/N`), `-a`, `-d`,
  `--numeric-suffixes[=FROM]`, `-x`, `--hex-suffixes[=FROM]`, `--additional-suffix`, `-e`,
  `-t`, `--verbose`, `-u`, the obsolete `-N`, and the `[INPUT [PREFIX]]` operands.
  `--filter` is visible and refused (card §3). The obsolete `-N` keeps cluster semantics
  (`-x300e` is `-x`, `-l 300`, `-e`).
- The strategies are `split.c`'s, function for function: `bytes_split`, `lines_split`,
  `line_bytes_split`, `lines_chunk_split`, `bytes_chunk_extract`, `lines_rr`, with `-e`'s
  elision and "Ensure NUMBER files are created" in each. Names come from the core's
  `gnu::SuffixGen` (automatic widening, fixed lengths, start values), opened as `create`
  does (`O_CREAT|O_EXCL`, the plain create over an existing name, the same-inode test, the
  truncation) and written through `cwrite`. `-n` on a non-regular input spools it instead
  of seeking; `-u` and everything else are the reference's behaviour, not an approximation.
- Diagnostics carry GNU's wording, exit status and quoting per call site — `quotef` for an
  input that cannot be opened or read, `quoteaf` for `creating file`, `failed to stat`,
  `would overwrite input` and a name the file system refused.
- Actions: `split.read` (Read, `Path(INPUT)`) and `split.write` (Write, `Path(PREFIX +
  '*')`, attr `suffix_pattern`), as card §5; `describe()` is §4.1's mask exactly — the
  `line` field is present for `--verbose` diagnostics and for nothing else, the lowering is
  `opaque`, no pushdown.
- Tests: 32 text, 8 structured, 10 pipeline, the errors/edge suites, and a 944-case GNU
  differential (`tests/gnu-diff.yaml`) that G5 reports identical. 131 upstream tests are
  accounted for, 117 ported under their upstream names and 15 listed with reasons in
  `UPSTREAM.md`; `cargo xtask uutils-tests split` reports none unaccounted.
- Benchmarks (card §10): `split -l 10000 {corpus:numbers-1e6}`.
- One bound of ours: `MAX_FILES = 262_144` output files, answered with GNU's own
  `output file suffixes exhausted` (NOTES.md, "Deliberate deviations").

Round after job 60 (this round, still 0.1.0):

- G3 in-process unit tests for the strategies the crate's own tests had never reached:
  `-C` (line ends, an over-long line, an unterminated tail, `-t`), `-n l/N` and `-n r/N`
  (including the empty files they create and `-e`), `-n N` past the end of the input,
  `-b`, `-t`, `--verbose` (names, suffix length, additional suffix), and the error exits —
  an unwritable directory, a directory as output, a name too long, an input that cannot be
  opened or read, an output that is the input, suffix exhaustion and a suffix that cannot
  be allocated. 24 tests, 71 in the crate. Line coverage 65.2% → 91.9%; nothing is
  excluded from coverage.
- Two answers corrected to what the reference prints, measured first: a failed input read
  quoted the name always, where `quotef` quotes only where needed (`system.h:813-815`), and
  `failed to stat` used locale quoting where `split.c:488` uses `quoteaf`.
- `platform::os_text` removed (nothing used it); a test's unwritable directory comes from
  `platform::test_setup`, since a `#[cfg]` for a platform is not allowed outside
  `src/platform/` (04 §6).
- G7: `split-huge-a-bounded-mem` sets `GVNIX_PIPEFAIL=1`. In a pipeline the last stage
  decides the status — that is what `split-no-pipefail` pins — and this case asks about the
  failing middle stage. The same run outside a pipeline, at exit 1, stays pinned by
  `split-huge-a-input`.
- NOTES.md written: what differs (spooling, one diagnostic's wording, `--filter`, rows) and
  what was checked and does not (`-t`'s rules, `-a` of an impossible length, empty pieces,
  an unterminated tail). `run.rs`'s header now cites the pinned 9.4 `split.c` by its real
  function ranges; the open item is re-deriving the per-statement numbers (NOTES.md).

Round after the hold on job 66 (this round, still 0.1.0):

- G10: output is buffered. `cwrite` passed every piece to `write(2)`, so `-l` was one
  system call per line — 1015 ms against GNU's 43 ms, x23.41 over a x1.5 budget. The
  reference writes through stdio, so `Out` now keeps a buffer and hands it over at `PIECE`,
  on close and on the next file, with a failed write reported once and at the file it was
  attempted for. Same run: 21 ms against GNU's 15 ms (x1.41), 5.9 MiB against 11.5.
- G9 edge: a suffix no name can hold is refused without being spelled out (`NAME_CAP`),
  with the reason and the boundary at `SPELL_MAX` in NOTES.md's deliberate deviations. The
  `--suffix-length=2147483647` edge case went from no exit in 10 s to 5 ms.
- G9 fuzz found an applet bug: `xint` accumulated into an `i128` and `-000a044…` (43
  digits) panicked with `attempt to multiply with overflow` at `args.rs:943`. Past
  `IDX_MAX` there is nothing to add — glibc saturates and sets `ERANGE` — so the loop now
  only checks that nothing but digits follows. Measured, `-a`/`--suffix-length`/the
  `-000a…` cluster of a 43-digit or 20-digit value all print `invalid suffix length: ‘…’:
  Value too large for defined data type`, exit 1; the test covers each spelling.
- An elided tail is no longer walked: `-e -n 4·10⁹` on a 4-byte file does not spend half a
  minute on four billion no-ops (NOTES.md, checked against GNU: the same files).
- The fuzz target's chunk-count clamp covers `-n` inside a cluster (`-en9…`), not only a
  leading `-n`.
