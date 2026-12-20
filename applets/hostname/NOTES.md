# `hostname` notes

## Known differences from GNU

Three, all in what the reference reads from the system gvnix has no door for:

- **`-a` (alias) prints the empty line.** The reference reads the alias list through
  `gethostbyname` (hostname.c:343-352), which glibc answers from NSS — on a host whose
  `/etc/hosts` carries aliases it prints them; in the netdiff container it printed the
  container's own id. gvnix has no hosts-file/NSS door, so `-a` prints the empty line a
  resolver without aliases gives (spec card §2: "empty with modern resolvers"). The case is
  out of the netdiff matrix for this reason.
- **`-f` prints the name as given, not the resolver's canonical name.** The reference prints
  `res->ai_canonname` (hostname.c:337-341); gvnix's resolver door (`RunCtx::net_resolve`,
  api-0.118) answers addresses only, no canonical name, so the nodename stands in. With a
  hook (`GVNIX_TEST_RESOLVE`) the two agree whenever the name is already canonical; on a host
  whose `/etc/hosts` name differs from its canonical name they can differ. `-d` has the same
  shape: everything after the first dot of the name, where the reference cuts
  `strchr(res->ai_canonname, '.')`.
- **`-A` prints the empty line.** The reference reverse-resolves every interface address
  (`NI_NAMEREQD`, hostname.c:284-315) and prints the names that translate; gvnix has no
  reverse-lookup door yet, so no address ever translates and the line stays empty — exactly
  what the reference prints in a container with no PTR records. A host with reverse DNS would
  print names here.

Everything else was recorded from, or compared with, hostname 3.23 in the reference container
(`cargo xtask gnu-run hostname -- …`, 2026-12-07):

- the 5 text, 10 errors, 8 structured, 4 pipeline and 46 edge goldens (the `-f`/`-d`/`-i`/
  `-I` cases through `GVNIX_TEST_RESOLVE`/`GVNIX_TEST_UNAME`/`GVNIX_TEST_NETLINK`, the rest
  `--record-from-gnu`);
- a 16-row GNU differential matrix, all the usage paths: **16/16 identical** (stdout,
  normalized stderr, exit code), including glibc's five `getopt_long` fault wordings;
- the netdiff matrix: **7/7 identical** against the real GNU 3.23 on the fixture network
  (`cargo xtask netdiff hostname`), `-I` included — glibc's `getifaddrs` answers the IPv4
  group before the IPv6 one, and the walk follows that order, not the kernel's netlink dump
  order;
- all 5 upstream uutils tests ported (`cargo xtask uutils-tests hostname` → 5 ported,
  0 excluded, 0 unaccounted).

## Deliberate deviations (approved by Claude)

None beyond the three above, which the spec card itself states: §2 marks `-a` "empty with
modern resolvers", §3 puts the set paths and NIS out of scope, and §7 pitfall 2's resolver
messages are the reference's own.

- **The set paths** (`hostname NAME`, `-F FILE`, `-b`): the reference's non-root message
  (`hostname: you must be root to change the host name`, exit 1, measured) is what gvnix
  answers; as root, `hostname: setting the host name is not supported yet`, exit 1 (spec card
  §3 — an Admin action for later). `-F` follows the reference's read-first order
  (hostname.c:510-524) only for a missing file: `hostname: No such file or directory`,
  exit 1, before the root check. What differs, as measured: the reference reads an
  existing file and checks the name, so as a normal user an empty file, a comment-only
  file, an invalid name and a directory all give `hostname: the specified hostname is
  invalid` (exit 1), and an unreadable file gives `hostname: Permission denied` (exit 1);
  gvnix never reads the file and answers `hostname: you must be root to change the host
  name` (exit 1) for all of them. Same exit status in every case; setting is out of scope
  (card §3), so this deviation is approved: do not read the file.
- **NIS** (`-y`, `--yp`, `--nis`, and the `domainname` program names):
  `hostname: NIS is not supported`, exit 1 (spec card §3).
- **`-b` alone** prints the name (hostname.c:470-471: `boot` sets the type only when no name
  is available; with a name the reference prints it — measured: `-b` prints the name).

## Platform notes (spec card §6)

The nodename comes from the core's `ctx.uname()` (the `uname` template's contract): `uname(2)`
on Linux/macOS/BSD, the core's synthesis on Windows. `-I` reads the interface list through
the core's netlink door (`GVNIX_TEST_NETLINK` replays it in tests); on Windows the card asks
for the computer name and the interface list, which the same doors give. There is no
applet-owned platform code (`src/platform/` is the mandatory empty five files).

## Open questions for review

None.