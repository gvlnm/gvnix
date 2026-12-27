# Local patches to brush (base `c10a4238`)

| # | Where | What | Why |
|---|---|---|---|
| 0 | every `Cargo.toml` | `*.workspace = true` fields written out (brush's workspace values); `[lints] workspace = true` removed | the crates are built outside brush's workspace |
| 1 | `brush-interactive/Cargo.toml` | `rust-version` 1.95.0 → 1.88.0 | a policy number ("application tier"); the crate builds with gvnix's toolchain (1.89) |
| 2 | `brush-core/src/sys/unix/input.rs`, `brush-core/Cargo.toml` | the `terminfo` crate replaced by a fixed table of xterm/VT key sequences | `terminfo` is WTFPL, outside gvnix's license list (03 §2) |
| 3 | `brush-core/src/native.rs` (new), `lib.rs`, `commands.rs` (`ExecutionContext::execute`) | a host resolver: a command name that is not a function or builtin and that the host implements runs the host's binary (`argv[0]` the name) before any `PATH` search | gvnix applets in `gvnix sh` (ADR 0007 rev 2): one process per applet stage, a real PID, crash isolation, one policy. `type`/`command` report it too (2026-12-07: `brush-builtins/src/lookup.rs` `Resolved::Host`, `type_.rs`, `command.rs`; `native::HOST_KIND`): `wc is a gvnix applet`, `type -t` `file`, `type -p` nothing, `command -v` the name; a function or builtin still comes first, a path or `command -p` is the file |
| 4 | `brush-core/src/native.rs` (`Batch`, `stage_qualifies`), `interp.rs` (`ExecutionParameters::native_batch`/`native_stage`, `spawn_pipeline_processes`), `commands.rs` (`execute_external_command`) | a pipeline of two or more host commands (plain words; `<` on the first stage, `>`/`>>`/`>|` on the last) records each stage's launch instead of starting it, then starts one `HOST --gvnix-worker JSON` with the first stage's stdin/stderr, the last stage's stdout and a status pipe on fd 3; the worker is the last stage's process, waited for first (`wait_for_pipeline_processes_and_update_status`) so a stopped worker (`^Z`) becomes a stopped job holding it (`jobs`, `fg`, `kill %1`); the others' statuses come from the pipe; when they are missing (the worker crashed or was killed) every stage gets the worker's own status (128 + N for a signal, 2026-12-06), and it is reported unless a stop signal (INT, TERM, HUP, PIPE) ended the worker | ADR 0007 rev 2: threads, rows between stages and the whole plan in one worker; the shell runs no applet code; a dead worker is reported and the shell goes on |

| 5 | `brush-core/src/native.rs` (`PathUse`, `set_path_check`, `check_path`), `shell/fs.rs` (`Shell::open_file` takes the uses), its callers in `interp.rs` (redirections, `>` of a worker stage), `shell/execution.rs` (`.`/`source`, scripts), `shell/history.rs`, `patterns.rs` (a glob's `read_dir`) | the host's check before the shell opens a file itself (read, write, or both for `<>`) or lists a directory for a glob: a refusal is the open's `PermissionDenied` (`failed to redirect to PATH: …`); a refused listing matches nothing | gvnix policy files (02 §9.4a, 2026-12-07): `sh -c 'cat < /proc/x'` and `echo > /locked/f` went around the path rules that `cat` and `tee` obey |
| 6 | `brush-core/src/native.rs` (`name_as_argument`, `Batch::launch`), `sys/tokio_process.rs` | not on Unix: the host's binary gets the command's name as its first argument, and a pipeline of host commands starts one process for each stage instead of the worker | Windows has no `argv[0]` of its own and no fd 3 for a child (2026-12-27): `cat x` in `gvnix sh` ran `gvnix x`, and every pipeline failed |

`deny.toml`: `uucore` (banned for applets) is allowed only through `brush-builtins`, whose
`printf` uses its `format` module.

Known gaps (upstream brush 0.5.0, not patches): `$!` is empty for every background job
(`cmd &` runs as an internal task, `spawn_async_ao_list_in_task`), so `kill $!` cannot work;
plain `wait` and `jobs` do, but `jobs -p` prints nothing and `jobs -l` is refused, and
`kill %1` fails (docs/LIMITATIONS.md §6). Owner, 2026-12-02: brush's limitations stand for release 0.1; fixing
them (a divergence from brush-core) is later work.
