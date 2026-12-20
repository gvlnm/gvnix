# `pwdx` changelog

## 0.1.0 — unreleased

Initial implementation: procps-ng 4.0.4's `pwdx` (`src/pwdx.c`), the code the reference
container ships.

- **The loop is procps' loop, operand by operand.** Each operand goes through
  `check_pid_argument` (`args::check_pid`: glibc `strtol` base 10 after the `/proc/` prefix —
  white space and `+`/`-` are its, `0` is out, trailing junk is out, `ERANGE` is out), then the
  `cwd` link through `ctx.process(pid, Want { cwd: true, .. })` — never `std::fs` (card §1).
  A missing process prints `<operand>: No such process` and a cwd that cannot be read prints
  `<operand>: Permission denied`, each on stderr, and the loop goes on; a zombie (`stat` says
  `Z`) has no cwd at all and is `No such process`, as the reference's ENOENT-turned-ESRCH
  makes it. An invalid operand ends the run at the bad operand, with `pwdx: invalid process
  id: <operand>` — the operand's own bytes, not UTF-8-lossy — on stderr, after the lines of the
  good operands before it stay (measured). Exit 1 if any operand was not printed, 0 otherwise
  (`run.rs`; card §7).
- **The operand is echoed exactly as typed — and only the kernel's spelling resolves.**
  `/proc/77` prints `/proc/77: /srv/build`, the prefix kept, one line per occurrence, in
  argument order — not pid order, as the reference prints them and NOTES.md's known difference
  1 records against the card. But procfs resolves only the canonical decimal name, so
  `strtol`-valid operands under any other name (`077`, `+77`, ` 77`, `/proc/077`) are
  `No such process` even when the pid is there (measured, G12 round 1). The text formatter
  (`text.rs`) binds rows to operands by pid, so the operands the run did not find never take a
  row (`pwdx-fixture`, `pwdx-edge-dup`).
- **`-h`/`-V` exit inside the option loop, as procps' loop does**, and a cluster that sets
  both takes its first letter (`-Vh` prints the version, `-hV` the usage — getopt reads the
  cluster left to right). The usage and the version
  line are procps' bytes recorded from the reference (`args::USAGE_TEXT`,
  `args::VERSION_TEXT`), printed on stdout with status 0, and the operands after them are never
  read. The usage is also the usage-error hint in place of the "Try" line, which is what makes
  `pwdx -Q` byte-identical to the reference's `getopt_long` message (`errors.yaml`,
  `gnu-diff.yaml`).
- **The plan is rows of `gvnix.pwdx@1` — `{ pid, cwd }`, both always present** (card §4.1),
  opaque lowering, no pushdown; `-h`/`-V` are `OutputKind::Bytes` (`schema.rs`, `plan.rs`).
  `cwd` is `StrOrBytes`: a working directory that is not valid UTF-8 stays bytes in the row.
  One action, `pwdx.read`, class Read, no resources, whatever the operands are (`actions.rs`,
  golden `pwdx-actions-1`).
- **All nine upstream tests ported** (`tests/uutils.rs`), and the fixture tree
  (`tests/fixtures/proc`: pid 77 at `/srv/build`, pid 1 at `/`, pid 500 without a cwd link)
  carries the card's three pitfalls as goldens (`pwdx-fixture`, `pwdx-invalid`, `pwdx-denied`).
  The live comparison is `tests/procdiff.yaml` (16 cases, `0 different`) and
  `tests/gnu-diff.yaml` (19 cases, identical).