# `hostname` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/hostname` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69`
(tag 0.12.0; `vendor/uutils-coreutils/src/uu/hostname`, vendored 2026-12-07). Reference:
hostname 3.23, the Debian/Ubuntu `hostname` package (`gvnix-gnu-ref`, measured with
`cargo xtask gnu-run hostname -- …`, 2026-12-07).

Commands used: `cargo xtask upstream hostname --tests`, `cargo xtask uutils-tests hostname`
(5 ported, 0 excluded), `cargo xtask gnu-diff hostname` (16 rows, all identical),
`cargo xtask netdiff hostname` (7 rows, all identical), `cargo xtask gnu-run hostname -- …`,
and `cargo xtask golden hostname --record-from-gnu <id>`.

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `uu_app()` → `args::command()` | `src/uu/hostname/src/hostname.rs` (`uu_app`) | **adapted** (08 §1.1 approach 3) | Kept: the display flags `-d/-i/-f/-s` with GNU's long names. Changed: every flag of hostname 3.23's `getopt_long` table is declared (`-a`, `-A`, `-b`, `-F`, `-h`, `-I`, `-V`, `-y`, `--long`, `--yp` — upstream has none of them; hostname.c:437-453), each taking an optional value so `--fqdn=x` parses here and `scan()` answers with glibc's wording; `infer_long_args` is dropped (an ambiguous abbreviation must reach `scan()` for glibc's own message); the operands positional takes hyphen values, which makes the table lenient (getopt.rs) so the core's getopt model stays out of the way. |
| the option loop → `args::scan()` | — (upstream has none: clap does it) | **fresh, GNU wins** | hostname 3.23's loop is glibc's `getopt_long` (hostname.c:467-508): its five fault wordings (`invalid option -- 'x'`, `option '--file' requires an argument`, `option '--fqdn' doesn't allow an argument`, `unrecognized option '--bogus=x'`, `option '--all' is ambiguous; possibilities: …`), its in-loop `-h`/`-V` exit and its permuted operands are reimplemented and carried out as `HostnameArgs::fault`; `run()` prints glibc's message on stderr, the usage text on stdout, exit 255 (`case '?'`). Upstream's clap exits 1 with clap's own wording — the reference wins (UPSTREAM.md "Upstream bugs found" is not it: a different option stack, measured). |
| `display_hostname()` → `src/run.rs` (`show_name`) | `src/uu/hostname/src/hostname.rs` (`display_hostname`) | **adapted** | Same shape: the name, the dot cut for `-s`, the resolver for `-f`/`-d`/`-i`. Changed: the name comes from the core's `ctx.uname()` (spec card §1 — the `uname` template's contract; it honours `GVNIX_TEST_UNAME`), not the `hostname` crate; `-f`/`-d` resolve through `RunCtx::net_resolve` (api-0.118, `GVNIX_TEST_RESOLVE`) — upstream's `(hostname, 1).to_socket_addrs()` has no test door and its `:1` port-suffix truncation is a hack for exactly that; `-i` prints the resolved addresses space-separated with no trailing space (hostname.c:359-377), upstream trims the last one; `-I`/`-A` are fresh below. |
| `-I` (all interface addresses) → `run.rs` `Type::AllIps` | — (upstream has none) | **fresh, GNU wins** | hostname.c:274-330: `getifaddrs`, skip interfaces without an address, the loopback and the ones that are not UP, IPv6 link-local and multicast link-local; `getnameinfo(..., NI_NUMERICHOST)` per address; trailing space. The order is glibc's `getifaddrs` — the v4 group before the v6 one, each in ifindex order (measured in the netdiff container) — walked over the core's netlink door (`GVNIX_TEST_NETLINK` replays it). |
| `-A` (all FQDNs), `-a` (alias), `-y` (NIS) → `run.rs` | — (upstream has none) | **fresh, GNU wins** | `-A`: the reference reverse-resolves each address (`NI_NAMEREQD`, untranslatable skipped, hostname.c:284-315); a stage has no reverse-lookup door, so the empty line it prints in a container is what gvnix prints (NOTES.md). `-a`: `gethostbyname`'s alias list (hostname.c:343-352) has no gvnix door; the empty line a resolver without aliases gives (spec card §2). `-y`: §3 out of scope, `hostname: NIS is not supported`, exit 1. |
| the set paths → `run.rs` (`set_name`) | — (upstream has none: it calls the `hostname` crate's `set`) | **fresh, GNU wins** | §3 is out of scope: the reference's read-first order (hostname.c:510-524 — a missing `-F` file is `err(1, NULL)` before the root check), its non-root refusal (measured), and root's `setting the host name is not supported yet` (gvnix's own text, spec card §3). |
| `usage()` text → `args::USAGE` | — (upstream has none) | **fresh, GNU wins** | hostname.c:145-181's text, byte for byte as `cargo xtask gnu-run hostname -- -h` shows it; `-V` prints `hostname 3.23` (hostname.c:46). |

## Excluded upstream tests

None — all five tests of `vendor/uutils-coreutils/tests/by-util/test_hostname.rs` are ported
(`tests/uutils.rs`). Two changed their expectation, because the pinned GNU answers differently
than uutils (the reference wins):

- `test_invalid_arg`: upstream's clap exits 1 for `--definitely-invalid`; hostname 3.23's
  `getopt_long` prints glibc's message and the usage text and exits 255 (hostname.c:503-505,
  measured). The golden cases `hostname-bad-option` and the gnu-diff matrix pin the exact
  bytes.
- the name-dependent tests (`test_hostname`, `test_hostname_ip`, `test_hostname_full`,
  `test_hostname_domain_empty`) hook `GVNIX_TEST_UNAME`/`GVNIX_TEST_RESOLVE` instead of
  depending on the host's name, and `-f`/`-s` carry the resolver hook too: the reference
  resolves the name for every display type (hostname.c:355), so a dotless name still needs
  the hook to answer.

There is no `vendor/uutils-coreutils/tests/fixtures/hostname/` directory.

## Upstream bugs found

None against the reference's behaviour — upstream simply implements a different option stack
(clap, four flags) than hostname 3.23 (glibc `getopt_long`, thirteen); every difference above
is the reference winning, recorded here so Claude can report the gap upstream if it wants.