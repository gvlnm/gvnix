# `nproc` notes

## Known differences from GNU

None for in-scope behaviour. Every case in the text suite (33), the errors suite (37), the
structured suite (17), the pipeline suite (12), the edge suite (78) and the GNU differential
matrix (378 argument-and-environment cases, 6 environments) matches the pinned GNU
coreutils 9.4 in the reference container — the number itself under every combination of
`OMP_NUM_THREADS`, `OMP_THREAD_LIMIT`, `--all` and `--ignore=N` that does not depend on the
host's CPU count; the exact bytes of every usage error, including glibc's `invalid option --
'a'`, the `‘…’` quoting of `invalid number:` and `extra operand ‘…’`, `unrecognized option`,
the "Try `nproc --help' for more information." line and exit 1; the saturation of a too-large
`OMP_NUM_THREADS` to `18446744073709551615`; and the `ERANGE` wording of a too-large
`--ignore=`. What the suites cannot compare with GNU on a shared runner — the bare count, and
anything whose answer is "however many CPUs the machine has" — is pinned with
`GVNIX_TEST_CPUS="4 8"` and tagged `[hook]` instead (18 of the 33 text cases). See "What the
differential can and cannot compare".

## Deliberate deviations (approved by Claude)

- `nproc --help` and `nproc --version` print gvnix's text, not GNU's bytes: `help_text()`
  renders `command()` (GNU's two-line summary, its `Usage:`, its option rows in GNU's order,
  no `Arguments:` section because the operand is hidden, exactly as GNU's help has none), and
  `version_text()` is a `nproc (gvnix 0.1.0)` banner in the `echo`/`dirname` shape. G11 asks
  for the in-scope options to be listed, not GNU's wording, so the two rows whose *bytes* are
  the help/version text are kept out of the G5 matrix; their **recognition** is GNU's exactly.
  Measured and pinned: `--help`/`--version` are handled inside the option loop and end option
  processing there, so `nproc --help --definitely-invalid` and `nproc x --help` print the help
  and exit 0 while `nproc --definitely-invalid --help` is an error (`errors.yaml:
  nproc-help-*`, `nproc-version-*`; the help case's `stdout:` is dropped for the reason above).
- GNU 9.4's `nproc` recognises **no short option at all** — measured: `-a`, `-h` and `-V` are
  each `invalid option -- '…'`, exit 1 — so `--all`, `--help` and `--version` are long-only and
  only `--ignore` takes a value. That is implemented and recorded (`errors.yaml:
  nproc-err-no-short-all`, `-help`, `-version`; the `gnu-diff.yaml` rows `["-h"]`, `["-V"]`,
  `["-a", "1"]`), and it is what the spec card's `-a` in §2 cannot mean; see "Open questions
  for review".
- `--ignore=`'s value is validated by the applet, not by clap, because GNU's word for a bad
  one is `invalid number: ‘…’` with exit 1 (clap's would be `error: invalid value '…' for
  '--ignore <N>'` with exit 2). The grammar is GNU's `xstrtoumax`: C whitespace, one optional
  `+`, digits only, and `ERANGE` — with a message carrying `strerror`'s text — reports an
  overflowing value as an error rather than saturating it. Upstream saturates it, and its own
  test asserts the saturated behaviour; the port in `tests/uutils.rs` asserts GNU's
  (`UPSTREAM.md`, "Adapted upstream tests").
- `nproc` is not a `VERBATIM_ARGS` applet, so the gvnix options (04 §8) are recognised anywhere
  in its arguments: `nproc --emit jsonl`, `nproc --ignore=1 --sql …`. A consequence, shared
  with every non-verbatim applet and harmless here because `nproc` takes no operands: an
  argument that happens to spell a reserved option belongs to the core, not to `nproc`'s own
  "extra operand" check — `nproc --sql` asks the core for a query, while `nproc -- --sql` and
  `nproc x` are `extra operand ‘--sql’` / `extra operand ‘x’` (measured, `errors.yaml`).
- Inside a gvnix pipeline a downstream stage that stops reading is not an error: `nproc` stops
  and succeeds (02 §8, `pipeline.yaml: nproc-early-close`). Standalone, a stdout whose reader
  went away gives 141, as SIGPIPE does for GNU `nproc`.
- Windows: the applet compiles for the Windows targets (G1, `x86_64-pc-windows-msvc` and
  `-gnu` in the gate run), and nothing in `src/` is platform-specific — the counts come from
  `RunCtx::cpus()`, whose `#[cfg]` code is the core's. No Windows behaviour is claimed or
  tested; there is no Windows runner (spec card §12, future track F7).

## What the differential can and cannot compare

GNU 9.4 has no hook: `GVNIX_TEST_CPUS` is gvnix-only, so a GNU run in the reference container
answers with the container's 32 CPUs. Two consequences, both handled the way `df` (api-0.109)
and `id` handle theirs:

- the machine-dependent cases are hand-written against the pinned `(4, 8)` pair and tagged
  `[hook]`, not recorded; `skip_gnu` is not available for them, because the runner rejects it
  in the `text` suite of an applet that has a GNU tool, and that is correct — the cases *are*
  in scope, they just have a different number to compare against;
- the G5 matrix pins the number from the *other* side, with environments GNU does read:
  `OMP_NUM_THREADS` and `OMP_THREAD_LIMIT`. Five of the six environment sets in
  `tests/gnu-diff.yaml` force a count that has nothing to do with the host's, so both sides
  print, say, `2` and the row is comparable; the sixth, `{OMP_THREAD_LIMIT: 1}`, clamps any
  machine to 1, which is what lets `--all`-free default runs appear in the matrix at all.
  There is no bare environment in the matrix: with one, every default row would print the
  host's count on the GNU side and 4 on ours, and the row would measure the runner.

The two counts the hook separates — available (4) and configured (8) — are equal on most
machines, which is why `--all` needs the hook to be tested at all: `nproc` vs `nproc --all`
is `4` vs `8` here and identical on a machine with no affinity mask.

## Timing (spec card §10: G10 applies, one benchmark row)

`cargo xtask gate nproc --only G10` on this branch's tip, in the reference container, pinned
release build, CPU slot `21-25`:

| Row | Wall | GNU | Ratio | Threshold | Peak RSS | GNU | Limit |
|---|---|---|---|---|---|---|---|
| `nproc-1` (no arguments) | 1.60 ms | 1.53 ms | ×0.83 net of gvnix's 0.317 ms start-up (raw ×1.04) | ×1.5 | 5632 KiB | 1792 KiB | 11776 KiB |

`bench nproc: within thresholds`, G10 PASS. The row is the whole of `nproc`'s work — one
number to stdout — so the wall time is process startup on both sides; the ratio CI reports
for it is startup noise and moves by ±15% between runs, and the deep stage's numbers are the
record (this one is here for information, as spec card §10 asks).

## Open questions for review

1. **Spec card §2 lists "`-a`, `--all`" as in-scope flags; GNU 9.4's `nproc` has no `-a`.**
   Evidence: `cargo xtask gnu-run nproc -- -a` →
   `nproc: invalid option -- 'a'` + `Try 'nproc --help' for more information.`, exit 1; and
   GNU's `nproc --help` lists `--all` with no short form. Upstream 0.12.0 agrees with GNU
   here (`uu_app()` declares `Arg::new(OPT_ALL).long("all")`, no `.short('a')`). The
   implementation follows GNU (`errors.yaml: nproc-err-no-short-all`,
   `nproc-err-no-short-help`, `nproc-err-no-short-version`; `gnu-diff.yaml` rows `-a`, `-h`,
   `-V`), so nothing is unimplemented — the card's `-a` looks like a typo for `--all`. Card
   text is the owner's, so it is reported here and in the job reply rather than edited.
2. **`GVNIX_TEST_CPUS` is the right hook, and it is the one the core already has** (api-0.107,
   `docs/04-linkage-contract.md`), so no new hook was needed. Worth confirming at review that
   pinning `(available, configured)` to two *different* numbers (4, 8) everywhere is the
   intent for `nproc`'s suite: it is what makes `--all` observable, and it is why 26 of the
   text cases carry a hand-written `[hook]` expectation instead of a recorded GNU byte string.
3. **`lineno` stays absent** at the applet's describe level (`gvnix help nproc --schema` prints
   it as "absent with these arguments"), per spec card §4. `--sql` still names it in the
   "unknown field" hint (`fields: line, lineno`), which is the core's shared `gvnix.text@1`
   wording, not the applet's; no action needed, but it is the one place the schema's absent
   field is visible to a user.
