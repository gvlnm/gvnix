# `whoami` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/whoami` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag `0.12.0`; `vendor/uutils-coreutils/src/uu/whoami`). Behaviour reference: GNU coreutils 9.4

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `uumain` | `src/uu/whoami/src/whoami.rs` | fresh | The dispatch is the core's: `AppletImpl::run` in `src/run.rs`. Upstream's `println_verbatim(username)` becomes `io.out().line(name.as_bytes())`, which honours `Flow::Stop` (04 §7) where upstream's `println!` cannot. |
| `whoami()` (`get_username`) | `src/uu/whoami/src/whoami.rs` | fresh | The look-up is `RunCtx::process_ids()` + `RunCtx::passwd_by_uid(euid)` (spec card §6), the pair the test hooks `GVNIX_TEST_IDS`/`GVNIX_TEST_PASSWD` reach; upstream calls `geteuid()` and `uucore::entries::uid2usr()` directly, which no hook can see. The failure branch keeps GNU's shape: a null `passwd` entry (`None` **or** a database error) is `whoami: cannot find name for user ID <euid>` on stderr, status 1 — GNU only tests the pointer (`src/whoami.c`), and `getpwuid` cannot say "database unreadable" apart. |
| `uu_app()` | `src/uu/whoami/src/whoami.rs` | adapted (`// upstream:` markers in `src/args.rs::command`) | Keeps upstream's shape: `version`, `about` ("Print the user name associated with the current effective user ID.\nSame as id -un." — GNU's own `--help` text), `override_usage` ("whoami [OPTION]...", GNU's), `infer_long_args(true)`. Two gvnix changes: `help_template` is dropped (gvnix renders its own help), and the help/version flags are long-only with glibc's messages, because GNU's optstring has no `h`/`V` and clap's default `-h`/`-V` would not be GNU's. `args_override_self(true)` plus a declared `OPERAND` positional let the first operand be refused with GNU's `extra operand` message (04 §2) instead of clap's own. |
| `platform::get_username` (unix) | `src/uu/whoami/src/platform/unix.rs` | fresh, not copied | Replaced by the core's identity services (above), so the applet is the same code on every platform (spec card §Platforms `ALL`); nothing platform-specific remains to copy. |
| `platform::get_username` (windows) | `src/uu/whoami/src/platform/windows.rs` | fresh, not copied | Same: the effective-user lookup is the core's, so the Windows `GetUserNameW` path has no counterpart here. |
| `src/platform/*` (gvnix scaffold) | — | stubs, kept | 04 §6 requires the five files; `whoami` has no platform module of its own (the lookup is a core service), so each is the scaffold's empty `pub fn _none() {}`. |

## Excluded upstream tests

| Test | Reason |
|---|---|
| (none) | All five tests of `tests/by-util/test_whoami.rs` are ported to `tests/uutils.rs` under their upstream names; the only porting changes are the imports (`uutests` → `gvnix_test`) and the `LC_ALL=C.UTF-8` pin on `expected_result`, as in `applets/id` (upstream's `TestScenario` default locale differs from the pinned reference container's). |

## Upstream bugs found

None.