# `ip` upstream

fresh: there is no uutils `ip` (01 M5.6, "written reason: no upstream").

The reference is iproute2 6.1.0 (Ubuntu 24.04's 6.1.0-1ubuntu6.4, pinned in the reference
image), read from its source (`ip/ip.c`, `ip/ipaddress.c`, `ip/iproute.c`, `ip/ipneigh.c`,
`lib/json_print.c`, `lib/json_writer.c`, `lib/utils.c`): the code in `src/` follows those
functions, named in each module's comments. It is GPL-2.0 code that was read, not copied:
the Rust is written anew against the core's network API.

No upstream tests exist to port; `tests/uutils.rs` is empty on purpose. The comparison is
`cargo xtask netdiff ip` (tests/netdiff.yaml) and `src/iproute2_cases.rs` (iproute2's own
output for every case, recorded with the network in tests/fixtures/).

ip's usage texts (`src/help/*.txt`) are reproduced byte for byte, as its users and scripts
see them, as `ps` reproduces procps's usage tail.
