# `shred` notes

## Known differences from GNU

Measured with `cargo xtask gnu-run shred -- …` (GNU coreutils 9.4 in the pinned reference
image) and `cargo xtask gnu-diff shred` (488 cases identical at this tip). The differences
below are all consequences of the sandbox's file API (`crates/gvnix-applet-api`): no
`lseek` on a write handle, no `renameat2`, no directory `fsync`, a sequential stdout port.
None is observable in the golden or gnu-diff sets; each is listed with what a future API
would restore.

* **A `-` (stdout) operand on a regular file is refused unless it is a single pass.** The
  output port is sequential: it cannot be rewound or truncated, so a schedule of more than
  one pass would append instead of overwrite (measured: `shred -n 3 -x - 1<>f` left 48
  bytes where GNU's leaves 16; `-z` left 64, 48 of them non-zero) and exit 0 — success for
  a result GNU never produces. gvnix therefore refuses a `-` whose target is a regular file
  and whose schedule has more than one pass (`-n`'s iterations plus `-z`'s zero fill) or
  `-u`, with `shred: -: cannot overwrite standard output in place`, exit 1, nothing
  written. One pass (`-n 1` without `-z`/`-u`) stays as it is: it writes from the current
  offset, which `1<>` makes 0. A non-regular stdout (pipe, tty, FIFO, socket) is refused
  with GNU's own `invalid file type` before anything is written, which is the only case the
  tests and the matrix reach. The port also cannot be fsynced (`dosync` skips it; GNU
  syncs the stdout fd). A rewind-and-truncate output-port API would restore the refused
  shapes.
* **`--remove` renames through an existence check, not `RENAME_NOREPLACE`.** GNU's
  `wipename` renames with `renameat2(…, RENAME_NOREPLACE)` and retries via `incname` on
  `EEXIST`. `AuthFs::rename` overwrites, so the no-replace semantics are emulated with a
  `metadata` probe before each rename: a file created by another process in the window
  between probe and rename would be overwritten where GNU would have renamed on past it.
  The rename sequence itself (`0000`, `000`, … down to one character) and the messages are
  GNU's.
* **No directory `fsync` after each rename.** GNU opens the parent directory in
  `remove_wipesync` and `fsync`s it after every obfuscating rename (`shred.c:1048`); the
  API has no directory sync, so gvnix skips that (the renames and the unlink are
  unchanged). Only `--remove=wipesync` loses anything: the durability of the renames
  themselves, not of the data.
* **No `O_DIRECT` and no bad-sector `lseek` skip.** GNU's `direct_mode` /
  `try_without_directio` retry and its `EIO`-driven `lseek` past bad sectors have no
  counterpart here: a write error is reported (`shred: f: error writing at offset N`) and
  the pass ends. A regular-file `EIO` is vanishingly rare; a full device (`ENOSPC`) ends
  the pass the same way with the pass's own error text.
* **The file is opened once per pass, never seeked.** gvnix opens with `open_write` and
  writes from offset 0 each pass (the API has no positional I/O); GNU keeps one fd for
  the whole file and rewinds it. Same bytes, one `openat` more per pass.
* **Every re-open is checked against the file's identity.** Because of the per-pass
  re-open above, gvnix could not be sure the name still stood at the file it opened: a
  name replaced during the run would have got the remaining passes (measured in review
  round 1: with `t` and `victim` at 100 MiB each, `mv victim t` 0.4 s into `shred -n 6 t`,
  GNU's victim kept all 104857600 bytes while gvnix shredded 410420 of them). `wipefile`
  therefore remembers the first handle's identity (`WriteHandle::metadata()`'s dev and
  inode) and every re-open compares it — in `dopass` and in the `-u` truncate, before a
  byte is written. A mismatch stops that operand with
  `shred: NAME: file changed during the run` (gvnix-only wording: GNU's one fd never meets
  the case), status 1, no `-u` rename/unlink of whatever stands at the name now, and the
  next operand goes on. Pinned by `run.rs::smoke_swap_between_passes_stops_the_operand`.
  The re-open is also **preceded by a stat** (review round 2, finding 3): a name swapped
  for a FIFO would block the open itself — there is no `O_NONBLOCK` in the API — before
  the handle check could look at it (measured: `mv t t.old; mkfifo t` 0.4 s into
  `shred -n 6 t` hung gvnix past a 30 s `timeout`; GNU exits 0). So each re-open (and the
  `-u` truncate) stats the name first, following a symlink as the open does, and compares
  its identity: a mismatch stops the operand without opening, and the handle check after
  the open stays. What remains: a swap in the microseconds between the stat and the open
  can still block until a reader comes. That window closes only when the core gives
  `WriteHandle` a rewind and shred keeps one handle for the whole file, as GNU does (a
  core item, not an applet one).
* **`-v` progress for `-` has no size.** GNU `lseek`s the stdout fd to size the
  percentage; the port cannot, so a `-` run reports no `<offset>/<size> <pct>%` tail.
* **A non-ASCII directory in `-u` verbose output** would print the obfuscated names
  lossily (`path_raw`); GNU prints the raw bytes. The obfuscated names themselves are
  pure NAMESET (ASCII), so only the directory part could differ.

## Deliberate deviations (approved by Claude)

* **`--version` is the core's text** (08 §2, api-0.137, owner option A): GNU 9.4's
  version in its shape, naming gvnix as the implementation; gvnix's own version is
  `--gvnix-version`. Pinned by `edge.yaml`'s `shred-version-text`.
* **The pass engine is GNU's, not upstream's**, and the random source is gnulib's
  `randint`/`randread` port: the two differ measurably in pass order and source
  consumption, and the spec card §1.1 says the reference wins. `UPSTREAM.md` carries the
  measurements and the citations.
* **A gvnix-only re-open error**: GNU opens the file once in `wipefile` and reuses the fd;
  gvnix opens per pass, so a re-open that fails after the first pass succeeded reports
  `failed to open for writing` where GNU would have kept writing. This only happens if
  the file disappears or changes permissions mid-run.
* **Non-regular file operands are refused with `invalid file type`** (GNU's own refusal
  wording, previously used only for a non-regular `-` target). The port has no
  `O_NONBLOCK`, so opening a FIFO would block forever, and a character or block device
  takes an endless blind write: GNU `shred /dev/null` measured still writing random
  passes 10 s in at 23 GiB and counting, and GNU `shred fifo` writes into the pipe with
  no reader to end it. gvnix probes the metadata before the open (a directory falls
  through to the open and keeps GNU's `EISDIR` text; a missing or dangling path likewise)
  and reports `shred: <operand>: invalid file type`, exit 1. The deep stage of 2026-12-08
  failed on exactly these shapes (`edge-operand-dev-null`, `edge-operand-fifo`); the
  regression cases are `edge.yaml`'s `shred-dev-null-is-invalid-file-type` and the
  generated `edge-operand-fifo` row.
* **`-n`/`--iterations` above 64 is refused** (`shred: -n N: gvnix runs at most 64
  passes`), exit 1, nothing written, before any operand is opened. GNU runs any count it
  parses — `-n 2147483647` is 2^31 fsync'd passes, which never finishes — and one
  invocation must end (05 §G9's huge-argument cases allow 10 s); G9 allows rejecting the
  value, clamping it or streaming the result, and for shred rejecting is the only safe
  one of the three: a clamp runs fewer passes than asked over the file's bytes and still
  reports success. 64 is a ceiling only, above every schedule a real workload names
  (Gutmann's 35 is the best-known published; GNU's examples and tests are ≤ 25), so
  `-n 35` runs all 35 passes, and nothing in CI runs more than 25 passes (the ported
  uutils suite's `-vn25` is the most). The earlier clamp also lost as a timing bet: a
  clamped 25-pass golden hung past its 10 s on the host at load average 22 (review round 2).
  Pinned by `edge.yaml`'s `shred-huge-iterations-refused`, `run.rs`'s
  `iterations_limit_check` and `smoke_huge_iterations_refused`.
* **`-s N` above the file's own size and above 256 MiB is refused** (`shred: NAME: -s N
  would grow the file past gvnix's limit of 268435456 bytes`), exit 1, no pass, no `-u`,
  the file unchanged, and the next operand goes on. Same rule as `-n`: rejecting is the
  safe one of G9's three, and a clamp leaves bytes of the file un-overwritten while the
  run reports success — with `-u`, removes the file (measured in review round 2:
  `shred -v -u -s 300M g` on a 300 MiB file clamped to 256 MiB, leaving 44 MiB of old
  bytes in free blocks). `-s N` at or below the file's `st_size` is the file's own bytes
  and is never limited, however large the file is; above the file's size, N grows the
  file (GNU writes N bytes) and the growth is allowed up to the limit — the limit sits at
  256 MiB, the size of the G10 bench file (`-s 268435456` on an empty file sits exactly
  at it and must pass). No pass-count reduction exists any more: no path may run fewer
  passes than asked over the file's bytes. Pinned by `edge.yaml`'s
  `shred-huge-size-refused*` and `shred-size-at-file-size`/`shred-size-growth-under-cap`,
  and by `run.rs`'s `size_rule_never_limits_the_files_own_bytes` and
  `smoke_huge_size_refused_file_untouched`.

## Findings from the port

* GNU's `incname` skips a byte outside `nameset` as-is (`if (pos)`, `shred.c:992-1003`);
  the first port used `.expect()` there. Fixed in job 269 (`continue` now, plus the unit
  test in `passes.rs::incname_orders`).
* GNU's `dopass` treats a downstream `EPIPE` on stdout as a zero write and lets the size
  logic decide (`Flow::Stop` → 0 in `dopass`), matching the measurement that GNU then
  finishes the pass count and exits 0.

## Open questions for review

None.