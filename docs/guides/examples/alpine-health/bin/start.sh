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
