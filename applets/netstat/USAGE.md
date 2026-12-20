# `netstat` usage

`netstat` prints network connections, routing tables, interface statistics and the
protocol counters of a Linux network namespace. This build implements the socket tables
(`Active Internet connections` and, once the contract gap in `CONTRACT_REQUEST.md` is closed,
`Active UNIX domain sockets`), the routing table (`-r`) and the interface table (`-i`); the
statistics, masquerade and group modes are listed under "Not answered yet". The options every
command shares (`--sql`, `--emit`, routing, ports, `explain`) are explained once in
[../USAGE.md](../USAGE.md); this page shows them on `netstat`.

## What is answered

```
netstat [-vWeenNcCF] [<Af>] -r
netstat {-V|--version|-h|--help}
netstat [-vWnNcaeol] [<Socket> ...]
netstat { [-vWeenNac] -i | [-cnNe] -M | -s [-6tuw] }
```

Every flag in that text is accepted, and the ones a socket table needs are printed as
net-tools 2.10 prints them:

| Flag | Effect |
|---|---|
| `-t`, `-u`, `-x` | the TCP, UDP and UNIX tables |
| `-a` | both listening and non-listening sockets |
| `-l` | listening sockets only |
| `-n` | addresses and ports numeric (`--numeric-hosts`, `--numeric-ports`, `--numeric-users` and `--symbolic` for the three halves separately) |
| `-e`, `-ee` | the `User` and `Inode` columns; `--extend` |
| `-p`, `--programs` | the `PID/Program name` column |
| `-W`, `--wide` | no width limit on the two address columns |
| `-v`, `--verbose` | accepted; net-tools 2.10 adds nothing to these tables |
| `-o`, `--timers` | the timer column of `-e`'s table |
| `-4`, `-6`, `-A <af>`, `--inet`, `--inet6`, `--unix`, `--tcp`, `--udp`, `--raw` | family and protocol selection |
| `-Z`, `--context` | accepted; no SELinux context is kept, so `-` |
| `-c`, `-F`, `-N`, `-C`, `-d`, `-h`, `-2`, `-f <proto>` | accepted and ignored, as net-tools does for the tables it does not read here |
| `-h`, `--help` | the usage text on stdout and the address-family list on stderr |
| `-V`, `--version` | net-tools' version text, then `(gvnix netstat 0.1.0, api-0.119)` |

A `<Socket>` operand (`-i`'s address filters, netstat's `<Af>` selectors) is parsed and
accepted; net-tools 2.10 uses them for the tables this build does not print yet.

Two mode flags together (`-r -i`, `-s -r`, ...) are netstat's `usage(E_OPTERR)`: the usage
text and the family list on stderr, exit 3, and no `<prog>:` prefix, because that path never
reaches getopt's own message. An unknown address family (`-A bogus`) answers
`` Unknown address family `bogus'. `` on stderr with exit 1, as `aftrans_opt` does.

## Structured

`netstat` lowers to the core's socket table, so every row carries typed fields -- the same
ones `ss` reports (`gvnix netstat --describe`): `netid`, `family`, `state`, `recv_q`,
`send_q`, `local_addr`, `local_port`, `remote_addr`, `remote_port`, `iface`, `uid`, `user`,
`inode`, `cookie`, `v6only`, `peer_inode`, `pid`, `program`, `fd`, `timer`, `retrans`,
`rtt`, `cwnd`, `rmem`, `wmem` and the rest.

```sh
gvnix netstat -tln --emit jsonl                       # one JSON object per listening socket
gvnix netstat -tan --sql "WHERE state = 'LISTEN'"     # netstat's own layout, filtered
gvnix netstat -tln --select netid,state,local_port    # four fields, tab-separated
gvnix netstat -tln --out_K="local_port = 2222" --port K=file:ssh.txt   # route a subset to a file
```

## Snapshots: new listeners

`netstat` rows are the core's socket rows, keyed as `ss`'s. See the shared guide's §13 (`../USAGE.md`) for where snapshots live (`u:`/`s:`) and the diff rows' fields.

```sh
gvnix netstat -tln --snapshot listen                          # the listening TCP sockets now
gvnix netstat -tln --diff listen --sql "WHERE change = 'added'"   # a socket that started listening since
```

## Not answered yet

`NOTES.md` and `CONTRACT_REQUEST.md` record why, and which gate covers each:

- `-s`, `-M`, `-g` -- the SNMP counters, the masquerade table and the multicast group table.
- `-r -6` against net-tools: the v6 route table's `Ref`/`Use` columns and its `e` (expired)
  flag are live kernel counters a netlink dump does not carry (`CONTRACT_REQUEST.md` 4).
- The UNIX socket rows' `RefCnt` is a fallback, not the kernel's `sk_refcnt`, which
  `sock_diag` does not report (`CONTRACT_REQUEST.md` 1).
