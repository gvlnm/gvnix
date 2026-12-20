# brush, forked for `gvnix sh` (M7, ADR 0007 revision 2)

[brush](https://github.com/reubeno/brush) (MIT, `LICENSE`), the bash-compatible shell in
Rust, **forked at a fixed commit** and compiled into the `gvnix` binary as `gvnix sh`
(`crates/gvnix-shell`). Owner, 2026-12-02: our base code, inside the one multicall binary,
so that one policy governs the shell, the applets and every program the shell starts.

| | |
|---|---|
| Upstream | https://github.com/reubeno/brush |
| Tag | `brush-shell-v0.5.0` |
| Commit | `c10a42388bced8949a905fb784040ca31eb1ae93` (2026-11-26) |
| Crates kept | `brush-core` 0.6.0, `brush-parser` 0.5.0, `brush-builtins` 0.3.0, `brush-interactive` 0.5.0, `brush-winnow-args-adapter` 0.1.0 |
| Not kept | `brush-shell` (gvnix has its own entry, `gvnix-shell`), the coreutils/experimental builtins, test harness, fuzz, benches, docs |

Unlike `vendor/` (read-only reference, never compiled), this tree **is compiled and
patched**. It is outside the workspace (`exclude`), so gvnix's lints do not apply to it;
`cargo deny` does. Every change from upstream is listed in [PATCHES.md](PATCHES.md), and
each patched spot carries a `gvnix patch N` comment. To compare with upstream:
`git clone https://github.com/reubeno/brush && git -C brush checkout c10a4238` and diff
the crate directories.

Moving the base: take the new upstream commit's crates, re-apply PATCHES.md, update this
table, run the `gvnix sh` tests and the B11 golden run.
