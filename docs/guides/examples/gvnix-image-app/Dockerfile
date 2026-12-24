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
FROM docker.io/gssmahadevan/gvnix:0.1.1
COPY --from=build /rootfs/ /
# The image has a user "app" (uid 1000); nothing runs as root.
USER app
WORKDIR /data
EXPOSE 8080
# Exec form: no shell needed. (The image's /bin/sh is gvnix's own shell, bound by the same policy.)
HEALTHCHECK --interval=10s --timeout=3s --start-period=5s --retries=2 \
  CMD ["gvnix", "curl", "-fsS", "-o", "/dev/null", "http://localhost:8080/health"]
ENTRYPOINT ["/app/demo-web"]
