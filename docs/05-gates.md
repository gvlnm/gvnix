# 05 — Applet Gates

An applet is **done** only when every applicable gate passes. Run them all with:

```bash
cargo xtask gate <name>            # all gates, in order; stops at the first failure
cargo xtask gate <name> --only G4  # one gate
```

The command writes its report to `target/gates/<name>.md`: build output, never committed. The maintainers' CI re-runs the gates on every push of `applet/<name>`, in two stages (below: fast on each push, deep once per job); only a **green** CI result of both stages for the branch's current tip counts.

Rules:
- Run the gates **in order**. Do not work on G6 while G4 fails.
- A gate that "mostly passes" has failed.
- Never weaken a test, delete a golden case, add an exclusion, or change a threshold to make a gate pass. If you believe a test is wrong, write the reason in `applets/<name>/NOTES.md` and leave it for Claude's review.
- Gates marked *(M3+)* or *(M4+)* apply once that milestone's core features exist. Before that, `xtask gate` reports them as `SKIP (core not ready)`, which is acceptable for M2.

## CI stages: fast and deep (owner, 2026-11-28)

Status: **design, approved; being built** (until it is, CI runs every gate on every push).

CI runs an applet's gates in two stages. Every gate still has to pass; the split decides
**when** a gate runs and who waits for it, never whether it runs.

| Stage | Gates | Runs | Who waits |
|---|---|---|---|
| **fast** | G0–G8, G11, G12 | on every push of `applet/<name>` | the worker (it waits for CI) |
| **deep** | G9 (fuzz + edge suite), G10 (benchmarks) | once per finished job: when the worker reports `done` | nobody: the worker takes its next job |

Why: fuzzing and benchmarks are most of a CI job's time (fuzz: 2 targets × 150 s on 4 CPUs),
and an applet's fuzz or benchmark failure can only break that applet. Run on every push,
they made every worker wait in one queue while the GPU sat idle (2026-11-28: 4 workers
waiting for CI, GPU 0 %). Run once per job, by one runner, they cost 4 cores at a time.

- **The flow.** The worker pushes and waits for **fast** only, fixes and pushes until fast is
  green, then reports `done`. The job becomes **verifying** in the job queue (the worker is free) and
  CI queues **deep** for the branch's tip. Deep green: the job is done (Claude reviews). Deep
  red: CI queues the job **again**, with the failing gate's summary and the fuzz artifacts
  (`results/<branch>/<sha>.artifacts/`) in the job's prompt, and Claude gets an event; the next
  free worker resumes the job's saved pi session. After 3 deep failures of one job it is
  **blocked** for Claude instead.
- **The deep runner** is one CI runner, one job at a time, in a `gate` slot of its host (the
  same pool as the fast runner and the agents' `--quick` gates). It starts a deep job only when
  no fast job is queued, so pushes keep priority (and G10 measures on a machine with one CI
  job fewer). A G10 red is red, as today: the rules for its thresholds do not change.
- **Fuzz passes stand as before** (G9 below): a deep run on unchanged fuzzed code does not fuzz
  again, so a tip that only adds `REVIEW.md` or docs reruns only the benchmarks.
- **Merge still needs every gate.** CI's check of `applet/<name>` is green only when **both**
  stages are green for the current tip; CLAUDE.md's merge rule is unchanged. `GATES.md` at
  merge is CI's table of both stages.
- **Core and main.** `claude/next` and `main` keep the full run (`cargo xtask ci-full`): a change
  to `crates/` can break every applet.
- **Locally**, agents keep `cargo xtask gate <name> --quick` (G0–G4). A worker sent back by
  deep reproduces the failure with `cargo xtask fuzz <name>` / `cargo xtask bench <name>` (they
  wait for a slot) and the artifacts named in the prompt.

---

## Summary

| Gate | Name | Command | Pass criterion |
|---|---|---|---|
| G0 | Spec ready | `xtask gate --only G0` | Spec card complete; scaffold present |
| G1 | Build | `cargo build -p applet-<n>` + `check` Windows/macOS | Zero errors, zero warnings |
| G2 | Lint & conventions | `cargo xtask lint-applet <n>`, clippy, fmt | Zero findings |
| G3 | Unit tests + coverage | `cargo test -p applet-<n>`, `xtask coverage <n>` | All pass; ≥ 85% line coverage |
| G4 | Golden (text mode) | `cargo xtask golden <n>` | All cases pass; required cases present |
| G5 | GNU & uutils compatibility | `cargo xtask gnu-diff <n>`, `cargo xtask uutils-tests <n>`; process applets also `cargo xtask procdiff <n>` (06 §4) | 100% of in-scope cases identical |
| G6 | Structured, SQL, routing *(M3+/M4+)* | `cargo xtask golden <n> --suite structured` | All pass |
| G7 | Pipeline & threading | `cargo xtask golden <n> --suite pipeline` | All pass; no hang (timeout 30 s per case) |
| G8 | Errors, exit codes, actions, auth | `cargo xtask golden <n> --suite errors` + the manifest check | All pass |
| G9 | Robustness & fuzz | `cargo xtask fuzz <n> --secs 600` + the edge suite | No crash, no hang, no panic |
| G10 | Performance & memory | `cargo xtask bench <n>` | Within the thresholds in the spec card |
| G11 | Docs | `cargo xtask gate --only G11` | Help text, schema docs, and actions docs generated; CHANGELOG entry |
| G12 | Review (Claude) | review of the pushed branch + `PR.md` | Claude's checklist approved, then merged by Claude |

---

## G0 — Spec ready

- `docs/applets/<name>.md` exists and has every section filled.
- `cargo xtask new-applet <name>` has been run, and `applets/<name>/` has the full layout ([CONTRIBUTING](../CONTRIBUTING.md#a-new-command)).
- `AppletMeta` matches the spec card (name, `gnu_ref`, `upstream`, kind, input, platforms, `bounded_memory`).

## G1 — Build

```bash
cargo build -p applet-<name>
cargo check -p applet-<name> --target x86_64-pc-windows-msvc
cargo check -p applet-<name> --target aarch64-apple-darwin
```

Zero errors and zero warnings on all three targets. Windows and macOS only need to **compile**.

## G2 — Lint and conventions

```bash
cargo xtask lint-applet <name>
cargo clippy -p applet-<name> --all-targets -- -D warnings
cargo fmt -p applet-<name> -- --check
```

`lint-applet` checks:
- the forbidden APIs of [04 §7](04-linkage-contract.md#7-forbidden-in-applet-code-enforced-by-cargo-xtask-lint-applet)
- that platform `#[cfg]` and `std::os::*` appear only in `src/platform/`
- that all five platform files exist and `platform/mod.rs` matches the template exactly
- that no option collides with a reserved prefix ([04 §8](04-linkage-contract.md#8-reserved-command-line-options-core-owned-removed-before-your-parser-runs))
- that every action name returned in tests is in `manifest()` and every manifest entry has a doc string
- that no dependency outside [04 §1](04-linkage-contract.md#1-dependencies-an-applet-may-use) is used (in particular no `uucore`/`uu_*` crates)
- that every file in `src/upstream/` has the MIT header and `// upstream: <path>@<commit>` markers, and that `UPSTREAM.md` exists

The gate also reads the built option table (`gvnix --gvnix-introspect <name>`) and fails on
any long option or alias that takes a reserved name the applet does not claim. The source
lint sees only `.long("…")` literals; this check also catches names built at run time, such
as `retry` 0.1.0's refused `--seed`, which first surfaced in `catalog-check` at merge
(2026-12-08).

## G3 — Unit tests and coverage

```bash
cargo test -p applet-<name>
cargo xtask coverage <name>        # fails below 85% line coverage of src/ (excluding platform/{unix,windows,unsupported}.rs)
```

Required unit tests (minimum):
1. `parse`: every flag in scope, combined short flags (`-nr`), long options with `=` and with a separate value, abbreviated long options, the `--` end of options, invalid values → `UsageError`.
2. `actions`: one test per action-changing flag listed in the spec card, plus the default action.
3. `describe`: the presence mask for each flag that activates fields; the `lowering` fragment for each flag that maps to a plan operation; behaviour with an upstream text schema vs an upstream structured schema (if the applet reads rows).
4. Core logic functions (e.g. number formatting, field splitting) tested directly.

## G4 — Golden tests (text mode)

```bash
cargo xtask golden <name>
```

- Every case listed under **Required golden cases** in the spec card must exist (matched by `id`) and pass.
- Expected outputs are generated by running the **pinned GNU tool** in the reference container, never written by hand. Use `cargo xtask golden <name> --record-from-gnu <case-id>` to record new cases. This command is allowed for Qwen, because it records from GNU and doesn't re-baseline against our own output.
- Each case checks stdout bytes, stderr (normalized: the program name prefix is replaced by `<prog>`), and the exit code.
- G4 (and G7) run every case twice: normally and with `GVNIX_TEST_FORCE_ROWS=1` (`[rows path]` ids), so an applet's text fast path (04 §9.1) must print exactly what its `TextFormatter` prints.

## G5 — GNU and uutils compatibility

```bash
cargo xtask gnu-diff <name>        # differential: same args+input to GNU and gvnix, compare
cargo xtask uutils-tests <name>    # tests ported from uutils tests/by-util/test_<name>.rs
```

- `gnu-diff` runs the spec card's **flag matrix**: every in-scope flag alone and the listed combinations, against the standard input corpus (`tests/corpus/`: empty, one line, no trailing newline, CRLF, long lines, UTF-8 multibyte, invalid UTF-8, NUL bytes, 1 MiB random text).
- **Rows in parallel.** In the reference container the rows run one per CPU of the slot (`xargs -P`); each has its own directory and output files. After them, one at a time in their order: rows with `during:` steps, and rows whose arguments may reach outside their directory (a `..`, an absolute path: `mv -v ..` moves `input` into the shared `/work`). A row that left no exit code fails the run (`the reference container did not run job …`): both sides empty would otherwise compare identical.
- **Row timeout.** Each row runs under `timeout(1)`, 30 s by default. A matrix whose rows are quick but a few are endless by design (`sleep inf`) sets `timeout_ms:` low and lists those rows under `endless:`. Then any other row that runs into the timeout fails (`ran into the row timeout … not compared`): two sides stopped by a timeout would otherwise look identical without having been compared. A row listed under `endless:` fails if GNU ends by itself.
- **Fixture files** (api-0.96). `files:` at the top of `gnu-diff.yaml` (the goldens' syntax, paths relative to `tests/`) is written into every case directory on both sides, so a row can name a file of its own (`shuf --random-source=rs.bin`). `input` is reserved for the corpus item.
- `uutils-tests` runs the ported uutils tests, and **fails if any upstream test function is neither ported (same name in `tests/uutils.rs`) nor listed in `UPSTREAM.md` → "Excluded upstream tests" with a reason**. Exclusions are allowed only for out-of-scope flags, locale-dependent cases, or proven upstream-vs-GNU differences; Claude approves the list in G12.
- Pass criterion: **100%** of in-scope cases identical (stdout, normalized stderr, and exit code).

## G6 — Structured mode, SQL, routing *(M3+ for SQL, M4+ for routing)*

```bash
cargo xtask golden <name> --suite structured
```

Required (the scaffold generates the skeleton cases):
1. `--emit jsonl` output matches the expected rows, and fields not in `present` are omitted.
2. `gvnix describe <name> <flags>` matches the spec card's schema for each field-activating flag.
3. `--sql "WHERE <field> …"` for at least two fields from the schema.
4. `--sql "SELECT a,b"` **and** `--select a,b` both trigger projection pushdown (the debug counter `gvnix.fields_computed` shows only the needed fields) if the applet declares `projection_pushdown`; `--select a AS x` renames correctly.
5. `--out_X='<cond>' --port X=file:…` puts matching rows in X and the rest on stdout; `--err_E='errno = "ENOENT"'` routes error records.
6. Reading structured input from an upstream applet, if `input` is `Rows` or `Either`.
7. Plan-time error for an unknown field.

## G7 — Pipeline and threading

```bash
cargo xtask golden <name> --suite pipeline
```

Required:
1. Runs as a middle stage: `gvnix run 'cat F | <name> … | cat'` ≡ GNU output.
2. Early close: `gvnix run 'seq 1 100000000 | <name> … | head -1'` finishes in under 2 s (the applet handles `Flow::Stop`).
3. Backpressure / bounded memory: 1 GiB streamed through the applet keeps peak RSS growth under 64 MiB (if `bounded_memory: true`).
4. `Eos` status propagates: a failing applet in the middle gives the right `pipefail` status.
5. Cancellation: SIGINT during a long run stops it within 1 s.
6. A panic inside the applet (in the test build, injected via `GVNIX_TEST_PANIC=<name>`) is reported as an error, and the other stages stop cleanly.
7. **Multi-input applets only** (`join`, `paste`, `comm`, and any applet whose `AppletMeta.inputs` has more than one port): a diamond graph (one source fanned out by routing to two branches that feed this applet's inputs) completes without deadlock and with peak RSS growth under 64 MiB on a 1 GiB source.

## G8 — Errors, exit codes, actions, auth

```bash
cargo xtask golden <name> --suite errors
```

Required:
1. Missing file, permission denied, is-a-directory (where relevant): message text and exit code identical to GNU; processing continues with the next operand where GNU continues.
2. Error records on `:err` have `applet`, `path`, `errno`, `message`.
3. Usage errors give exit code 2 (or GNU's exact code) and GNU's "Try '<prog> --help'" line.
4. Every row of the spec card's **Actions** table is tested: given args → expected actions (names, class, resources, attrs).
5. With the test policy `DenyAll` (`GVNIX_TEST_POLICY=deny`), the applet does nothing and exits with the auth-denied code (`126`), and no output file is created.
6. Runtime-discovered paths (if any) go through `authorize_path`; there's a test with a policy that denies one sub-path.

## G9 — Robustness and fuzz

```bash
cargo xtask fuzz <name> --secs 600
cargo xtask golden <name> --suite edge
```

- Fuzzing targets: argument vectors (mutating in-scope flags), and input bytes. Zero panics, zero hangs (5 s per input), zero sanitizer findings.
- `--secs 600` is a budget of CPU-seconds: 300 per target. Both targets run at the same time, each with `w` libFuzzer workers (`-fork=w`, `GVNIX_FUZZ_WORKERS`, default min(4, cores/2), counting the CPUs the process may use) for `300/w` s of wall time, and the corpus is kept between runs (`UBOX_FUZZ_CORPUS`, default `~/.cache/ubox-fuzz/<name>/<target>`). In a 5-CPU `gate` slot on the CI host G9 fuzzes for 150 s of wall time instead of 10 minutes, for the same fuzzing work.
- **A pass stands while the fuzzed code is unchanged.** A run without findings is recorded under a key: the hash of the applet's `Cargo.toml`, `build.rs`, `src/` and fuzz targets, the core `crates/`, the workspace `Cargo.toml` and `Cargo.lock`, `rust-toolchain.toml`, nightly's `rustc -vV`, the harness (`xtask/src/tools.rs`), the budget and the sanitizer (files by content, so uncommitted changes count). A later run with the same key does not fuzz again, and G9 says so: `no findings (code unchanged since the pass at <commit>, <time>, …)`. A push that changes only tests, goldens or docs keeps the pass; any change to the code or the core fuzzes afresh. CI (`UBOX_CI=1`) records its passes in `passed-ci/` and trusts only those; a local `cargo xtask fuzz` may stand on either. `GVNIX_FUZZ_FRESH=1` fuzzes anyway. A run with findings is never recorded. libFuzzer's output goes to `applets/<name>/fuzz/<target>.log`.
- The edge suite (auto-generated): empty input; a file with no trailing newline; a single 64 MiB line; invalid UTF-8; NUL bytes; filenames with spaces, newlines, leading `-`, and invalid UTF-8; `/dev/null` as input; a FIFO as input; a read-only output target.
- **Huge arguments** (`edge-huge …`, auto-generated): each value in a fixed list (`2147483647`, `18446744073709551615`, `1e999999999`, `1e-999999999`, `1-18446744073709551615`, `%2147483646d`, `%.2147483646f`, `%01000000000g`, …) is passed as an operand (`V`, `1 V`, `V 1`) and to every valued long option in the spec card's in-scope table (`--opt=V input`, `--opt=V 1`). stdout is cut at 1 MiB, as `| head -c` would; `GVNIX_TEST_MAX_SLEEP=10`; `GVNIX_TEST_MAX_FILES=4096` (api-0.97: the 4097th file created fails with `EDQUOT`, so endless output files end the same way). Each case must exit within 10 s without a panic, a hang, or a signal (141 after the cut is fine). For a `bounded_memory: true` applet, peak RSS may grow at most **64 MiB** over `gvnix --version`. Rejecting the value, clamping it or streaming the result are all fine; allocating in proportion to it is not (08 §2).
- Fuzzing runs with `-rss_limit_mb=1024 -malloc_limit_mb=256` (inputs are at most a few KiB, so either limit is an argument-driven blow-up) and with stdout capped at 1 MiB (`GVNIX_TEST_MAX_OUTPUT_BYTES`).

## G10 — Performance and memory

```bash
cargo xtask bench <name>
```

- hyperfine runs against GNU on the spec card's benchmark commands (text mode, standalone, not in a pipeline).
- The gvnix side is the release binary as it ships (docs/02: one static binary). On Linux x86_64 xtask builds it statically linked and not position-independent (`--target x86_64-unknown-linux-gnu`, `-C relocation-model=static -C target-feature=+crt-static`, api-0.20), so a sub-millisecond benchmark measures the applet and not the dynamic loader.
- Default thresholds, unless the spec card overrides them: **wall time ≤ 1.5× GNU**, **peak RSS ≤ 2× GNU + 8 MiB**. A row whose stages are separate processes (`gvnix_stages`) adds them up and gets 8 MiB per gvnix process (owner, 2026-12-23): each reports the same shared pages of the program file.
- **Start-up** (owner, 2026-12-01): G10 compares the work, as a JVM benchmark is read after warm-up. The same hyperfine run times `gvnix --gvnix-startup-only <the benchmark's command line>` (planned, clap-parsed, authorized and wired, then stopped before the applet's `run`) and `true`; their difference, when positive, comes off gvnix's mean before the ratio. GNU's time is taken whole. The gate line shows the ratio it gated and the raw one. hyperfine runs each command at least 10 times and for at least 3 s (`--min-runs 10`). gvnix's start-up itself (clap's first parse, cold page faults; about 0.25 ms in the reference container) is an open issue, docs/LIMITATIONS.md.
- **`wall_recorded_only: true`** (owner, 2026-12-01) in a `benches/bench.yaml` row: the wall ratio is measured and written in the gate line but does not gate; RSS still does. Only where the spec card says the reference does less work and the owner agreed: `updatedb` (plocate stores names; gvnix stats every path for its snapshot fields and diffs). Its numbers are the baseline of 01 §5 F20.
- **`max_wall_ms: <ms>`** (owner, 2026-12-03) in a `benches/bench.yaml` row: an absolute wall budget, for a card that sets a fixed time rather than a ratio to a reference that can run the same input (`locate` card §10: `locate PATTERN` over a 200k-path database in ≤ 1 s; plocate cannot read gvnix's snapshot database, and the owner waived the relative check for 0.1.0). No GNU baseline runs: the row gates on gvnix's wall alone, and RSS is recorded, not gated. The input is a corpus item like any other — `locate-200k` is the release `gvnix updatedb` over `tree-200k`, built once per corpus build.
- The pipeline benchmark (`gvnix run` with 3+ stages vs a bash pipeline) is recorded but only gates at M8.

## G11 — Docs

- `gvnix <name> --help` matches GNU's option list for the in-scope flags (wording can differ, but every in-scope option must be listed). The one waiver (owner 2026-12-08, option A): when GNU's `--help` is not an option for that name (`test`: `test --help` is a true, silent expression; the help belongs to `[`), the card's §2 says, in these words, "G11's help-listing check is waived for `NAME`". Only this check is waived; the gate's detail says so, and the rest of G11 applies.
- `gvnix help <name> --schema [ARGS…]` and `gvnix help <name> --actions` are generated with no empty doc strings. `--schema` takes the applet's own arguments (fields they leave out are marked); with none, an applet that needs operands is described with the first of `x`, `1`, `-f 1`, `a b` it accepts, and the output says which.
- One version: `AppletMeta.version` (what `gvnix --gvnix-introspect` reports), `[package] version` in `applets/<name>/Cargo.toml`, and the **top** `## ` entry of `applets/<name>/CHANGELOG.md` are the same number. Write `version: env!("CARGO_PKG_VERSION")` in `src/lib.rs` so `Cargo.toml` is the one place the version lives.
- `applets/<name>/NOTES.md` lists known differences from GNU (must be empty for in-scope flags) and deliberate deviations approved by Claude.
- `applets/<name>/USAGE.md` exists and links the shared `applets/USAGE.md` (owner, 2026-11-14): the user's page, modelled on `applets/ls/USAGE.md`, with every in-scope option, the fields, the gvnix features on them, and what is planned. Its examples are run, not invented (reviewed in G12). `NAME --examples` prints them (api-0.140, 04 §8), so write each as a command running gvnix in a ```` ```sh ```` block under a `##` heading (the group), with ` # what it does` after it, and outputs as `# ` lines; G11 fails a page with fewer than 3.

## G12 — Review (Claude)

Claude checks the code, the tests and the page against the spec card and either approves or lists required changes. After any change, re-run **all** gates.

**G12 approves the current round** (owner, 2026-11-23). The gate passes only when the last
`Status:` line of `REVIEW.md` starts with `approved` **and** the reviewed agent (the author in
`tools/agents/qwen.env`) has not committed to `applets/<name>/` since the commit that last
touched `REVIEW.md`. When the agent runs the gate, its uncommitted changes count as well. So
an approval of round N does not carry over to round N+1: each round gets its own `REVIEW.md`
section with its own `Status: approved`. Claude's and the owner's commits after a review
(core sweeps, merges, `GATES.md` at merge) do not reopen it.

With two repositories (docs/14; `GVNIX_DEV_DIR` set) the review is
`records/<name>/REVIEW.md` in the private one, and its last round must also hold
`Reviewed-tree: <id>`, the output of `git rev-parse HEAD:applets/<name>`. Any change to the
applet after that needs a new round, whoever made it. Without that directory and without a
`REVIEW.md` the gate is PENDING ("not run here"), which does not fail the run.
