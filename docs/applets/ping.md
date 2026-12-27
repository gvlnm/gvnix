# `ping` — Applet Spec Card

| Key | Value |
|---|---|
| Owner | Qwen |
| Milestone | M6 |
| Kind | Source |
| Input | None |
| Output | Rows |
| Compatible with (`gnu_ref`) | iputils 20240117 |
| Upstream (`upstream`) | fresh |
| Platforms | Linux and Android, Windows (elsewhere `Unsupported` at run time) |
| `bounded_memory` | true |
| Input ports (`AppletMeta.inputs`) | none |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

ICMP echo to one host (owner, 2026-11-20; release 0.1's M6-lite, 2026-12-02): iputils'
lines and summary as text, and one row per probe plus a summary row as data, so
`ping -c 5 db --sql "WHERE status <> 'ok'"` or `ping -c 100 h --emit jsonl` work. No
privileges asked for: the core's unprivileged ICMP socket (api-0.113, `ctx.pinger`); where the
kernel refuses it, a raw socket, as iputils does, which opens only for a process that already
has `CAP_NET_RAW`, such as `sudo gvnix ping` (owner 2026-12-08, api-0.138). The gvnix binary
carries no capability.

`bounded_memory` is true: only the running statistics are kept (min, max, sum, sum of
squares, counts), never the rows.

## 1.1 Upstream reuse (08 §1.1)

- **Source:** none (no uutils `ping`). Fresh over `ctx.pinger(v6, ttl)` and
  `gvnix_applet_api::net::{Pinger, Echo, ping_open_error_text}` (api-0.113: read the row in
  docs/04 and `crates/gvnix-sys/src/net/ping.rs`). Name resolution: `std::net::ToSocketAddrs`
  (`(host, 0)`), the system resolver. `UPSTREAM.md` says "fresh: no uutils upstream".
- **Reference to read:** iputils 20240117 `ping/ping.c`, `ping/ping_common.c`
  (`main_loop`, `finish`, `pr_echo_reply`, the statistics), from
  `https://github.com/iputils/iputils/archive/refs/tags/20240117.tar.gz` into scratch.
  Behaviour is measured with `cargo xtask netdiff ping`, never assumed.
- **Tests:** none upstream.

## 2. Flags — in scope

| Flag / operand | Meaning / notes |
|---|---|
| `HOST` | a name or an address; exactly one (iputils' usage error otherwise) |
| `-c COUNT` | stop after COUNT replies or timeouts (without it: until `^C` or `-w`) |
| `-i INTERVAL` | seconds between probes, fractional (default 1) |
| `-W TIMEOUT` | seconds to wait for each reply (default 10, as iputils with `-c`/`-w`: measure) |
| `-w DEADLINE` | stop after DEADLINE seconds whatever was sent (pitfall 4) |
| `-s SIZE` | data bytes (default 56): `100(128) bytes of data`, replies of `108 bytes` |
| `-t TTL` | outgoing TTL / hop limit (`ctx.pinger(v6, Some(ttl))`) |
| `-4` / `-6` | the family; without them, the address the name resolves to first |
| `-n` | no reverse names in reply lines (the pilot never resolves reverse names: `-n` changes nothing but is accepted; NOTES.md) |
| `-q` | only the header and the summary |
| `-D` | `[EPOCH.MICROS]` before each reply line |
| `-O` | `no answer yet for icmp_seq=N` when a probe's reply is late |

## 3. Flags — out of scope (pilot)

Refuse with `UsageError::unsupported` naming the flag: `-f` (flood), `-a`, `-A`, `-b`,
`-B`, `-d`, `-e`, `-F`, `-h` (it is help: gvnix's usual help, measure), `-I`, `-l`, `-L`,
`-m`, `-M`, `-N`, `-p`, `-Q`, `-r`, `-R`, `-S`, `-T`, `-U`, `-v`.

`-V` is in scope (owner 2026-12-08, api-0.137): iputils prints its version, so ping prints
the core's text, `gvnix_applet_api::version_text(&META)` (first line `ping from gvnix (iputils
compatible) 20240117`), exit 0. iputils has no `--version`: it stays an unrecognized option.

## 4. Schema

`net.ping@1`, a new schema in the applet's `schema.rs`:

| Field | Type | Cost | Meaning |
|---|---|---|---|
| `kind` | Str | Free | `probe` or `summary` |
| `seq` | U64 | Free | the probe's `icmp_seq` (summary: none) |
| `host` | Str | Free | HOST as given |
| `addr` | Str | Free | the address pinged |
| `bytes` | U64 | Free | reply bytes (ICMP header included: 64 for `-s 56`) |
| `ttl` | U64 | Free | the reply's TTL / hop limit |
| `rtt` | Dur | Free | round trip (probe); average (summary) |
| `status` | Str | Free | `ok`, `timeout` (probe); `ok`, `loss` (summary: any probe lost) |
| `sent`, `received` | U64 | Free | summary only |
| `loss_pct` | F64 | Free | summary only |
| `rtt_min`, `rtt_max`, `rtt_mdev` | Dur | Free | summary only (`mdev` as iputils computes it) |

Fields that do not apply to a row are `Absent`. The text output is iputils' (§7), from
the same rows.

### 4.1 Field activation (`present` mask)

All fields present.

### 4.2 Plan lowering

`-c N` is a limit on the source; `--sql` sees the rows (a `WHERE status = 'timeout'`
filter does not change what is sent).

### 4.3 Pushdown support

None.

## 5. Actions

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| always | `ping.probe` | Net | `Host(HOST)` |

## 6. Platform notes

`ctx.pinger` is Linux/Android (api-0.113) and Windows (api-0.159, every user); elsewhere `ping: <the message>`, exit 2. On a
host whose `net.ipv4.ping_group_range` excludes the user (the CI host's is `1 0`), the socket is
refused: print `ping: ` + `net::ping_open_error_text(&e)` and exit 2. The five
`src/platform/` files are mandatory (04 §6).

## 7. Pitfalls (iputils 20240117, measured 2026-12-02 in the netdiff fixture network)

1. **Header.** IPv4: `PING 10.9.0.1 (10.9.0.1) 56(84) bytes of data.` (data and data + 28);
   IPv6: `PING ::1 (::1) 56 data bytes`. A name: `PING localhost (127.0.0.1) …`.
2. **Reply lines.** `64 bytes from 10.9.0.1: icmp_seq=1 ttl=64 time=0.052 ms`; with a name:
   `64 bytes from localhost (127.0.0.1): …`. Times: three decimals under 100 ms, then fewer
   (read `pr_echo_reply` and measure: `time=12.3 ms`, `time=123 ms`).
3. **Summary.** A blank line, `--- HOST ping statistics ---`, `N packets transmitted, M
   received, P% packet loss, time Tms`, and when anything was received `rtt min/avg/max/mdev
   = a/b/c/d ms`; with no replies a blank line instead of the rtt line. `-q` prints the header
   and the summary only.
4. **`-w DEADLINE`** wins over `-c`: `-c 3 -i 0.2 -w 1` to a host that does not answer sent
   5 probes in 831 ms. `-c` alone with no answer: `-c 2 -W 1` sent 2, `time 1021ms`.
5. **`-O`:** `no answer yet for icmp_seq=1` printed when the next probe goes out without an
   answer to this one. **`-D`:** `[1796226266.418959] 64 bytes from …`.
6. **Exit codes.** 0: at least one reply (with `-c`, iputils: all? measure `-c 3` with one
   reply lost); 1: no reply; 2: an error (`ping: nosuchhost: Temporary failure in name
   resolution` with no DNS in the namespace; `ping: connect: Invalid argument` for an address
   behind a blackhole route, 203.0.113.0/24 in the fixture).
7. **`time`** in the summary is the wall time from the first send to the end, in ms
   (mask it in the netdiff matrix, with every `time=` and the rtt line's numbers: they vary).
8. **`^C`** prints the summary and exits as iputils does (measure: 0 with replies, 1 without);
   the core's cancel flag (`ctx.cancelled()`) is how the applet learns of it.

## 8. Required golden cases

Goldens cannot ping (the golden runner has no network namespace); they test the parts that
need no network, and G5's `cargo xtask netdiff ping` tests the rest against iputils.

| Case id | What it covers | Suite |
|---|---|---|
| `ping-no-host` | no operand: iputils' usage text, exit 2 | errors |
| `ping-two-hosts` | two operands: usage, exit 2 | errors |
| `ping-bad-count` | `-c 0`, `-c x`: iputils' message | errors |
| `ping-unsupported` | `-f` refused, naming it | errors |
| `ping-describe` | the schema | structured |

The scaffold also generates the standard cases below; fill them in, don't delete them (a
case that needs the network is `skip_gnu` with `GVNIX_TEST_*` unavailable: mark it with the
reason, Claude reviews):

- errors (G8): `ping-err-usage`, `ping-auth-denied`, plus one `ping-actions-<n>` case per row of §5
- structured (G6): `ping-jsonl`, `ping-describe`, `ping-sql-1`, `ping-sql-2`, `ping-select`, `ping-route`, `ping-unknown-field`
- pipeline (G7): `ping-middle-stage`, `ping-early-close`, `ping-bounded-mem`, `ping-pipefail`, `ping-cancel`, `ping-panic-isolation`

## 9. GNU differential matrix (G5)

`cargo xtask netdiff ping`: `applets/ping/tests/netdiff.yaml`, run in the fixture network
(xtask/src/netdiff.rs: `ping_group_range` and `NET_RAW` are set for this, 2026-12-02).
Rows: a host that answers (`10.9.0.1`, `127.0.0.1`, `::1`, `localhost`), one that does not
(`10.9.0.99`, with `-W 1`), a missing name, the blackhole address, each flag of §2 alone and
the meaningful pairs (`-c -i -w`, `-c -O`, `-q -c`, `-s -t`, `-D`), masks for the varying
numbers (pitfall 7). `differ=0` is required.

## 10. Benchmarks (G10)

`ping -c 20 -i 0.01 127.0.0.1` in the namespace: wall within 1.5× iputils, RSS within the usual
limit (`wall_recorded_only` if the interval dominates: measure).

## 11. Allowed extra dependencies

None beyond `gvnix-applet-api` and its re-exports.

## 12. Gate checklist

Copy this into the PR. Every box must be checked (or marked n/a/waived exactly as stated here).

| Gate | Applies | Status |
|---|---|---|
| G0 Spec ready | required | [ ] |
| G1 Build (Linux + check Win/macOS) | required | [ ] |
| G2 Lint & conventions | required | [ ] |
| G3 Unit tests + ≥85% coverage | required | [ ] |
| G4 Golden text | required (no-network cases) | [ ] |
| G5 GNU compatibility (netdiff; no upstream tests) | required | [ ] |
| G6 Structured / SQL / routing | required | [ ] |
| G7 Pipeline & threading | required | [ ] |
| G8 Errors, exit codes, actions, auth | required | [ ] |
| G9 Robustness & fuzz (600 s) | required | [ ] |
| G10 Performance & memory | required | [ ] |
| G11 Docs | required | [ ] |
| G12 Review (Claude) | required | [ ] |
