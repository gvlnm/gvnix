# 19. Your app on the gvnix image: no distribution, still debuggable, with a policy

> gvnix 0.1.0 · [all guides](README.md) · the complete example folder is
> [examples/gvnix-image-app](examples/gvnix-image-app/); everything below was built and run with
> rootless podman, outputs copied from those runs

Teams that ship a static binary (Go, Rust, Zig, static C) often choose between two images:

- **Alpine or Debian slim**: a shell, `ps`, `ls`, `curl` for debugging and health checks, and with
  them a package manager, an interpreter or two, and a few hundred files to scan and patch.
- **`FROM scratch` or distroless**: only the app. Small and clean, until something goes wrong
  and `docker exec` has nothing to run, or the health check needs a `curl` that is not there.

The gvnix image is a third option: `FROM scratch` plus **one** static binary (33 MB, amd64 and
arm64) that is `ls`, `ps`, `ss`, `du`, `find`, `grep`, `curl`, `retry`, a shell and over a hundred other
commands. No libc, no package manager, no interpreter. And because every one of those commands asks
gvnix's policy before acting, **one policy file governs everything that can run in the container
besides your app**.

## 1. The result

```
$ podman image ls localhost/demo-web --format '{{.Size}}'
35.2 MB

$ podman exec web gvnix ps -eo pid,user,rss,args
    PID USER       RSS COMMAND
      1 app        672 /run/podman-init -- /app/demo-web
      7 app        468 /app/demo-web
     26 app       9340 gvnix ps -eo pid,user,rss,args

$ podman exec web gvnix du -sh /usr/bin/gvnix /app/demo-web
33M	/usr/bin/gvnix
476K	/app/demo-web
```

The app is a 476 KB Rust web server (a stand-in for yours). Running as the image's user `app`
(uid 1000), on a read-only root file system, with all capabilities dropped.

## 2. The Dockerfile

```dockerfile
# Your application on the gvnix image: no distribution, no shell, no package manager.
# The final image holds /usr/bin/gvnix, your binary, a policy file and empty directories.
# Build:  docker build -t demo-web .      (or: podman build --format docker -t demo-web .)

# 1. Build the application as a static binary (Rust on Alpine links musl statically).
#    Go: CGO_ENABLED=0 go build; C: -static. Anything that runs without a libc on the image.
FROM docker.io/library/rust:1-alpine AS build
WORKDIR /src
COPY app/ .
RUN cargo build --release

# 2. Lay out the final file system with the right owners and modes; the final stage
#    has no shell to run chmod in, so it is prepared here and copied in one piece.
COPY gvnix/policies/ /rootfs/etc/gvnix/policies/
RUN mkdir -p /rootfs/app /rootfs/data/backups /rootfs/var/log/gvnix /rootfs/tmp \
 && cp target/release/demo-web /rootfs/app/ \
 && chmod 755 /rootfs/etc/gvnix /rootfs/etc/gvnix/policies \
 && chmod 644 /rootfs/etc/gvnix/policies/*.json \
 && chmod 1733 /rootfs/var/log/gvnix \
 && chmod 1777 /rootfs/tmp \
 && chown -R 1000:1000 /rootfs/data

# 3. The image: gvnix (FROM scratch, amd64 or arm64) plus the files above.
FROM docker.io/gssmahadevan/gvnix:0.1.0
COPY --from=build /rootfs/ /
# The image has a user "app" (uid 1000); nothing runs as root.
USER app
WORKDIR /data
EXPOSE 8080
# Exec form: no shell needed. (The image's /bin/sh is gvnix's own shell, bound by the same policy.)
HEALTHCHECK --interval=10s --timeout=3s --start-period=5s --retries=2 \
  CMD ["gvnix", "curl", "-fsS", "-o", "/dev/null", "http://localhost:8080/health"]
ENTRYPOINT ["/app/demo-web"]
```

Already have an image built `FROM scratch` or distroless? Replace the final `FROM` with the gvnix
image and add the policy: nothing else changes.

## 3. The policy

`gvnix/policies/50-app.policy.json`, root-owned and read-only in the image:

```json
{
  "version": 1,
  "audit": { "file": "/var/log/gvnix/audit-{uid}.jsonl" },
  "deny": [
    { "class": "exec", "paths": ["/**"] },
    { "net": ["public", "link-local", "cgnat"] },
    { "class": "delete", "paths": ["/data/backups/**"] },
    { "class": "write", "paths": ["/etc/**", "/app/**"] }
  ]
}
```

| Rule | Effect |
|---|---|
| exec `/**` | gvnix commands, the shell and `find -exec` cannot start programs (the runtime still starts your app) |
| net | no internet, no cloud metadata (`169.254.169.254`); the container itself and the internal network are allowed (the watcher must reach NATS) |
| delete | backups survive a mistyped `rm -r` |
| write | the app and the configuration stay as built, even on a writable root |
| audit | every decision, one JSON line per command |

## 4. What an operator can do with `podman exec` (or `kubectl exec`)

Look around, as with any small Linux:

```
$ podman exec web gvnix id
uid=1000(app) gid=1000(app) groups=1000(app)

$ podman exec web gvnix ls -l /app /data
/app:
total 476
-rwxr-xr-x 1 root root 484104 Dec 21 09:16 demo-web

/data:
total 8
drwxr-xr-x 2 app app 4096 Dec 21 09:16 backups
-rw-r--r-- 1 app app  120 Dec 21 09:24 requests.log

$ podman exec web gvnix ss -tln
State  Recv-Q Send-Q Local Address:Port Peer Address:PortProcess
LISTEN 0      128          0.0.0.0:8080      0.0.0.0:*
```

Plus `gvnix tail -F`, `grep`, `du`, `find`, `top`-like `ps` queries
([guide 08](08-ps.md)), `curl` to a neighbour, and `gvnix sh` for an interactive shell. What the
policy forbids is refused, whoever asks:

```
$ podman exec web gvnix curl -sS -m 3 http://169.254.169.254/latest/meta-data/
curl: (7) connection refused by policy: http 169.254.169.254 (169.254.169.254:80, link-local): permission denied by policy /etc/gvnix/policies/50-app.policy.json: net.connect on http 169.254.169.254 (169.254.169.254:80, link-local)

$ podman exec web gvnix curl -sS -m 3 -o /dev/null https://example.com/
curl: (7) connection refused by policy: https example.com (104.20.23.154:443, public): permission denied by policy … (and the same for each of its addresses)

$ podman exec web gvnix rm -r /data/backups
rm: permission denied by policy /etc/gvnix/policies/50-app.policy.json: rm.delete on /data/backups

$ podman exec web gvnix sh -c /app/demo-web
error: failed to execute command '/app/demo-web': /app/demo-web: permission denied by policy /etc/gvnix/policies/50-app.policy.json: gvnix.exec on /app/demo-web

$ podman exec web gvnix touch /app/x
touch: permission denied by policy /etc/gvnix/policies/50-app.policy.json: touch.write on /app/x
```

And a file written to the data volume cannot be run: it is mounted `noexec`.

```
$ podman exec web gvnix cp /usr/bin/gvnix /data/gv
$ podman exec web /data/gv ls
Error: runc: exec failed: unable to start container process: exec: "/data/gv": permission denied: OCI permission denied
```

Every refusal is in the audit log, and the log is rows:

```
$ podman exec web gvnix from jsonl /var/log/gvnix/audit-1000.jsonl --sql "SELECT command, reason WHERE decision = 'deny'" --emit jsonl
{"command":"curl net.connect","reason":"permission denied by policy /etc/gvnix/policies/50-app.policy.json: net.connect on http 169.254.169.254 (169.254.169.254:80, link-local)"}
…
{"command":"rm -r /data/backups","reason":"permission denied by policy /etc/gvnix/policies/50-app.policy.json: rm.delete on /data/backups"}
{"command":"/app/demo-web","reason":"permission denied by policy /etc/gvnix/policies/50-app.policy.json: gvnix.exec on /app/demo-web"}
{"command":"touch /app/x","reason":"permission denied by policy /etc/gvnix/policies/50-app.policy.json: touch.write on /app/x"}
```

## 5. A health watcher from the same image

The same image, started with a different entrypoint, is a sidecar that checks the app every 10
seconds and publishes **state changes** to NATS ([guide 13](13-ports.md),
[guide 14](14-triage.md)): the latest state in a key-value bucket, unhealthy states as alarms in a
JetStream stream, and the rest in its log. From `compose.yaml`:

```yaml
  watch:
    image: demo-web             # the same image: gvnix, the policy, nothing else
    depends_on:
      web: { condition: service_started }
      nats-setup: { condition: service_completed_successfully }
    healthcheck: { disable: true }   # the image's check is for the app, not the watcher
    read_only: true
    cap_drop: [ALL]
    volumes:
      - audit:/var/log/gvnix    # the policy asks for an audit log; gvnix runs nothing it cannot audit
    environment:
      # the credential "nats" (fields username, password), used as cred=nats
      GVNIX_CRED_NATS__USERNAME: ${NATS_USER}
      GVNIX_CRED_NATS__PASSWORD: ${NATS_PASS}
    entrypoint:
      - gvnix
      - retry
      - --every=10s
      - --fail-after=2
      - --sql=SELECT 'web' AS host, *
      - --out_Latest+=TRUE
      - --port=Latest=nats://nats:4222/web.http?kv=health&heartbeat=30&format=jsonl&cred=nats&tls=false
      - --out_Down=state = 'unhealthy'
      - --port=Down=nats://nats:4222/alarms.web.http?js=true&format=jsonl&cred=nats&tls=false
      - curl -fsS -o /dev/null -m 3 http://web:8080/health
```

The rule order matters: the first matching rule wins, so the copy for the bucket (`+=`) comes
before the alarm rule. And the audit volume is not optional: the policy asks for an audit log, so
on a read-only file system without it the watcher refuses to start
(`retry: the audit log /var/log/gvnix/audit-1000.jsonl cannot be opened (Read-only file system): a
policy file asks for one, so nothing runs without it`).

What happened in the run: the app was made to fail (`gvnix touch /data/down`: it then answers 503),
recovered, and was then stopped.

```
$ podman logs watch
web	1	2026-12-21 09:22:50.910787723	3	0	0	true	healthy	true
web	5	2026-12-21 09:23:31.041024210	3	9996	0	true	healthy	true
```

The two unhealthy rows went to NATS, not the log. An `ops` container (the plain gvnix image)
subscribes to `alarms.>` and sorts them by curl's exit code: 22 is an HTTP error from the app,
anything else means unreachable:

```
$ cat alarms/http-errors.jsonl
{"host":"web","state":"unhealthy","status":22,"attempt":3}
$ cat alarms/unreachable.jsonl
{"host":"web","state":"unhealthy","status":6,"attempt":7}
```

The bucket keeps the latest state of each service:

```
$ nats kv get health web.http --raw
{"host":"web","attempt":7,"started":1797845031104472873,"elapsed_ms":3,"slept_ms":9996,"status":6,"ok":false,"state":"unhealthy","changed":true,"error":null}
```

`podman stop watch` took 0.23 s, and the watcher's last word in the bucket was
`"state":"stopped","error":"SIGTERM"`. If a watcher dies without a word, the heartbeat stops and
the key expires after the bucket's 90 s: silence becomes "unknown", not a stale "healthy".

## 6. Run it

```
examples/gvnix-image-app/
├── Dockerfile
├── app/                               # the stand-in app (Cargo.toml, src/main.rs)
├── gvnix/policies/50-app.policy.json
├── compose.yaml                       # nats, nats-setup, web, watch, ops
├── run-podman.sh                      # the same with plain rootless podman
└── .env.example                       # NATS_USER, NATS_PASS (copy to .env)
```

```sh
cp .env.example .env && docker compose up --build     # or: ./run-podman.sh up
docker compose exec web gvnix touch /data/down        # fail; gvnix rm /data/down to recover
docker compose logs -f watch; cat alarms/*.jsonl
```

The runs above used `run-podman.sh`. `compose.yaml` has the same containers and options, with one
difference: it mounts the data volume without `noexec`. Add it with your runtime's volume options
(`run-podman.sh` shows podman's `--mount type=volume,…,noexec`).

## 7. Where this is a boundary

In this container, everything that can run besides your app is gvnix: the image has no other
program, the root is read-only, the writable places are `noexec`, and there is no interpreter.
So the policy is not just a guard rail for operators' commands, it is the set of things anyone who
gets a shell here can do: no downloads from the internet, no metadata credentials, no new
programs, no deleted backups. Your app itself is not governed by gvnix (it is not a gvnix
command), so its own network access is a matter for your network policy.

On a full distribution the same policy governs only what is run *through* gvnix
([guide 16](16-policies.md) §7, [guide 18](18-health-checks-on-alpine.md) for Alpine).

## What it does not do (yet)

- For `https` to your own services, copy your private CA into the image and use `--cacert` (curl)
  or `ca=` (ports).
- No time-zone database: times are UTC unless you copy `/usr/share/zoneinfo` in
  ([LIMITATIONS.md](../LIMITATIONS.md) §1).
- `net` rules are address classes; "only NATS at 10.89.0.5" needs a network policy for now.
- The NATS and MQTT ports are previews ([guide 13](13-ports.md)).
- Full list: [LIMITATIONS.md](../LIMITATIONS.md) §10.
