#!/bin/sh
# The same as compose.yaml with plain rootless podman (no compose tool needed).
# Usage: ./run-podman.sh up | down
set -eu
cd "$(dirname "$0")"
[ -f .env ] || cp .env.example .env
. ./.env
NET=gvnix-app-demo
CRED="-e GVNIX_CRED_NATS__USERNAME=$NATS_USER -e GVNIX_CRED_NATS__PASSWORD=$NATS_PASS"
case "${1:-up}" in
up)
  podman build -q --format docker -t localhost/demo-web . >/dev/null
  podman network exists $NET || podman network create $NET >/dev/null
  podman run -d --name nats --network $NET docker.io/library/nats:2.11-alpine \
    -js --user "$NATS_USER" --pass "$NATS_PASS" >/dev/null
  podman run --rm --network $NET -e NATS_URL=nats://nats:4222 -e NATS_USER="$NATS_USER" \
    -e NATS_PASSWORD="$NATS_PASS" docker.io/natsio/nats-box:latest sh -c '
      until nats server check connection >/dev/null 2>&1; do sleep 1; done
      nats stream add ALARMS --subjects "alarms.>" --defaults >/dev/null
      nats kv add health --ttl 90s >/dev/null'
  mkdir -p alarms
  # shellcheck disable=SC2086
  podman run -d --name ops --network $NET -v "$PWD/alarms:/alarms:Z" $CRED \
    docker.io/gssmahadevan/gvnix:0.1.1 gvnix from jsonl \
    --port='in=nats://nats:4222/alarms.>?cred=nats&tls=false' \
    --sql='SELECT host, state, status, attempt' \
    --out_Http='status = 22' --port=Http=/alarms/http-errors.jsonl \
    --port=out=/alarms/unreachable.jsonl --emit=jsonl >/dev/null
  # the data volume is mounted noexec: nothing written there can be run
  podman run -d --name web --hostname web --network $NET --init --read-only --cap-drop ALL \
    --tmpfs /tmp:rw,noexec,nosuid,mode=1777 \
    --mount type=volume,src=demo-web-data,dst=/data,noexec \
    -v demo-web-audit:/var/log/gvnix -p 8080:8080 localhost/demo-web >/dev/null
  # shellcheck disable=SC2086
  # the watcher shares the audit volume: the policy asks for an audit log, and gvnix runs
  # nothing it cannot audit
  podman run -d --name watch --network $NET --read-only --cap-drop ALL --no-healthcheck $CRED \
    -v demo-web-audit:/var/log/gvnix --entrypoint gvnix \
    localhost/demo-web retry --every=10s --fail-after=2 \
    --sql="SELECT 'web' AS host, *" \
    --out_Latest+=TRUE \
    --port='Latest=nats://nats:4222/web.http?kv=health&heartbeat=30&format=jsonl&cred=nats&tls=false' \
    --out_Down="state = 'unhealthy'" \
    --port='Down=nats://nats:4222/alarms.web.http?js=true&format=jsonl&cred=nats&tls=false' \
    'curl -fsS -o /dev/null -m 3 http://web:8080/health' >/dev/null
  echo "up: podman logs -f watch; podman exec web gvnix touch /data/down (fail) / gvnix rm /data/down (recover)"
  ;;
down)
  podman rm -f -t 15 watch web ops nats >/dev/null 2>&1 || true
  podman volume rm demo-web-data demo-web-audit >/dev/null 2>&1 || true
  podman network rm $NET >/dev/null 2>&1 || true
  echo down
  ;;
esac
