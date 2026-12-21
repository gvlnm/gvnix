# An Alpine image with gvnix for health checks, health events to NATS and a network policy.
# Build:  docker build -t web-demo .      (or: podman build --format docker -t web-demo .)
FROM docker.io/library/alpine:3.22

# gvnix: one static binary, copied out of the published image (amd64 or arm64, picked for you).
COPY --from=docker.io/gssmahadevan/gvnix:0.1.0 /usr/bin/gvnix /usr/local/bin/gvnix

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
