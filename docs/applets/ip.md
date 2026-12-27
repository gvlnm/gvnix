# `ip` — Applet Spec Card

| Key | Value |
|---|---|
| Owner | Claude |
| Milestone | M5.6 |
| Kind | Source |
| Input | None |
| Output | Rows |
| Compatible with (`gnu_ref`) | iproute2 6.1.0 |
| Upstream (`upstream`) | fresh |
| Platforms | Linux and Android, Windows (elsewhere `Unsupported` at run time) |
| `bounded_memory` | false |
| Input ports (`AppletMeta.inputs`) | none |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Show network interfaces, addresses, routes and neighbours, **read-only** in the pilot
(owner, 2026-11-20): `ip [OPTIONS] OBJECT [show|list] [SELECTORS]`. It is also the
reference for an object/command grammar with iproute2's prefix matching (`ip a`, `ip r s`).
The rows are the shared `net.link@1`, `net.addr@1`, `net.route@1`, `net.neigh@1`
(`gvnix_applet_api::net`, api-0.100): `describe` picks the schema of the object named, so
each object's rows are stable for this applet's version (01 §6.3: arguments change only the
presence mask within an object's schema).

`bounded_memory` is false: an object's table is read whole, as ip reads it.

## 1.1 Upstream reuse (08 §1.1)

- **Source:** none: there is no uutils `ip`. Fresh implementation over the core. Reference:
  iproute2 6.1.0's `ip/ip.c`, `ipaddress.c` (`print_linkinfo`, `print_addrinfo`, the brief
  forms), `iproute.c` (`print_route`), `ipneigh.c`, `lib/utils.c` (`matches`), measured with
  `cargo xtask netdiff ip`.
- **Tests:** none upstream.

## 2. Flags — in scope

| Flag / operand | Meaning / notes |
|---|---|
| `OBJECT` | `link`, `address`/`addr`, `route`, `neighbour`/`neighbor`; any prefix iproute2 accepts (`l`, `a`, `r`, `n`, `ro`, …: its `matches()`, first match in ip.c's table order) |
| `COMMAND` | `show`, `list`, `lst` (and prefixes); none given: show |
| `-4` / `-6` / `-f, -family inet\|inet6\|link` | address family |
| `-br, -brief` | the brief tables (`link`, `address`; `neigh` and `route` as ip 6.1 does) |
| `-o, -oneline` | one record per line, the line breaks as `\` |
| `-s, -stats, -statistics` | `link`/`addr` counters (once; `-s -s` measured, else refused) |
| `-d, -details` | link details (`promiscuity`, `minmtu`, kind, `addrgenmode`, queue counts, gso/tso/gro) |
| `-j, -json` / `-p, -pretty` | iproute2's own JSON as text (key order and omissions as ip prints them); `-p` its pretty form. `--emit jsonl` gives gvnix's rows instead |
| link selectors | `dev NAME` or `NAME`, `up`, `type KIND` |
| addr selectors | `dev NAME` or `NAME`, `up`, `scope SCOPE`, `label PATTERN` (measure the pattern rule) |
| route selectors | `table ID\|NAME\|all\|main\|local`, `dev NAME`, `proto PROTO`, `scope SCOPE`, `type TYPE`; with `dev`, `dev X` is left out of each line (as ip) |
| neigh selectors | `dev NAME` (then `dev X` is left out), `nud STATE`, `to ADDRESS` (or a bare address) |

## 3. Flags — out of scope (pilot)

Every command that changes state: `add`, `del`/`delete`, `set`, `change`, `replace`,
`append`, `flush`, `save`, `restore`, `prepend`, `test`, `get` (`route get` and `neigh
get` ask the kernel to resolve: later), and every other object (`rule`, `maddr`, `mroute`,
`tunnel`, `netns`, `xfrm`, `monitor`, …): refused with `UsageError::unsupported` naming the
command or object. Options `-batch`, `-force`, `-n`/`-netns`, `-c`/`-color`, `-t`/
`-timestamp`, `-r`/`-resolve`, `-a`/`-all`, `-rc`/`-rcvbuf`, `-l`/`-loops`, `-h`/`-human`,
`-iec`.

## 4. Schema

| Object | Schema (docs/04 api-0.100) |
|---|---|
| `link` | `net.link@1` (`net::LINK`) |
| `address` | `net.addr@1` (`net::ADDR`): one row per address; `-j`'s `addr_info` nesting is text only |
| `route` | `net.route@1` (`net::ROUTE`) |
| `neighbour` | `net.neigh@1` (`net::NEIGH`) |

### 4.1 Field activation (`present` mask)

All fields of the object's schema; the Lookup ones (`ifname` of an address, `dev`,
`table`, `protocol`, `group`, `link`, `master`) are filled, since ip's text needs them.

### 4.2 Plan lowering

The selectors are predicates over the rows (as ip filters its dump); `--sql` sees the rows
after them.

### 4.3 Pushdown support

None: each object is one dump.

## 5. Actions

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| always | `ip.read` | Read | none |

## 6. Platform notes

`ctx.links()` and the other network calls (api-0.100) answer on Linux and Android, and
on Windows (api-0.159) in Linux's numbers; elsewhere they are
`Unsupported`: print `ip: <the message>` and exit 1. The five `src/platform/` files are
mandatory (04 §6).

## 7. Pitfalls (iproute2 behaviours to match; measured in the fixture network)

1. **Exit codes and messages.** No object or `ip help`: the usage on stderr, exit 255.
   `Object "foo" is unknown, try "ip help".` exit 1. `Command "bogus" is unknown, try "ip
   link help".` exit 255. `Device "nosuch" does not exist.` exit 1. `Option "-Z" is
   unknown, try "ip -help".` exit 255. `Error: argument "nosuch" is wrong: table id value
   is invalid` (and a blank line) exit 255.
2. **Defaults.** `ip route` is table main, IPv4 only; `ip -6 route` the same for v6;
   `table all` lists v4 then v6. A route's line leaves out `type` when unicast, `table`
   when main, `proto` when boot, `scope` when global (`universe`), and `dev X` under a `dev`
   selector; v6 routes end with `pref medium` and no trailing space.
3. **Names.** `link@peer` for a link with `IFLA_LINK` (`v0@v1`), `@ifN` / `@NONE` when the
   peer is elsewhere; NO-CARRIER first in the flags of a link that is up without carrier.
4. **`ip addr`** prints each link's block then its addresses, `valid_lft forever` for
   `u32::MAX`; v6 lines carry a trailing space after the flags (`scope link `).
5. **JSON.** `-j` is one array on one line; keys in print order (`ifindex`, `link`,
   `ifname`, …); a route's `flags: []` always; `-p` indents as iproute2's json_writer.
6. **Brief.** Name padded to 16, state to 14 (`%-16s %-14s`), each address with a space
   after it, a trailing space at the end of the line.

## 8. Required golden cases

Text goldens read a recording (`GVNIX_TEST_NETLINK: fixtures/net.txt`, made with `cargo
xtask net-record`), `skip_gnu` with the text taken from iproute2 in the same network (the
live comparison is G5's netdiff).

| Case id | What it covers | Suite |
|---|---|---|
| `ip-link` | each object | text |
| `ip-addr` | each object | text |
| `ip-route` | each object | text |
| `ip-neigh` | each object | text |
| `ip-prefix` | `ip a`, `ip r s`, `ip l` | text |
| `ip-br-addr` | brief | text |
| `ip-br-link` | brief | text |
| `ip-o-addr` | oneline | text |
| `ip-s-link` | stats, details | text |
| `ip-d-link` | stats, details | text |
| `ip-j-link` | JSON | text |
| `ip-j-addr` | JSON | text |
| `ip-j-route` | JSON | text |
| `ip-route-table-all` | route selectors | text |
| `ip-route-dev` | route selectors | text |
| `ip-unknown-object` | errors | errors |
| `ip-unknown-device` | errors | errors |
| `ip-mutating` | errors | errors |

The scaffold also generates the standard cases below; fill them in, don't delete them:

- errors (G8): `ip-err-usage`, `ip-auth-denied`, plus one `ip-actions-<n>` case per row of §5
- structured (G6): `ip-jsonl`, `ip-describe`, `ip-sql-1`, `ip-sql-2`, `ip-select`, `ip-route`, `ip-unknown-field`
- pipeline (G7): `ip-middle-stage`, `ip-early-close`, `ip-bounded-mem`, `ip-pipefail`, `ip-cancel`, `ip-panic-isolation`

## 9. GNU differential matrix (G5)

`cargo xtask netdiff ip` with `applets/ip/tests/netdiff.yaml`: each object with each
option alone and in pairs, each selector; `differ=0`. **The JSON oracle** (01 M5.6): for
each object, gvnix's rows (`--emit jsonl`) equal `ip -j`'s objects field for field (the
`addr_info` entries flattened), checked in the same container.

## 10. Benchmarks (G10)

- `ip addr` and `ip route show table all` on the live host: ≤ 1.5× iproute2.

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
| G5 GNU compatibility (netdiff + JSON oracle; no upstream tests) | required | [ ] |
| G6 Structured / SQL / routing | required | [ ] |
| G7 Pipeline & threading | required | [ ] |
| G8 Errors, exit codes, actions, auth | required | [ ] |
| G9 Robustness & fuzz (600 s) | required | [ ] |
| G10 Performance & memory | required | [ ] |
| G11 Docs | required | [ ] |
| G12 Review (Claude) | required | [ ] |
