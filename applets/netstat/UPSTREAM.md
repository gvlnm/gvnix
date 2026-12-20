# `netstat` upstream reuse record (08 §1.1)

Upstream: fresh

netstat.c itself is not reused: the tables are printed from `printf` widths taken from the
captured reference output and the net-tools 2.10 source read alongside it (the source was
downloaded into `target/scratch/` for the job and is not vendored). What is reused is our own
`ss` applet's two helper tables, which solve the same `getserv*`/hosts questions.

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `Services` (`/etc/services`) | `applets/ss/src/services.rs` | adapted, minus `BUILTIN`, `Services::number`'s table lookup and its tests | The same `getservbyname`/`getservbyport` semantics; netstat needs the port→name half only, and a built-in fallback would answer a name `/etc/services` does not carry |
| `HostNames` (`/etc/hosts`) | `applets/ss/src/hostnames.rs` | verbatim, tests dropped | `gethostbyaddr`'s canonical name is the first on the line in both tools |
| Option grammar | `applets/ss/src/args.rs` (clap wiring only) | adapted | netstat's `getopt_long` string, its counted `-e` and its `aftrans_opt` family words are not ss's |
| Text formatter | `applets/ss/src/text.rs` | adapted | netstat prints whole sections whose banners depend on the flags, not per-row headers |
| Row layout, section selection, widths | — | fresh from the captured reference output | 04 §9: the applet's own layout, one line per row, keyed by inode |

## Excluded upstream tests

| Test | Reason |
|---|---|
| net-tools 2.10's own `testsuite/` | It runs the binary against a live network in a namespace; our comparison is `cargo xtask netdiff` (G5) and the recorded goldens (G4) |

## Upstream bugs found

None.
