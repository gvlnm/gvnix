# `ping` upstream reuse record (08 §1.1)

Upstream: fresh: no uutils upstream. `ping` is not a uutils coreutils/rust-coreutils
applet; the reference is iputils 20240117 (C), read for behaviour, not ported. Everything
below is written fresh against `gvnix-applet-api`'s `Pinger`/`Echo` and the core's row
schema, with iputils line numbers cited in the code comments as the behavioural source.

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| option parsing (`args.rs`) | `ping.c` `main`'s getopt loop | fresh | iputils' optstring and `strtol_or_err` bounds re-derived from the source; clap has no long-name feature in this workspace, so ids are the letters (NOTES.md) |
| numeric parse bounds (`strtol_or_err`) | `iputils_common.c:71` | fresh | the ERANGE/garbage/range split re-implemented; the ERANGE text is glibc's `strerror(ERANGE)` via `gvnix_applet_api::error_text`, measured against GNU |
| C's `%g` (`text.rs::c_g`) | glibc printf, via `finish()` | fresh | six significant digits, exponent form outside `[1e-4, 1e6)`; unit-tested against the values `finish()` can produce |
| reply line + `time=` tiers (`text.rs`) | `ping_common.c:799-826` | fresh | the four tiers and the `timing` gate (`ping.c:1017`: `datalen >= sizeof(struct timeval)`) re-implemented; netdiff `ping-size-zero` pins the gate |
| statistics + summary (`run.rs`, `text.rs`) | `ping_common.c:727` `gather_statistics`, `:874` `finish()` | fresh | running min/max/sum/sum-of-squares instead of the full table (bounded memory); the mdev branch at `tsum < INT_MAX` re-implemented; the final `putchar('\n')` (`:941`) reproduced |
| loss cast | `ping_common.c:893` | fresh | `(float)` then `%g`, i.e. through `f32`, unit-tested (`the_loss_casts_through_f32`) |
| send/recv loop (`run.rs`) | `ping.c` `ping4_run`/`main_loop` | fresh | over `ctx.pinger(v6, ttl)` (SOCK_DGRAM ICMP); the `-i 0` 10 ms fallback (`ping_common.c:334-338`) reproduced without the token bucket |
| pre-flight connect (`run.rs::preconnect`) | `ping.c:834-841` | fresh | the UDP `bind`+`connect` that makes GNU print the broadcast/firewall message; netdiff `ping-size-zero` and the G9 `2147483647` evidence pin it |
| exit codes (`run.rs`) | `ping_common.c:945` `finish()`'s predicate | fresh | `!nreceived \|\| (deadline && nreceived < npackets)` → 1 else 0; `^C` never 130 from the applet (NOTES.md difference 10) |
| `-D` timestamps (`text.rs::timestamp`) | `ping_common.c:295` `print_timestamp` | fresh | `[{secs}.{micros:06}] ` taken at the formatter (NOTES.md difference 9) |
| rows schema (`schema.rs`) | — | fresh | the card §4's 14 fields; no upstream counterpart |

## Excluded upstream tests

| Test | Reason |
|---|---|
| — | iputils has no portable test suite to port; card §5 excludes upstream tests, and G5's netdiff matrix is the differential |

## Upstream bugs found

None.