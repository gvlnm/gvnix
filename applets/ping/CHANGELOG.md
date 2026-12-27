# `ping` changelog

## 0.1.4 — Windows (api-0.159)

- **`ping` runs on Windows**, without administrator rights. An ICMP error from a router on the way counts
  as no answer there, and IPv6 answers have no `ttl`.
- Nothing changes on Linux.

## 0.1.3 — unreleased

- The unit tests no longer touch DNS (job 350, 2026-12-11): under `GVNIX_TEST_PING`, a name
  is answered by a fake resolver in `run.rs` — a literal is itself, `GVNIX_TEST_RESOLVE`
  (`name=addr[,addr…]`, the hook curl uses, api-0.118) answers that name, `name=again` is
  glibc's `EAI_AGAIN` text, any other name is `EAI_NONAME` — so `999.999.999.999` yields
  "Name or service not known" on every host. CI once got "Temporary failure in name
  resolution" for it from the host's resolver (staging bfe5cd61) and only a retry passed;
  the resolver failure texts are now pinned hermetically, exit 2, empty stdout as before.

## 0.1.2 — unreleased

- Name-lookup errors print in glibc's words on every build (job 339, 2026-12-10): `gai_text`
  takes its text from the core's `error_text`, which (core 2026-12-10) maps std's resolver
  errors to glibc's `gai_strerror` on Linux whatever libc gvnix is linked with. The arm64
  image is a musl build and printed "Name does not resolve" where iputils (and the x86-64
  image) print "Name or service not known"; `ping 256.1.1.1` now agrees on both.

## 0.1.1 — unreleased

- `-V` prints the version, as iputils' does: the core's text, first line `ping from gvnix
  (iputils compatible) 20240117` (owner 2026-12-08: the reference's options take precedence;
  api-0.137). It was refused as out of scope. `--version` stays unrecognized, as in iputils.

## 0.1.0 — unreleased

- Initial implementation (fresh, no upstream port — see UPSTREAM.md): ICMP echo over
  the core's `Pinger` (SOCK_DGRAM, unprivileged where `ping_group_range` allows).
- In-scope flags (card §2): `-4`, `-6`, `-c COUNT`, `-i INTERVAL`, `-s SIZE`, `-t TTL`,
  `-W TIMEOUT`, `-w DEADLINE`, `-q`, `-D`, `-n` (accepted, no effect), `-O`,
  plus multiple operands (last pinged, the rest source-route hops).
- Refused with the Try line (card §3): `-f`, `-a`, `-A`, `-b`, `-B`, `-d`, `-e`, `-F`,
  `-h`, `-I`, `-l`, `-L`, `-m`, `-M`, `-N`, `-p`, `-Q`, `-r`, `-R`, `-S`, `-T`, `-U`,
  `-v`, `-V`, plus `-C`, `-H`, `-?` (iputils optstring letters the card's list does not
  name; NOTES.md).
- Rows output (card §4): one `probe` row per reply or timeout plus one
  `summary` row; 14 fields, all free, `bounded_memory: true` (running stats only).
  Duplicate replies are counted and printed `(DUP!)` (iputils' `rcvd_tbl`);
  the header and `-O`'s `no answer yet` lines are `net.ping.event@1` side rows
  (text-only structure, never in `--sql`/`--emit`).
- Text output matching iputils 20240117: the header, the reply line with the four
  `time=` tiers and the `timing` gate (`-s 0` prints no time), the `no answer yet`
  line, and `finish()`'s statistics block including the final newline and the
  `, +N duplicates` tier; exit codes 0/1
  per `finish()`'s predicate, 2 for usage.
- Actions: `ping.probe` (Net, one `Host` resource per operand).
- `--help`: gvnix's own page (every in-scope option, exit 0; G11/USAGE.md). iputils has
  no `--help`; `-h` stays out of scope (NOTES.md difference 12).
- Socket before resolver: `run()` opens the echo socket before it resolves, GNU's order
  (`ping.c:601-606` before `:656`), so a host that refuses unprivileged ICMP exits 2 at
  the open instead of spending the resolver's retry budget first (the deep stage's G9
  finding — PR.md "Deep stage round 1").
- Tests: the golden suites (errors, structured, pipeline, text, edge) — the row suites
  run under the core's `GVNIX_TEST_PING=answer` fake (api-0.117, NOTES.md deviation 3) so
  they need no socket — the netdiff matrix (10 cases, 0 differences against iputils
  20240117), and the G10 bench from card §10.