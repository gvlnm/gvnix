# `logname` notes

## Known differences from GNU

None for in-scope behaviour. Every case in the errors suite, the structured suite, the
pipeline suite, the edge suite and the GNU differential matrix (17 argument rows) matches
the pinned GNU coreutils 9.4 in the reference container: the exact bytes of the operand
refusal (`extra operand ‘x’` with the first operand named, the locale's quoting, `Try`
line, exit 1), of `no login name` (exit 1, nothing on stdout) for an unset login uid and
for one the user database has no entry for, and of the option refusals (no `-h`/`-V`:
glibc's `invalid option`, long-only flags, `--help=x` refused, an option error before the
operand check). What the suites cannot compare on a shared runner — the name itself,
which belongs to the machine each side runs on — is pinned with `GVNIX_TEST_LOGINUID`/
`GVNIX_TEST_PASSWD` and tagged `[hook]` in the text suite, and compared for real by the G5
differential, which runs both tools in the same container (`tests/gnu-diff.yaml` row
`[]`).

There is **no utmp fallback**, and neither side has one here: glibc's `getlogin` — which
GNU `logname` 9.4 calls for the name — reads only the audit login uid
(`/proc/self/loginuid`) in this configuration, so a kernel without audit support (no such
file) or an unset uid (`4294967295`) gives null and the `no login name` complaint, never
a name from utmp/utx. The core mirrors that (spec card §6): `RunCtx::login_uid()` answers
`None` for unset and — since api-0.124, G12 round 1 — `Ok(None)` when
`/proc/self/loginuid` does not exist at all, the same null `getlogin` answers; the
applet maps both, and `Unsupported` off Linux, to GNU's message and status 1. So on such
a kernel `gvnix logname` says `logname: no login name` exactly where GNU's does.

## Deliberate deviations (approved by Claude)

- `logname --help` and `logname --version` print gvnix's text, not GNU's bytes: `command()`
  carries GNU's summary line ("Print the user's login name."), its `Usage: logname
  [OPTION]` without the `...`, and its two option rows in GNU's order — no `Arguments:`
  section, because the operand is hidden (`.hide(true)` in `src/args.rs`), exactly as
  GNU's measured help has none. G11 asks for the in-scope options to be listed, not GNU's
  wording, so the two rows whose *bytes* are the help/version text are kept out of the G5
  matrix (the reason `tests/gnu-diff.yaml`'s header records); their **recognition** is
  GNU's exactly: `--help`/`--version` fire anywhere in the arguments (`logname x --help`
  prints the help on both sides) and abbreviate as glibc's model does (`--vers`).
- GNU 9.4's `logname` recognises **no short option at all** — measured: `-h`, `-V` and `-x`
  are each `invalid option -- '…'`, exit 1 — so `--help` and `--version` are long-only
  (`errors.yaml: logname-err-no-short-help`, `-no-short-version`, `-usage`).
- The text/edge/errors identity cases are hand-written from the hook, not recorded from
  GNU: the login uid is whatever the machine's runtime left (unset in the reference
  container as measured, `root` in the owner's rootless-Podman image — card §7 note), and
  GNU cannot be *given* one (it ignores the hooks). Each pins `GVNIX_TEST_LOGINUID`/
  `GVNIX_TEST_PASSWD` and asserts the bytes the hook's value produces; the real
  `getlogin` — the part the hook replaces — is what the G5 matrix compares in the shared
  reference container. The usage cases (`logname-extra-operand`, `logname-unset`,
  `logname-unknown-uid` and the option refusals) are recorded from the pinned GNU.
- Inside a gvnix pipeline a downstream stage that stops reading is not an error: `logname`
  stops and succeeds (02 §8, `pipeline.yaml: logname-early-close`). Standalone, a stdout
  whose reader went away gives 141, as SIGPIPE does for GNU `logname`.
- Windows: the applet compiles for the Windows targets (G1), and nothing in `src/` is
  platform-specific — the login uid comes from `RunCtx::login_uid()`, whose `#[cfg]` code
  is the core's (`Unsupported` there → GNU's message, spec card §6). No Windows behaviour
  is claimed or tested; there is no Windows runner (spec card §12, future track F7).

## Open questions for review

None. The gnu-diff matrix is 0 differences over 17 rows, and the one review round that
ran (G12, 2026-12-06) asked only for the three changes this job made: the api-0.124
missing-file comment/test pin in `src/run.rs`, this NOTES.md, and hiding the operand from
`--help`.
