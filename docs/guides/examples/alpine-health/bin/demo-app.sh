#!/bin/sh
# A stand-in for your application: answers http://localhost:8080/health with 200 while
# /tmp/up exists, 503 otherwise (rm /tmp/up to make it "fail", touch /tmp/up to recover).
# Note: it prepares each answer before the request arrives, so a change shows one request late.
touch /tmp/up
while :; do
  if [ -e /tmp/up ]; then r="200 OK"; else r="503 Down"; fi
  printf 'HTTP/1.0 %s\r\nContent-Length: 3\r\n\r\nok\n' "$r" | nc -l -p 8080 >/dev/null 2>&1
done
