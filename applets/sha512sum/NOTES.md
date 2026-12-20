# `sha512sum` notes

GNU coreutils 9.4 is the contract (docs/00-overview-and-conventions.md §2); `docs/applets/sha512sum.md`
is the scope. This file records what is **in the core**, what is in this applet, and the
behaviour that a reader could otherwise change by accident.

## Where the behaviour is

`sha512sum` is a thin wrapper. `src/` holds this program's `Program` (name, algorithm, GNU's
`--help` text, gvnix's `--version`), its `AppletMeta`/actions/schema/plan/text-formatter glue,
and nothing else about checksums:

| what | where |
|---|---|
| the algorithm table, the digest, the hex length | `crates/gvnix-applet-api/src/checksum/algo.rs:13-24,59-70,102,108,129,327` |
| the clap builder (`-b/-t/--tag/-z/-c/…`; `-l` and `-a` only where GNU has them, `args.rs:192-205`) | `checksum/args.rs:179-230` |
| GNU's option loop replayed in argv order, the nine checks after it | `checksum/args.rs:284-334` and the `usage(...)` calls after it |
| the checksum-line classifier — GNU's `split_3`/`bsd_split_3`, as `split_line`/`bsd_split`, with `filename_unescape` and the three-state `bsd_reversed` as `NameForm` | `checksum/line.rs:44-56` (the minimum line length), `:61` (the tag), `:116-130` (`NameForm`), `:142-229`, `:230`, `:280` |
| the two runs (digest each operand; check each list), streaming, verdicts, warnings, tally | `checksum/run.rs:277` (`run`), `:340` (`emit_digest`), `:363` (`emit_verdict`), `:569` (`warning`), `:576` (`check`) |
| the text formatter (`coreutils.sha512sum@1` rows) | `checksum/text.rs:65-123`, `applets/sha512sum/src/text.rs` |
| the line reader behind every list (`StageIo::lines`) | `crates/gvnix-applet-api/src/io.rs:31` |

What is `sha512sum`'s own: `src/args.rs` (the `Program`, the two text functions), `src/lib.rs`
(`AppletMeta`, actions, the harness its unit tests run through), `src/plan.rs`, `src/schema.rs`,
`src/actions.rs`, `src/text.rs`, and the unit tests. The digest of a byte string is one call
(`checksum::Algo::Sha512`, RustCrypto `sha2` — `Cargo.toml:66` in the workspace, `algo.rs:129`).
`docs/applets/sha512sum.md` §4 says the same thing at the design level, and the study of the
line format itself — `split_3`'s in-place mutation, the three-state `bsd_reversed`, why a NUL
ends a name but rejects an escaped one — is in `applets/sha256sum/NOTES.md` §2-§3. It applies
byte for byte here; the only difference is the digest width.

## Behaviour pins

Each of these is a golden case recorded from the reference
(`cargo xtask golden sha512sum --suite text --record-from-gnu <id>`), so changing the core
breaks a case here rather than silently.

1. **The digest width is the program's, not the line's.** `SHA512` prints 128 hex digits;
   `-c` accepts a field of exactly `algo.hex_len()` (`line.rs:44-56`,
   `Rules::Fixed(a) => a.hex_len() + 1 + 1` = 130 bytes minimum line). Measured, and pinned
   by `sha512sum-c-short-digest` (an 8-hex field), `sha512sum-c-long-digest` (256 hex) and
   `sha512sum-c-base64` (the 88-character base64 of this program's own 64-byte digest). All
   three print `<prog>: <list>: no properly formatted checksum lines found` and exit 1: a
   base64 field is `cksum`'s and `b2sum`'s, never this program's.
2. **A BSD line must name *this* algorithm, exactly.** `algorithm_from_tag` (`line.rs:61-71`)
   compares the tag against `Algo::type_string()` (`algo.rs:69`), byte for byte. Measured on
   GNU 9.4 and here, with the same file:
   `SHA512 (a.txt) = <128 hex>` checks `a.txt`; `SHA384 (a.txt) = <96 hex>` (a real SHA-384
   of the same bytes) is *not* a checksum line; `SHA256 (a.txt) = …` is not either; and
   lower-case `sha512 (a.txt) = …` is not either. Pinned by `sha512sum-c-other-algo` (MD5),
   `sha512sum-c-sibling-tag` (SHA384, right length for a sibling, wrong program) and
   `sha512sum-c-tag-case` (case). `--tag` writes the upper-case form (`--tag` output in
   `sha512sum-tag`, `sha512sum-c-bsd`).
3. **`-c` drops a trailing CR before the name.** A list written by a Windows tool still
   works: `…  a.txt\r\n` names `a.txt` (`checksum/run.rs:667-676`, where the CR is stepped
   over with the NL). Pinned by `sha512sum-c-list-crlf` (exit 0, `a.txt: OK`)
   and `sha512sum-c-list-crlf-then-lf` (a CRLF line and an LF line in one list, the second
   failing: the per-list form state and the tally do not care which ending a line carried).
4. **One format per list.** `bsd_reversed` (`line.rs:116-130`, as `NameForm`) is three-state
   and per file;
   one space after the digest selects the reversed form, two spaces the standard one, and
   switching mid-list is "improperly formatted". Pinned by `sha512sum-c-one-space`,
   `sha512sum-c-three-spaces`, `sha512sum-c-reversed-then-standard`,
   `sha512sum-c-standard-then-reversed`. Upstream uutils models this as "which parser matched
   last" and accepts one of the four combinations; GNU wins (UPSTREAM.md).
5. **Warnings are not error records.** The per-file `errno` lines go through
   `StageIo::err_record` (`stage.rs:395`) and set the status; the `WARNING:` lines, `-w`'s
   per-line notice, `no properly formatted checksum lines found` and `no file was verified`
   are the core's `warning` (`run.rs:569`), which writes the error port directly and leaves
   the status to the tally. `sha512sum-warning-is-not-an-error-record` pins that a
   `--err_…=errno` rule does not catch a warning, because a warning carries no errno.
6. **The exit status is a tally of five counters**, not "did anything fail": two good lines
   and one malformed line exit **0** while printing `WARNING: 1 line is improperly formatted`;
   `--strict` makes that exit 1; `--ignore-missing` with every listed file missing exits 1
   (`sha512sum-c-missing-none`).
7. **Binary mode is the marker only.** `-b`, `-t` and `--tag` write one `binary` int in GNU's
   loop; the digest is the same bytes either way (`sha512sum-binary`, `sha512sum-text`,
   `sha512sum-tag`), and the order of those three flags in argv decides the marker
   (`sha512sum-err-tag-text-later`, `sha512sum-err-tag-check-before-binary`,
   `sha512sum-err-binary-check`).
8. **Streaming and whole lines.** `src/run.rs`'s unit tests are the guards that a row reaches
   the reader before the next operand or the next list line is read, that every `write` of a
   long run is one whole row (GNU's reason for line buffering, `src/digest.c:1363-1365`), and
   that a closed stdout ends both runs with 141 — except the `missing` verdict, which writes
   nothing and so never meets a closed pipe. `a_check_run_writes_each_verdict_with_one_call`
   is this applet's own addition: `applets/sha256sum/tests` guards the digest path's
   whole-row property but not the verdict path's, and `emit_verdict`
   (`checksum/run.rs:363`) is where a batch would creep back in.

## Measurements

Everything below is from this worktree at commit `38e6c4a6`+ (branch `applet/sha512sum`,
base `36866e0e`), GNU from the pinned `gvnix-gnu-ref:72a9779a6837` container through
`cargo xtask`.

| gate | result |
|---|---|
| G3 unit tests | 37 passed, 0 failed; line coverage **95.7 %** |
| G4 golden | text **75** cases (150 runs, both sides), structured 33, pipeline 19, errors **61** (G8); edge **46**, generated by xtask |
| G5 gnu-diff | `gnu-diff sha512sum: 1320 cases, 1320 identical, 0 different` (66 argument vectors × 10 corpus items × {stdin, operand}) |
| G5 upstream | `uutils-tests sha512sum: 2 upstream tests, 2 ported, 0 excluded, 0 unaccounted` — the lister sees only the two plain `#[test]`s; all six `test_digest!`-generated ones are ported too, 8 in total, 8 passing |
| G10 bench | 5 rows, all within thresholds (below) |
| `--help` | byte-identical to GNU 9.4's, the `info '(coreutils) sha2 utilities'` footer included: `cargo xtask gnu-run sha512sum -- --help` vs `target/debug/gvnix-dev sha512sum --help`, `diff` clean |

G10 (`cargo xtask gate sha512sum --only G10`, LTO-fat release build, same run):

| row | wall | GNU | ratio (start-up deducted) | RSS | limit |
|---|---|---|---|---|---|
| `sha512sum-random-1mib-x100` | 217.57 ms | 173.83 ms | x1.25 (raw x1.25) | 5632 KiB | 14848 KiB |
| `sha512sum-random-1mib-x100-operands` | 180.21 ms | 130.75 ms | x1.37 (raw x1.38) | 5888 KiB | 14848 KiB |
| `sha512sum-random-1mib-stdin` | 3.93 ms | 4.36 ms | x0.77 (raw x0.90) | 5632 KiB | 14848 KiB |
| `sha512sum-lines-1g` | 2159.45 ms | 1710.98 ms | x1.26 (raw x1.26) | 5632 KiB | 14848 KiB |
| `sha512sum-line-64mib` | 141.32 ms | 106.96 ms | x1.32 (raw x1.32) | 5632 KiB | 14848 KiB |

The three CPU-bound rows sit at x1.25-1.38: `sha2` via RustCrypto against glibc-optimised
assembly on the same single thread (spec card §6, "no threads, no SIMD beyond what the hash
crate does"). They are inside the card's §10 ≤ 1.5×, and SHA-512 is where a hash-crate gap
shows worst — the wider compression function leaves less room for the wrapper to matter.
`sha512sum-random-1mib-stdin` is the one row faster than GNU. The RSS rows are all 5632 KiB
against GNU's 3328 KiB, which is the static binary's floor, not the digest: `sums are rolling`
(card §8) is pinned by `sha512sum-bounded-mem`, `sha512sum-bounded-mem-operand` and
`sha512sum-check-long-line-64mib` in `tests/golden/pipeline.yaml`, and the 1 GiB row above is
flat at that same figure.

Fuzzing (G9) was **not** run for this branch — the task scoped it out of the fast gates.
`applets/sha512sum/fuzz/` is present and wired from the scaffold, with the corpus seeds under
`fuzz/corpus/`.

## Deliberate deviations

1. **`--version` names gvnix.** GNU prints `sha512sum (GNU coreutils) 9.4` and GPLv3+; we print
   `sha512sum (gvnix 0.1.0)`, GPL-3.0-or-later, "Written to match GNU coreutils 9.4, from
   uutils/coreutils." (`src/args.rs::version_text`). Measured both sides: `cargo xtask gnu-run
   sha512sum -- --version` and `target/debug/gvnix-dev sha512sum --version`. It is the only
   argument vector in the 1320-case matrix that differs, and `tests/gnu-diff.yaml` leaves
   `--version` out on purpose; no golden case pins it against GNU. `sha256sum` deviates
   identically, and for the same reason.
2. **`command()` states `.infer_long_args(true)` although the core's builder already does**
   (`checksum/args.rs:188`). `cargo xtask lint-applet sha512sum` reads this applet's
   `src/args.rs` for the 04 §8 rule, and the delegation hid it. The call is a no-op at
   runtime; it is here so the lint sees the rule in the file it scans.
3. **The bench card's `{corpus:random-1mib}x100` became two rows.** hyperfine takes no
   "this operand, a hundred times", and there is no corpus item named `random-1mib}x100`
   (`cargo xtask corpus` lists the ones there are). `benches/bench.yaml` asks for the same
   100 MiB as the item that holds them (`random-1mib-x100`, one concatenated file) and, in a
   second row, for the same volume as a hundred *opens* — which is what the card's `x100`
   also measures (an operand per open, a row per digest). `applets/cut` and `applets/grep`
   spell the same card line the same way.
4. **`-b`/`-t` are listed in the builder, where the core hides them only for `cksum`**
   (`checksum/args.rs:200-205`). GNU's `--help` prints both for `sha512sum` and G11 asks
   every in-scope option to appear; nothing user-visible changes.
5. **The card's §3 options are refused, and that is GNU's refusal too.** `-l`/`--length`
   (`b2sum`'s) and `-a`/`--algorithm` (`cksum`'s) are not declared for this program, so clap
   answers `unrecognized option '--length=256'` / `invalid option -- 'l'` / `unrecognized
   option '--algorithm=sha256'`, exit 1 — recorded from the reference as
   `sha512sum-err-length`, `sha512sum-err-length-short` and `sha512sum-err-algorithm`. Which
   programs get those options is the core's decision, not ours: `args::command` declares `-l`
   when `Program::takes_length()` (`checksum/args.rs:40`, true for the `Blake2b` and `Cksum`
   families) and `-a` for `is_cksum()`; this `Program` is `Family::Fixed(Algo::Sha512)`
   (`src/args.rs:34`), so neither is declared and both fall to clap's unknown-option path.

## Known differences from GNU

**None measured.** `--help` is byte-identical; the 1320-case gnu-diff matrix is identical
(stdout, stderr, exit code, per case); the golden suites are recorded from the reference; the
structured rows and the pipeline shapes pass against the same text. The one place the two
could still be told apart is not covered by any gate I ran: **merged-stream order**. The
golden harness compares the two streams separately, and `cargo xtask gnu-run`/`gvnix-run`
funnel the child's stdout and stderr through docker's stream multiplexer, which reorders them
— so a run of `sha512sum -c <list naming a missing file>` looks interleaved differently on the
two sides without either being wrong. `applets/sha256sum/tests/tools/order-check.sh` is the
tool that answers that (both sides, in the container, `2>&1` into one file, 15 mixed shapes).
It has not been re-run for `sha512sum`: running it needs a direct `docker run`, which
`docs/08-qwen-applet-playbook.md` rule 6 keeps to the owner. The order itself is core behaviour
(`run.rs`'s `warning`/`err_record` flush stdout before writing), it is shared with `sha256sum`,
and this applet adds no diagnostic of its own; `cargo xtask gnu-run sha512sum -- a nope` shows
the two messages and their order, and both sides' stderr lines match case for case.

## Open questions for review

* Should `benches/bench.yaml` keep both `x100` rows (the 100 MiB single file and the hundred
  operands)? The card's §10 line reads as one row; the second costs ~50 s of G10 per run.
* `order-check.sh` above: worth a `sha512sum` copy in `tests/tools/` so the owner can run it
  in the same pass as `sha256sum`'s?
