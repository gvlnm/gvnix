# `netstat` notes

## Known differences from GNU

1. **The UNIX table's `RefCnt`.** It is `/proc/net/unix`'s first column, `sk_refcnt`, which
   `sock_diag` does not report; the core reads it from `/proc/net/unix` since api-0.115
   (`SockInfo::refcnt`). Only when that is unreadable (a recording from before api-0.115) does
   the row print the usual count for its shape (2 listening, 3 connected, else 1), not a
   reading (`run.rs` `refcnt`; corrected at merge, 2026-12-05).
2. **The route and interface tables print; the statistics modes do not.** `-r`, `-rn`,
   `-r -6` and `-i` are laid out per net-tools' `lib/inet_gr.c`, `lib/inet6_gr.c` and
   `lib/interface.c`, printed from `RunCtx::routes()` and `RunCtx::links()`; the goldens
   `netstat-r`, `-rn`, `-rn6` and `-i` are recorded from the fixture network. The `-r -6`
   netdiff case is out until the contract carries `/proc/net/ipv6_route`'s `Ref`/`Use` and
   the expired flag (CONTRACT_REQUEST.md §4). `-s`, `-M` and `-g` read `/proc/net/snmp`, the
   multicast store and the ip_vs store, which no ctx call exposes: they exit 0 with no output.
3. **`--version` says two things.** net-tools 2.10's five lines, then `(gvnix netstat 0.1.1,
   api-0.111)` (the `ss` applet's line, so the two front ends tell the same story). The
   golden expects both.
4. **A listener's `Send-Q` is 0, not its backlog.** `tcp_do_one` reads `/proc/net/tcp`, whose
   `tx_queue` of a listening socket is 0; `sock_diag` reports the accept backlog in
   `idiag_wqueue`. Printing the backlog would make `netstat -t -l` differ from the reference on
   every listener, so the row prints 0 (`CONTRACT_REQUEST.md` §2).
5. **`--u` lists one fewer possibility than GNU's does.** GNU's `longopts` carries `unix`
   twice (the `AFTRANS_OPTS` entry and the `<Socket>` word's own), so `--u` is
   `'--unix' '--udp' '--udplite' '--unix'`; clap forbids one long name on two arguments,
   so gvnix lists `'--udp' '--udplite' '--unix'`. Both are ambiguous, exit 3, with the same
   usage text; every other abbreviation GNU's table produces matches (`--a --i --l --r --t
   --v`, measured).

## Deliberate deviations (approved by Claude)

1. **`--help` once named the long family options; 0.1.1 retracted it.** The spec card
   (docs/applets/netstat.md §2) lists `--inet`, `--inet6` and `--unix` as in-scope
   spellings, and G11 requires `--help` to list every in-scope option, which net-tools'
   own text does not. One extra line followed net-tools' last option line: `  <AF>=long
   names, as this build accepts them: --inet, --inet6, --unix`. 0.1.1
   measured that line against the reference build and made the
   usage text GNU's byte for byte: the line is gone from every path that prints the usage,
   and G11's help-listing check is waived for `netstat` on the card instead.

## Benchmarks (G10)

`cargo xtask bench netstat` in a gate slot, at the tip that merged main's core fix
`db5fed5a` (`sock_diag` asks only the real TCP states, CONTRACT_REQUEST.md §5):

| Row | ours | GNU | ratio (limit x1.5) | RSS (limit 2× + 8 MiB) |
|---|---|---|---|---|
| `netstat -tan` | 14.27 ms (x1.33 raw, x1.29 less 0.417 ms start-up) | 10.76 ms | **x1.33** | 7168 KiB vs 2048 KiB (limit 12288 KiB) |
| `netstat -tuan` | 14.33 ms (x1.32 raw, x1.28 less 0.418 ms start-up) | 10.86 ms | **x1.32** | 7424 KiB vs 2048 KiB (limit 12288 KiB) |

Both rows PASS. Before the core fix the same run measured x1.66–x1.68 (job 188's deep
stage) and failed; CONTRACT_REQUEST.md §5 has the measurement that identified the
`idiag_states` mask as the cause.

## Open questions for review

1. **`-p` in a golden needs a process fixture that belongs to the recording.** The capture in
   `tests/golden/text.yaml`'s `netstat-tlnp` uses `tests/fixtures/proc`, whose two `socat`
   directories hold `socket:[…]` links to the listener inodes of `tests/fixtures/net.txt`.
   Those inode numbers are the recording's, so the fixture is tied to that one `net.txt`; a
   re-record invalidates it. `ss`'s fixture is tied the same way.
2. **`-T` prints the INET header and no rows.** net-tools 2.10's AX.25 table is empty in the
   fixture network (measured), so the case is indistinguishable from `-a` there; it is left
   out of both `tests/golden/text.yaml` and `tests/netdiff.yaml` rather than claimed as a
   feature.
3. **`-W`'s column width.** `Wide` drops the 22-column cap on the two address columns only;
   the rest of the row keeps net-tools' fixed widths, which is what the reference prints.
