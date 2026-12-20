# `retry` notes

## Known differences from GNU

None: gvnix-native, no GNU counterpart.

## Deliberate deviations (approved by Claude)

- From the design (02 §14.1): watch mode prints a line per state change as text (the design
  said silent); a watcher in a terminal otherwise shows nothing. Wait mode stays silent.
- An attempt whose status is 126 or 127 stops retry at once (card §7 pitfall 1): a program
  that cannot run will not start running on the next attempt.
- A pipeline operand that is not UTF-8 is a usage error (gvnix's parser reads UTF-8): it
  could never run, and retrying it would never end (found by the edge suite).

- Watch defaults (0.2.0): `--fail-after 3` and an attempt time limit of the `--every`
  period, as Kubernetes probes and Docker's `HEALTHCHECK` (0.1.0 had 1 and none). A hung check
  must not stop the watching: an MQTT pinger would keep a retained "healthy" alive meanwhile.
- `--jitter` in watch mode delays only the first attempt: the schedule runs start to start, so
  the random start keeps watchers apart, and jitter on every period would only blur the
  interval. In wait mode it is added to each sleep too (reconnects spread).
- Signals: `retry` catches SIGINT and SIGTERM, writes a `stopped` row and exits 128 + the
  signal itself; other signals (SIGHUP, SIGQUIT) still end it as the core does for every
  command.

## Open questions for review

- In-process attempts for gvnix pipelines (no child process) need a nested-pipeline API in
  the core (02 §14.1 "Core work it needs"); after 0.1.
