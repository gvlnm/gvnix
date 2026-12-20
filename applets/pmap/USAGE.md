# `pmap` usage

`gvnix pmap` reports a process's memory map exactly as procps-ng 4.0.4's `pmap` does, and
gives every mapping typed fields you can filter, aggregate, route and reformat. The options
every command shares (`--sql`, `--emit`, `--select`, routing, ports, `explain`) are
explained once in [../USAGE.md](../USAGE.md); this page shows them on `pmap`.

The examples below ran over the test fixture
(`applets/pmap/tests/fixtures/pmap/proc`, a small `/proc` tree read through the
`GVNIX_TEST_PROC` test hook): their output is real, the process is not. On a live system
drop the environment and name any pid.

## 1. As procps's `pmap`

```sh
gvnix pmap 1                    # the default table: address, size, mode, mapping, total
gvnix pmap -x 1                 # the smaps numbers: Kbytes, RSS, Dirty, total kB
gvnix pmap -d 1                 # the device format: offset, device, mapped/writeable/shared footer
gvnix pmap -X 1                 # every smaps field (and -XX: the page sizes and VmFlags too)
gvnix pmap -q 1                 # quiet: no column header, no trailer (the pid line stays)
gvnix pmap -p 1                 # the mapping column keeps its full path
gvnix pmap -A 7f0,7fff000000 1  # only the mappings inside an address range (hex, 0x ok)
gvnix pmap 1 1234               # several processes, each with its own table
gvnix pmap -h                   # procps's own usage text
gvnix pmap -r 1                 # -r warns ("option -r is ignored") and runs anyway
```

Exit codes are procps's: the status is the OR of 42 (a pid's command line cannot be read;
that pid prints nothing and the next one still runs) and 1 (a format's file cannot be read
or parsed), so 1, 42 or 43. The rc-file options `-c`, `-C`, `-n`, `-N` are not supported
yet and are refused with `config files are not supported` (see NOTES.md).

```
$ gvnix pmap 1
1:   /bin/sh -c echo hi
0000555555554000      8K r---- sh
0000555555556000     20K r-x-- sh
000055555555b000      8K rw--- sh
00007ffff7fda000      8K r-x-- ld-linux-x86-64.so.2
00007ffffffdd000      8K rw---   [ stack ]
 total               52K
$ gvnix pmap -x 1 | tail -2
---------------- ------- ------- -------
total kB              52      42       6
$ gvnix pmap 999999
$ echo $?
42
```

## 2. Fields

`gvnix help pmap --schema` shows them; every one can be used in `--sql`, `--select`,
routes and templates, with or without the option that normally shows it.

| Field | Type | |
|---|---|---|
| `pid` | u64 | the process the mapping belongs to |
| `address` | u64 | the mapping's start address |
| `kbytes` | u64 | the mapping's size in KiB |
| `rss` | u64 | resident set in KiB — present with `-x`, `-X`, `-XX` |
| `dirty` | u64 | Shared_Dirty + Private_Dirty in KiB — present with `-x`, `-X`, `-XX` |
| `mode` | text | the permissions, procps's five-character mode (`r----`, `r-xp`, …) |
| `mapping` | text | the mapping as procps renders it (`sh`, `[ stack ]`; the full path with `-p`) |

The header line (`1:   /bin/sh -c echo hi`), the column headers, the separator and the
trailers are side rows: they pass through `--sql` and reach the next stage, but `--emit`
drops them, so structured output is only the data rows.

## 3. As data

```sh
gvnix pmap --emit jsonl 1       # one JSON object per mapping
gvnix pmap -x --sql "SELECT mapping, rss WHERE rss > 4" 1
gvnix pmap --select pid,address,kbytes,mode,mapping 1
```

```
$ gvnix pmap --emit jsonl 1 | head -2
{"pid":1,"address":93824992231424,"kbytes":8,"mode":"r----","mapping":"sh"}
{"pid":1,"address":93824992239616,"kbytes":20,"mode":"r-x--","mapping":"sh"}
```

## 4. Planned

- the rc-file options `-c`, `-C`, `-n`, `-N` (procps reads and writes `~/.config/pmap/rc`;
  the card keeps them out of 0.1.0).