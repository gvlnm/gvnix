# `pwdx` notes

The reference is `pwdx.c` of procps-ng 4.0.4 — `check_pid_argument`, `usage` and `main`'s two
loops — which is what the reference container's `/usr/bin/pwdx` is (`procps=2:4.0.4-*`, which is
what `tests/gnu-ref/Dockerfile` pins). Every behavioural claim below was measured there
(`cargo xtask gnu-run pwdx -- ARGS`) or is pinned by a case of `tests/procdiff.yaml` /
`tests/gnu-diff.yaml`.

## Known differences from GNU

1. **Argument order, not pid order — and the card says "pid order".** docs/applets/pwdx.md §7's
   pitfall 1 says the lines come "in pid order". The reference prints in **argument order**: it
   reads one operand per loop pass, in the order the command line gave them
   (`for (i = optind; i < argc; i++)` in `main`). Measured twice: `pwdx 1 99999 77` answers
   `1: /work` and then `99999: No such process`, `77: No such process`, and reversing the
   operands reverses the lines. The reference wins; `tests/golden/text.yaml`'s
   `pwdx-fixture` (`77 1 99999` → `77`, `1`) and `tests/uutils.rs`'s
   `test_non_existing_and_existing_pid` pin it in both orders.

2. **Duplicates print twice.** The reference has no deduplication: `pwdx 1 1` prints `1: /work`
   twice (measured; golden `pwdx-edge-dup`). The card's §7 says nothing here, so there is nothing
   to reconcile — but the shape is worth pinning because it is what a naive "unique pids"
   implementation would get wrong.

3. **The operand is echoed exactly as typed, white space and all — and only the kernel's own
   spelling of the pid resolves.** `/proc/77` prints `/proc/77: /work`, the prefix kept, because
   the line prints the operand as `argv[i]` gave it, not the parsed number (measured). But
   procfs resolves only the canonical decimal name: `077`, `+77`, ` 77` and `/proc/077` are
   `strtol`-valid operands that name no link, so the reference answers
   `<operand>: No such process` for them even when the pid is alive (measured with a live pid,
   G12 round 1). `check_pid` still decides "invalid process id" with `strtol`'s rules; the
   canonical-spelling check is `run.rs`'s. Goldens `pwdx-fixture-as-typed`, `pwdx-edge-space`,
   `pwdx-edge-lead-zero`, gnu-diff `01`/`+1`/`/proc/01`; uutils parses instead of echoing, which
   `UPSTREAM.md` records.

4. **An operand past `u32::MAX` is `No such process`, not invalid.** `9223372036854775807`
   (`LONG_MAX`) parses as a pid on the reference and prints `<operand>: No such process`, because
   no process can have it (measured). gvnix's `RunCtx::process` takes a `u32` pid, so a larger
   one goes down the same `Ok(None)` path without touching the API — same bytes, same exit.

5. **`-h`/`-V` win over everything, including operands.** procps exits inside its option loop, so
   `pwdx invalid -h` prints the usage with status 0 and reads nothing (the core's option walk
   reproduces the loop, 04 §2; `args::Display`). The messages *after* an option error keep
   procps' shape because the usage text is recorded byte for byte from the reference:
   `pwdx: unrecognized option '…'`, blank line, usage, status 1 (recorded in
   `tests/golden/errors.yaml`, compared live by `tests/gnu-diff.yaml`).

6. **Nothing is lossy.** G12 round 1 removed the last lossy site: the `invalid process id`
   *message* is written as the operand's own bytes on stderr (`pwdx: invalid process id:
   \xff`, measured), not through `RunError::Other`'s text. The operand echoes on the
   `No such process`/`Permission denied` lines are `strtol`-validated and so ASCII; `cwd` is
   `Value::from_bytes`.

## Deliberate deviations (approved by Claude)

None.

## Open questions for review

1. **Card §7.1 says "in pid order"; the reference prints in argument order** (known difference
   1). The card text should be corrected to match the reference; the implementation follows the
   reference per card §1.1 and 08 §4.