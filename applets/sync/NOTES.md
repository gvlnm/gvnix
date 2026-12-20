# `sync` notes

Reference: GNU coreutils 9.4 in the reference image (`gvnix-gnu-ref`), measured with
`cargo xtask gnu-run sync -- …` and recorded with
`cargo xtask golden sync --suite <suite> --record-from-gnu all`. Everything not cited is
measured, not assumed.

## Known differences from GNU

None for the in-scope options (`FILE…`, `-d/--data`, `-f/--file-system`, `--help`,
`--version`).

Everything else matches:

- `cargo xtask gnu-diff sync`: 58 cases, 58 identical, 0 different — every row of
  `tests/gnu-diff.yaml` (stdout, normalized stderr, exit code), including the `die()`s
  below, the usage paths (`-x`, `-h`, `-V`, `--definitely-invalid`, the abbreviations
  `--d`/`--f`), the quoting rows (`na me`, `we'ird`, `nl\nname`) and the option-after-
  operand rows.
- `cargo xtask golden sync`: every recorded expectation from the reference; the `skip_gnu`
  cases (structured, the memory/cancel/panic pipeline rows) are written from the spec card
  and checked by the gates.
- `cargo xtask uutils-tests sync`: 17 upstream tests, 17 ported, 0 excluded, 0 unaccounted.

## Deliberate deviations

1. **`--help` / `--version` print gvnix's text.** The option list is clap's rendering of
   GNU's option table (measured from `--help`: `-d, --data  sync only file data, no
   unneeded metadata`, `-f, --file-system  sync the file systems that contain the files`,
   `--help`, `--version`), in GNU's order and with GNU's `Usage: sync [OPTION] [FILE]...`
   (singular `[OPTION]`, measured) and about-line. The behaviour matches: `--help` exits 0
   and ends option processing; `--version` exits 0. GNU has no `-h` or `-V` (optstring
   `"df"`), and neither do we — measured, both are `invalid option` with exit 1. So
   `--help`/`--version` are not gnu-diff rows (the text would differ) and are pinned by
   the `src/args.rs` tests and the errors suite instead.
2. **The two `die()`s are emitted by the applet, not by clap.** `sync: --data needs at
   least one argument` and `sync: cannot specify both --data and --file-system` have no
   "Try 'sync --help'" line, so they are `UsageError::fatal(msg, 1)` in `args::parse`
   (card §7 pitfalls 2–3), with the conflict checked before the operands — measured:
   `sync -d -f nosuch` gives the both-message, not the open error.
3. **`-` is a FILE operand, not the stage's input.** `sync` reads no port (card: Input =
   none), so `-` names a file called `-`: `sync -` reports
   `sync: error opening '-': No such file or directory` (measured), like any other FILE.
   The same is why `Action::files` carries every operand, `-` included (`src/actions.rs`).
4. **The golden `sync-fifo` row uses `/dev/null`.** Card §7 pitfall 5 is about a FIFO
   operand: the open does not wait for a writer (no hang) and the flush fails with EINVAL.
   The golden harness's fixtures cannot hold a FIFO (`xtask/src/golden.rs::materialize`
   makes files, directories, symlinks, hardlinks and trees only), so the row pins the same
   observable shape with `/dev/null`, which `open_for_sync` opens exactly the way it opens
   a FIFO — read-only, non-blocking — and whose flush fails with the same
   `error syncing '/dev/null': Invalid argument` (measured in the reference). The real
   FIFOs are pinned where a test can make one: the ported upstream test
   `test_sync_data_fifo_fails_immediately` (`tests/uutils.rs`, `AtPath::mkfifo`, 2 s
   timeout — no hang, `error syncing '<fifo>': Invalid argument`), the generated
   `edge-operand-fifo` row (G9), and `src/run.rs`'s in-process FIFO test.
5. **The read-only-open error wins when both opens fail** (card §7 pitfall 6): a directory
   at mode `000` reports the read-only open's `Permission denied`, not the write-only
   retry's — which is what `AuthFs::open_for_sync` (api-0.123) already does; the applet
   just reports the error it gets.

## Platform notes (card §6)

- **macOS**: no `syncfs(2)`, so `-f` falls back to `sync(2)` — every file system — inside
  the core (`crates/gvnix-sys/src/unix.rs`: `libc::syncfs` on linux/android, else
  `sync_all_filesystems()`). The interface and the exit codes are the same; `-f f` flushes
  more than GNU-on-Linux would, which is what the core's contract (04 §6) says.
- **Windows**: a FILE is flushed (`SyncHandle::sync_all` — buffers and media; the file is
  opened read-only, `crates/gvnix-sys/src/unsupported.rs:212` — there is no `O_NONBLOCK`
  dance or write-only retry there, only on UNIX); with no FILE there is nothing to do and
  the run exits 0 (`fs::sync_all_filesystems` is a no-op on unsupported platforms).
  `src/platform/*.rs` are the scaffold's empty ones — the core does the per-platform work.

## Timing (card §10, informational — G10 waived)

Card §10 waives G10: the time is the storage's, not the applet's. The harness still
requires at least one row in `benches/bench.yaml`, so that file carries one
absolute-budget row (`max_wall_ms: 5000` over `sync {corpus:one-line}` — no GNU
baseline, wall alone gates, RSS recorded): a hang or pathologically slow open/flush
fails it, host speed cannot. The recorded timing:
host (Ubuntu 22.04, kernel 5.15), 1000 small files (64–72 bytes) as operands, three runs
each, `sync` of 1000 files given as operands:
host (Ubuntu 22.04, kernel 5.15), 1000 small files (64–72 bytes) as operands, three runs
each, `sync` of 1000 files given as operands:

```
gnu  0.03 s     gvnix 0.03 s        (GNU coreutils 8.32, host)
gnu  0.03 s     gvnix 0.03 s
gnu  0.02 s     gvnix 0.04 s
```

(`gvnix` is the debug-linked binary `target/debug/gvnix-dev`; the flush itself is the cost,
so the profile barely matters here.)

## Open questions for review

1. **The no-FILE golden rows carry `timeout_ms: 120000`.** `sync(2)` flushes every file
   system on the machine, dirty data included: one run of `sync` (empty host) measured
   28.1 s, close to the 30 s default, so `sync-all`, `sync-file-system-no-file` and the
   structured/pipeline rows that run `sync(2)` get an explicit generous timeout. If the
   review wants the default back, it is one line per row.
2. **`/dev/null` for `sync-fifo`** (deviation 4 above): if the review wants a real FIFO in
   the golden errors suite, the harness needs a FIFO fixture form first — deliberately not
   invented in this applet (the constraint files under `applets/sync/` only).