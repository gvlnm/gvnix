# `ip` usage

`gvnix ip` is iproute2 6.1.0's `ip` for looking, not changing: interfaces, their
addresses, routes and neighbours, printed exactly as ip prints them (text, `-j`,
`-j -p`), and every interface, address, route and neighbour is a row of typed fields you
can filter, sort, route and reformat. The options every command shares (`--sql`,
`--emit`, routing, ports, `explain`) are explained once in [../USAGE.md](../USAGE.md);
this page shows them on `ip`.

The examples below ran over the test network's recording (`tests/fixtures/net.txt`).

## 1. As iproute2 `ip`

```sh
gvnix ip link                     # interfaces (ip l)
gvnix ip addr                     # with their addresses (ip a, ip a s)
gvnix ip route                    # the main table, IPv4 (ip r)
gvnix ip -6 route                 # the main table, IPv6
gvnix ip route show table all     # every table: main, local, 100, …
gvnix ip neigh                    # ARP/NDP entries (ip n)
gvnix ip -br addr                 # one line per interface
gvnix ip -br link                 # name, state, MAC, flags
gvnix ip -o addr                  # one line per address
gvnix ip -s link                  # with counters (-s -s: error counters)
gvnix ip -d link                  # with details (kind, addrgenmode, queues)
gvnix ip -j addr                  # iproute2's JSON; -j -p indents it
gvnix ip -4 addr show dev d0      # one interface, IPv4 only
gvnix ip addr show scope link     # link-local addresses
gvnix ip addr show label 'd0*'    # by label (a glob)
gvnix ip link show type veth      # by kind; up: only those up
gvnix ip route show table all type local    # by type; proto, scope, dev too
gvnix ip neigh show nud stale     # by state
```

```text
$ gvnix ip -br addr
lo               UNKNOWN        127.0.0.1/8 ::1/128 
d0               UNKNOWN        10.9.0.1/24 10.9.0.2/24 2001:db8:9::1/64 fe80::ff:fe00:d0/64 
v1@v0            UP             10.10.0.2/30 fe80::ff:fe00:a1/64 
v0@v1            UP             10.10.0.1/30 fe80::ff:fe00:a0/64 
d1               DOWN           
$ gvnix ip route
10.9.0.0/24 dev d0 proto kernel scope link src 10.9.0.1 
10.10.0.0/30 dev v0 proto kernel scope link src 10.10.0.1 
10.10.0.0/30 dev v1 proto kernel scope link src 10.10.0.2 
192.0.2.0/24 via 10.9.0.254 dev d0 metric 50 
blackhole 203.0.113.0/24 
```

## 2. Rows

Each object has its own rows: `net.link@1`, `net.addr@1` (one row per address),
`net.route@1`, `net.neigh@1`. `gvnix help ip --schema link` lists the fields.

```text
$ gvnix ip route show table all --sql "SELECT dst, dev, table WHERE type = 'local' AND family = 'inet' ORDER BY dst"
10.10.0.1	v0	local
10.10.0.2	v1	local
10.9.0.1	d0	local
10.9.0.2	d0	local
127.0.0.0/8	lo	local
127.0.0.1	lo	local
```

```sh
gvnix ip -br addr --select ifname,local                 # the exit gate's form
gvnix ip addr --emit jsonl --sql "SELECT ifname, count(*) AS n GROUP BY ifname"   # an address count per interface
gvnix ip route --out_K="protocol = 'kernel'" --port K=file:kernel-routes.txt      # kernel routes go to kernel-routes.txt
gvnix ip link --sql "WHERE operstate = 'DOWN'"          # in ip's own layout
```

## 3. Snapshots: addresses and routes

Rows are keyed by interface, address or route. See the shared guide's §13 (`../USAGE.md`) for where snapshots live (`u:`/`s:`) and the diff rows' fields.

```sh
gvnix ip addr --snapshot addrs                                # every address now
gvnix ip addr --diff addrs                                    # an address added or removed since
gvnix ip route --snapshot routes                              # the routing table now
gvnix ip route --diff routes --fail-on-change                 # exit 1 when a route changed
```

## 4. Not yet

Changing anything (`ip link set`, `ip addr add`, `ip route add`, `flush`, `get`, …),
other objects (`rule`, `netns`, `monitor`, …), `-r`, `-h`, `-c`, `-t`, `-n`, `-batch`, and
the kind-specific details of `-d` (bridge, vlan, …): see NOTES.md.
