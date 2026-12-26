#!/bin/sh
# The same as compose.yaml with plain rootless podman (no compose tool needed).
# Usage: ./run-podman.sh up | down
set -eu
cd "$(dirname "$0")"
[ -f .env ] || cp .env.example .env
. ./.env
NET=gvnix-demo
case "${1:-up}" in
up)
  podman build -q --format docker -t localhost/gvnix-web-demo . >/dev/null
  podman network exists $NET || podman network create $NET >/dev/null
  podman run -d --name nats --network $NET docker.io/library/nats:2.11-alpine \
    -js --user "$NATS_USER" --pass "$NATS_PASS" >/dev/null
  podman run --rm --network $NET -e NATS_URL=nats://nats:4222 -e NATS_USER="$NATS_USER" \
    -e NATS_PASSWORD="$NATS_PASS" docker.io/natsio/nats-box:latest sh -c '
      until nats server check connection >/dev/null 2>&1; do sleep 1; done
      nats stream add ALARMS --subjects "alarms.>" --defaults >/dev/null
      nats kv add health --ttl 90s >/dev/null'
  mkdir -p alarms
  podman run -d --name ops --network $NET -v "$PWD/alarms:/alarms:Z" \
    -e GVNIX_CRED_NATS__USERNAME="$NATS_USER" -e GVNIX_CRED_NATS__PASSWORD="$NATS_PASS" \
    docker.io/gssmahadevan/gvnix:0.1.2 gvnix from jsonl \
    --port 'in=nats://nats:4222/alarms.>?cred=nats&tls=false' \
    --sql 'SELECT host, state, status, attempt' \
    --out_Refused='status = 7' --port Refused=/alarms/refused.jsonl \
    --out_Http='status = 22' --port Http=/alarms/http-errors.jsonl --emit jsonl >/dev/null
  podman run -d --name web-1 --hostname web-1 --network $NET \
    -e GVNIX_CRED_NATS__USERNAME="$NATS_USER" -e GVNIX_CRED_NATS__PASSWORD="$NATS_PASS" \
    localhost/gvnix-web-demo >/dev/null
  echo "up: podman logs -f web-1; podman exec web-1 rm /tmp/up (fail) / touch /tmp/up (recover)"
  ;;
down)
  podman rm -f -t 15 web-1 ops nats >/dev/null 2>&1 || true
  podman network rm $NET >/dev/null 2>&1 || true
  echo down
  ;;
esac
