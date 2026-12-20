# `hostid` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/hostid` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag `0.12.0`; `vendor/uutils-coreutils/src/uu/hostid`). Behaviour reference: GNU coreutils 9.4

Upstream `hostid.rs` is ~100 lines and does one thing: compute glibc's `gethostid` itself
(`gethostid()`: read `/etc/hostid`, else resolve the host name and swap the IPv4 halves, else
0) and print it as `{result:0>8x}` after masking to 32 bits. The **print** is reused; the
**computation** is not — 04 §7 keeps the file read (`std::fs::read("/etc/hostid")`) and the
name resolution (`rustix`/`std::net` in an applet) out, and `RunCtx::host_id()` (api-0.122)
hands over the number the core computed the same way glibc does, already a `u32`. What
remains of upstream's `uumain` is the format line, which is `src/upstream/hostid.rs`.

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `uumain`'s print (`result &= 0xffff_ffff; writeln!(stdout(), "{result:0>8x}")`) → `upstream::hostid::line` | `src/uu/hostid/src/hostid.rs` | **adapted** | same output — eight lower-case hex digits, zero-padded, one line. Changed: the number comes from `RunCtx::host_id()` (api-0.122) and is already a `u32`, so the `c_long` mask is gone (it existed only because upstream's own `gethostid` returned a `c_long` whose upper bits are unspecified); the write itself happens in `run::run` through `StageIo`, so a closed downstream is `Flow::Stop` rather than an error (04 §4) and `--emit jsonl` gets the one `{line: …}` row (04 §9) |
| `gethostid()` (`/etc/hostid` read, `rustix::system::uname` + `to_socket_addrs`, halves swapped, the `0` fallback) | same | **not copied** | 04 §7: an applet opens no file and resolves no name. The core's `Sys::host_id` computes glibc's value with the same three sources, in the same order (`/etc/hostid`, the name's IPv4 with the 16-bit halves swapped, else 0), and the applet asks for it |
| `uu_app()` → `args::command()` | same | **adapted** | same command name and `infer_long_args(true)`; upstream declares no operands of its own (clap refuses them with clap's wording and exit 2, where GNU 9.4 says `hostid: extra operand ‘x’` + the Try line, exit 1 — measured). Changed: `--help`/`--version` are declared as GNU's long-only options with clap's automatic `-h`/`-V` disabled (GNU 9.4's `hostid` has no short options; `nproc`/`uname`/`dirname` set the pattern), the usage line is GNU's `hostid [OPTION]`, and the hidden no-operand positional turns an operand into GNU's `extra operand ‘…’` |
| `--help` / `--version` text (`help_template`, `translate!`, `crate_version!`) | same | **fresh** (`help_text`, `version_text`) | the banner names gvnix and the license lines are gvnix's, as in `nproc`/`echo`/`dirname`; G11 asks for every in-scope option to be listed, not GNU's bytes. Recorded as a known difference in `NOTES.md` |
| `src/uu/hostid/src/main.rs` | same | not needed | the multicall binary is the core's dispatcher |
| upstream `#[test]`s inside `src/uu/hostid` | none exist | n/a | all 3 of its tests live in `tests/by-util/test_hostid.rs` |
| unit tests for the format | none upstream | **fresh**, in `src/upstream/hostid.rs` and `src/run.rs` | G3: `eight_lower_case_hex_digits` pins the padding against the values spec card §7 pitfall 1 measured (10.0.2.100 → `000a6402`, 127.0.1.1 → `007f0101`), and `run.rs`'s tests pin the hook's value space end to end |

## Excluded upstream tests

| Test | Reason |
|---|---|

None. All 3 upstream test functions in `tests/by-util/test_hostid.rs` are ported to
`tests/uutils.rs` under their upstream names and pass: `cargo xtask uutils-tests hostid` →
"3 upstream tests, 3 ported, 0 excluded, 0 unaccounted", 3 passed, 0 failed.

`tests/fixtures/hostid/` does not exist upstream, so there are no fixtures to port; the
ported runs pin `GVNIX_TEST_HOSTID="7f0101"` where an identifier is printed, which is what
turns upstream's "exactly 8 lowercase hex digits" regex into an exact-bytes assertion too
(the regex is kept and asserted as well).

## Adapted upstream tests

| Test | What changed, and why |
|---|---|
| `test_output_format` | none in substance: the upstream regex `^[0-9a-f]{8}\n$` is asserted verbatim, plus the exact bytes of the pinned hook (`007f0101\n`). Upstream could only assert the shape because it reads the machine's own identifier; the hook makes both possible |
| `test_help` | unchanged: gvnix's `--help` carries GNU's summary line "Print the numeric identifier", which is what the test asserts |
| `test_invalid_flag` | unchanged |

## Upstream behaviour that differs from GNU

Not bugs in the sense of a crash, but three places where upstream's 0.12.0 `hostid` answers
differently from the pinned GNU 9.4, and gvnix follows GNU. Every GNU side below was measured
in the reference image (`cargo xtask gnu-run hostid -- …`).

1. **An unknown option is clap's, not glibc's.** Upstream's clap reports
   `error: unexpected argument '--invalid-argument' found` with exit 2; GNU 9.4 says
   `hostid: unrecognized option '--invalid-argument'` + the Try line, exit 1. The same covers
   short options: upstream has none but clap words `-x` as its own; GNU words
   `invalid option -- 'x'`. Pinned in `tests/golden/errors.yaml`
   (`hostid-err-unknown-long`, `-short`, `-no-short-*`).
2. **An operand is accepted silently.** Upstream's `uu_app()` declares no positionals, so
   `hostid x` fails in clap with exit 2 and clap's wording; GNU 9.4 names the first operand
   (`extra operand ‘x’` + the Try line, exit 1, measured). gvnix's hidden operand positional
   reproduces GNU's.
3. **The 32-bit mask is upstream's own idea, and it is harmless — but only upstream needs
   it.** `result &= 0xffff_ffff` exists because upstream's `gethostid` returns a `c_long`.
   The core's `RunCtx::host_id()` returns a `u32`, so gvnix has nothing to mask; the output is
   the same eight digits either way (this is listed here for completeness, not as a
   difference a user could see).

## Upstream bugs found

None. Upstream's output format matches GNU 9.4's byte for byte (`{result:0>8x}`); the
differences above are all "upstream chose a different behaviour", each visible in its source,
and none is tested upstream either way.