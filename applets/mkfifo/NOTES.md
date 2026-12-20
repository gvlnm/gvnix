# `mkfifo` notes

Reference: GNU coreutils 9.4 in the reference image (`gvnix-gnu-ref`), and the unpacked
`coreutils-9.4` sources where cited. Everything not cited is **measured** with
`cargo xtask gnu-run mkfifo -- …` or `cargo xtask golden mkfifo --record-from-gnu <id>`.

## Known differences from GNU

None for the in-scope options (`NAME…`, `-m/--mode=MODE`, `--help`, `--version`).

Everything else matches:

- `cargo xtask gnu-diff mkfifo`: every row of `tests/gnu-diff.yaml` identical (stdout,
  normalized stderr, exit code), including the error text, the usage paths and the mode
  refusals.
- `cargo xtask golden mkfifo`: every expectation recorded from the reference
  (`--record-from-gnu`); the `skip_gnu` cases (actions, auth, structured) are written from
  the spec card and checked by the gates.
- `cargo xtask uutils-tests mkfifo`: the 12 ported upstream tests pass, which are the ones
  that can `stat` the result and set the umask (`-m` modes under 8 umasks, the default
  mode under umask 022 and 777, EEXIST leaving the existing file's bits alone).

## Deliberate deviations

1. **`--help` / `--version` print gvnix's text.** The option list is clap's rendering of
   GNU's option table (measured from `--help`: `-m, --mode=MODE`, `-Z`,
   `--context[=CTX]`, `--help`, `--version`), in GNU's order. The behaviour matches: `--help` exits 0 and
   ends option processing; `--version` exits 0. GNU has no `-h` or `-V` (optstring
   `"m:Z"`), and neither do we — measured, both are `invalid option` with exit 1. So
   `--help`/`--version` are not gnu-diff rows (the text would differ) and are pinned by
   the errors suite and `src/args.rs` tests instead.
2. **`-Z` and `--context` (and their abbreviations) are refused** (`UsageError::unsupported`,
   card §3): `mkfifo: option '-Z' is not supported by gvnix yet` + the Try line, exit 1.
   GNU accepts them: with no SELinux/SMACK kernel `-Z` does nothing, and `--context=X`
   prints `mkfifo: warning: ignoring --context; it requires an SELinux/SMACK-enabled
   kernel` and carries on (measured). Refusing is deliberate — a half-implemented label
   would be a lie (08 §2).
3. **The mode with `-m` is put on with `lchmod` after the creation, not by shaping the
   umask.** GNU computes the mode with gnulib's `mode_adjust` and, when `-m` was given,
   `mkfifo(2)`s and then `lchmod`s to the exact bits, so the umask cannot take bits away;
   card §7 pitfall 7 says to do the same through the core. An applet may not shape the
   process umask (04 §7), so we
   `AuthFs::mknod(path, FileKind::Fifo, a=rw|spec, 0)` and, when `-m` was given,
   `AuthFs::set_mode(path, mode & 0o777, false)` — which is the same `lchmod` (no
   `follow`). The end state is the same; the FIFO is briefly visible with the umask
   applied to it, never with more permissions than requested. The default mode (`a=rw -
   umask`) needs no fix-up: the kernel applies the umask at creation, exactly as GNU's
   does without `-m`.
4. **The mode check runs at parse time.** Card §7 pitfall 3 says a bad mode stops the run
   before any operand: syntax (`invalid mode`) and the special-bit refusal (`mode must
   specify only file permission bits`) are in `args::parse`, before `run()` starts. The
   value itself needs the run's umask, which only `run()` is given, so it is computed
   there (`gnu::parse_gnu_mode`).

## Open questions for review

1. **`mkfifo-basic`'s "ls -l style check of the mode in a structured or stat case".**
   There is no sequential-stat possibility in a golden pipeline: `gvnix sh` is pipelines-
   only (`crates/gvnix-runner/src/pipeline.rs:129-130` refuses `&&`, `;`, `(`), and the
   stages of a pipeline run concurrently (`crates/gvnix-runner/src/exec.rs:4-5`), so
   `mkfifo d | stat -c %A d` is a race on both sides. The modes are pinned where a test
   can `stat` the FIFO instead: the ported upstream tests in `tests/uutils.rs`
   (`test_create_fifo_with_mode_and_umask`, `test_create_fifo_with_umask`,
   `mkfifo_mode_exact_with_m_under_any_umask` — 16 mode assertions with `umask()` and
   `display_permissions`) and `src/run.rs` (`mode_is_exact_with_m`,
   `the_mode_computation_is_gnus`). If the review wants a golden row instead, the only
   honest shape is a case that *fails* to stat (there is no such API), so this is flagged
   rather than guessed.
2. **Windows**: no FIFOs in the file system; every operand is an error with the core's
   message (card §6). `src/platform/windows.rs` is where that message belongs when a
   Windows build is exercised; today the crate only builds and runs on UNIX targets
   (`AppletMeta::platforms = PlatformSet::UNIX`), and the `platform/*.rs` files are the
   scaffold's empty ones.