# `b2sum` changelog

## 0.1.0 — unreleased

- Initial implementation: BLAKE2b digests and check runs to GNU coreutils 9.4, over the shared
  `crates/gvnix-applet-api` checksum core with `Algo::Blake2b`. Adds `-l`/`--length` (a multiple
  of 8, at most 512; `0` means 512), which the fixed-width `sha*sum` applets do not carry;
  `--tag` names the length only when it is not 512 (`BLAKE2b-BITS`), and the `algo` field is
  `blake2b` / `blake2b-<bits>`.
