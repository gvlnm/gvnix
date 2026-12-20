# `ping` usage

`gvnix ping` sends ICMP ECHO_REQUEST packets to a host exactly as iputils' `ping` does, and
gives every probe and the summary typed fields you can filter, aggregate, route and
reformat. The options every command shares (`--sql`, `--emit`, routing, ports, `explain`)
are explained once in [../USAGE.md](../USAGE.md); this page shows them on `ping`.

## 1. As iputils `ping`

```sh
gvnix ping 127.0.0.1              # until ^C, one probe a second, 56 data bytes
gvnix ping -c 4 10.9.0.1          # four probes, then the summary
gvnix ping -i 0.2 example.org     # five probes a second (fractional intervals)
gvnix ping -W 2 -c 3 203.0.113.1  # wait 2 s for each reply instead of 10
gvnix ping -w 5 example.org       # stop after 5 s whatever was sent, then the summary
gvnix ping -s 1000 -c 2 large.host  # 1000 data bytes (the reply says 1008)
gvnix ping -t 64 -6 ::1           # outgoing TTL / hop limit; -4/-6 pick the family
gvnix ping -q -c 3 10.9.0.1       # quiet: only the header and the summary
gvnix ping -D -c 2 10.9.0.1       # [EPOCH.MICROS] before each line
gvnix ping -O -c 5 -W 3 203.0.113.1  # "no answer yet for icmp_seq=N" lines
```

The exit code is iputils': 0 when every probe answered and the deadline (if any) held,
1 when a reply never came. Unprivileged: the socket is SOCK_DGRAM ICMP, so
`net.ipv4.ping_group_range` / `net.ipv6.ping_group_range` must admit you (the core names
the sysctl when it does not).

## 2. Fields

`gvnix help ping --schema` shows them; every one can be used in `--sql`, `--select`,
routes and templates. A probe row carries the first eight; a summary row the last six
(the probe's own `sent`/`received`/`loss_pct`/rtt fields are null, and vice versa).

| Field | Type | |
|---|---|---|
| `kind` | text | `probe` or `summary` |
| `seq` | u64 | the probe number, from 1 (null on the summary) |
| `host`, `addr` | text | the host as typed, the address it resolved to |
| `bytes` | u64 | reply size (null on a timeout or the summary) |
| `ttl` | u64 | the reply's TTL / hop limit (null without one) |
| `rtt` | dur | round trip in nanoseconds on a probe; the average on the summary |
| `status` | text | `ok`, `dup` or `timeout` on a probe; the summary's overall status |
| `sent`, `received` | u64 | the summary's counters |
| `loss_pct` | f64 | packet loss, percent (the summary only) |
| `rtt_min`, `rtt_max`, `rtt_mdev` | dur | the rtt statistics in nanoseconds (the summary only) |

A `dur` is nanoseconds as an integer everywhere structured (`--select`, `--emit`); the
`0.045 ms` tiers belong to the applet's own text output (§1), rendered by its formatter.

The header and the `-O` `no answer yet` lines are not rows of this schema: they are
`net.ping.event@1` side rows, text-only — `--sql`, `--select` and `--emit` never see
them.

## 3. Filter, aggregate

```sh
gvnix ping -c 10 -q 10.9.0.1 --sql "WHERE kind = 'summary'" --select sent,received,loss_pct   # the summary row: sent, received, loss
# 10       10       0
gvnix ping -c 10 10.9.0.1 --sql "WHERE kind = 'probe' AND status = 'timeout'" --select seq   # the probes that never answered, and nothing else
gvnix ping -c 20 10.9.0.1 --sql "WHERE kind = 'summary' AND loss_pct > 0"   # the summary only when something was lost
```

## 4. Other formats

```sh
gvnix ping -c 3 10.9.0.1 --emit jsonl --select kind,seq,status   # kind, seq and status as one JSON object per line
# {"kind":"probe","seq":1,"status":"ok"}
# …
# {"kind":"summary","seq":null,"status":"ok"}
gvnix ping -c 3 10.9.0.1 --select kind,seq,rtt        # tab-separated; null fields empty
gvnix ping -c 3 --emit 'fmt:{seq} {rtt|human}' 10.9.0.1   # a template: each line as "seq rtt-in-human"
```

## 5. Route in one pass

```sh
gvnix ping -c 10 --out_P='kind = "probe"' --port P=file:probes.txt 10.9.0.1   # probes to probes.txt, the summary stays here
```

## 6. Look before running

```sh
gvnix actions ping -c 4 10.9.0.1   # ping.probe, class Net, the host as a resource
gvnix explain 'ping -c 4 10.9.0.1 --sql "WHERE kind = '"'"'summary'"'"'"'   # the plan: fields, the query, the actions
```

## 7. Planned

- `-f` flood and `-A` adaptive pacing (out of scope for 0.1; card §3).
- Source-route hops: iputils pings the last operand and treats the others as hops; the
  pilot pings the last operand (NOTES.md).