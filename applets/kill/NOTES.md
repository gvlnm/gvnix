# `kill` notes

## Known differences from GNU

1. **The program name on stderr is always `kill`.** procps prints
   `program_invocation_name` verbatim (card §7.1), so a run invoked as
   `/usr/bin/kill -B 1` starts its line `/usr/bin/kill: invalid argument B`, while
   gvnix answers `kill: invalid argument B` under every argv[0]. The procdiff
   harness execs both sides as `kill` (`exec -a kill`, xtask/src/procdiff.rs), so
   the matrix cannot see this; the goldens record the bare name, which is what
   `gvnix kill` prints too.
2. **procps' signal-word grammar is owned by the applet, not the contract.**
   `signal_number()` (api-0.82, 04 §9) answers only the 31 table names and plain
   numbers in that table, so `crate::args` carries its own copy of procps'
   `local/signals.c:156-200,251-290` (aliases `CLD`/`IO`/`IOT`, `EXIT`/`NULL`,
   `RTMIN`, `RTMIN+n`, bare numbers up to `127 - SIGRTMIN`). Any future consumer
   that reaches for the core's `signal_number()` instead — `pgrep -G`, `skill` —
   diverges from GNU on every word the table does not hold: `kill -RTMIN 1`
   parses, `kill -BOGUS 1` does not, and the difference would be invisible until
   someone runs it. `CONTRACT_REQUEST.md` §1 asks the core to own the grammar.
3. **A real-time signal (32..=64) is not delivered to a live process.** The core
   pins with a pidfd and sends through `pidfd_send_signal`
   (`gvnix-sys/src/process.rs`, `send_pidfd`), whose signal type in rustix has no
   real-time variant: `Signal::from_named_raw(34..)` is `None` and the send
   answers `Invalid argument`. procps calls `kill(2)` and the signal lands.
   Measured: in the reference container `kill -64 1` is silent with rc 0;
   `/gvnix -64 1` prints `kill: (1): Invalid argument` with rc 1 — and by the same
   route `kill -RTMIN 1` and `kill -RTMIN+3 1` differ, which is why no RT number
   on a live pid is in the procdiff matrix (the same words on pid `3999999` are,
   where the kernel answers ESRCH before it looks at the number). A fixture run
   cannot see it either: `GVNIX_TEST_PROC` logs the number without sending it.
   `CONTRACT_REQUEST.md` §2 (typed signal errors) is where the bound belongs.
4. **Signal 0 on a pidfd answers from the pin, not the kernel.** `kill -0` on a
   live process checks sendability through the pinned fd (`exited()` poll), so a
   process that exists but may not be signalled answers sent where `kill(2)`
   would answer EPERM. The procdiff cases that run `-0` on pid 1 agree because
   the container's init is sendable from the same uid; outside the container the
   answer could differ. (pkill shares the path, docs/applets/pkill.md §5.)

## Deliberate deviations (approved by the card, §3 and §7.6)

- `-1`, a negative operand and any `case '?'` digit spelling that procps turns
  into `kill(-n, signo)` (`kill -94 1` is a send to group 9, kill.c:134-145) are
  refused before anything is looked at: the pilot never signals a group or every
  process. The goldens `kill-group`, `kill-group-zero`, `kill-group-negative`
  and `kill-group-cluster` record the refusals; the matrix stays clear of the
  form (a live group send would harm the container).
- `-q/--queue` is refused: `sigqueue(3)` carries a value and nothing in the
  core's signal path does.
- `kill` never signals its own process (card §7.6). procps has no such rule:
  `kill -TERM $$` kills a shell. The refusal line keeps procps' `(%ld)` shape.
- A pid operand must fit a `u32` and stay positive. procps casts its `long`
  straight to a `pid_t`, so the number sent is the low 32 bits: measured in the
  reference image, `kill -0 4294967296` is silent and rc 0 — the send went to
  pid 0, the caller's own process group — while ours answers `kill: failed to
  parse argument: '4294967296'` (the golden `kill-pid-out-of-range`, skip_gnu;
  `err-pid-huge` measures the 20-digit form, which `strtol_or_err` refuses on
  both sides).
- `--help` is gvnix's rendered help, not procps' usage block (card §2; the core
  owns `--help`, 04 §8, and G11 reads it). procps maps `--help` to `-h` and
  prints the usage block; `-h` itself is byte-identical on both sides and in the
  matrix (`usage-h`), `--help` is not in the matrix.

## Open questions for review

None.
