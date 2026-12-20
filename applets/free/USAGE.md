# `free` usage

`gvnix free` shows the amount of free and used memory in the system exactly as
procps-ng 4.0.4's `free` does, and gives every number as a typed field in bytes you can
filter, aggregate and reformat. The options every command shares (`--sql`, `--emit`,
routing, ports, `explain`) are explained once in [../USAGE.md](../USAGE.md); this page
shows them on `free`.

## 1. As GNU `free`

```sh
gvnix free                       # KiB, the six columns: total used free shared buff/cache available
gvnix free -h                    # human-readable: 10Gi 4.0Gi 2.0Gi 128Mi 1.8Gi 6.0Gi
gvnix free -w                    # wide: buffers and cache split out of buff/cache
gvnix free -t                    # a Total: line adding RAM and swap
gvnix free -l                    # Low: and High: memory lines between Mem: and Swap:
gvnix free -v                    # a Comm: line: commit limit, Committed_AS, and the difference
gvnix free -L                    # one line: SwapUse CachUse MemUse MemFree (beats every other flag)
gvnix free -b                    # bytes  (--kilo … --peta: powers of 1000, --si makes it explicit)
gvnix free -m                    # MiB    (--kibi … --pebi: powers of 1024)
gvnix free -h --si               # human-readable with 1000-based suffixes (G not Gi)
gvnix free -c 5 -s 2             # five reports, two seconds apart (Ctrl-C stops)
```

`-s` takes any positive number of seconds (`-s 0.5`, `-s ,5` — the comma separator
included, as procps parses them); `-c` a whole count. The last report is followed by
one blank line, but only in table mode. `--help` prints the usage block and
`-V`/`--version` the version text (the procps-ng version it was tested against;
`free --gvnix-version` for gvnix's own), both exiting 0; `-h` is `--human`, not help.

## 2. Fields

`gvnix help free --schema` shows them; every one can be used in `--sql`, `--select`,
routes and templates. All are in **bytes**, whatever `-b`/`-h`/`-m` show:

```sh
gvnix help free --schema                # the fields and their types, for --sql and --select
```

| Field | Type | |
|---|---|---|
| `kind` | text | the row: `Mem`, `Swap` (and `Low`, `High`, `Total`, `Comm` under `-l`, `-t`, `-v`) |
| `total`, `used`, `free` | u64 | MemTotal − MemAvailable (MemTotal − MemFree when no MemAvailable); the same for Swap |
| `shared` | u64 | Shmem (Mem rows only; NULL elsewhere) |
| `buff_cache` | u64 | Buffers + Cached + SReclaimable − Shmem (Mem rows only) |
| `buffers`, `cache` | u64 | Buffers and Cached + SReclaimable (present with `-w`) |
| `available` | u64 | MemAvailable, estimated like the kernel's (Mem rows only) |

## 3. Filter, aggregate

```sh
gvnix free --sql "WHERE kind = 'Swap'" --select kind,total,used   # --sql: WHERE picks rows, --select fields
# kind  total      used
# Swap  2147483648 1073741824
gvnix free --sql "SELECT kind, used * 100 / total AS pct"   # SQL over the fields: percent used per row
# Mem   40
# Swap  50
gvnix free -t --sql "WHERE kind <> 'Total'"   # -t's Total: line is a row like the others
```

## 4. Other formats

```sh
gvnix free --emit jsonl                    # one JSON object per row; every field in bytes
# {"kind":"Mem","total":10737418240,"used":4294967296,"free":2147483648,"shared":134217728,"buff_cache":1946157056,"available":6442450944}
# {"kind":"Swap","total":2147483648,"used":1073741824,"free":1073741824,"shared":null,"buff_cache":null,"available":null}
gvnix free -w --emit jsonl                # buffers and cache join the rows
gvnix free --emit 'fmt:{kind}: {total|human} total, {used|human} used'   # your own line; {x|human} scales
# Mem: 10.0Gi total, 4.0Gi used
gvnix free --select kind,total --emit csv   # the selected fields as CSV, with a header row
```

A field the row does not have (Mem-only fields on the Swap row) is `null`, never absent.

## 5. In pipelines

`free` reads no stdin and no files — its operand check is GNU's — so it drops whatever a
stage before it sends and adds its report:

```sh
gvnix run 'ps -eo comm | free -b | cat'      # free's report, whatever precedes it
gvnix run 'free | grep Swap'                 # the Swap: line flows on to the next stage
watch -n2 gvnix free                          # the usual way to watch memory
```

## 6. Look before running

```sh
gvnix explain 'free --sql "WHERE kind = '"'"'Swap'"'"'"'    # fields and actions
gvnix actions free                                        # free.read: plain read, no resources
```

## 7. Route in one pass

```sh
gvnix free --out_swap="kind = 'Swap'" --port 'swap=file:swap.txt'   # Swap rows to a file, Mem stays on stdout
```

The route rules run per row (first match wins, as everywhere — [../USAGE.md](../USAGE.md)
§5–6); a row no rule takes stays on stdout. Here the Swap rows land in `swap.txt` as
ordinary table lines.

## 8. Planned

- Nothing scheduled. `--tamper` (write faults into `/proc` for testing, a procps
  debug-only path) and `-o` (old-style output, removed from procps itself) are out of
  scope; see the spec card.