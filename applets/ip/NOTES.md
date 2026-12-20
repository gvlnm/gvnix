# `ip` notes

iproute2 6.1.0 is the reference. The live comparison is `cargo xtask netdiff ip`
(tests/netdiff.yaml: 144 command lines and 5 `ip -j` oracle cases on the fixture network,
0 different); `src/iproute2_cases.rs` replays iproute2's own output for 140 of them over a
recording made in the same container run (tests/fixtures/net.txt, expect.txt).

How it is built: `pr.rs` is iproute2's print layer (`print_*(PRINT_ANY, key, fmt, v)`,
`json_writer`), so text, `-j` and `-j -p` come from one path, as in ip. The rows decide what
is printed and in what order (`--sql` filters them); the formatter (`text.rs`) prints each
row as ip would, taking a link's details from the links the run kept (`Stash`).

## Known differences from GNU

1. **Kind-specific details.** `ip -d link` prints a link kind's own data (bridge, vlan,
   vxlan, bond, … `IFLA_INFO_DATA`, through each kind's `print_opt`); gvnix prints the kind
   and the generic details only. A host with a docker bridge shows the difference on
   `docker0`. Kinds without their own printer (veth, dummy) match.
2. **Route attributes not printed:** `RTA_ENCAP` (lightweight tunnels), `nhid`, MPLS `via`
   and `newdst`, `RTA_FLOW` realms, the route cache's `error`/`users`/`used`/`age`.
3. **Not shown:** VF info, XDP programs, `proto_down`, link events, the netns *name* of a
   peer (`link-netns NAME`: gvnix prints `link-netnsid N`, as ip does when the id has no
   name).
4. **IPv6 tables.** iproute2 treats IPv6 as one table until it has seen a v6 route outside
   `main` (`ip6_multiple_tables`); every current kernel has v6 routes in `local`, so gvnix
   always compares tables.
5. **`--sql` on `ip addr`'s text.** A link without any address is printed as ip prints it
   (its block, no addresses), even when a query filtered the address rows.
6. **Neighbour order** is the kernel's hash order, which can change between two dumps;
   two runs of ip itself can differ.

## Deliberate deviations (approved by Claude)

- Read-only (owner, 2026-11-20): every changing command (`add`, `del`, `set`, `change`,
  `replace`, `flush`, `save`, `restore`, `get`, …) and every object outside link, address,
  route and neighbour is refused: `option 'link add' is not supported by gvnix yet`, exit 1.
  `ip link s` is `set` in iproute2's order, so it is refused too.
- Options outside the pilot are refused the same way: `-r`, `-h`/`-human`, `-iec`, `-t`,
  `-ts`, `-c`/`-color`, `-b`/`-batch`, `-force`, `-n`/`-netns`, `-N`, `-a`, `-l`, `-rc`,
  `-echo`, `-M`, `-B`, `-family mpls|bridge`. Route selectors beyond `table dev oif proto
  scope type` (`to`, `root`, `match`, `exact`, `via`, `src`, `tos`, `metric`, `cached`,
  `vrf`, `iif`, `mark`, `realms`) and address prefixes (`to 10.0.0.0/8`) too.
- `--help` (exactly) is gvnix's help on stdout; ip's `-help`, `ip help` and `ip OBJECT help`
  are ip's usage on stderr, exit 255, byte for byte.
