# 06 — Testing Strategy

## 1. Test layers

| Layer | Where | Who writes | Gate |
|---|---|---|---|
| Unit | `applets/<n>/src/**` `#[cfg(test)]`, `crates/*/src/**` | applet author / Claude | G3 |
| Golden (text) | `applets/<n>/tests/golden/text.yaml` | applet author (recorded from GNU) | G4 |
| GNU differential | generated from the spec card flag matrix | `xtask` | G5 |
| uutils ported | `applets/<n>/tests/uutils.rs` | applet author | G5 |
| Structured / SQL / routing | `applets/<n>/tests/golden/structured.yaml` | applet author | G6 |
| Pipeline / threading | `applets/<n>/tests/golden/pipeline.yaml` | applet author (the scaffold generates most of it) | G7 |
| Errors / actions / auth | `applets/<n>/tests/golden/errors.yaml` | applet author | G8 |
| Security: races, users, file systems | `applets/<n>/tests/security.yaml` | Claude | G8 |
| Edge + fuzz | `applets/<n>/fuzz/`, the generated edge suite | scaffold + applet author | G9 |
| Benchmarks | `applets/<n>/benches/bench.yaml` | applet author | G10 |
| Core integration | `tests/pipelines/`, `tests/golden/{routing,sql,ports,secrets}` | Claude | the milestone exit gates |
| Cross-platform | `cargo check --target` for Windows/macOS on the CI host (later: home Windows/Mac machines) | automatic | G1 |

---

## 2. Determinism (every test)

Each test runs with these settings:

| Setting | Value | Why |
|---|---|---|
| `LC_ALL` | `C.UTF-8` | GNU output depends on the locale |
| `TZ` | `UTC` | date and time output |
| `GVNIX_TEST_NOW` | `2026-01-01T00:00:00Z` (overridable per case) | `ctx.now()` returns this; GNU gets it via `faketime` in the reference container |
| `GVNIX_TEST_MAX_SLEEP` | unset (`xtask fuzz` sets `10`) | when set, `ctx.sleep` waits at most that many ms per call |
| `GVNIX_TEST_MAX_OUTPUT_BYTES` | unset (`xtask fuzz` sets `1048576`) | when set, `testing::run`'s stdout behaves like a pipe whose reader stopped after that many bytes: a larger write is taken in part, later writes fail with `BrokenPipe` (04 §9). Bounds `seq 3e12`-style outputs and single huge rows in fuzzing |
| `UBOX_TEST_MAX_DATA_MB` | `2048` (Linux; `0` = no cap) | every test, `cargo run` and `cargo bench` binary runs through `tools/ci/test-runner` (the runner in `.cargo/config.toml`; xtask's own test runs too): one process gets at most that much data (`RLIMIT_DATA`), so a runaway test fails its gate instead of taking the host's memory (owner, 2026-11-29: a planted sort mutant reached 68 GB in CI and the kernel killed the model server). Measured before the cap: the largest test process peaks at 1.03 GB (`applet_printf`), the next at 135 MB. CI as a whole is bounded by the service's `MemoryHigh=24G`/`MemoryMax=32G`. `UBOX_TEST_MEM_LOG=FILE` logs each run's peak RSS |
| `HOME` | a temp dir | no user config leaks in |
| `GVNIX_HOME` | a temp dir with a test `config.yml` (and test `ports/`, `creds/`, `filters/` when a case needs them) | known defaults; no real profiles or secrets leak in |
| `COLUMNS` | `80` | `ls` and others |
| Working directory | a fresh temp dir with the case's `files:` created | isolation |

---

## 3. GNU reference environment

- `tests/gnu-ref/Dockerfile` pins the distro and the GNU package versions. They're recorded in `tests/gnu-ref/VERSIONS.md`, and every spec card's `gnu_ref` must match.
- `cargo xtask gnu-diff` and `--record-from-gnu` run the GNU command **inside** this container, with the same files, environment, and stdin as the gvnix run.
- Normalization before comparing stderr: the program name prefix becomes `<prog>:`, and temp dir paths become `<tmp>`. Nothing else is normalized.

---

## 4. Golden test format (G4)

```yaml
# applets/head/tests/golden/text.yaml
applet: head
suite: text
cases:
  - id: head-n3-basic                 # unique, kebab-case; spec cards reference these ids
    args: ["-n", "3", "a.txt"]
    files:
      a.txt: "1\n2\n3\n4\n5\n"
    stdin: null                       # or a string, or {file: corpus/utf8.txt}, or {bytes_hex: "ff00"}
    env: {}                           # extra env
    expect:                           # RECORDED FROM GNU, never hand-written
      stdout: "1\n2\n3\n"
      stderr: ""
      code: 0
    tags: [flag:-n]

  - id: head-c-neg
    args: ["-c", "-2", "a.txt"]
    files: { a.txt: "abcdef" }
    expect: { stdout: "abcd", stderr: "", code: 0 }
```

Field rules:
- `stdout`/`stderr` may be `{hex: "..."}` for binary output, or `{file: path}` for large expected output stored next to the YAML.
- `expect.files: {out.txt: "..."}` checks files the command created.
- `skip_gnu: true` is only allowed in `structured.yaml`/`pipeline.yaml` (gvnix-only features). In those cases `expect` is written by hand and **must be reviewed by Claude**.
- Process applets (M5.5: `ps`, `pgrep`, `pkill`) read fixture trees (`GVNIX_TEST_PROC`), which procps cannot read, so their text and errors goldens are `skip_gnu` too. Their GNU comparison is live instead: `applets/<name>/tests/procdiff.yaml`, run by `cargo xtask procdiff` in the pinned container on the same processes (G5 requires 0 different). The exception holds only for an applet that has that file.
- `timeout_ms` defaults to 30000.
- `pty: true` (api-0.136, `stty`): stdin is a fresh pseudo-terminal, the kernel's default
  settings, 24 rows by 80 columns, and after the command the runner appends one line to
  stdout, `[pty] SETTINGS ROWS COLS` (SETTINGS as `stty -g` prints them): what the command
  left. Only with `skip_gnu` (the recording container has no terminal). The GNU comparison
  is `tests/procdiff.yaml` with `pty: true` per case: GNU and gvnix each run on their own
  fresh terminal in the pinned container (`script`), and the same `[pty]` line, read by GNU's
  `stty` on both sides, ends each case.
- `version: true` in `procdiff.yaml` and `netdiff.yaml` cases (api-0.137, 08 §2): the case
  prints a version, the core's text on our side and the reference's on theirs. Its exit status
  and stderr still compare, and stdout only as "a text was printed", so `kill -l -V` still
  checks which option wins. The text itself is G11's: `NAME --version` must print
  `gvnix_applet_api::version_text`. A `gnu-diff` matrix has no vector that prints a version
  (it differs from the reference's by design); `-V` where GNU's is an invalid option stays.
- **No case may touch a terminal it did not get** (api-0.136): the runner sets
  `GVNIX_TEST_TERM_ONLY` for every case (empty, or the case's own pty), and every in-process
  run of `gvnix_applet_api::testing` (fuzzing included) is fenced the same way without the
  variable, so `-F /dev/pts/0 raw` from a case or a fuzz input is refused instead of changing
  someone's terminal. Unit tests make their own with `testing::Pty` and pass `Pty::env()`.
- `during:` (api-0.38, for `tail -f`): file changes made while the command runs, in the case dir, each `{after_ms, <op>: FILE, …}` with one op: `append`/`write` (plus `data`, in the forms `stdin` takes), `truncate`, `rename` (plus `to`), `remove`. Host runs apply them from a thread; the reference container from a background subshell, so GNU sees the same changes.
- `tmp: tmpfs` (2026-11-22, xtask only): the gvnix side runs with `TMPDIR` set to a fresh, empty directory on tmpfs (`/dev/shm`, Linux), and the case fails if anything is left in it afterwards (`temporary files left in TMPDIR: …`). For a case that times a cancellation while temporary files are written: on disk, a host I/O stall can keep a process from exiting until the blocked I/O completes, which is the host's latency, not the applet's. The time bound itself is unchanged. Used by `sort-cancel-spilling`.
- `expect.timed_out: true`: the command is meant to run until `timeout_ms` stops it (a follow without `--pid`); what it wrote by then is compared, and the code is 124. Recording from GNU sets it when GNU had to be stopped. Keep such cases short (`timeout_ms: 1000`–`2000`) and leave at least 200 ms between a change and the timeout.

Runner details (`cargo xtask golden`, M0):
- `files:` values may be a string, `{hex: "…"}`, `{content: "…", mode: "0000"}`, `{dir: true}`, `{symlink: target}`, or `{hardlink: target}` (a hard link to an earlier entry; the target is relative to the case directory). `stdin:` may also be `{corpus: <item>}`, and `{corpus:<item>}` inside `args`/`pipeline` expands to a corpus path.
- `GVNIX_XTASK_BIN=PATH` runs the cases with that gvnix instead of building one; on an x86-64
  machine with qemu-user (binfmt), the arm64 image's musl build (`target/aarch64-unknown-linux-musl/release/gvnix`,
  `make image-multiarch`) runs every suite this way. It must be built from the same tree.
- `expect: null` means "not recorded yet" and fails. `--record-from-gnu <id>|all` rewrites only that case's `expect:` block, so comments and layout survive.
- A `pipeline` case without `expect` is compared live against the same pipeline run by `sh` with the GNU tools in the reference container.
- Each case needs certain core features (`run`, `describe`, `actions`, `auth`, `sql`, `select`, `emit`, `route`, …); cases the current core can't run are reported `SKIP (core not ready: needs …)`.

### 4.1 Structured cases (G6)

```yaml
suite: structured
cases:
  - id: ls-jsonl-basic
    args: ["-l", "--emit", "jsonl", "d"]
    files: { d/a: "x", d/bb: "yy" }
    skip_gnu: true
    expect:
      rows:                                     # compared field by field; order matters unless `unordered: true`
        - { name: "a",  size: 1, kind: "file" }
        - { name: "bb", size: 2, kind: "file" }
      absent: [btime, owner]                    # must NOT be present
      code: 0

  - id: ls-sql-filter
    args: ["-l", "d", "--sql", "WHERE size > 1"]
    files: { d/a: "x", d/bb: "yy" }
    skip_gnu: true
    expect: { stdout: "…text rendering of bb only…", code: 0 }

  - id: ls-route
    args: ["-l", "d", "--out_Big=size > 1", "--port", "Big=file:big.txt"]
    files: { d/a: "x", d/bb: "yy" }
    skip_gnu: true
    expect:
      files: { big.txt: "…bb line…" }
      stdout: "…a line…"
      code: 0

  - id: ls-select
    args: ["-l", "d", "--select", "name,size", "--emit", "jsonl"]
    files: { d/a: "x" }
    skip_gnu: true
    expect:
      rows: [ { name: "a", size: 1 } ]
      absent: [mode, owner, mtime]

  - id: ls-describe
    describe: ["-l"]                            # runs `gvnix describe ls -l`
    expect:
      present: [name, path, kind, size, mode, nlink, uid, gid, owner, group, mtime]
```

### 4.2 Pipeline cases (G7)

```yaml
suite: pipeline
cases:
  - id: head-middle-stage
    pipeline: "cat a.txt | head -n 2 | cat"     # run via `gvnix run`, compared to the bash+GNU equivalent
    files: { a.txt: "1\n2\n3\n" }
  - id: head-early-close
    pipeline: "seq 1 100000000 | head -n 1"
    expect: { stdout: "1\n", code: 0, max_ms: 2000 }
  - id: head-bounded-mem
    pipeline: "cat {corpus:1g-lines} | head -c 1 "
    expect: { max_rss_growth_mib: 64 }
```

A case with `max_rss_growth_mib` runs the **release** binary (the one that ships, built once
per run and reused by G10 and the release smoke), and its growth is measured from the
release `gvnix --version`. The corpus and the bound are the same as in the debug build; the
release build gets through 1 GiB 10-40 times faster (`sort-bounded-mem` 48 s → 12 s,
`sha256sum-bounded-mem-check` 38 s → under 2 s). Every other case runs the debug build.

### 4.3 Error, action, and auth cases (G8)

```yaml
suite: errors
cases:
  - id: head-missing-file
    args: ["nope.txt", "a.txt"]
    files: { a.txt: "1\n" }
    expect: { recorded_from_gnu: true }         # stdout/stderr/code filled by --record-from-gnu
  - id: head-actions-default
    actions: ["-n", "1", "a.txt"]               # runs `gvnix actions head -n 1 a.txt` → JSON
    expect:
      actions: [ { name: "head.read", class: "Read", resources: [ { path: "a.txt" } ] } ]
  - id: head-auth-denied
    args: ["a.txt"]
    env: { GVNIX_TEST_POLICY: "deny" }
    files: { a.txt: "1\n" }
    skip_gnu: true
    expect: { stdout: "", code: 126 }
```

### 4.4 Security cases (G8)

`applets/<n>/tests/security.yaml`, run by `cargo xtask security <n>`: what the command does when
another user, another file system or a path swapped under its hands is involved. They run in the
reference container under rootless Podman, with two temporary file systems (`$W`, the working
directory, and `$O`) and two more users, `alice` and `bob`. Nothing of the host is writable there.

```yaml
cases:
  - id: link-planted-at-the-destination
    about: a move to another file system writes through a link planted at the destination
    setup: echo secret >$O/victim; echo new >src      # bash, as root
    user: root                                        # who runs the command (default root)
    run: [mv, src, $O/dst]
    swap: rm -f $O/dst; ln -s $O/victim $O/dst        # what an attacker does
    check: grep -qx secret $O/victim                  # bash, as root: 0 when all is well
```

- Every case first runs with nobody interfering, on both sides: `check` must pass, and its output
  and the command's stdout, stderr and status must be GNU's (or `gnu_differs:` says why not).
  A file with `gnu_missing: why` is for a command the image does not have: only gvnix runs then.
- With `swap:` the command then runs once per system call that looks up a path in the test's
  directories. It is stopped right before that call, `swap` runs, and it goes on. A swap changes
  only what a later look-up finds, so this covers every moment at which it can matter, each time
  and not by luck, and the case names no system call. `$PHASE` is `race` in `check` then, and `$OUT`
  is the file with the command's stdout.
- With `restore:` each call is also raced with the swap undone right after it, so that only that
  look-up sees the planted path.
- `program: {owner: 'bob:bob', mode: '4755'}` runs a copy of the program with that owner and mode.
- `gnu_loses_too:` marks a race that GNU loses as well, and says what a fix needs. Both must be
  seen losing it, so the mark has to go once ours is fixed.
- A command that hangs after a swap fails the case. One that only its `timeout_ms` ends, like
  `tail -F`, says with `min_stops:` how many look-ups the race must have reached.
- `--case ID --show` prints every stop; `--gnu` runs the races on GNU's tool as well.
- `cargo xtask security --self-check` runs small scripts that have the bugs
  (`tests/security/self-check.yaml`): each must be caught.

---

## 5. Porting uutils tests (G5)

1. Run `cargo xtask upstream <name> --tests`. It lists every test function in the vendored `vendor/uutils-*/tests/by-util/test_<name>.rs` at the pinned commit.
2. Copy the tests for **in-scope flags** into `applets/<name>/tests/uutils.rs`. Use the `gvnix-test` crate's `UCommand`-compatible shim (`new_ucmd!()`, `.args()`, `.pipe_in()`, `.succeeds()`, `.stdout_is()`, …), so most tests port with only an import change.
3. **Port every test that touches an in-scope flag**, keeping its upstream function name. List every test you did **not** port under "Excluded upstream tests" in `UPSTREAM.md`, with a reason (out-of-scope flag, locale-dependent, upstream differs from GNU). `xtask uutils-tests` fails if a test is in neither place, and Claude reviews the list.
4. Never change an assertion's expected value. If our output differs and GNU agrees with upstream, our code is wrong.

uutils also has scripts to run the **GNU test suite** against its binaries (see the uutils repository's `util/` directory). Claude adapts those in M5 to run the GNU suite subset for our applets as an extra, non-gating report.

---

## 6. Input corpus (`tests/corpus/`)

`empty`, `one-line`, `no-trailing-nl`, `crlf`, `utf8-multibyte`, `invalid-utf8`, `nul-bytes`, `long-line-64mib` (generated), `random-1mib`, `numbers-1e6`, `numbers-fields-1e6` and `numbers-si-1e6` (generated: the same numbers as `N x 2048` and `NK`, for `numfmt`), `sorted-dups-1e6` (generated: about a million sorted lines in runs of 1-19 equal ones, for `uniq`), `jsonl-1e6` (generated: a million log-like records, for `from`), `csv-sample`, `jsonl-sample`, `tree/` (a directory tree with symlinks, a FIFO, unreadable entries, and names with spaces, newlines, leading `-`, and invalid UTF-8). `xtask` regenerates the large items, which aren't committed.

---

## 7. Core test suites (Claude)

| Suite | Content |
|---|---|
| `gvnix-sql` | 300+ expression tests; property tests comparing our evaluator with SQLite on random expressions over random rows (the shared subset: arithmetic, comparisons, `AND`/`OR`/`NOT`, `LIKE`, `IN`, `BETWEEN`, `NULL` logic) |
| `gvnix-route` | Property: every row lands in exactly one port in `First` mode; order is preserved within each port |
| `gvnix-ports` | 10⁷-frame stress, closed-reader, backpressure (bounded memory), URI parsing, `fd:` with real file descriptors |
| `gvnix-runner` | Tokenizer, redirections, `pipefail`, panic isolation, SIGINT, legacy fallback |
| `gvnix-secrets` | Profiles, precedence, 0600 refusal, inline refusal, **a canary secret never appears** in stdout, stderr, `gvnix explain` output, error messages, the audit log, or the schema/plan caches |
| `gvnix-cli` | Argument splitter, reserved-prefix collision, `--out` vs `--out_X`, `--select` parsing and ordering |
| `gvnix-ports` profiles | `@scheme/name` resolution order, overlays per profile, search path, `deny_unknown_fields`, 0600 refusal, masking in `ports show`/`explain`, profile vs ad-hoc URI → identical `PortSpec` |
| Envelopes | `SchemaAnnounce` sent once per (port, schema); `SchemaRef` resolution; seq ordering; schema change mid-stream |
| Graphs | Diamond detection inserts spill buffers; tee → two branches → join finishes with bounded RSS |
| Shell (M7) | The whole golden suite under three modes: brush threads, bash + handshake, bash with one GNU side |

---

## 8. Fuzzing (G9)

- `cargo-fuzz` targets per applet, generated by the scaffold: `fuzz_args` (structured mutation of in-scope flags plus random operands) and `fuzz_input` (random stdin bytes with a fixed arg set chosen from the spec card).
- Run with address sanitizer (nightly toolchain) in the nightly fuzz job on the CI host. Interactive Qwen runs may skip sanitizers.
- Crashing inputs are minimized and added to `tests/golden/edge.yaml` as regression cases.

---

## 9. Performance (G10)

```yaml
# applets/<n>/benches/bench.yaml
benches:
  - id: wc-l-1g
    args: ["-l", "{corpus:1g-lines}"]
    max_ratio_wall: 1.5        # vs GNU
    max_ratio_rss:  2.0
  - id: tee-stdin-100mib           # an applet whose input is the stage's (tee)
    args: ["out1", "out2"]
    stdin: "{corpus:random-1mib-x100}"   # fed to both commands (hyperfine --input)
  - id: chmod-R-10k                # a command that changes the corpus it names
    args: ["-R", "u+w", "{corpus:tree-10k}"]
    writable: true                 # a fresh copy before every run
  - id: grep-1                     # GNU grep stops at the first match on a /dev/null stdout
    args: ["ERROR", "{corpus:log-1gb}"]
    output_pipe: true              # hyperfine --output=pipe; the RSS run `| cat`
  - id: grep-3                     # a correct answer that is a non-zero exit
    args: ["-rn", "TODO", "{corpus:tree-10k}"]
    exit_code: 1                   # both sides checked to exit 1, then timed with -i
```

- `output_pipe: true` sends both commands' stdout to a pipe instead of /dev/null. GNU grep
  (and `grep -c`) sees a /dev/null stdout and stops at the first match, so a grep row on
  /dev/null times almost nothing on GNU's side. Use it for any row whose GNU tool checks
  where its output goes.
- `exit_code: N` (default 0) is for a row whose right answer is a non-zero exit (a search
  that selects nothing). Before timing, each side runs once and must exit with N, so a crash
  is never timed; hyperfine then runs with `-i`. If hyperfine fails, its own message is the
  "benchmark did not run" reason.

- `writable: true` is for commands that change the corpus they name (`chmod -R`, `rm -r`,
  `mv`, `touch`). Each `{corpus:…}` item becomes a writable copy under `/work`. The copy is
  restored before every timed run (hyperfine `--prepare`, not timed) and before each RSS run,
  so every run does the same work on the same tree. Without it the corpus is mounted
  read-only, and such a command fails with EROFS ("benchmark did not run").

- **Pipeline rows (api-0.72).** `gvnix_stages` / `gnu_stages` (lists of shell fragments, one
  per stage; a gvnix stage runs as `gvnix STAGE`) hold one gvnix command or pipeline against the
  GNU pipeline that does the same work, e.g. `find T --sql "SELECT path ORDER BY size"`
  against `find T -printf '%s %p\n' | sort -n`. Wall time is the whole pipeline's; **RSS is
  the sum of the stages' peaks**, each measured on its own (a pipeline holds every stage at
  once; `/usr/bin/time` on the pipeline would report only the largest). The thresholds are
  the same. The query-layer rows use the generated `tree-200k` (200 000 files with varied
  sizes and mtimes). A row that fails on a cost outside what it measures is kept in the
  file, commented `PENDING` with its numbers, never given a looser threshold.

- Run with hyperfine: 3 warm-up runs and 10 measured runs, on the CI host while no CI job or model inference is running (the runner's lock file and a check of GPU/CPU load ensure that).
- M8 also records pipeline benchmarks: the same 3–6 stage pipeline as bash+GNU, as `gvnix run`, and as Python (pandas/Polars) where relevant. Measure throughput and peak RSS.

---

## 10. CI matrix (all local)

| Job | Where | Trigger | What runs |
|---|---|---|---|
| applet gates | the CI host | push of `applet/<name>` | `ci/run.sh` → `cargo xtask gate <name>` (G0–G11) |
| full | the CI host | push of `main` | `cargo xtask ci-full`: fmt, clippy, `lint-applet` for all, `catalog-check`, `cargo deny`, unit, golden, gnu-diff (Docker), uutils, structured, pipeline, errors, edge |
| cross check | the CI host | push of `main` | `cargo check --target x86_64-pc-windows-gnu` and `aarch64-apple-darwin` |
| aarch64 | the CI host (cross + qemu-user) or a home ARM board, later | nightly | unit + golden |
| fuzz | the CI host (cron, nightly) | nightly | 10 min per applet on a rotating subset |
| bench | the CI host (cron, weekly, idle) | weekly | G10 for all applets; trend report in `~/ci/results/bench/` |
| win / mac | home machines, from ~M3 | timer, fetch from hub over SSH | `cargo check` + unit + golden; results copied back to the CI host |
