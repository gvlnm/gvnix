# 18. Health checks that report: gvnix on Alpine, with `retry`, NATS events and a curl that cannot reach your metadata service

> gvnix 0.1.0 · [all guides](README.md) · the complete example folder is
> [examples/alpine-health](examples/alpine-health/)

Most containers check their health with one line, `until curl -fsS http://localhost:8080/health; do sleep 2; done`,
and a `HEALTHCHECK` that runs curl or wget. It works, but three things are missing:

- **No record.** The loop only prints errors. When the service went down, and for how long, is
  lost unless someone was watching the logs.
- **No event.** The orchestrator learns that the container is unhealthy. Your alerting, your
  dashboards and the services that depend on it do not, unless you add an agent.
- **No limits.** The curl in the image can fetch anything the container can reach, including
  `http://169.254.169.254/` (the cloud metadata service and its credentials) and every
  internal address. One server-side request forgery bug (SSRF), or one bad health URL, is
  enough.

[gvnix](https://github.com/gvlnm/gvnix) is a single static binary with GNU coreutils, findutils,
grep, sed, procps, iproute2 and curl (urlx, a Rust rewrite of curl) inside, and every command
can emit rows (JSON lines, CSV) and take SQL. This guide adds it to an Alpine image and uses three of its
pieces:

1. `gvnix retry`: a start-up wait and a health watcher, one process, no shell loop.
2. Routing (triage): state changes go to NATS as events, the bad ones to an alarm stream.
3. A policy file: `gvnix curl` may not connect to private, link-local or other address
   classes you name, checked on every address a name resolves to.

Everything below was run on Alpine 3.22 with gvnix 0.1.0, a nats-server 2.11 with JetStream, and
podman. The outputs are copied from those runs; the only edits are the host names (`web-1`,
`web-2`), and long lines shortened where marked `…`.

## 1. Add gvnix to an Alpine image

No package, no build: copy the binary out of the published image. It is the same file for
glibc and musl distributions, and Docker picks amd64 or arm64 for you.

```dockerfile
FROM alpine:3.22
COPY --from=docker.io/gssmahadevan/gvnix:0.1.7 /usr/bin/gvnix /usr/local/bin/gvnix

# your application here …

HEALTHCHECK --interval=10s --timeout=2s --retries=3 \
  CMD ["gvnix", "curl", "-fsS", "http://localhost:8080/health"]
```

(The complete Dockerfile, with the policy file, the audit log, a non-root user and the NATS
credentials, is in section 5.) That adds 34 MB to Alpine's 8.6 MB. Alpine's own BusyBox tools stay as they are: you call
`gvnix curl`, `gvnix ls`, … by name. The binary alone is also on the
[release page](https://github.com/gvlnm/gvnix/releases) (15 MB compressed) if you prefer `ADD`.
The image's own health check runs it like any curl:

```
$ podman healthcheck run web && echo healthy
healthy
```

## 2. A start-up wait without a shell loop

```sh
# wait for the service: sleep 1s, 2s, 4s … up to 15s between tries, give up after 2 minutes
gvnix retry -v --policy exponential --max-sleep 15s --max-time 2m 'curl -fsS http://localhost:8080/health'
```

```
curl: (22) The requested URL returned error: 503
retry: attempt 1 failed (exit 22), next in 1s
curl: (22) The requested URL returned error: 503
retry: attempt 2 failed (exit 22), next in 2s
curl: (22) The requested URL returned error: 503
retry: attempt 3 failed (exit 22), next in 4s
retry: attempt 4 succeeded
```

Exit 0 when it worked, 1 when it ran out of time. Without `-v` it is silent. `--plan` prints
the schedule without running anything. In `ps` it is one process whose command line says what
it waits for, not a `sleep 2` under an anonymous `sh`.

## 3. A health watcher that publishes events to NATS

`--every` turns the wait into a watcher with the usual health-probe rules: an attempt every
period, a time limit per attempt (the period, unless you set `--attempt-timeout`), `--fail-after N`
failures in a row before it is `unhealthy` (default 3, as Kubernetes and Docker), and
`--recover-after` successes back to `healthy`. It writes a row only when the state changes, so
a healthy service produces no messages at all, not one every few seconds.

Each row is a small record (`attempt`, `started`, `elapsed_ms`, `status`, `ok`, `state`,
`changed`, `error`), and like every gvnix command's rows it can go through SQL and out of a
port: a file, S3, MQTT or NATS.

### Example 1: the latest state of every host, in a NATS key-value bucket

```sh
# Once, on the NATS side: a bucket whose keys expire after 90 s without an update.
#   nats kv add health --ttl 90s
#
# In each container: every state change becomes the value of the key <host>.web.
# heartbeat=30 writes the last value again every 30 s, so the key stays alive while the
# watcher does. If the container dies without a word (killed, host down, network cut),
# the key expires: silence turns into "unknown" instead of a stale "healthy".
gvnix retry --every 10s --jitter 5s --start-period 1m \
  --sql "SELECT hostname() AS host, *" \
  --port 'out=nats://nats.example.net/{host}.web?kv=health&heartbeat=30&cred=nats' \
  'curl -fsS http://localhost:8080/health'
```

A dashboard or another service reads the bucket (`nats kv get health web-1.web`, or a watch on
the whole bucket) and sees one current value per host:

```json
{"host":"web-1","attempt":1,"started":1797827185659695800,"elapsed_ms":1,"slept_ms":0,"status":0,"ok":true,"state":"healthy","changed":true,"error":null}
```

Stopped politely (SIGTERM from a rolling update, Ctrl-C), the watcher writes one last row with
`"state":"stopped","error":"SIGTERM"`, so the bucket says the host was stopped, not that it failed.

### Example 2: triage, so alarms go to their own stream

`--out_<NAME>=CONDITION --port NAME=URI` sends the rows for which the SQL condition holds to
that port. Every other row continues to the normal output. This is gvnix's routing, and every
command has it.

```sh
# Once: a JetStream stream that stores every alarm.
#   nats stream add ALARMS --subjects 'alarms.>' --defaults
#
# Unhealthy rows go to alarms.<host>.web. js=true waits for the stream's acknowledgement,
# and a message resent after a reconnect is stored once. The other changes
# (healthy, stopped) are printed as rows on standard output, the container's log.
gvnix retry --every 10s --fail-after 2 \
  --sql "SELECT hostname() AS host, *" \
  --out_Down="state = 'unhealthy'" \
  --port 'Down=nats://nats.example.net/alarms.{host}.web?js=true&cred=nats' \
  'curl -fsS http://localhost:8080/health'
```

What the ALARMS stream held after we made the service return 503 (curl's exit 22):

```json
{"host":"web-1","attempt":6,"started":1797827195691990762,"elapsed_ms":3,"slept_ms":1996,"status":22,"ok":false,"state":"unhealthy","changed":true,"error":null}
```

In the container's log that looks like this (host, attempt, start, …, state, error); here a
watcher stopped by `--max-time`:

```
web-1	5	2026-12-21 04:31:24.412941180	0	0		false	stopped	true	out of time
```

Routing is "first matching rule wins" in 0.1, so an unhealthy row goes to the alarm port
*instead of* the normal output. To have both the alarm and the key-value state, run the two
watchers (they are cheap: one process each, idle between attempts).

### Example 3: the receiving side, triaged as well

The same binary subscribes. Here, on an operations host, alarms are read from NATS and sorted
into files: connection failures (curl's exit 7: nothing is listening) in one, HTTP errors
(exit 22: it answered, badly) in another, and anything else to standard output.

```sh
gvnix from jsonl --port 'in=nats://nats.example.net/alarms.>?cred=nats' \
  --sql "SELECT host, state, status, attempt" \
  --out_Refused="status = 7"  --port Refused=/var/log/alarms/refused.jsonl \
  --out_Http="status = 22"    --port Http=/var/log/alarms/http-errors.jsonl \
  --emit jsonl
```

```
$ cat /var/log/alarms/http-errors.jsonl
{"host":"web-2","state":"unhealthy","status":22,"attempt":4}
```

A port can also be another NATS subject, an MQTT topic or an S3 object, so the same three lines
could forward HTTP errors to a pager bridge and keep the rest for later.

### Where `cred=nats` comes from

`cred=nats` names a credential; the password itself is never in the command, the URI or the
image. gvnix looks it up in two places, in this order:

1. **Environment variables**, `GVNIX_CRED_<NAME>__<FIELD>` (two underscores). The natural form for
   containers: the orchestrator injects them from its secret store.

   ```yaml
   environment:                                   # compose.yaml; in Kubernetes: env + secretKeyRef
     GVNIX_CRED_NATS__USERNAME: ${NATS_USER}
     GVNIX_CRED_NATS__PASSWORD: ${NATS_PASS}
   ```

   Each gvnix process removes these variables from its own environment as it starts, so the
   commands it runs do not inherit them. One consequence: start gvnix commands from a normal
   shell (`sh`, `bash`, as the example's `start.sh` does), not from inside `gvnix sh`, which
   takes the variables for itself.

2. **A file**, `~/.gvnix/creds/nats.yml`, a flat YAML map. `hosts:` binds it to servers: the
   password is sent to those hosts only.

   ```yaml
   username: demo
   password: change-me-please
   hosts: [nats.example.net]
   ```

   gvnix reads it only when the directory is `0700`, the file `0600`, both yours, and neither a
   symbolic link.

`gvnix secret check nats` shows what it found, never the values:

```
$ gvnix secret check nats
nats: fields password, username (from the file)

$ chmod 644 ~/.gvnix/creds/nats.yml && gvnix secret check nats
gvnix secret: /root/.gvnix/creds/nats.yml: holds secrets, so it must be mode 0600 and yours (chmod 600 /root/.gvnix/creds/nats.yml)

$ gvnix seq 2 --port 'out=nats://localhost/test.a?cred=nats&tls=false'   # the file says hosts: [nats.example.net]
seq: nats://localhost: secret nats: bound to nats.example.net; not sent to localhost
```

**TLS.** With a credential, gvnix requires TLS: it will not send a password to a server that does
not offer it.

```
$ gvnix seq 2 --port 'out=nats://localhost/test.a?cred=nats'
seq: nats://localhost: the server does not offer TLS, which a credential, ca= or tls=true needs (tls=false sends the credential in clear text)
```

In production, give the NATS server a certificate and add `ca=/path/to/ca.pem` for a private CA.
For a local demo on a private network, `tls=false` says in writing that the password may go in
clear text; the example below does that. A wrong password gets the server's own answer:
`the server refused the connection: Authorization Violation`.

Secrets are plain text in 0.1 (environment or a `0600` file); there is no `password_file:` field
yet, and encrypted secrets come later.

## 4. A curl that cannot reach what it should not

Every connection gvnix makes (curl, and the S3, MQTT and NATS ports) is an action, `net.connect`,
checked against the policy **on each address the name resolves to**, with the address's class:
`loopback`, `private`, `link-local`, `cgnat`, `multicast`, `reserved` or `public`.

A system policy is a JSON file in `/etc/gvnix/policies/`, owned by root. It can only add refusals:

```json
{ "version": 1,
  "audit": { "file": "/var/log/gvnix/audit.jsonl" },
  "deny": [ { "net": ["link-local", "private", "cgnat"] } ] }
```

With it, in the same container:

```
$ gvnix curl -sS http://169.254.169.254/latest/meta-data/
curl: (7) connection refused by policy: http 169.254.169.254 (169.254.169.254:80, link-local): permission denied by policy /etc/gvnix/policies/50-net.policy.json: net.connect on http 169.254.169.254 (169.254.169.254:80, link-local)

$ gvnix curl -sS http://billing.internal/          # /etc/hosts: billing.internal = 10.20.30.40
curl: (7) connection refused by policy: http billing.internal (10.20.30.40:80, private): permission denied by policy …

$ gvnix curl -sS http://localhost:8080/health      # loopback is not denied
ok
$ gvnix curl -sS -o /dev/null -w "%{http_code}\n" https://example.com/
200
```

Two things to note:

- **The name does not matter, the address does.** `billing.internal` was refused because it
  resolved to a private address. A rule list of host names can be beaten by a resolver that
  answers with an internal address (DNS rebinding). An address-class rule cannot.
- **The refusal is curl's own exit code 7** ("could not connect"), so scripts and `retry` treat
  it like any unreachable host. A refused stage elsewhere exits 126.

Every decision lands in the audit log as one JSON line, allowed or denied:

```json
{"actions":[{"class":"Net","name":"net.connect","resources":[{"net":{"addr":"169.254.169.254","class":"link-local","host":"169.254.169.254","port":80,"scheme":"http","via_proxy":false}}]}],"command":"curl net.connect","decision":"deny",…,"reason":"permission denied by policy /etc/gvnix/policies/50-net.policy.json: …"}
```

### Tighter still: a health check that may only talk to itself

`GVNIX_RESTRICT_POLICY` holds one more policy in the environment. Like the files it can only
restrict, so honouring it from the environment cannot open anything:

```sh
export GVNIX_RESTRICT_POLICY='{"version":1,"deny":[{"net":["public","private","link-local","cgnat"]}]}'
gvnix curl -fsS http://localhost:8080/health      # ok: loopback
gvnix curl -sS https://example.com/               # curl: (7) connection refused by policy: … (public) …
```

Set it in the health check's or the watcher's environment, and a wrong or injected health URL
cannot send anything anywhere but the container itself.

## 5. All of it in one folder

Everything above as one runnable example: an Alpine image with the policy file, the audit
directory, a non-root user, the `HEALTHCHECK`, a start script with the start-up wait and both
watchers, and a compose file with NATS, its setup, and the alarm reader.

```
examples/alpine-health/
├── Dockerfile
├── gvnix/policies/50-net.policy.json
├── bin/start.sh          # the app, the start-up wait, the two watchers, a polite stop
├── bin/demo-app.sh       # a stand-in for your application
├── compose.yaml          # nats, nats-setup, web-1, ops
├── run-podman.sh         # the same with plain rootless podman
└── .env.example          # NATS_USER, NATS_PASS (copy to .env)
```

```sh
cp .env.example .env && docker compose up --build     # or: ./run-podman.sh up
docker compose exec web-1 rm /tmp/up                  # make it fail; touch /tmp/up to recover
```

What we saw with `run-podman.sh`: the health check reported `unhealthy` while the app returned
503; the alarm reached the ALARMS stream and the `ops` container wrote it to
`alarms/http-errors.jsonl` (`{"host":"web-1","state":"unhealthy","status":22,"attempt":5}`);
the bucket then held the recovered `healthy`. As user 10001 inside, `gvnix curl` to the metadata
address and to a public site was refused (exit 7) and logged in `audit-10001.jsonl`, and writing a
policy file failed (`Permission denied`). `podman stop` took 0.2 s, and the bucket's last value
said `"state":"stopped","error":"SIGTERM"`.

The policy in this image differs from section 4 on purpose: it denies `public`, `link-local`
and `cgnat`, and allows `private`, because the watchers must reach NATS on the internal network.
So gvnix commands in this container may talk to the container itself and the internal network,
never the internet or the metadata service. The `HEALTHCHECK` is narrowed further to loopback with
`GVNIX_RESTRICT_POLICY`.

`Dockerfile`:

```dockerfile
# An Alpine image with gvnix for health checks, health events to NATS and a network policy.
# Build:  docker build -t web-demo .      (or: podman build --format docker -t web-demo .)
FROM docker.io/library/alpine:3.22

# gvnix: one static binary, copied out of the published image (amd64 or arm64, picked for you).
COPY --from=docker.io/gssmahadevan/gvnix:0.1.7 /usr/bin/gvnix /usr/local/bin/gvnix

# The system policy: root-owned, not writable by the app user, read by every gvnix command.
# gvnix refuses to run at all if this directory or file is writable by group or others.
COPY gvnix/policies/50-net.policy.json /etc/gvnix/policies/50-net.policy.json
RUN chmod 755 /etc/gvnix /etc/gvnix/policies \
 && chmod 644 /etc/gvnix/policies/50-net.policy.json \
 # the audit log: one file per user (audit-<uid>.jsonl), in a sticky directory anyone can add to
 && mkdir -p /var/log/gvnix && chmod 1733 /var/log/gvnix \
 && adduser -D -u 10001 app

COPY bin/start.sh bin/demo-app.sh /app/
RUN chmod 755 /app/start.sh /app/demo-app.sh

USER app
WORKDIR /home/app
ENV NATS_URL=nats://nats:4222

# The orchestrator's check. GVNIX_RESTRICT_POLICY narrows this one command further:
# it may connect to the container itself (loopback) and nothing else.
HEALTHCHECK --interval=10s --timeout=2s --retries=3 \
  CMD ["sh", "-c", "GVNIX_RESTRICT_POLICY='{\"version\":1,\"deny\":[{\"net\":[\"public\",\"private\",\"link-local\",\"cgnat\"]}]}' exec gvnix curl -fsS http://localhost:8080/health"]

# NATS credentials are given at run time, never baked into the image:
#   GVNIX_CRED_NATS__USERNAME, GVNIX_CRED_NATS__PASSWORD   (see compose.yaml)
ENTRYPOINT ["/app/start.sh"]
```

`gvnix/policies/50-net.policy.json`:

```json
{
  "version": 1,
  "audit": { "file": "/var/log/gvnix/audit-{uid}.jsonl" },
  "deny": [
    { "net": ["link-local", "cgnat", "public"] }
  ]
}
```

`bin/start.sh`:

```sh
#!/bin/sh
# Starts the application, waits until it is healthy, then two health watchers that publish
# to NATS. Needs NATS_URL and the credential nats (GVNIX_CRED_NATS__USERNAME/__PASSWORD).
set -u

# The NATS connection. tls=false: the demo's NATS server has no TLS, so we must say that a
# password may go in clear text (gvnix refuses otherwise). In production, give the server TLS
# and use ca=/path/to/ca.pem instead of tls=false.
NATS_OPTS="cred=nats&tls=false"

# 1. The application.
/app/demo-app.sh &
APP=$!

# 2. Start-up wait: 1s, 2s, 4s … up to 15s between tries, give up after 2 minutes.
gvnix retry -v --policy exponential --max-sleep 15s --max-time 2m \
  'curl -fsS http://localhost:8080/health' || { echo "app never became healthy" >&2; exit 1; }

# 3. Watcher 1: the latest state of this host as key <host>.web in the KV bucket "health".
#    heartbeat=30 writes the value again every 30 s; with the bucket's TTL of 90 s, a host
#    that dies without a word disappears from the bucket.
gvnix retry --every 10s --jitter 5s \
  --sql "SELECT hostname() AS host, *" \
  --port "out=$NATS_URL/{host}.web?kv=health&heartbeat=30&$NATS_OPTS" \
  'curl -fsS http://localhost:8080/health' &
W1=$!

# 4. Watcher 2: triage. Unhealthy rows go to the JetStream stream ALARMS (subject
#    alarms.<host>.web, acknowledged, stored once); the other state changes are printed as
#    rows on standard output, the container's log.
gvnix retry --every 10s --fail-after 2 \
  --sql "SELECT hostname() AS host, *" \
  --out_Down="state = 'unhealthy'" \
  --port "Down=$NATS_URL/alarms.{host}.web?js=true&$NATS_OPTS" \
  'curl -fsS http://localhost:8080/health' &
W2=$!

# Stop politely: the watchers write a last row, state "stopped", before they exit.
trap 'kill -TERM $W1 $W2 $APP 2>/dev/null; wait $W1 $W2; exit 0' TERM INT
wait $APP
```

`bin/demo-app.sh`:

```sh
#!/bin/sh
# A stand-in for your application: answers http://localhost:8080/health with 200 while
# /tmp/up exists, 503 otherwise (rm /tmp/up to make it "fail", touch /tmp/up to recover).
# Note: it prepares each answer before the request arrives, so a change shows one request late.
touch /tmp/up
while :; do
  if [ -e /tmp/up ]; then r="200 OK"; else r="503 Down"; fi
  printf 'HTTP/1.0 %s\r\nContent-Length: 3\r\n\r\nok\n' "$r" | nc -l -p 8080 >/dev/null 2>&1
done
```

`compose.yaml`:

```yaml
# docker compose up --build      (values from .env: copy .env.example first)
# Services: nats (the broker), nats-setup (creates the stream and the bucket, then exits),
# web-1 (the Alpine image with gvnix), ops (reads alarms and sorts them into files).
services:
  nats:
    image: docker.io/library/nats:2.11-alpine
    command: ["-js", "--user", "${NATS_USER}", "--pass", "${NATS_PASS}"]

  nats-setup:
    image: docker.io/natsio/nats-box:latest
    depends_on: [nats]
    environment:
      NATS_URL: nats://nats:4222
      NATS_USER: ${NATS_USER}
      NATS_PASSWORD: ${NATS_PASS}
    # ALARMS keeps every alarm; health keeps one value per key and drops it after 90 s of silence
    command: >
      sh -c 'until nats server check connection >/dev/null 2>&1; do sleep 1; done;
             nats stream add ALARMS --subjects "alarms.>" --defaults;
             nats kv add health --ttl 90s'

  web-1:
    build: .
    hostname: web-1
    depends_on:
      nats-setup: { condition: service_completed_successfully }
    environment:
      NATS_URL: nats://nats:4222
      # the credential "nats" (fields username and password), read by gvnix as @cred:nats / cred=nats
      GVNIX_CRED_NATS__USERNAME: ${NATS_USER}
      GVNIX_CRED_NATS__PASSWORD: ${NATS_PASS}

  ops:
    image: docker.io/gssmahadevan/gvnix:0.1.7
    depends_on:
      nats-setup: { condition: service_completed_successfully }
    environment:
      GVNIX_CRED_NATS__USERNAME: ${NATS_USER}
      GVNIX_CRED_NATS__PASSWORD: ${NATS_PASS}
    volumes: ["./alarms:/alarms"]
    # every alarm from every host: connection failures (curl exit 7) and HTTP errors (exit 22)
    # into their own files, anything else to the log
    command:
      - gvnix
      - from
      - jsonl
      - --port
      - in=nats://nats:4222/alarms.>?cred=nats&tls=false
      - --sql
      - SELECT host, state, status, attempt
      - --out_Refused=status = 7
      - --port
      - Refused=/alarms/refused.jsonl
      - --out_Http=status = 22
      - --port
      - Http=/alarms/http-errors.jsonl
      - --emit
      - jsonl
```

`.env.example`:

```sh
# Copy to .env and change both values. They are demo values: never commit a real .env.
NATS_USER=demo
NATS_PASS=change-me-please
```

`run-podman.sh` is in the example folder (the same containers, started with `podman run` on a
podman network).

## 6. What this does not do (yet)

Plainly, because these matter when you decide:

- **The policy governs gvnix, not the container.** Alpine still has BusyBox `wget` and `nc`, and
  your application can open any socket. A policy covers the whole container only when gvnix is
  the only executable besides the application, the root filesystem is read-only, writable mounts
  are `noexec` and no interpreter is installed. The FROM-scratch image `gssmahadevan/gvnix` is built for
  that case. On Alpine, treat the policy as protection for the commands you run *through* gvnix
  (health checks, scripts, operators' commands), plus an audit trail of them.
- **Address classes, not CIDRs, in 0.1.** "Deny 10.42.0.0/16 only" comes later; rules by host name
  are not planned (see above for why).
- **The NATS and MQTT ports are previews.** NATS: user/password or token only (no NKEY or JWT
  `.creds` files), no cluster failover, TLS on Linux only; core publishes are at most once,
  `js=true` and `kv=` are stored once. MQTT: publish only, QoS 0 or 1.
- **Secrets are plain-text files or environment variables**, protected only by permissions;
  on a computer with a TPM they can be encrypted ([guide 15](15-secrets.md)).
- `retry`'s routing is first-match only (`--mode all` is planned), and the command's own output
  is discarded in 0.1 (success is its exit status).

The full list is in [LIMITATIONS.md](../LIMITATIONS.md).

## Try it

```sh
docker run --rm docker.io/gssmahadevan/gvnix retry --examples
docker run --rm docker.io/gssmahadevan/gvnix retry --plan --policy exponential --tries 6 --max-sleep 8s true
```

- Code, docs and the release binaries (Linux x86-64 and arm64, macOS): https://github.com/gvlnm/gvnix
- Image (amd64 + arm64): https://hub.docker.com/r/gssmahadevan/gvnix
- `retry` in full: [applets/retry/USAGE.md](../../applets/retry/USAGE.md)

gvnix is GPL-3.0-or-later. It was built by AI agents under one person's direction: Claude as the
master agent, Qwen3.8 and Qwen4-35B (open weights, run locally) as workers, and every command is
tested against the real GNU, procps or iproute2 tool before it is merged. Bug reports are welcome.
