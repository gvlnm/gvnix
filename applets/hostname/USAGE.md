# `hostname` usage

`gvnix hostname` prints the host name and its parts exactly as hostname 3.23 (the Debian/
Ubuntu `hostname` package, what containers ship) does, and gives the name as one line of the
shared text schema. The options every command shares (`--sql`, `--emit`, routing, ports,
`explain`) are explained once in [../USAGE.md](../USAGE.md); this page shows them on
`hostname`.

The examples show one machine's values. To reproduce them exactly, set the core's test hooks
first — with them unset, `hostname` reports your own system:

```sh
export GVNIX_TEST_UNAME="Linux gvnix-ref 6.8.0-147-generic #147-Ubuntu SMP PREEMPT_DYNAMIC Thu Sep 24 11:33:16 UTC 2026 x86_64"
export GVNIX_TEST_RESOLVE="gvnix-ref=10.0.0.1,10.0.0.2"
```

## 1. As hostname 3.23

Every flag of the reference (spec card §2):

```sh
$ gvnix hostname                    # the name
gvnix-ref
$ gvnix hostname -s                 # up to the first dot
gvnix-ref
$ gvnix hostname -f                 # the long name (the resolver's canonical name)
gvnix-ref
$ gvnix hostname -d                 # the DNS domain (everything after the first dot)
gvnix-ref
$ gvnix hostname -i                 # the addresses of the name
10.0.0.1 10.0.0.2
$ gvnix hostname -I                 # every interface address (not loopback, not v6 link-local)
10.9.0.1 10.9.0.2 10.10.0.2 10.10.0.1 2001:db8:9::1
$ gvnix hostname -a                 # alias names (empty with modern resolvers)
$ gvnix hostname -A                 # every FQDN (empty where no address reverse-resolves)
$ gvnix hostname -V                 # the version tested against, in hostname's shape
hostname 3.23 (gvnix, hostname compatible)
Tested against hostname 3.23; gvnix's own version: hostname --gvnix-version
$ gvnix hostname -h                 # the reference's usage text, exit 255
```

The order of `-I` is glibc's `getifaddrs` order: the IPv4 addresses first, then the IPv6
ones, each in interface order (measured against the reference).

Errors are the reference's. A bad option gets glibc's `getopt_long` message, the usage text
on stdout and exit 255:

```sh
$ gvnix hostname -x   # invalid option: glibc's message, usage, exit 255
hostname: invalid option -- 'x'
Usage: hostname [-b] {hostname|-F file}         set host name (from file)
       ...
$ gvnix hostname --definitely-invalid   # an unknown long option: getopt_long's message
hostname: unrecognized option '--definitely-invalid'
$ gvnix hostname --all   # an ambiguous abbreviation: the possibilities listed
hostname: option '--all' is ambiguous; possibilities: '--all-fqdns' '--all-ip-addresses'
```

Setting the name is out of scope (spec card §3): the reference's non-root refusal is what
gvnix answers,

```sh
$ gvnix hostname newname   # setting the name: root-only, refused
hostname: you must be root to change the host name
$ gvnix hostname -F /etc/hostname   # -F file: refused the same way
hostname: you must be root to change the host name
```

and NIS (`-y`, `-y`, `domainname`) is refused with `hostname: NIS is not supported`, exit 1.

## 2. Fields

The output is the shared text schema `gvnix.text@1` (spec card §4): `line`, always present —
there are no custom fields, and `hostname` has no input lines to number, so `lineno` is not
part of its output.

| Field | Type | |
|---|---|---|
| `line` | text | the whole printed line, as the reference prints it |

The gvnix features of [../USAGE.md](../USAGE.md) §1 work on that one field:

```sh
$ gvnix hostname --emit jsonl   # the line as JSON
{"line":"gvnix-ref"}
$ gvnix hostname --sql "WHERE line = 'gvnix-ref'"   # the one field is testable
gvnix-ref
$ gvnix hostname --select line --emit jsonl   # projecting the only field
{"line":"gvnix-ref"}
```

A run is one line, so `hostname` composes like any source — it drops whatever is in front
of it:

```sh
$ printf 'A\nB\n' | gvnix hostname   # its own line, whatever is in front
gvnix-ref
```

## Planned

Setting the name as root (`hostname NAME`, `-F FILE`, `-b`) is an Admin action for a later
milestone (spec card §3); until then the reference's non-root refusal is what gvnix answers.
`-A` prints the empty line a resolver without reverse lookup gives (NOTES.md).