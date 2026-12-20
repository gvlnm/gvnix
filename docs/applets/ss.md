# `ss` — Applet Spec Card

| Key | Value |
|---|---|
| Owner | Qwen |
| Milestone | M5.6 |
| Kind | Source |
| Input | None |
| Output | Rows |
| Compatible with (`gnu_ref`) | iproute2 6.1.0 |
| Upstream (`upstream`) | fresh |
| Platforms | Linux and Android in the pilot (others build; `Unsupported` at run time) |
| `bounded_memory` | false |
| Input ports (`AppletMeta.inputs`) | none |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

List sockets: TCP, UDP and unix (raw with `-w` once the core reads them, §3), with
iproute2's columns, filters and detail lines. The rows are the shared `net.socket@1`
(`gvnix_applet_api::net::SOCKET`), so `ss -tlnp --sql "WHERE local_port < 1024"` works and a
later `netstat` front end prints the same rows its own way (01 M5.6).

`bounded_memory` is false: a host's socket table is read whole, as ss reads it.

## 1.1 Upstream reuse (08 §1.1)

- **Source:** none: there is no uutils `ss`. Fresh implementation over the core
  (`ctx.sockets`, `ctx.socket_owners`, `ctx.sockstat`, `gvnix_applet_api::net`). `UPSTREAM.md`
  says "fresh: no uutils upstream" (01 M5.6).
- **Reference to read:** iproute2 6.1.0's `misc/ss.c` (download
  `https://mirrors.edge.kernel.org/pub/linux/utils/net/iproute2/iproute2-6.1.0.tar.xz`
  into scratch): the column layout (`render_*`, `field_*`), `tcp_show_info`, the `-s`
  summary, the filter grammar (`ssfilter.y`). Behaviour is measured with `cargo xtask
  netdiff ss`, never assumed.
- **Tests:** none upstream.

## 2. Flags — in scope

| Flag / operand | Meaning / notes |
|---|---|
| `-t, --tcp` / `-u, --udp` / `-x, --unix` | socket kinds (none given: all of them, as ss) |
| `-4, --ipv4` / `-6, --ipv6` | families; `-f, --family=inet\|inet6\|unix` the same; `-A, --query=QUERY` with `all, inet, tcp, udp, unix, unix_stream, unix_dgram, unix_seqpacket` (and `!` negation as ss) |
| `-a, --all` / `-l, --listening` | all states / listeners only (default: connected and non-listening) |
| `-n, --numeric` | no service names; without it ports are named from `/etc/services` (Lookup) |
| `-r, --resolve` | host names from `/etc/hosts` only (no DNS in the pilot: NOTES.md says so) |
| `-p, --processes` | `users:(("prog",pid=N,fd=M),…)` (`ctx.socket_owners`, Lookup) |
| `-e, --extended` | `uid:` (when not the caller's … measure), `ino:`, `sk:` (the cookie, hex), `cgroup:` (§7.5), `<->` / `-->` / `<--` shutdown marks |
| `-m, --memory` | `skmem:(r…,rb…,t…,tb…,f…,w…,o…,bl…,d…)` |
| `-o, --options` | `timer:(NAME,TIME,RETRANS)`, ss's time format (§7.3) |
| `-i, --info` | the tcp_info line (`TcpInfo::parse`), as `tcp_show_info` prints it |
| `-s, --summary` | the summary (`ctx.sockstat` + the socket counts), §7.4 |
| `-H, --no-header` | |
| `FILTER` | `state STATE…` / `exclude STATE…` (names and ss's groups `all`, `connected`, `synchronized`, `bucket`, `big`), and `sport`/`dport`/`src`/`dst` comparisons with `=`/`==`/`!=`/`<`/`>`/`<=`/`>=` (also `eq`, `ne`, `lt`, `gt`, `le`, `ge`), joined by `and`/`or`/`not`/`!` and parentheses (`'( dport = :ssh or sport = :ssh )'`). It lowers to the plan as a predicate over the rows (§4.2) |

## 3. Flags — out of scope (pilot)

Refuse with `UsageError::unsupported`: `-w/--raw`, `-0/--packet`, `-S/--sctp`,
`-d/--dccp`, `--tipc`, `--vsock`, `--xdp`, `-M/--mptcp`, `-b/--bpf`, `-K/--kill`, `-E/--events`,
`-Z/-z/--context`, `-N/--net`, `-D/--diag`, `-F/--filter` (a file), `--inet-sockopt`,
`-O/--oneline` (measure first; move it to §2 if cheap), `-T/--threads`, `--cgroup`; filter
terms beyond §2 (`dev`, `fwmark`, `cgroup`, `autobound`, address prefixes with `/len` …
measure each and refuse those not done) with the same error naming the term.

## 4. Schema

`gvnix_applet_api::net::SOCKET` (`net.socket@1`, docs/04 api-0.100), unchanged. The Lookup
fields are filled only when the query names them (`users`, `pid`, `program`, `fd` also with
`-p`; `timer`, `rtt`, … also with `-o`/`-i`/`-m`).

### 4.1 Field activation (`present` mask)

All fields present; Lookup ones `Absent` unless asked for (by an option or the query).

### 4.2 Plan lowering

- The kind and family options choose the `SockWant` (only those sockets are asked for).
- `-l`/`-a`/the default and `state`/`exclude` lower to a predicate on `state`; the
  `sport`/`dport`/`src`/`dst` terms to predicates on `local_port`, `remote_port`,
  `local_addr`, `remote_addr`. `--sql` sees the rows after them.

### 4.3 Pushdown support

Kinds and families are pushed down to the request (`SockWant`); everything else filters
rows.

## 5. Actions

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| always | `ss.read` | Read | none |

## 6. Platform notes

`ctx.sockets()` (api-0.100). Off Linux and Android it is `Unsupported`: print
`ss: <the message>` and exit 1 (measure ss's code for a failed netlink dump and use it).
The five `src/platform/` files are mandatory (04 §6).

## 7. Pitfalls (iproute2 behaviours to match; measured in the fixture network)

1. **Columns.** ss sizes its columns to the terminal (`COLUMNS`, else 80) and to the
   widest value, and the `Process` column header is glued to `Peer Address:Port` when
   ports are names (`Peer Address:PortProcess`). Reproduce `render_calc_width` exactly;
   netdiff runs with `COLUMNS=200`, goldens set `COLUMNS` themselves.
2. **Addresses.** `*` for any address (v4, and a dual-stack `[::]`: `v6only` false); `[::]`
   for v6-only; `[addr]:port` for v6; `%dev` after a bound address (`127.0.0.53%lo:53`);
   `*` for a peer port of 0. Unix: the path (or `@abstract`, `*` unnamed) and the inode in
   the port column; the peer inode, `0` for none.
3. **Times** (`-o`, `-i`): ss prints `ms` under 1 s with up to 3 decimals, `sec`, `min`,
   and `lastsnd:` etc. in ms; read `print_ms_timer` / `tcp_show_info`.
4. **`-s`**: `Total:` (sockstat `sockets used`), the TCP line (`estab`, `closed`,
   `orphaned`, `timewait` from sockstat and the socket counts), and the
   `Transport Total IP IPv6` table with tabs, as measured:
   ```
   Total: 36
   TCP:   61 (estab 2, closed 57, orphaned 0, timewait 0)

   Transport Total     IP        IPv6
   RAW	  0         0         0
   ```
5. **`cgroup:`** (`-e`): ss turns the cgroup id into a path by walking the cgroup2 mount
   (`/sys/fs/cgroup`); in the container it is `/`. Do the same with `ctx` file calls
   (the id is the cgroup directory's inode on cgroup2); if that is not possible within the
   API, write CONTRACT_REQUEST.md and print the id meanwhile (NOTES.md).
6. **Exit codes**: 0 normally; an unknown option is getopt's message, the usage text and
   exit **255**; a filter that does not parse prints ss's two lines (`Error: "x" does not
   look like a port.` / `Cannot parse dst/src address.`) and exits **1**.
7. **Default set**: without `-a`/`-l`, ss shows connected and non-listening sockets of
   every kind, unix included, and UDP sockets only when connected; measure each kind.

## 8. Required golden cases

Text goldens read a recording (`GVNIX_TEST_NETLINK`, made with `cargo xtask net-record
applets/ss/tests/fixtures/net.txt`) and a process fixture (`GVNIX_TEST_PROC`, for `-p` and
`-s`); iproute2 cannot read either, so they are `skip_gnu` with the expectation taken from
ss's output in the same network (the live comparison is G5's netdiff).

| Case id | What it covers | Suite |
|---|---|---|
| `ss-default` | no options | text |
| `ss-tan` | each kind, all states | text |
| `ss-uan` | each kind, all states | text |
| `ss-xan` | each kind, all states | text |
| `ss-tln` | listeners, numeric and named | text |
| `ss-tl` | listeners, numeric and named | text |
| `ss-tlnp` | `-p` | text |
| `ss-e` | the detail lines | text |
| `ss-m` | the detail lines | text |
| `ss-o` | the detail lines | text |
| `ss-i` | the detail lines | text |
| `ss-s` | the summary | text |
| `ss-H` | no header | text |
| `ss-filter-state` | the filter grammar | text |
| `ss-filter-port` | the filter grammar | text |
| `ss-filter-expr` | the filter grammar | text |
| `ss-filter-bad` | a filter that does not parse: exit 1 | errors |

The scaffold also generates the standard cases below; fill them in, don't delete them:

- errors (G8): `ss-err-usage`, `ss-auth-denied`, plus one `ss-actions-<n>` case per row of §5
- structured (G6): `ss-jsonl`, `ss-describe`, `ss-sql-1`, `ss-sql-2`, `ss-select`, `ss-route`, `ss-unknown-field`
- pipeline (G7): `ss-middle-stage`, `ss-early-close`, `ss-bounded-mem`, `ss-pipefail`, `ss-cancel`, `ss-panic-isolation`

## 9. GNU differential matrix (G5)

`cargo xtask netdiff ss` (docs/03 C56.5): move the core's draft `tests/netdiff/ss.yaml` to
`applets/ss/tests/netdiff.yaml` and add every in-scope flag alone and in pairs, every
filter form, `-p`/`-e`/`-m`/`-o`/`-i` with masks only for values that change between two
runs (timers, RTTs, rates, `lastsnd`). `differ=0` is required. Also the structured oracle:
`ss -tuxan --sql "SELECT netid, state, local_addr, local_port, remote_addr, remote_port"`
row for row against `ss -tuxanH`'s columns (a golden or a test in the netdiff run).

## 10. Benchmarks (G10)

- `ss -tan` on the live host: ≤ 1.5× iproute2.
- `ss -tuxan` with 5 000 extra TCP listeners opened by the bench's setup: ≤ 1.5×, and
  peak RSS within the usual limit.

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
| G4 Golden text | required | [ ] |
| G5 GNU compatibility (netdiff; no upstream tests) | required | [ ] |
| G6 Structured / SQL / routing | required | [ ] |
| G7 Pipeline & threading | required | [ ] |
| G8 Errors, exit codes, actions, auth | required | [ ] |
| G9 Robustness & fuzz (600 s) | required | [ ] |
| G10 Performance & memory | required | [ ] |
| G11 Docs | required | [ ] |
| G12 Review (Claude) | required | [ ] |
