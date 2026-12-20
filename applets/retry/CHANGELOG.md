# `retry` changelog

## 0.2.0 — unreleased

F34 step 1 (docs/ideas/health-events.md, owner 2026-12-08: "MQTT first is fine, go ahead"):
watch mode as today's health monitors do it.
- SIGTERM and SIGINT end the loop, not the process (api-0.135 `catch_stop_signals`): a last
  row, state `stopped`, then exit 143 or 130. An MQTT port closes politely, so the broker
  publishes no will. A watch that reaches `--tries` or `--max-time` ends with a `stopped`
  row too, so a retained "healthy" is not left behind.
- `--start-period D` (Docker's rule) and `--jitter D` (seeded by the core's `--seed`).
- Watch defaults as Kubernetes probes and Docker: `--fail-after` 3 (was 1), and
  `--attempt-timeout` the `--every` period (was none).

## 0.1.0 — unreleased

- Initial implementation, the 0.1 subset of docs/02 §14.1 (owner 2026-12-08): wait and
  watch modes, fixed and exponential sleeps, `--tries`, `--max-time`, `--attempt-timeout`,
  `--fail-after`/`--recover-after`, rows `gvnix.retry@1`, `-v`, `--plan`.
