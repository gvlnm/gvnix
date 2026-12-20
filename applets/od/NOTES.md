# `od` notes

## Known differences from GNU

- `-tfL` (80-bit `long double`) is slower than GNU: 2.8x on 1 MiB of random data
  (release, best of 3, this host: 1.31 s vs GNU's 0.47 s). Approved in G12 review
  round 2. Rust has no 80-bit float type, so each datum's exact decimal expansion is
  computed with exact rational arithmetic (`src/bignum.rs`) and the round trip is an
  exact rational comparison standing in for glibc's hardware `strtold`; the exact
  expansion of an x87 value runs to over 11000 digits, which no f64 shortcut can
  carry. The output is byte-identical to GNU (gnu-diff, goldens, the review's 128
  cases). `-tfF`/`-tfD` had the same cost in round 1 and now run natively (Rust's
  formatting and parse are correctly rounded, ties-to-even, like glibc): measured
  0.9x and 0.47x of GNU on the same input.

- `--help` lists the nine traditional aliases GNU accepts but its own `--help` omits
  (`-B -D -e -F -H -I -L -O -X`; measured: coreutils 9.4 `--help` stops at `-x`).
  Spec card §2 has them in scope and G11 requires every in-scope option in `--help`,
  so they are appended after GNU's 78 lines; every other line is GNU's, byte for byte.
  The mappings were measured: `-B` = `-t o2`, `-D` = `-t uI`, `-e`/`-F` = `-t fD`,
  `-H`/`-X` = `-t xI`, `-I`/`-L` = `-t dL`, `-O` = `-t oI` (all zero-padded tails,
  `--endian`-aware like their `-t` equivalents).

- `-j BYTES` past the end of a char/block device (e.g. `/dev/null`, `/dev/zero`):
  GNU positions the device with `lseek` and dumps from the seek position (measured:
  `od -j1 /dev/null` prints `0000001`, exit 0). The stage's `Input` has no public
  forward seek, so `Concat::skip` satisfies the whole skip from a char/block device
  without reading and the dump starts at the device's beginning. For `/dev/null` and
  `/dev/zero` the output is byte-identical to GNU's; the one case that could differ
  is data on a block device after the skipped range (GNU reads from the seek
  position), which no test or gnu-diff input can produce. Pipes, FIFOs and regular
  files keep GNU's `cannot skip past end of combined input` error (measured:
  `od -j5 <fifo>`).

- `--width=N` for any N ≤ 0: GNU aborts with a core dump (silent exit 134 —
  measured: `od -w0`, `od -w-1`, `od -w-9223372036854775808` all dump core). gvnix
  does not reproduce the crash: it rejects the value with the usual
  `invalid --width argument 'N'` (or `invalid -w argument 'N'` for the short option)
  wording and exit 1 (goldens `od-width-zero-rejected`, `od-width-negative`).
  Reason: 05 §G9 reads every exit in 129..=192 as a signal death, and its generated
  edge-huge cases feed `--width=-9223372036854775808` to every applet, while
  docs/05 §G9 names "rejecting the value" as an acceptable response. A core dump is
  not behaviour to reproduce; `-w0` gets the same treatment (review round 1, item 6).
  gnu-diff tests neither zero nor a negative width.

- A missing file between two existing files: GNU's block refill after the failed
  open re-renders stale buffer content and truncates the rest (measured, review round 1:
  `od f1 MNOP f2` with f1 = 40 `A` bytes and f2 = 32 `B` bytes prints 64 bytes — all
  40 of f1, then 16 more `A` bytes, then only the first 8 of f2 — ending `0000100`,
  exit 1, with the missing-file message). gvnix processes operands in order and keeps
  all of them (72 bytes — 40 `A` then 32 `B` — ending `0000110`, same message, same
  exit 1). The GNU output depends on its internal buffer refilling across operands;
  reproducing the stale bytes would mean reproducing that buffering accident.

- `-j BYTES` on a regular file: GNU `lseek`s past the skipped range; gvnix reads and
  discards the first `BYTES` bytes (the stage's `Input` exposes no public forward
  seek). The dump is byte-identical; only wall time differs, and only for big skips
  on big files (measured, review round 1: `-j 3221225472` on a 4 GiB file: 1.1 s vs
  GNU's 0.00 s). gnu-diff and the benches use skips far below the buffer size.

- Widths and `-S` sizes near the machine's memory limit: GNU `calloc`s its pair of
  block buffers up front (demand-paged, so it "succeeds" until the address space runs
  out) and prints `od: memory exhausted` when even that fails (measured, review round
  1: `-w2147483648 -tx1` under `ulimit -v 4194304`: GNU exit 1 `memory exhausted`).
  gvnix probes by reserving the width once and dropping it, then buffers only what the
  input fills, so its reject point tracks real available memory instead of GNU's
  up-front `calloc`: near the limit the two can disagree on which sizes fit (a
  `-w` GNU rejects under pressure may dump on gvnix, whose memory follows the input).
  Sizes no machine can hold are refused by both (review round 1, items 2 and 3: huge
  `-w` and `-S` values now fail with `od: memory exhausted` before any allocation,
  instead of panicking or silently succeeding). GNU itself wraps at exactly 2^31
  (`-w2147483648 -tx1` on 64 bytes prints 2^31+16 padded bytes, exit 0, measured);
  gvnix treats that value as unholdable.

## Deliberate deviations (approved by Claude)

None.

## Open questions for review

- The 79 upstream test functions are fully accounted: 75 ported, 4 excluded with
  reasons in `UPSTREAM.md` (one ERANGE diagnostic GNU does not have, three
  `feat_diagnostics` caret snippets the plain-message reference does not print).
  Nothing else is outstanding.
