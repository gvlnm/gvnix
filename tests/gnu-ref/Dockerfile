# GNU reference environment (03 C0.3, 06 §3). Pinned base image digest + pinned package
# versions; the versions are recorded in VERSIONS.md and checked by `cargo xtask gnu-ref`.
# If a pinned version disappears from the archive the build fails: update the pins,
# VERSIONS.md, and every spec card whose `gnu_ref` changes, together.
FROM ubuntu:24.04@sha256:fe81560990fae86dc4743202b2cb4d3df98d0bcf949173cecef15ce1127ef852

ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update \
 && apt-get install -y --no-install-recommends --allow-downgrades \
      coreutils=9.4-3ubuntu6.3 \
      findutils=4.9.0-5build1 \
      grep=3.11-4build1 \
      sed=4.9-2ubuntu0.24.04.1 \
      util-linux=2.39.3-9ubuntu6.6 \
      procps=2:4.0.4-4ubuntu3.3 \
      iproute2=6.1.0-1ubuntu6.4 \
      net-tools=2.10-0.1ubuntu4.4 \
      iputils-ping=3:20240117-1ubuntu0.1 \
      socat=1.8.0.0-4ubuntu0.1 \
      sysvinit-utils=3.08-6ubuntu3 \
      plocate=1.1.19-2ubuntu2 \
      faketime=0.9.10-2.1 \
      libfaketime=0.9.10-2.1 \
      hyperfine=1.18.0-2build1 \
      time=1.9-0.2build1 \
 && apt-mark hold coreutils findutils grep sed util-linux procps iproute2 net-tools iputils-ping \
 && rm -rf /var/lib/apt/lists/*

# Determinism (06 §2). Tests add GVNIX_TEST_NOW / faketime, HOME, and the work dir.
ENV LC_ALL=C.UTF-8 TZ=UTC COLUMNS=80
WORKDIR /work

# Never root (owner, 2026-12-02): a container started without `--user` (an agent's own
# `docker run`, a forgotten flag) runs as an unprivileged user, never as root. xtask passes
# the caller's `--user uid:gid` anyway, so files written to bind mounts are the caller's.
ENV HOME=/tmp
USER 1000:1000
