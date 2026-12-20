# `netstat` — Applet Spec Card

| Key | Value |
|---|---|
| Owner | Qwen |
| Milestone | M5.6 |
| Kind | Source |
| Input | None |
| Output | Rows |
| Compatible with (`gnu_ref`) | net-tools 2.10 |
| Upstream (`upstream`) | fresh |
| Platforms | Linux and Android in the pilot (others build; `Unsupported` at run time) |
| `bounded_memory` | false |
| Input ports (`AppletMeta.inputs`) | none |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

The name people type on macOS, Windows and the BSDs, and on Linux hosts of habit: a thin
**text front end** over the rows `ss` and `ip` already have (01 M5.6, decided 2026-11-20).
No new row source: sockets are `ss`'s `net.socket@1`, the routing table (`-r`) is `ip`'s
`net.route@1`, the interface table (`-i`) is `ip`'s `net.link@1` counters. So
`netstat -tlnp --sql "WHERE local_port < 1024"` and `ss -tlnp --sql …` give the same rows;
only the text differs, which is net-tools 2.10's.

`bounded_memory` is false: the tables are read whole, as netstat reads `/proc/net/*`.

## 1.1 Upstream reuse (08 §1.1)

- **Source:** none (no uutils `netstat`). Fresh over the core (`ctx.sockets`,
  `ctx.socket_owners`, `ctx.links`, `ctx.routes`, `gvnix_applet_api::net`), and **reuse
  `applets/ss` and `applets/ip` where they already solve it**: the family/kind options,
  the default socket set, service and host names from `/etc/services` and `/etc/hosts`, the
  route and link decoding. Copy (do not depend on another applet's crate: 04 §6) and say
  so in `UPSTREAM.md`: "fresh: no uutils upstream; parts adapted from applets/ss and
  applets/ip (file, function)".
- **Reference to read:** net-tools 2.10's `netstat.c` (`tcp_do_one`, `udp_do_one`,
  `unix_do_one`, `prg_cache_*`, the headers in `prg_cache_load` and `main`), `lib/inet_gr.c`
  and `lib/inet6_gr.c` (`-r`), `lib/interface.c` (`-i`), from
  `https://sourceforge.net/projects/net-tools/files/net-tools-2.10.tar.xz` into scratch.
  Behaviour is measured with `cargo xtask netdiff netstat`, never assumed.
- **Tests:** none upstream.

## 2. Flags — in scope

| Flag / operand | Meaning / notes |
|---|---|
| `-t, --tcp` / `-u, --udp` / `-x, --unix` | socket kinds; none given: TCP, UDP and unix (raw is §3), each kind its own table with its own heading (§7.1) |
| `-4` / `-6`, `-A FAMILY`, `--inet`, `--inet6`, `--unix` | address families (`-A inet,unix`, comma lists as netstat) |
| `-a, --all` / `-l, --listening` | all sockets / listeners only (default: non-listening; §7.1 for UDP) |
| `-n, --numeric`; `--numeric-hosts`, `--numeric-ports` | no names. Without them: ports from `/etc/services`, hosts from `/etc/hosts` only (no DNS in the pilot, NOTES.md), routes' `default` |
| `-p, --program` | the `PID/Program name` column (`ctx.socket_owners`, Lookup); its width and `-` for an unknown owner, and the stderr notice when not root (§7.4) |
| `-e, --extend` | once: `User` and `Inode` columns; twice (`-ee`) the same here (measure: net-tools adds nothing for TCP at `-ee` in 2.10) |
| `-W, --wide` | no truncation of addresses (§7.2) |
| `-r, --route` | the kernel routing table, main table only (§7.5); with `-6` the IPv6 table |
| `-i, --interfaces` | the interface table (§7.6) |
| `-v, --verbose` | measure; at least accepted |
| `-h, --help`, `-V, --version` | gvnix's usual help and banner |

G11's help-listing check is waived for `netstat` (owner 2026-12-10, job 334): `--help` is
net-tools 2.10's usage text byte for byte, and that text names the long family options
only as `--<af>` with a list of families, not `--inet`, `--inet6` or `--unix` one by one.
They are accepted all the same (`--<af>`, `-A <af>`) and USAGE.md shows them. Only that
check is waived; the rest of G11 applies.

## 3. Flags — out of scope (pilot)

Refuse with `UsageError::unsupported` naming the flag: `-s, --statistics` (the
`/proc/net/snmp` tables: a later version), `-c, --continuous` (an unbounded refresh; a
later version with `unbounded`), `-g, --groups`, `-M, --masquerade`, `-o, --timers`,
`-C, --cache`, `-F, --fib` (the default anyway: accept `-F`, refuse `-C`), `-Z, --context`,
`-w, --raw`, `-U, --udplite`, `-N, --symbolic`, `-S, --sctp`, `-ie`/`-i -e` (ifconfig's long form: a later version), other address families
(`--ax25`, `--ipx`, `--netrom`, `--ddp`, `--bluetooth`).

## 4. Schema

| Mode | Schema (docs/04) |
|---|---|
| sockets (default, `-t -u -x …`) | `net.socket@1` (`net::SOCKET`, api-0.100), as `ss` |
| `-r` | `net.route@1` (`net::ROUTE`), as `ip route` |
| `-i` | `net.link@1` (`net::LINK`) with the rx/tx counters, as `ip -s link` |

`describe` picks the schema of the mode, as `ip` does per object. One stage prints one
mode; `-r -i` together is netstat's usage error (exit 3, §7.10).

### 4.1 Field activation (`present` mask)

All fields of the mode's schema; Lookup fields (`pid`, `program`, `users`) only with `-p`
or when the query names them.

### 4.2 Plan lowering

Kinds and families choose the `SockWant`; `-l`/`-a`/the default lower to a predicate on
`state` (as `ss`); `-r`'s main-table choice is a predicate on `table`. `--sql` sees the
rows after them.

### 4.3 Pushdown support

Kinds and families are pushed down to the request (`SockWant`), as `ss`.

## 5. Actions

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| always | `netstat.read` | Read | none |

## 6. Platform notes

As `ss` and `ip`: `ctx.sockets()`, `ctx.links()`, `ctx.routes()` are Linux/Android; off
them `Unsupported` is printed as `netstat: <the message>`, exit 1. The five
`src/platform/` files are mandatory (04 §6). macOS/BSD/Windows `netstat` are F7.

## 7. Pitfalls (net-tools 2.10 behaviours to match; measured 2026-12-02 in the netdiff fixture network)

1. **Tables and headings.** Each kind prints its own heading and column line:
   `Active Internet connections (servers and established)` with `-a`, `(only servers)`
   with `-l`, `(w/o servers)` by default; then `Active UNIX domain sockets (…)` with the
   same three endings. TCP before UDP (and the v4 file before v6: `tcp` rows, then `tcp6`).
   Columns: `Proto Recv-Q Send-Q Local Address           Foreign Address         State      `
   (note the trailing spaces); unix: `Proto RefCnt Flags       Type       State         I-Node   Path`.
2. **Addresses.** `-n`: `:::2222` and `:::*` for v6 any (not `[::]`); without `-n`:
   `[::]:ubtest`, `[::]:*`, `localhost:52106`. A v4-mapped v6 socket prints as v4 under
   `tcp6` (`127.0.0.1:2222`). Addresses are cut to fit 23 columns unless `-W`
   (`netstat.c`'s `--wide` logic: the host part is trimmed, the port kept).
3. **UDP state** is empty (the column padded), `ESTABLISHED` only for a connected UDP
   socket (measure); UDP listeners appear with `-a`/`-l`, not by default.
4. **`-p`.** Header `PID/Program name` after `State` (`-e` columns come first: `User`,
   `Inode`); the value `PID/comm` left-aligned in 19 columns, `-` when the owner is not
   known. Not root: netstat prints to **stderr** `(Not all processes could be identified,
   non-owned process info\n will not be shown, you would have to be root to see it all.)`
   once, before the table; root (the container) does not. `-e`'s `User` is the name, or the
   uid with `-n`/`--numeric-users`.
5. **Unix columns `RefCnt` and `Flags`** (`[ ACC ]` for a listener, `[ ]`, `[ W ]`, `[ N ]`)
   come from `/proc/net/unix`, which `sock_diag` does not carry. Read them through the
   core's proc file access (`GVNIX_TEST_PROC` covers `/proc/net`, 01 M5.6); if no `ctx`
   call gives them, write CONTRACT_REQUEST.md for one (Claude adds it) and print what the
   core has meanwhile (NOTES.md). Abstract names print with `@`.
6. **Row order** is the kernel's `/proc/net/tcp` (`tcp6`, `unix`) order. `sock_diag`'s
   dump order may differ: measure on the fixture; if it does, sort as `/proc/net/*` would
   (listening hash, then established, by bucket) only if that can be derived from the rows;
   otherwise the netdiff cases sort both sides (`sort: true`, as `ss`'s matrix does) and
   NOTES.md says so.
7. **`-r` (IPv4).** `Kernel IP routing table`, then
   `Destination     Gateway         Genmask         Flags   MSS Window  irtt Iface`; main
   table only (table 100 is not shown); `U`/`G`/`H`/`R`/`D`/`M`/`!` flags; `irtt` is the
   route's `rtt` in ms (`80` for the fixture's `rtt 80ms`); a blackhole route's `Iface` is
   `*`. Without `-n`: `default` for `0.0.0.0/0` and names from `/etc/hosts` and
   `/etc/networks` only. Multipath routes print their first hop only (measured:
   `198.18.0.0 10.9.0.254 … d0`).
8. **`-r -6`.** `Kernel IPv6 routing table`, columns
   `Destination                    Next Hop                   Flag Met Ref  Use If`, local
   and multicast routes included (`::1/128 … Un 0 5 0 lo`, `ff00::/8`, the `!n -1` unreachable
   `::/0` rows on `lo`), every next hop of a multipath route on its own line, `e` for an
   expiring route (`UGe`). The `Ref` column is the route's reference count: mask it in the
   matrix if it moves.
9. **`-i`.** `Kernel Interface table`, then
   `Iface             MTU    RX-OK RX-ERR RX-DRP RX-OVR    TX-OK TX-ERR TX-DRP TX-OVR Flg`;
   one row per link with an address alias as its own row (`d0:sec  1400  - no statistics
   available -  BORU`); `RX-OVR`/`TX-OVR` are `rx_fifo_errors`/`tx_fifo_errors` (measure
   against `lib/interface.c`); `Flg` letters `B`roadcast `L`oopback `M`ulticast `O` (NOARP)
   `P`ointopoint `R`unning `U`p, in netstat's order. A link that is down is listed only
   with `-a` (measured: `-ia` adds `d1  1500 … BO`, in ifindex order before the aliases).
10. **Exit codes** (measured): 0 normally. An unknown option (`--bogus`, and `-T`, which
    2.10 does not have) prints getopt's line (`netstat: unrecognized option '--bogus'`,
    `netstat: invalid option -- 'T'`) and netstat's whole usage text to **stderr**, exit
    **3**; `-r -i` together prints the usage, exit 3. A flag netstat has but §3 refuses is
    gvnix's `unsupported` (exit 2).

## 8. Required golden cases

Text goldens read the recording `applets/ss/tests/fixtures/net.txt` (copy it to
`applets/netstat/tests/fixtures/`, with `GVNIX_TEST_NETLINK`) and a process fixture for
`-p`; net-tools cannot read either, so they are `skip_gnu` with the expectation taken from
netstat in the same network (the live comparison is G5's netdiff).

| Case id | What it covers | Suite |
|---|---|---|
| `netstat-default` | no options (TCP, UDP, unix tables) | text |
| `netstat-tan` | TCP, all, numeric | text |
| `netstat-ta` | names (`[::]:ubtest`, `localhost`) | text |
| `netstat-tln` | listeners | text |
| `netstat-uan` | UDP | text |
| `netstat-xa` | unix: RefCnt, Flags, paths | text |
| `netstat-tlnp` | `-p` columns | text |
| `netstat-tanee` | `-e` columns | text |
| `netstat-W` | `-W` on a long v6 address | text |
| `netstat-rn` | v4 routes | text |
| `netstat-r` | v4 routes with names | text |
| `netstat-rn6` | v6 routes | text |
| `netstat-i` | the interface table | text |
| `netstat-s-refused` | `-s` refused, naming the flag | errors |
| `netstat-bad-option` | an unknown option: usage, exit code | errors |
| `netstat-rows-equal-ss` | `netstat -tuan --sql "SELECT …"` = `ss -tuan --sql "SELECT …"` | structured |

The scaffold also generates the standard cases below; fill them in, don't delete them:

- errors (G8): `netstat-err-usage`, `netstat-auth-denied`, plus one `netstat-actions-<n>` case per row of §5
- structured (G6): `netstat-jsonl`, `netstat-describe`, `netstat-sql-1`, `netstat-sql-2`, `netstat-select`, `netstat-route`, `netstat-unknown-field`
- pipeline (G7): `netstat-middle-stage`, `netstat-early-close`, `netstat-bounded-mem`, `netstat-pipefail`, `netstat-cancel`, `netstat-panic-isolation`

## 9. GNU differential matrix (G5)

`cargo xtask netdiff netstat` (the reference image pins net-tools 2.10, 2026-12-02):
`applets/netstat/tests/netdiff.yaml` with every in-scope flag alone and in pairs
(`-t -u -x` × `-a -l` default × `-n` × `-p` × `-e`, `-4`/`-6`/`-A`, `-W`, `-r`, `-rn`,
`-rn -6`, `-i`), masks only for values that change between two runs (`Ref`/`Use` of `-r -6`,
counters of `-i`, inode numbers if the setup's own sockets differ). `differ=0` is required.

## 10. Benchmarks (G10)

- `netstat -tan` on the live host: ≤ 1.5× net-tools.
- `netstat -tuan` with 5 000 extra TCP listeners opened by the bench's setup: ≤ 1.5×
  (netstat parses `/proc/net/tcp` text; ours is the netlink dump), and peak RSS within the
  usual limit.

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
