# Changelog — `ip`

## 0.1.2 — Windows (api-0.159)

- **`ip addr`, `ip link`, `ip route` and `ip neigh` run on Windows**, with the names Windows shows for the
  interfaces (`Ethernet 2`). The routes to the computer's own, broadcast and multicast addresses are in
  the table `local`, as on Linux.
- Nothing changes on Linux.

## 0.1.1 (2026-11-30)

- Routes print their metrics (`mtu lock 1300 rtt 80ms initcwnd 10 congctl cubic`,
  `hoplimit 64`), the route cache info's `expires Nsec`, and multipath next hops
  (`nexthop via … dev … weight N`), as `print_rta_metrics`, `print_rta_cacheinfo` and
  `print_rta_multipath` do, in text and JSON (api-0.103). Found on the reference host: `ip -6 route`'s
  router-advertised routes carry `expires` and `hoplimit`.
- `route show dev X` matches a route's own output device only, not its next hops (as ip).

## 0.1.0 (2026-11-30)

- First version (M5.6): iproute2 6.1.0's `ip`, read-only: `link`, `address`, `route`,
  `neighbour` with `show`/`list`, every prefix ip accepts, `-4 -6 -f -br -o -s -d -j -p -V`,
  and the selectors of spec card §2. Text, `-j` and `-j -p` through one port of
  iproute2's print layer. Rows are `net.link@1`, `net.addr@1`, `net.route@1`,
  `net.neigh@1` (api-0.100–0.102).
