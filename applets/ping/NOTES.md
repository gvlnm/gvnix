# `ping` notes

## Known differences from GNU

Measured on the reference host (iputils 20240117 as the reference, `cargo xtask netdiff ping` and
`cargo xtask gnu-run ping`), with the dev binary. The netdiff matrix (9 cases) is green
with 0 differences; everything below is what it does not cover.

1. **Name-resolution error text.** For a name that does not resolve, GNU prints
   `ping: <host>: Temporary failure in name resolution` (glibc's `EAI_AGAIN` text on
   the host's resolver); the pilot resolves through Rust's `ToSocketAddrs` and prints
   `ping: <host>: Name or service not known` (`EAI_NONAME`). Both are `gai_strerror`
   texts; which one a given bad name produces depends on the resolver's state. The
   exit code (2) and the `ping: <host>: ` prefix match. This is why the
   `ping-two-hosts` golden is `skip_gnu` with a reason in its header.
2. **The reply line's name is the operand as given.** GNU's `_pr_addr` reverse-resolves
   the reply address and prints `name (addr)` when the name differs from the address;
   with `-n` it stays numeric. The pilot never reverse-resolves, so a numeric target and
   `localhost` (whose reverse name equals the operand's family) print identically — the
   netdiff `ping-loopback` and `ping-localhost` cases confirm — but a target whose
   operand name differs from its PTR record would differ. `-n` is accepted and has no
   effect, because the pilot is always in the `-n` state.
3. **The header prints at start, as a side row.** iputils prints
   `PING {host} ({addr}) …` before the first probe (`ping.c:1026`, before `setup()`);
   the pilot prints it as the first thing `drive()` does — as a `net.ping.event@1` row
   (structure, not data), so `--sql`/`--select`/`--emit` never see it and the text
   formatter renders it. iputils has no structured mode; the split is the schema-first
   pipeline's.
4. **Out-of-scope flags are refused in the card's list order.** GNU's getopt reports the
   first unknown letter in command-line order; the pilot scans its `OUT_OF_SCOPE` list
   (card §3's order) and refuses the first match. `ping -f -z` says `-f` in the pilot and
   `-z` (unknown letter) in GNU. The refusal itself (`option '-f' is not supported by
   gvnix yet` + the Try line, exit 1) matches the merged applets' precedent.
5. **A duplicate reply is counted, but its trip time is not counted twice.** iputils
   keeps an answered-seq bitmap (`rcvd_tbl`, ping.h:111) and counts `nrepeats`: the
   second reply for an answered seq prints its line with ` (DUP!)` after it
   (ping_common.c:828) and the summary carries `, +N duplicates` (:886). The pilot does
   the same: the row is `status = 'dup'`, and the summary's tier sits before `, +N
   errors` in `finish()`'s order. One gap remains: iputils reads the reply's send time
   from the raw packet, while the core `Echo` carries no timestamp — so a dup line has
   no `time=` tier and the rtt stats keep the first reply's only. Over SOCK_DGRAM ICMP
   the kernel delivers each reply once per seq, so the state needs a test fake to reach
   (the applet's fake makes every reply twice).
6. **Transport errors raise the errors counter without iputils' warning line.** iputils
   surfaces a send failure through the socket error queue: `ping4_receive_error_msg`
   (ping.c:1394) prints `local error: {strerror}` — or
   `local error: message too long, mtu=%u` for `EMSGSIZE` — and raises `nerrors`. The
   pilot raises the same counter (a failed send or receive shows up as `, +N errors` in
   the summary) but prints no `local error: …` line: the core `Pinger`'s error carries
   no errno detail to name it with.
7. **No `(truncated)` tier.** iputils prints ` (truncated)` when a reply is shorter than
   `datalen + 8`; over SOCK_DGRAM the kernel only delivers whole echo replies, so the
   tier is unreachable in the pilot.
8. **No `ipg/ewma` line.** iputils prints it when `nreceived && !interval` (or `-f`/`-A`)
   and more than one probe went out. `-f`/`-A` are out of scope (card §3), and the
   interval-less modes that reach the line are root-only there: an interval under 2 ms is
   refused for a non-root user (`setup()`, ping_common.c:488-490) — and gvnix is always
   unprivileged, so `-i 0` and `-i 0.001` exit 2 with `ping: cannot flood, minimal
   interval for user must be >= 2 ms, use -i 0.002 (or higher)` exactly as iputils does
   (the 10 ms `MIN_INTERVAL_MS` pacing behind `-i 0` was measured as root in the container
   and never applies here). The `ipg/ewma` line itself is not printed.
9. **The `-D` timestamp is taken when the row reaches the formatter**, not when the
   packet is received. With one row per probe the two are microseconds apart; under a
   slow consumer they can drift by the consumer's pace.
10. **Exit code 130 around `^C` is the core's, not the applet's.** The card's pitfall 8
    (iputils exits 0 or 1 after `^C`, never 130) is the applet's own status, and the
    pilot keeps it: `run()` returns `Status::OK`/`code(1)` and prints the summary. The
    pipeline runner overlays any SIGINT with `Status::cancelled()` (130) —
    `gvnix-runner`'s `aggregate()` — the way a shell reports `^C`. The `ping-cancel`
    golden expects 130 and checks the summary is still printed.
11. **The refusal list is a superset of the card's.** Card §3 names 24 letters; the
    pilot also refuses `-C` (iputils' `opt_connect_sk`), `-H` (`opt_force_lookup`) and
    `-?` (getopt's error letter), because they are in iputils' optstring
    (`ping.c:366`) and in no in-scope table. GNU accepts `-C`/`-H` silently; the pilot
    refuses them with the Try line like every other out-of-scope letter.
12. **`--help` exists; iputils has no such flag.** `gvnix ping --help` prints the command's
    own page (every in-scope option, exit 0 — G11's user-page rule, `USAGE.md`). It is a
    long-only clap flag the applet defines itself; `-h` stays out of scope and refused.
    The netdiff matrix never passes `--help`, so iputils' side is unaffected.
13. **The socket-open failure text is the core's, not GNU's.** On a host that refuses
    unprivileged ICMP, and a process without `CAP_NET_RAW` (api-0.138: the core then tries a
    raw socket, as iputils does), the pilot prints `ping: ` + `net::ping_open_error_text(&e)` —
    the core's wording, which names `net.ipv4.ping_group_range` and `CAP_NET_RAW` — and exits 2, exactly as
    card §6 prescribes. iputils prints two lines of its own (`socktype: SOCK_DGRAM`,
    `socket: Permission denied`, ping.c:191-196) with the same exit 2. The case is in
    neither the netdiff matrix (the fixture namespace allows ICMP) nor a golden (the
    golden runner's host policy is not something the applet can rely on); the gated unit
    test `a_name_target_stops_at_the_socket_when_icmp_is_refused` pins the pilot's side
    on the hosts that refuse.

## Deliberate deviations (for Claude's review)

1. **The card's §8 table rows `ping-no-host` and `ping-two-hosts` disagree with the
   measured reference.**
   - The table says `ping-no-host`: "iputils' usage text, exit 2". Measured (twice, via
     `cargo xtask gnu-run ping`): iputils exits **1** (`ping: usage error: Destination
     address required`). The golden expects the measured 1, and the harness compares it
     against live GNU, so the table's "exit 2" cannot hold.
   - The table says `ping-two-hosts`: "two operands: usage, exit 2". iputils does not
     treat two operands as a usage error: the last operand is pinged and the others are
     source-route hops (card §7 says exactly this, and `ping.c`'s `main` parses them
     that way). The pilot follows iputils and card §7; the golden's exit 2 comes from
     the second operand (`256.1.1.1`) failing to resolve, not from operand count.
2. **A G9 generated edge case hangs for any faithful ping.** `edge-huge operands
   2147483647 1` (the generated suite's `V 1` shape): the target is `1`, which
   `inet_aton` reads as `0.0.0.1`, and on the host `0.0.0.1` is routable
   (`ip route get 0.0.0.1` → `via 192.168.1.1`). With no `-c` the run is infinite by
   design — GNU ping does the same on the host (measured: `timeout 8` kills the pilot
   with rc=124 and no output; `0.0.0.1` never answers). The generated suite's premise
   ("output is cut at 1 MiB, so a streaming applet stops on EPIPE") needs an applet that
   finishes or streams a megabyte; ping at one reply per second streams ~60 bytes per
   second and never finishes. Inside the netdiff container the same arguments exit 2
   (`connect` to `0.0.0.1` gets `EACCES` there — the fixture netns has no route), which
   is why netdiff does not see it. On a host that refuses unprivileged ICMP (`1 0` — CI)
   the reordered run exits 2 at the socket open before any probe, so the case passes
   there; the hang is specific to hosts that allow it (the host's current `0 2147483647`),
   where the same class shows up in the local fuzz too (a `fuzz_args` artifact that is
   the single byte `7` → `0.0.0.7`, dead, no `-c`). Per docs/05-gates.md ("if you believe
   a test is wrong, write the reason here and leave it for Claude's review") this is left
   unfixed: G9 is the deep gate, the fast gates are unaffected, and no applet-side
   change can make an infinite ping finite without breaking card §7.
3. **(Retired in review round 1, item 13.)** The goldens' row cases used to run under
   the applet's own `GVNIX_TEST_PING_FAKE` hook. Since api-0.117
   (`GVNIX_TEST_PING=answer|silent|dup|lossy`) `RunCtx::pinger` returns the core's fake,
   so the applet's fake is gone: every golden row case sets `GVNIX_TEST_PING` in the
   stage env, and the behaviour tests drive `run()` over `Pinger::fake` — the same
   dependency the hook had (the golden runner's host policy is not something the applet
   can rely on: the host's `ping_group_range` has flip-flopped during this PR's lifetime,
   and CI is `1 0`). What the real socket prints stays covered where a socket is
   allowed: netdiff (G5, the fixture namespace sets `ping_group_range`) and the unit
   tests that open a real socket when the host allows it.
4. **(Retired in review round 1, item 14.)** `run.rs` and `text.rs` used to read the
   clocks through type aliases (`use std::time::Instant as Clock`,
   `use std::time::SystemTime as WallClock`) because the only sanctioned clock, `ctx.now()`,
   was pinned at the stage start while `Pinger::recv` demands live instants. Since
   api-0.117 `RunCtx::monotonic()` and `RunCtx::wall_clock()` are the live clocks, and
   the aliases are gone: every read in `run.rs` is `ctx.monotonic()`, and `-D`'s stamp
   comes from `ctx.wall_clock()` — `run()` reconfigures the text formatter with a
   context-bound clock before any row flows, because the trait hook `text_formatter`
   has no `RunCtx`.
5. **The second family's socket is opened lazily, and its failure stops the run.**
   iputils opens both socket families before resolving (ping.c:601-606: sock4 unless
   `-6`, requisite only under `-4`; sock6 unless `-4`, requisite only when sock4 failed)
   and keeps both open from the start. On a host where one family's datagram socket is
   refused it limits the resolved family to the surviving socket (ping.c:618-624): a
   target with no record of the surviving family exits 2 with `Address family for
   hostname not supported` (ping.c:672), and a target with one pings through the
   surviving socket. The pilot opens the family it resolves to — v6 under `-6`, v4
   otherwise — and the other family only when the resolved address needs it; an open
   failing there exits 2 with the core's text. The two agree on exit 2 in the
   `EAI_ADDRFAMILY` case; the pilot's text is the open error's, and the "pings through
   the surviving socket" case needs a host whose v4 and v6 datagram sockets disagree
   (`net.ipv4.ping_group_range` vs `net.ipv6.ping_group_range`) plus a dual-stack name —
   no gate reaches it (netdiff's fixture namespace allows both families).

## Open questions for review

- (retired in review round 1: `-i` under 2 ms is refused for unprivileged users, the same
  as iputils — the `ipg/ewma` line's flood-mode premise cannot occur.)
- (retired in review round 1: the clock aliases, deviation 4 — api-0.117's
  `RunCtx::monotonic()`/`wall_clock()` answered the question.)
- The name-resolution text (difference 1): worth matching GNU's `EAI_AGAIN`-first
  ordering by probing the resolver, or is the pilot's `ToSocketAddrs` text acceptable?