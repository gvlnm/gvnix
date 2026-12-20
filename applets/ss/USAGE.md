# `ss` usage

`gvnix ss` is iproute2 6.1.0's `ss` for looking: the sockets of the running kernel's
TCP, UDP and unix tables, read over sock_diag, in the columns and widths ss itself
uses — and every socket is also a row of typed fields (`net.socket@1`) you can
filter, project, sort, aggregate and route. The options every command shares
(`--sql`, `--select`, `--emit`, `--out_*`, `--port`, `explain`) are explained once in
[../USAGE.md](../USAGE.md); this page shows them on `ss`.

The examples below ran over the test network's recording (`tests/fixtures/net.txt`);
`-p` read the `tests/fixtures/proc` tree, `-r` the `tests/fixtures/hosts` file, and
the terminal was 80 columns wide. Socket inodes and ports are the recording's, so
they look arbitrary: they are exactly what the kernel reported.

## 1. As iproute2 `ss`

```sh
gvnix ss                          # sockets with a peer or a backlog (ss's default)
gvnix ss -a                       # every socket in the tables, closed ones too
gvnix ss -l                       # listening ones only
gvnix ss -t                       # TCP; -u UDP, -x unix, -4 IPv4, -6 IPv6
gvnix ss -t -a -n                 # numeric: no service names (ports, not `/etc/services`)
gvnix ss -H -tln                  # no header line (-H)
gvnix ss -f unix -ln              # by family: inet, inet6, unix
gvnix ss -A tcp,udp -l            # by socket table: a comma list, `!NAME` takes one away
gvnix ss -o -t -a                 # with each TCP timer (-o)
gvnix ss -e -t -l                 # extended: inode, sk:, cgroup, v6only, shutdown (-e)
gvnix ss -m -t                     # socket memory (`skmem:(…)`) on its own line (-m)
gvnix ss -i -t                     # internal TCP info: rtt, cwnd, pacing_rate … (-i)
gvnix ss -p -tln                   # which process holds it (-p)
gvnix ss -s                        # the sockstat summary, not a socket listing
gvnix ss -V                        # iproute2's version line, and gvnix's
```

```text
$ gvnix ss -t -a -n
State  Recv-Q Send-Q      Local Address:Port        Peer Address:Port Process
ESTAB  0      0               127.0.0.1:46488          127.0.0.1:2222
LISTEN 0      5                       *:2222                   *:*
LISTEN 0      5                    [::]:2223                [::]:*
ESTAB  0      0      [::ffff:127.0.0.1]:2222  [::ffff:127.0.0.1]:46488
```

`-n` turns names off; `-r` turns the other resolution on — an address becomes the
name `/etc/hosts` gives it (`ss -r` never queries DNS):

```text
$ gvnix ss -t -a -r
State  Recv-Q Send-Q Local Address:Port   Peer Address:Port  Process
ESTAB  0      0              loop4:46488         loop4:ubtest
LISTEN 0      5                  *:ubtest            *:*
LISTEN 0      5               [::]:2223           [::]:*
ESTAB  0      0              loop4:ubtest        loop4:46488
```

The `Netid` column appears when a run consults more than one table (`-t -u`, `-x`,
`-A tcp,udp`), and the `State` column disappears when a single `state` filter says
what every row's state is:

```text
$ gvnix ss -t -a state established
Recv-Q Send-Q      Local Address:Port         Peer Address:Port  Process
0      0               127.0.0.1:46488           127.0.0.1:ubtest
0      0      [::ffff:127.0.0.1]:ubtest [::ffff:127.0.0.1]:46488
```

`gvnix ss -s` prints iproute2's own summary block; it is text, not rows, so it goes
out ahead of the table and no `--emit` format carries it.

## 2. FILTER expressions

The state filter and the expression grammar are ss's, character for character:
`state` and `exclude` take `established`, `listening`, `time-wait`, … or the groups
`connected`, `synchronized`, `bucket`, `big`, `all`; the expression compares ports
and addresses with `and`, `or`, `not` and parentheses.

```sh
gvnix ss -tan 'sport = :2222'                     # a local port
gvnix ss -tan 'dport >= 2222 and dport <= 2223'   # a port range
gvnix ss -tan 'dport = :22 or sport = :2223'      # either end
gvnix ss -tan 'src 127.0.0.1'                     # one address (an inet prefix too)
gvnix ss -tan 'dst = 127.0.0.0/8'                 # both ends, unless src/dst says which
gvnix ss -xan 'src = /tmp/u.sock'                 # a unix path, with -x
```

```text
$ gvnix ss -x -a -n 'src = /tmp/u.sock'
Netid State  Recv-Q Send-Q Local Address:Port     Peer Address:Port    Process
u_str LISTEN 0      5        /tmp/u.sock 62608688            * 0
u_str ESTAB  0      0        /tmp/u.sock 62608689            * 62745831
```

Two rules are iproute2's, not ours: `src`/`dst` take `=` (or nothing) and no other
comparison — `src > 127.0.0.1` makes bison bellow — and with `-x` a `src`/`dst` value
is a path, so an address under `-x` matches no socket. A name that is neither an
address, a port nor a path matches nothing rather than erroring.

## 3. Rows

Every socket is one row of `net.socket@1`. `gvnix describe ss <flags>` lists them with
the flags that make them present; the text columns are what the flags print, and the
fields exist whether or not you asked for their column.

| Field | Type | Present with | |
|---|---|---|---|
| `netid` | text | several tables | `tcp`, `udp`, `raw`, `u_str`, `u_dgr`, `u_seq` |
| `family` | text | always | `inet`, `inet6`, `unix` |
| `state` | text | always | `ESTAB`, `LISTEN`, `UNCONN`, `TIME-WAIT`, … |
| `recv_q`, `send_q` | u64 | always | queued bytes; for a listener, backlog and its limit |
| `local_addr`, `remote_addr` | text | always | `*` for any; a unix path (`@name` abstract, null unnamed) |
| `local_port`, `remote_port` | u64 | always | null for unix sockets, and `remote_port` with no peer |
| `iface` | text | `-e` | the interface an address is scoped to (`%eth0`) |
| `uid`, `inode`, `cookie` | u64 | always, `-e` | owner, socket inode, kernel cookie (`sk:`) |
| `user` | text | `-e` | the owner's name, from the passwd database |
| `pid`, `program`, `fd`, `users` | u64, text, u64, list | `-p` | the holding task(s); `users` in pid order as `program,pid,fd` |
| `peer_inode` | u64 | `-e` | the unix socket at the other end (`-x`) |
| `v6only` | bool | `-e` | `IPV6_V6ONLY` of an `inet6` socket |
| `timer`, `timer_left`, `retrans` | text, dur, u64 | `-o` | the TCP timer, its expiry, its count |
| `congestion`, `rtt`, `rttvar`, `cwnd`, `bytes_sent`, `bytes_received` | text, dur, dur, u64, u64, u64 | `-i` | from `tcp_info` |
| `rmem`, `rcvbuf`, `wmem`, `sndbuf`, `drops` | u64 | `-m` | the `skmem:(…)` counters |

```sh
gvnix ss -tln --emit jsonl                        # one object per socket
gvnix ss -tln --select netid,state,local_addr,local_port    # a projection, tab-separated
gvnix ss -tln --emit csv                          # csv, tsv, msgpack, cbor, bson, fmt:…
```

```text
$ gvnix ss -tln --emit jsonl
{"family":"inet6","state":"LISTEN","recv_q":0,"send_q":5,"local_addr":"*","local_port":2222,"remote_addr":"*","remote_port":null,"uid":0,"inode":62618390}
{"family":"inet6","state":"LISTEN","recv_q":0,"send_q":5,"local_addr":"::","local_port":2223,"remote_addr":"::","remote_port":null,"uid":0,"inode":62656088}

$ gvnix ss -tln --select netid,state,local_addr,local_port
tcp	LISTEN	*	2222
tcp	LISTEN	::	2223
```

The address fields are the printed ones: `local_addr` is `*`, `::` or a path, so a
name is what `-n` would have hidden and `::ffff:127.0.0.1` stays written that way.
A `--select`/`--sql` that names one of these fields brings it along without its flag,
except for the `timer`, `congestion`, `rtt` … `drops` numbers, which the kernel only
sends when `-o`, `-m` or `-i` asked for them: named on their own they print nothing.

## 4. Filter, sort, aggregate with `--sql`

`--sql` runs on the rows after the kernel and the FILTER have had their say, and
without `--emit`/`--select` its result is printed back in ss's own layout. `-h` and
`-V` answer on their own only: with a query option they print nothing, because their
text is not rows (NOTES.md §Open questions).

```sh
gvnix ss -tan --sql "WHERE state = 'LISTEN'"           # --sql: ss's text, only the rows that stay
gvnix ss -tln --sql "SELECT netid, state, local_port WHERE local_port > 2000 ORDER BY local_port"  # project and order the listeners
gvnix ss -an --emit jsonl --sql "SELECT netid, count(*) AS n GROUP BY netid ORDER BY netid"   # a count of sockets per table
gvnix ss -tan --sql "WHERE local_addr <> '*' ORDER BY local_port DESC LIMIT 3"   # top 3 ports of sockets with a real local address
```

```text
$ gvnix ss -an --emit jsonl --sql "SELECT netid, count(*) AS n GROUP BY netid ORDER BY netid"
{"netid":"tcp","n":4}
{"netid":"u_dgr","n":18}
{"netid":"u_str","n":9}
{"netid":"udp","n":2}
```

A field the schema has not is the core's answer, before any socket is read:

```text
$ gvnix ss -tln --select nosuchfield
ss: --select 'nosuchfield': column 8: unknown field 'nosuchfield' (fields: netid, family, …)
```

## 5. Route in one pass

`--out_<PORT>=<condition>` sends matching rows elsewhere; the rest go on stdout, each
in ss's layout. `--port` says where a port leads.

```sh
gvnix ss -tln --out_K="state = 'LISTEN' AND local_port = 2222" --port K=file:k.txt  # 2222 goes to k.txt, the rest stays
```

```text
$ gvnix ss -tln --out_K="state = 'LISTEN' AND local_port = 2222" --port K=file:k.txt
State  Recv-Q Send-Q Local Address:Port Peer Address:PortProcess
LISTEN 0      5               [::]:2223         [::]:*
$ cat k.txt
State  Recv-Q Send-Q Local Address:Port Peer Address:PortProcess
LISTEN 0      5                  *:2222            *:*
```

## 6. In pipelines

`ss` reads no standard input — it is a pure source, so a pipeline can start with it
and the upstream stage's bytes are dropped, not buffered.

```sh
gvnix run 'ss -tan --emit jsonl --select netid,state,local_port | cat'   # run: a pipeline in quotes
gvnix run 'ss -tln | cat'                        # ss's own text, downstream
gvnix ss -tan | grep LISTEN                      # in a shell pipe: GNU text
```

## 7. Look before running

```sh
gvnix explain 'ss -tln --sql "WHERE local_port > 2000"'    # fields, pushdown, actions
gvnix actions ss -tln                                      # ss.read, nothing else
gvnix ss -tln --dry-run                                    # authorized, not run
```

```text
$ gvnix explain 'ss -tln --sql "WHERE local_port > 2000"'
stage 1: ss -tln --sql 'WHERE local_port > 2000'
  runs: in process
  input: bytes
  output: rows net.socket {family, state, recv_q, send_q, local_addr, local_port, remote_addr, remote_port, uid, inode}
  lowering: opaque
  + query: --sql 'WHERE local_port > 2000'
    plan: Applet > Filter
    output: net.socket {…} as the applet's text
actions:
  ss.read (Read)
```

## 8. Snapshots: new listeners

Socket rows are keyed by protocol, local and remote address and port. See the shared guide's §13 (`../USAGE.md`) for where snapshots live (`u:`/`s:`) and the diff rows' fields.

```sh
gvnix ss -tln --snapshot listeners                            # the listening TCP ports now
gvnix ss -tln --diff listeners --sql "WHERE change = 'added'" # a port that started listening since
gvnix ss -tln --diff listeners --fail-on-change > /dev/null   # exit 1 when any listener came or went
gvnix ss -tln --diff listeners --sql "SELECT hostname() AS host, * WHERE change = 'added'" --port 'out=nats://nats.lan/security.{host}.listen?cred=nats'   # each new listener as an alarm
```

## 9. Not yet

Refused with `ss: option '…' is not supported by gvnix yet` and exit 255, like the
options this pilot does not do at all: the tables it cannot read (`-w/--raw`,
`-0/--packet`, `-S/--sctp`, `-d/--dccp`, `--tipc`, `--vsock`, `--xdp`, `-M/--mptcp`),
the ones that change or watch sockets (`-K/--kill`, `-E/--events`, `-N/--net`,
`-b/--bpf`, `-T/--threads`, `-D/--diag`, `-F/--filter`), the security context
(`-Z/--context`, `-z/--contexts`), the extra columns (`--tos`, `--cgroup`,
`--inet-sockopt`, `--tipcinfo`) and `-O/--oneline`.

Also not done, with the reasons in [NOTES.md](NOTES.md): the `nl` and `packet` rows
of `ss -a` and `-A all` (the core reads TCP, UDP and unix), `ss -A raw`/`ss -A packet`
(names of tables this pilot has none of), and DNS for `-r` — only `/etc/hosts` answers.
`-A` therefore names `all`, `inet`, `tcp`, `udp`, `unix`, `unix_stream`, `unix_dgram`
and `unix_seqpacket`, with `!NAME` to take one away; anything else is ss's own
`"NAME" is illegal socket table id`. Taking them all away is its own line:
`ss: no socket tables to show with such filter.`
