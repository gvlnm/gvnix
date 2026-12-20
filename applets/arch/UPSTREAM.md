# `arch` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/arch` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69`
(tag 0.12.0; `vendor/uutils-coreutils/src/uu/arch`, vendored 2026-12-05). Reference: GNU
coreutils 9.4 (`gvnix-gnu-ref`, measured with `cargo xtask gnu-run arch -- …`, 2026-12-05).

Commands used: `cargo xtask upstream arch --tests`, `cargo xtask uutils-tests arch`
(4 ported, 0 excluded), `cargo xtask gnu-diff arch` (12 rows, all identical),
`cargo xtask gnu-run arch -- …`, and `cargo xtask golden arch --record-from-gnu <id>`.

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `uu_app()` → `args::command()` | `src/uu/arch/src/arch.rs` (`uu_app`) | **adapted** (08 §1.1 approach 3) | Kept: `infer_long_args(true)`, the two long options `--help`/`--version` with GNU's help wording. Changed: `uucore::crate_version!`/`translate!`/`localized_help_template` replaced by the core's `help_text()`/`version_text()` (no uucore dependency, 04 §1), `--help`/`--version` declared as plain `SetTrue` flags printed by `run()` (the core keeps glibc's order, 04 §2), and the operands positional added so the core's clap pass accepts every vector and `parse()` produces GNU's own complaint. |
| `uumain` (the `PlatformInfo::new()` + error mapping) → `src/run.rs` | `src/uu/arch/src/arch.rs` (`uumain`) | **adapted** | Same two writes (the machine, then `b"\n"`). Changed: the machine comes from the core's `ctx.uname()` (spec card §1 — the `uname` template's contract, api-0.12; it honours `GVNIX_TEST_UNAME`), not the `platform_info` crate, and a failing call maps to GNU's `cannot get system name: <strerror>` with exit 1, like the template. |
| `trim_ascii()` on the machine | `uumain` | **dropped, GNU wins** | GNU 9.4 prints the `uname(2)` machine field as it is (`src/arch.c` in the unpacked sources); spec card §7 pitfall 3 asks for byte-identity with `uname -m`, and the template's `-m` does not trim either. On Linux the field is NUL-terminated and never padded; if a platform's `utsname` padded it, `uname -m` would pad too, and identity is what the card asks for. |
| the operand check | — (upstream has none) | **fresh, GNU wins** | GNU 9.4 rejects any operand with `extra operand ‘x’` (`cargo xtask gnu-run arch -- x` → exit 1); upstream accepts and ignores operands. `parse()` produces GNU's message with the core's locale quoting, as the `uname` template does. |

## Excluded upstream tests

None — all four tests of `vendor/uutils-coreutils/tests/by-util/test_arch.rs` are ported
(`tests/uutils.rs`). `test_arch_help` changed its assertion from `"architecture name"`
(upstream's `translate!` text) to `"Usage: arch"`: the pinned GNU prints "Print machine
architecture." and gvnix's help renders the same line, so the usage line is what both agree
on. The full help text is pinned by the unit test instead. There is no
`vendor/uutils-coreutils/tests/fixtures/arch/` directory.

## Upstream bugs found

None.