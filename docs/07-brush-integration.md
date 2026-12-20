# 07 — Shell Integration (brush fork, plain bash)

**Owner:** Claude Code. **Milestone:** M7 (a spike may start earlier).

brush (`reubeno/brush`) is a bash-compatible shell written in Rust. Instead of patching GNU bash's C code, we fork brush (or, better, upstream a small hook) so that pipelines of native gvnix applets run as threads, while everything else still runs as normal processes.

> **Verify first.** brush's internal crate layout and APIs change over time. Step 1 below is a spike that reads the current brush source and records the actual hook points in an ADR before any code is written. The names here describe intent, not existing brush APIs.

---

## 1. Goals and non-goals

**Goals**
1. `a | b | c`, where every stage is a native gvnix applet, runs as one in-process thread pipeline through `gvnix-runner`.
2. Mixed pipelines work: contiguous native segments run as threads, and non-gvnix commands are spawned normally, with OS pipes bridged to ports.
3. bash semantics are preserved: `$?`, `PIPESTATUS`, `set -o pipefail`, `set -e`, redirections (`<`, `>`, `>>`, `2>`, `2>&1`, `N>`), here-docs, here-strings, process substitution, `&`, `wait`.
4. A toggle: `GVNIX_THREADS=0` gives classic fork/exec everywhere (the escape hatch and A/B comparison).

**Non-goals (pilot)**
- Stopping individual stages of a thread pipeline. Job control works per job instead, because every job runs in a worker process (§6.3): Ctrl-Z, `fg` and `bg` stop and continue the whole job.
- Running shell builtins (`read`, `cd`) as threads. Builtins keep brush's behaviour.

---

## 2. Steps

| Step | Task | Output |
|---|---|---|
| B1 | **Spike**: read brush's pipeline execution path (parsing → command resolution → spawn → wait). Identify where a pipeline's stages are resolved and spawned. | `docs/adr/0007-brush-hook.md` naming the exact functions and types |
| B2 | Choose an approach: (a) upstream a generic "pipeline executor" trait to brush (preferred), or (b) keep a minimal-patch fork | ADR decision; if (a), open an issue/PR upstream |
| B3 | **Segmenter**: split a resolved pipeline into maximal runs of native gvnix applets vs other commands | Unit tests |
| B4 | **Bridges**: `OsPipeToInPort` and `OutPortToOsPipe` adapter stages, so native segments can talk to spawned processes. They use the pipe-inode handshake when the neighbour is `gvnix` in legacy mode | Integration tests |
| B5 | **Context snapshot**: at pipeline start, pass the shell's cwd, exported environment, umask, and the principal to `RunCtx`. Applets never mutate shell state | Tests: `cd` in a script before the pipeline is honoured |
| B6 | **Redirections**: per-stage redirections become port bindings (`2>f` → the stage's `err` port = `file:f`, `N>f` → `fd:N`) | Tests |
| B7 | **Status**: fill `PIPESTATUS` from each stage's `Eos` status; `pipefail` and `set -e` semantics | Tests comparing to bash |
| B8 | **Cancellation**: SIGINT → cancel token → stages stop within 1 s; exit status 130. External commands (pipeline stages, `env CMD`, `find -exec`) are signalled with gvnix and killed when the runner stops waiting: none outlives it (api-0.85, `crates/gvnix-cli/tests/signals.rs`) | Tests |
| B9 | **Background**: `cmd &` runs the pipeline in a job worker of its own (§6.3), so `$!` is a real PID and `wait`, `kill`, `jobs`, `/proc/$!` work unchanged | Tests comparing to bash |
| B12 | **Fault isolation**: native pipelines and `$(…)` run in a worker process, never in the shell process (§6.1); a crashed worker is reported and replaced | Tests: stack overflow, abort and OOM in a stage leave the shell running |
| B10 | **Completions** from schemas (field names after `--sql`/`--out_*=`, port names, URI schemes) | Snapshot tests |
| B11 | Run the golden suites under brush with threads and with `GVNIX_THREADS=0`; run brush's own compatibility tests to check nothing regressed | CI job `shell-brush` |

---

## 3. Mixed pipeline example

```
gvnix-cat log | python enrich.py | gvnix-grep ERROR | gvnix-sort -k ts
└── native ──┘ └── spawned ────┘ └────── native segment ───────┘
   thread       OS pipe ⇄ bridge          threads + InProc queues
```

- Segment 1: `cat` → `OutPortToOsPipe` → python's stdin.
- Segment 2: python's stdout → `OsPipeToInPort` → `grep` → `sort` → the terminal.
- `PIPESTATUS` has 4 entries, as in bash.

---

## 4. Plain bash (no brush)

When users run gvnix applets from their normal bash (`gvnix ls -l | gvnix sort -k size`):

1. Each `gvnix` process detects whether its stdout or stdin is a pipe.
2. **Pipe-inode handshake** (02 §12.2): the writer registers a schema key for its stdout pipe inode before its first write. The reader looks up its stdin inode after the first data arrives.
3. If both sides are gvnix, they switch to structured msgpack frames on the pipe. Otherwise, text.
4. Each process still runs its own internal plan, so `--sql`/routing work per command. Cross-process pushdown is **not** available in plain bash; that's a documented limitation.

---

## 5. Risks

| Risk | Mitigation |
|---|---|
| brush internals change upstream | Prefer the upstream hook (B2a); otherwise keep the fork patch small and rebase monthly |
| bash edge-case semantics (subshell variable scoping, `lastpipe`) | Native applets never touch shell variables; `read` and other builtins keep brush's logic |
| Users expect job control | Every job is a worker process, so `Ctrl-Z`/`fg`/`bg` work per job (§6.3); `GVNIX_THREADS=0` stays the escape hatch |
| A thread stage blocked in a syscall ignores cancellation | Stages check `ctx.cancelled()` between batches; the I/O helpers use timeouts or polling where possible; past the watchdog deadline the worker process is killed (§6.2) |
| A stage aborts the process (stack overflow, OOM, a fault in `unsafe`/FFI code) | Stages never run in the shell process (§6.1); explicit stage stack size (`STAGE_STACK_BYTES`, 16 MiB); worker resource limits |

---

## 6. Fault isolation, background jobs, and tasks

Native pipelines run as threads for speed, but **one process** shares one fate. `catch_unwind`
around every stage (`gvnix-runner`) turns a panic into status 70 and cancels the other stages.
It cannot contain failures that end the process:

| Failure | Why a thread can't contain it |
|---|---|
| Stack overflow | Rust aborts; it doesn't unwind |
| Out of memory | An allocation failure aborts |
| Segfault | A bug in `unsafe` code (`gvnix-sys`, native plugins) or a C dependency |
| A stage that never checks `ctx.cancelled()` | A thread cannot be killed from outside |
| `process::exit` / `abort` in a dependency | Ends the process (applets are linted against it) |

If the shell itself hosted the threads, any of these would end the user's shell or script,
including inside a `$(…)`. The rules below keep that from happening.

### 6.1 The shell process never runs applet code

- brush keeps the shell state (variables, functions, job table) in its own process. Native
  pipelines, native `$(…)` and process substitutions run in a **worker process**: a long-lived
  child that brush forks (the "zygote") at the first native pipeline and reuses for every
  foreground pipeline after that.
- A request to the worker is: the resolved stages, the context snapshot (B5), and the fds to
  use for stdin/stdout/stderr (passed over a Unix socket with `SCM_RIGHTS`). The reply is one
  status per stage (`PIPESTATUS`) and the pipeline status.
- If the worker dies, brush reports `gvnix: pipeline crashed (signal N)` on stderr, sets the
  status to `128 + N` (bash's convention for a killed child), and forks a fresh worker for the
  next pipeline. The shell, its variables and its other jobs are untouched.
- Cost: one fork per worker (at the first native pipeline), not one per command. A
  foreground pipeline is a socket round trip plus thread start-up, which is still far below a
  fork/exec per stage.
- `GVNIX_THREADS=inproc` runs pipelines inside the shell process (no isolation, for
  benchmarks); `GVNIX_THREADS=0` is classic fork/exec (§1 goal 4).

### 6.2 Limits inside a worker

- Every stage thread gets an explicit stack (`gvnix_runner::STAGE_STACK_BYTES`, 16 MiB; it is
  reserved virtual memory, committed only as used). Rust's default is 2 MiB, below the 8 MiB a
  forked GNU tool gets from `ulimit -s`.
- The worker runs under `RLIMIT_AS` (or a cgroup `memory.max` where available), configurable
  in the gvnix config, so a runaway stage ends the worker, not the machine.
- **Watchdog:** after cancellation (Ctrl-C, `pipefail`, a downstream that closed), every stage
  must finish within a deadline (default 2 s). Past it, the worker is killed and replaced, and
  the status is 130 for Ctrl-C, otherwise `128 + SIGKILL`.
- **Segmenter policy (B3):** a stage runs as a thread only if its applet passed G7 and G9
  (`bounded_memory` where the spec card claims it). Everything else, and every non-gvnix
  command, is forked as usual.

### 6.3 Background jobs: `&`, `$!`, `wait`, `kill`

Scripts treat `$!` as a PID: `kill $!`, `wait $!`, `kill -0 $!`, `ps -p $!`, `/proc/$!`,
`pidwait`. A synthetic id would break every one of them that runs outside brush, so:

- `pipeline &` forks a **job worker** for that one job (from the zygote, so no exec), and runs
  the threaded pipeline there. `$!` is the job worker's real PID. bash forks once for `&`
  too, so the cost is the same.
- The job worker's exit status is the pipeline status (`pipefail` applied as in the shell).
  `wait $!` and `wait` (all jobs) are brush's normal `waitpid` path. Per-stage statuses for
  `PIPESTATUS` after `wait` come over the worker's control socket.
- Signals keep their OS meaning, because the target is a process. The job worker translates
  them into the task model (§6.4):

  | Signal to the job worker | Effect on its stages |
  |---|---|
  | `SIGINT`, `SIGTERM`, `SIGHUP` | cancel every stage (cooperative), then the watchdog (§6.2); exit `128 + N` |
  | `SIGKILL` | the OS ends the process; nothing to translate |
  | `SIGTSTP`, `SIGSTOP` / `SIGCONT` | the OS stops/continues the whole process, and with it every stage thread: job control (`Ctrl-Z`, `fg`, `bg`) works for background and foreground jobs alike, which removes the pilot's non-goal (§1) |
  | `SIGPIPE` | ignored; a closed downstream is seen as `Flow::Stop` on the port (04 §9) |

- `jobs`, `fg`, `bg`, `disown` and `%1` stay brush's, because each job is an ordinary child
  process with its own process group.

### 6.4 One task model: processes, threads, and later actors

Everything the runner starts is a **task** with one interface, whatever runs it:

```rust
pub trait Task: Send {
    fn id(&self) -> TaskId;                 // stable within a job; a PID only for a Process task
    fn poll(&mut self) -> Option<Status>;   // non-blocking: finished yet?
    fn wait(self: Box<Self>) -> Status;     // blocking join
    fn signal(&self, s: TaskSignal);        // Cancel | Kill | Pause | Resume
}

pub enum TaskKind { Thread, Process, Actor /* later */, Remote /* later */ }
```

- **Thread task:** a stage thread. `Cancel` sets its cancel token; `Kill` is not available
  in-process, so it escalates to the hosting worker (§6.2). `Pause`/`Resume` stop pulling from
  its input port, so backpressure stops the upstream stages without OS signals.
- **Process task:** a spawned non-gvnix command or a job worker. `Cancel` = `SIGTERM`, `Kill` =
  `SIGKILL`, `Pause`/`Resume` = `SIGSTOP`/`SIGCONT`.
- **Actor task (future):** a stage scheduled as a message handler on an executor instead of
  owning a thread. Its ports are already message queues (`InProc` channels, 02 §8), so an
  applet's `run()` keeps its shape. What changes is who drives it. The same `Task` interface
  covers it, so the shell, `wait` and the watchdog don't change when actors arrive.
- A **job** is a group of tasks plus the port edges between them, owned by a **supervisor**
  (the worker's runner). The supervisor applies one policy to the group:
  - `one-for-all` (pipelines today): one failure cancels the rest.
  - `restart` (future, for long-lived routing or `gvnix serve` graphs): a crashed task is
    restarted from its last checkpoint, the actor model's "let it crash".

  The shell sees only the job's process (§6.3). Inside, the supervisor sees only tasks.

This layering is what makes the three models interchangeable. The OS-visible boundary is
always a process (crash isolation, PIDs, job control, signals). Inside it, threads or actors
are an implementation choice per stage, made by the segmenter.

