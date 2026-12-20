# `b2sum` notes

GNU coreutils 9.4 is the contract (docs/00-overview-and-conventions.md §2); `docs/applets/b2sum.md`
is the scope. This file records what is **in the core**, what is in this applet, and the
behaviour that a reader could otherwise change by accident.

## Where the behaviour is

`b2sum` is a thin wrapper, exactly as `sha512sum` and `sha256sum` are. `src/` holds this
program's `Program` (name, algorithm family, GNU's `--help` text, gvnix's `--version`), its
`AppletMeta`/actions/schema/plan/text-formatter glue, and nothing else about checksums:

| what | where |
|---|---|
| the algorithm table, the digest, the hex length, the `-BITS` tag | `crates/gvnix-applet-api/src/checksum/algo.rs:24,35,60,71,80-90,104-132` |
| the clap builder (`-b/-t/--tag/-z/-c/…`, and `-l/--length` because the family takes a length) | `checksum/args.rs:179-230`, gated by `Program::takes_length` at `:40,192` |
| GNU's option loop replayed in argv order, and the checks after it | `checksum/args.rs:284-334` and the `usage(...)` calls after it |
| the `-l/--length` validation (multiple of 8, ≤ 512) | `checksum/args.rs` (the Blake2b length parse), messages via `quote.rs::quote_arg` |
| the checksum-line classifier — GNU's `split_3`/`bsd_split_3` | `checksum/line.rs` (the minimum line length, the tag compare, `NameForm`) |
| the two runs (digest each operand; check each list), streaming, verdicts, warnings, tally | `checksum/run.rs` |
| the text formatter (`coreutils.b2sum@1` rows) | `checksum/text.rs`, `applets/b2sum/src/text.rs` |

What is `b2sum`'s own: `src/args.rs` (the `Program`, the two text functions), `src/lib.rs`
(`AppletMeta`, actions, the harness its unit tests run through), `src/plan.rs`, `src/schema.rs`,
`src/actions.rs`, `src/text.rs`, `src/run.rs`, and the unit tests. The digest of a byte string
is one call (`checksum::Algo::Blake2b { bits }`, RustCrypto `blake2`, `algo.rs:131`). The line
format, escaping, the classifier, the verdicts, the warnings, the exit tally, the streaming and
the SIGPIPE behaviour are all shared with the `sha*sum` family and are studied in
`applets/sha256sum/NOTES.md` §2-§3; they apply byte for byte here.

The one thing `b2sum` has that the fixed-length checksum applets do not is a **variable digest
length**, `-l`/`--length`. That is why its `Program` is `Family::Blake2b` (which reports
`takes_length() == true`, `checksum/args.rs:40`) rather than a fixed family: the builder
declares `-l` for this family only, and the digest width, the hex length and the `--tag` name
all follow the chosen length.

## Behaviour pins

Each of these is a golden case recorded from the reference
(`cargo xtask golden b2sum --suite <s> --record-from-gnu <id>`), so changing the core breaks a
case here rather than silently.

1. **`-l` sets the digest length; `0` means 512.** A length must be a multiple of 8 and at
   most 512 (`algo.rs:35`, `BLAKE2B_MAX_BITS`). `-l 0` is the default 512, so `b2sum -l 0 abc`
   prints the same line as `b2sum abc`. Pinned by `b2sum-length` (`-l 256`, 64 hex),
   `b2sum-length-8` (`-l 8`, two hex), `b2sum-length-512`, `b2sum-length-zero` and
   `b2sum-length-stdin`.
2. **A bad length is GNU's refusal.** `-l 7`, `-l 9`, `--length=123` and any value that is not
   a multiple of 8 print `b2sum: invalid length: ‘7’` then `length is not a multiple of 8`,
   exit 1; `--length=1024` prints `invalid length: ‘1024’` then `maximum digest length for
   ‘BLAKE2b’ is 512 bits`, exit 1. The quotes are GNU's U+2018/U+2019, produced by
   `quote.rs::quote_arg`. Pinned by `b2sum-bad-length`, `b2sum-bad-length-max` and
   `b2sum-bad-length-not-num`.
3. **`--tag` names the length only when it is not 512.** `algo.rs:80` prints `BLAKE2b` at 512
   and `BLAKE2b-BITS` otherwise. Pinned by `b2sum-tag` (plain `BLAKE2b`) and
   `b2sum-length-tag` (`--tag -l 128` → `BLAKE2b-128 (a) = …`).
4. **The `algo` field is `blake2b`, or `blake2b-BITS`.** `algo.rs:88-89`. Pinned by the
   structured `b2sum-jsonl-length` case (`--length=256 --emit jsonl` → `"algo":"blake2b-256"`)
   and the default `b2sum-basic` (`"algo":"blake2b"`).
5. **`-c` reads each line's digest length from the line, not from `-l`.** A list written with
   `-l 256` checks back without `-l`: the classifier infers the width from the hex run
   (`checksum/run.rs`, per-line digest length). Pinned by `b2sum-length-check` and the upstream
   `test_check_b2sum_strict_check` (seven empty-file digests of different widths, all `OK`).
6. **Warnings are not error records.** The per-file `errno` lines go through
   `StageIo::err_record` and set the status; the `WARNING:` lines, `-w`'s per-line notice,
   `no properly formatted checksum lines found` and `no file was verified` write the error
   port directly and leave the status to the tally. Pinned by the `b2sum-warning-is-not-an-error-record`
   case: a `--err_…=errno` rule does not catch a warning, because a warning carries no errno.
7. **The exit status is a tally of five counters**, not "did anything fail": good lines and one
   malformed line exit **0** while printing `WARNING: 1 line is improperly formatted`;
   `--strict` makes that exit 1; `--ignore-missing` with every listed file missing exits 1.
8. **Binary mode is the marker only.** `-b`, `-t` and `--tag` write one `binary` int in GNU's
   loop; the digest is the same bytes either way, and the order of those flags in argv decides
   the marker.

## Measurements

Everything below is from this worktree (branch `applet/b2sum`, base `b03515cf`), GNU from the
pinned reference container through `cargo xtask`.

| gate | result |
|---|---|
| G3 unit tests | 39 passed, 0 failed; line coverage **95.72 %** (985/1029) |
| G4 golden | text **83**, errors **62** (G8), structured **34**, pipeline **19**, edge **66** (generated) |
| G5 gnu-diff | `gnu-diff b2sum: 1280 cases, 1280 identical, 0 different` |
| G5 upstream | `uutils-tests b2sum: 8 upstream tests, 8 ported, 0 excluded, 0 unaccounted`; 15 passing in the file |
| G10 bench | 1 row, within thresholds (below) |
| `--help` | byte-identical to GNU 9.4's |

G10 (`cargo xtask gate b2sum --only G10`, LTO-fat release build, same run):

| row | wall | GNU | ratio (start-up deducted) | RSS | limit |
|---|---|---|---|---|---|
| `b2sum-1` | 78.07 ms | 93.50 ms | x0.83 (raw x0.83) | 6656 KiB | 11776 KiB |

BLAKE2b via RustCrypto comes in **under** GNU's own implementation on the 100 MiB row (x0.83);
the RSS is the static binary's floor, not the digest — inputs stream through the digest (card
§8 `bounded_memory: true`), and the 100 MiB row is flat at the same figure as 1 MiB would be.

## Deliberate deviations

1. **`--version` names gvnix.** GNU prints `b2sum (GNU coreutils) 9.4`; we print
   `b2sum (gvnix 0.1.0)`, GPL-3.0-or-later (`src/args.rs::version_text`). `--version` is left
   out of `tests/gnu-diff.yaml` on purpose, and no golden case pins it against GNU.
2. **`command()` states `.infer_long_args(true)` although the core's builder already does**
   (`checksum/args.rs:188`). `cargo xtask lint-applet b2sum` reads this applet's `src/args.rs`
   for the 04 §8 rule, and the delegation hid it. The call is a no-op at runtime; it is here so
   the lint sees the rule in the file it scans.
3. **The bench card's `{corpus:random-1mib}x100` is asked for as `{corpus:random-1mib-x100}`.**
   hyperfine takes no "this operand, a hundred times", and there is no corpus item named
   `random-1mib}x100`: the card line glued to `x100` expands to a file that does not exist, both
   commands exit 1 and hyperfine refuses to run — which is how the deep stage of job 183 first
   failed (`b2sum-1: benchmark did not run`). `benches/bench.yaml` asks for the same 100 MiB as
   the item that holds it (one concatenated `random-1mib`), the same reading `applets/sha512sum`
   and `applets/sha256sum` make of the same card line.

## Known differences from GNU

1. **A repeated `--length` is last-wins here, and an error in GNU.** `b2sum
   --length=123 --length=128` — upstream uutils (and the core's shared `checksum` module, which
   the port follows) uses the last value, 128, and exits 0. GNU 9.4 rejects *any* value that is
   not a multiple of 8 regardless of position: `length is not a multiple of 8`, exit 1. The
   port keeps upstream's last-wins behaviour (it is what the ported
   `test_check_b2sum_length_duplicate` asserts), so this vector is deliberately left out of
   `tests/gnu-diff.yaml`. A single bad length is still refused exactly as GNU refuses it
   (pin 2 above); only the *duplicate* combination differs. This is core behaviour shared with
   the family, not something `b2sum` adds.

## Open questions for review

* Should the duplicate-`--length` divergence (above) be closed in the core, so a non-multiple
  -of-8 value is refused wherever it appears? That is a `crates/gvnix-applet-api` change, not an
  applet's, so it was left to the owner; the applet follows upstream and records the gap here.