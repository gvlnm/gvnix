# `sysctl` notes

## Known differences from GNU

1. **Write operations not supported (0.1)**: The `-w`, `-p`, `-f`, `--system` flags and `VARIABLE=VALUE` syntax are rejected with `sysctl: setting parameters is not supported yet`, exit 1 (spec card §3). procps-ng 4.0.4 supports writing to `/proc/sys` (when permissions allow). Writing is planned for a future version as an Admin action.

2. **`-a` is not in the gnu-diff matrix**: spec card §7.4 behaviour is implemented and tested (golden `sysctl-all`, unit tests in `src/run.rs`, `tests/procdiff.yaml`, G10 bench), but a live `-a` byte-comparison against procps is not deterministic: (a) transient `/proc` entries (binfmt_misc registrations, interface hotplug) can appear between the two runs; (b) gvnix lists keys in sorted order, procps in readdir order — see the next item. (The earlier second cause — a `read(2)` with a buffer under 512 bytes on a multi-line `/proc/sys` file (`dev/cdrom/info`) returning EOF after the first chunk, which truncated gvnix's `RunCtx::proc_read` to `CD-ROM information, Id: cdrom.c` — was a core bug, not an applet one, and is fixed: `gvnix-sys` `read_file` now reserves a 64 KiB first buffer instead of `read_to_end`'s 32-byte probe, commit `dcdde608` (Claude). gvnix's live `dev.cdrom.info` now matches procps line for line; the golden fixtures read fixed trees and were always unaffected.)

3. **Listings are sorted, procps lists in readdir order**: `gvnix-sys`'s directory listing returns sorted names (and `RunCtx::proc_list` keeps that), so a directory operand (`sysctl fs/binfmt_misc`, `sysctl kernel`) and `-a` print keys in sorted order, while procps prints in the order `readdir(3)` returns them. On the measured host this is visible only under `fs/binfmt_misc` (its `readdir` order is `llvm-18-runtime.binfmt, python3.12, register, status` vs the sorted order); every other subtree already comes back from `readdir` in sorted order, and the name *sets* are identical (`sysctl -a` byte-compared, modulo the volatile values and this reordering). Matching readdir order would mean changing `gvnix-sys::list_dir`, which is shared by every applet — recorded here instead.

4. **Permission-denied keys under `-a` do not count towards the exit**: measured in 4.0.4 as non-root — `sysctl -a` prints `sysctl: permission denied on key '…'` on stderr and still exits 0; write-only keys (mode without read bits: `vm.drop_caches`, `vm.compact_memory`, `net.ipv4.route.flush`, binfmt_misc's `register`) are skipped silently even by name and never appear in a listing.

5. ~~**An unknown option prints the error, then usage on stdout, and exits 0**~~ —
   **fixed in 0.1.1 (job 365, release sweep 12a)**: the round-1 note here was right that
   the stage dispatcher could not express "usage on stdout, exit 0" for a parse error —
   `ParseFailure::Usage` renders its tail on stderr and its stdout is always empty on
   main — but the mechanism belongs in the core's rendering, not in an applet-side
   hand-rolled parser. The core knob `AppletImpl::USAGE_ON_STDOUT` (api-0.146) is the
   answer: an option-table error (unknown long/short, missing argument, ambiguous)
   prints its message on stderr and `usage_hint()`'s whole usage text on **stdout**,
   exit `USAGE_EXIT` (0 here), no Try line; every unique abbreviation resolves and the
   ambiguity possibilities list in procps' `long_options` order. procps' `pgrep`/`vmstat`
   errors go to stderr with exit 1 (their `usage()` writes there), so no applet
   precedent existed for sysctl's own `usage(EXIT_SUCCESS)`-to-stdout shape.
   Non-option errors keep the Try line on stderr and exit 1 (`no variables specified`,
   the `-N`/`-q` conflict, the write refusal), as procps does. Goldens: the errors
   suite's `sysctl-dep-refused`…`sysctl-Q-invalid`; gnu-diff covers all nine rows.

6. **`--dry-run` is procps' option and the core's reserved name; 0.1 claims it and
   ignores it on reads** (job 365 item 2): procps 4.0.4's `--dry-run` ("Print the key
   and values but do not write") acts only on writes — measured on a read it is an
   ordinary read (`sysctl --dry-run kernel.ostype` → `kernel.ostype = Linux`, exit 0),
   and a write form is out of scope here (item 1 refuses every write). gvnix's core
   otherwise reserves the exact name for the plan output; the applet claims it
   (`CLAIMED_OPTIONS`, §8 — the mktemp precedent) so `--dry-run`, `--dr` and every other
   abbreviation reach the applet and read normally, byte-identical to procps (goldens
   `sysctl-dr-read`, gnu-diff rows). Known difference: gvnix's plan mode is not reached
   on this applet's command line — `gvnix sysctl --dry-run …` prints the read, not the
   plan; `gvnix sysctl --explain` (or the `--gvnix` marker) still prints the plan.

6. **The row's `value` drops the file's final newline, and `-n` puts it back** (G12 round 3):
   `gvnix.sysctl@1`'s `value` is the file's bytes with ONE trailing `\n` removed — the
   bytes the text formatter splits into `key = line` lines — so `--emit jsonl`, `--sql`
   and `--select` see the value, not the file (`WHERE value = 'Linux'` matches). Two
   consequences: (a) a 0-byte file (`kernel.sched_energy_aware`) has no line, and its
   row would be `""` — indistinguishable from the `\n`-only file's (`kernel.hotplug`),
   whose text is `key = `; the text stays byte-right and the row gives: a plain or `-n`
   read emits **no row** for a 0-byte file (procps prints nothing for it, exit 0). From
   round 4 on, a `-N` row carries no value at all — `key` set, `value` null — because
   `-N` never opens the file (item 7), so it has nothing to compute: round 3's
   `{"key":…,"value":""}` for the 0-byte key is `{"key":…,"value":null}` now, like
   every `-N` row. A `\n`-only file carries `""` and prints `key = ` as measured.
   (b) `-n` appends the newline the row dropped, so a file that ended *without* one
   would gain one in `-n` text; every one of the 1224 readable files under this host's
   `/proc/sys` ends with `\n` (measured 2026-12-09), so it is not observable in practice.

7. **`-N` never opens a key; the stat decides** (G12 round 4 finding 1): procps'
   `ReadSetting` order is stat → no read bits: skip → pattern (`-r`) → under NameOnly
   print the name → open, so `sysctl -N kernel.cad_pid` (0600, root-only) prints
   `kernel.cad_pid`, exit 0, on every host. `run.rs` follows the order under `-N`:
   `stat_named` on the resolved path, the name from the stat, no open. Under
   `GVNIX_TEST_PROC` the core exposes no stat of the fixture tree, so a read stands in
   for the stat and its bytes are dropped — the fixture files are owned by the test user
   and the tree carries no permission model of its own, so the open's *result* is all
   the stat's answer is used for anyway. A file the test user cannot read (a golden
   fixture made 0600) would there take the error path where procps lists it; the live
   behavior is covered by `tests/procdiff.yaml`'s `names-unreadable*` cases and the unit
   tests in `src/run.rs`.

8. **`-b` is text-only and refuses the structured combinations** (G12 round 4 finding 2):
   `-b` prints the raw value bytes with every newline cut — not rows of `gvnix.sysctl@1`
   — so 04 §9's row rules cannot carry it. With `--emit` anything but text, `--sql`,
   `--select` or a routed output port, run() refuses before reading anything:
   `sysctl: -b prints raw values; it cannot be combined with --sql/--select/--emit`,
   exit 1 (`USAGE_EXIT`, the core's usage-error status). `GVNIX_TEST_FORCE_ROWS=1`
   (G4/G7's rows-path pass) keeps the bytes path: it is the test hook flipping
   `renders_text()`, not a structured consumer. The alternative — accepting `-b` and
   losing the bytes silently on the rows port — is what round 4 rejected.

## Deliberate deviations (approved by Claude)

None yet - pending review.

## Open questions for review

1. For version 0.2, should write support (`-w`, `VARIABLE=VALUE`) be added, and if so, should it require an Admin action class?
