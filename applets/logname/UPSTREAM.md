# `logname` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/logname` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag `0.12.0`; `vendor/uutils-coreutils/src/uu/logname`). Behaviour reference: GNU coreutils 9.4

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `uumain` | `src/uu/logname/src/logname.rs` | fresh | The dispatch is the core's: `AppletImpl::run` in `src/run.rs`. Upstream's `println!("{}", userlogin)` becomes `io.out().line(name.as_bytes())`, which honours `Flow::Stop` (04 §7) where upstream's `println!` cannot. |
| `get_userlogin` | `src/uu/logname/src/logname.rs` | fresh | The look-up is `RunCtx::login_uid()` + `RunCtx::passwd_by_uid(uid)` (api-0.122, spec card §6), the pair the test hooks `GVNIX_TEST_LOGINUID`/`GVNIX_TEST_PASSWD` reach; upstream calls `libc::getlogin()` (and `getlogin_r` on platforms without it) directly, which no hook can see. The failure branch keeps GNU's shape: a null login (`None` — uid unset, no passwd entry, **or** a database error) is `logname: no login name` on stderr, status 1 — GNU only tests the pointer (`src/logname.c`), and glibc's `getlogin` cannot say "database unreadable" apart. |
| `uu_app()` | `src/uu/logname/src/logname.rs` | adapted (`// upstream:` markers in `src/args.rs::command`) | Keeps upstream's shape: `version`, `about` (GNU's own help text, "Print the user's login name.", measured), `override_usage` ("logname [OPTION]", GNU's — no ellipsis, unlike `whoami`), `infer_long_args(true)`. Two gvnix changes: `help_template` is dropped (gvnix renders its own help), and the help/version flags are long-only with glibc's messages, because GNU's option table has no `h`/`V` (measured: `logname -h` → `invalid option -- 'h'`) and clap's default `-h`/`-V` would not be GNU's. `args_override_self(true)` plus a declared `OPERAND` positional let the first operand be refused with GNU's `extra operand` message (04 §2) instead of clap's own. |
| `src/lib.rs` `logname` platform hooks | — | not applicable | Upstream has no platform module for `logname`: `getlogin` is one libc call. The gvnix scaffold's `platform/linux.rs` stays the scaffold's stub (04 §6 requires the file); the lookup is a core service, so the applet is the same code on every platform (spec card §Platforms `ALL`). |

## Excluded upstream tests

| Test | Reason |
|---|---|
| (none) | All four tests of `tests/by-util/test_logname.rs` are ported to `tests/uutils.rs` under their upstream names. Porting changes: the imports (`uutests` → `gvnix_test`); upstream's CI guard is kept but widened to ask the machine's state (`stderr` says `no login name`) instead of the `CI` env, because the CI runner here sets no `CI` env and the state is what decides — measured: the CI round on `7e4c8483` failed G3 on `test_normal`/`test_output_format`, and in the guarded state `test_normal` now checks GNU's refusal (status 1, empty stdout) rather than skipping; `test_output_format`'s `^\w+\n$` becomes the POSIX portable name class of docs/12 §2 rule 4. Unlike `applets/whoami`, the ports do **not** compare with the reference container's GNU: the container's login uid is whatever the runtime left there (measured 2026-12-05 on this host: unset, `gnu-run logname` → `no login name`; in the owner's rootless-Podman image: mapped, the reference prints `root` — card §7 note), a different answer about a different machine than the host's. |

## Upstream bugs found

None.