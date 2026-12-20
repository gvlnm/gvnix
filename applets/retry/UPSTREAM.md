# `retry` upstream reuse record (08 §1.1)

Upstream: fresh (gvnix-native). Design: docs/02 §14.1; prior art read for behaviour only,
no code taken: Docker `HEALTHCHECK` (states starting/healthy/unhealthy, retries), Kubernetes
probes (`failureThreshold`, `successThreshold`), systemd `RestartSteps` (capped exponential),
`curl --retry-max-time`.

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| all | — | fresh | no upstream program |
| `sched::utc` | — | fresh | Howard Hinnant's public-domain `civil_from_days` algorithm |

## Excluded upstream tests

| Test | Reason |
|---|---|
| — | no upstream tests (fresh) |

## Upstream bugs found

None.
