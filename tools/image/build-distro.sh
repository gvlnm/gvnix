#!/usr/bin/env bash
# gvnix-distro (owner 2026-12-05): a FROM-scratch image with gvnix as the whole userland, like
# Alpine's busybox. An app image is `FROM localhost/gvnix-distro` + its binary and files.
#
#   tools/image/build-distro.sh [--arch amd64|arm64] [--no-build] [--bin PATH] [--list-bin PATH]
#                               [--out DIR] [--tag NAME] [--no-save]
#
# --arch (owner 2026-12-09: x86-64 for Linux, WSL and Docker users, arm64 for Macs): the image's
# platform, default amd64. arm64 builds aarch64-unknown-linux-musl with `cargo zigbuild` (zig in
# ~/.local/bin) unless --bin is given. A binary this machine cannot run needs --list-bin: a gvnix
# of the SAME commit that runs here, for the applet list and the version text (`make
# image-multiarch` passes its x86-64 build). The image itself needs no emulation: FROM scratch,
# COPY only.
#
# `cargo xtask scratch-check` (ci-full) runs it with --bin (its static release binary),
# --tag localhost/gvnix-distro:ci and --no-save.
#
# Builds the static release binary (the flags `cargo xtask` uses for benchmarks: glibc
# crt-static, non-PIE), strips it, lays out a root file system and builds the image with
# rootless podman (never docker, never root). Leaves:
#   localhost/gvnix-distro:<short sha> and :latest   in podman's storage
#   $OUT/gvnix-distro-<sha>.oci.tar                  `docker load -i` / `podman load -i`
#   $OUT/gvnix-distro-<sha>.rootfs/                  the tree, for inspection
# What goes in (docs/12-portability.md §"scratch images"): /usr/bin/gvnix + one symlink per
# applet (and /bin, /sbin as links to usr/bin), /tmp 1777, /etc/passwd and /etc/group (root,
# nobody, app=1000), /etc/ssl/certs/ca-certificates.crt from the build host (for curl,
# later; gvnix falls back to built-in roots without it), /etc/os-release, empty /etc/gvnix and
# /var/lib/gvnix, /etc/gvnix/policies/default.policy.json (allow-all) and the restricted sample
# in /usr/share/gvnix/examples. No zoneinfo: gvnix carries IANA 2026f itself (api-0.120).
# /bin/sh is gvnix's shell (M7).
set -euo pipefail
umask 022
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
OUT="${HOME}/work/images"
build=1; save=1; BIN=""; TAG=""; ARCH=amd64; LISTBIN=""
while [ $# -gt 0 ]; do
  case "$1" in
    --no-build) build=0 ;;
    --out) OUT="$2"; shift ;;
    --bin) BIN="$2"; build=0; shift ;;
    --tag) TAG="$2"; shift ;;
    --arch) ARCH="$2"; shift ;;
    --list-bin) LISTBIN="$2"; shift ;;
    --no-save) save=0 ;;
    *) sed -n '2,28p' "$0"; exit 2 ;;
  esac
  shift
done
case "$ARCH" in
  amd64) T=x86_64-unknown-linux-gnu; machine=x86_64; elf='x86-64' ;;
  arm64) T=aarch64-unknown-linux-musl; machine=aarch64; elf='ARM aarch64' ;;
  *) echo "build-distro: --arch amd64 or arm64, not '$ARCH'" >&2; exit 2 ;;
esac
[ -n "$BIN" ] || BIN="${CARGO_TARGET_DIR:-$ROOT/target}/$T/release/gvnix"
# absolute: the script works inside the image tree below
BIN="$(realpath -m "$BIN")"; [ -z "$LISTBIN" ] || LISTBIN="$(realpath -e "$LISTBIN")"
mkdir -p "$OUT"; OUT="$(cd "$OUT" && pwd)"
cd "$ROOT"
flags="$ROOT/tools/image/release-flags.sh"
[ "$build" = 0 ] || export CFLAGS="$("$flags" cflags)"
if [ "$build" = 1 ] && [ "$ARCH" = amd64 ]; then
  cargo build -q --release -p gvnix-cli --bin gvnix --target "$T" --config \
    "target.$T.rustflags=[\"-C\", \"relocation-model=static\", \"-C\", \"target-feature=+crt-static\", \"-C\", \"link-arg=-Wl,--wrap=__register_frame_info\", \"-C\", \"link-arg=-Wl,--wrap=__deregister_frame_info\"]" \
    --config "$("$flags" config "$T")"
elif [ "$build" = 1 ]; then
  PATH="$HOME/.local/bin:$PATH" cargo zigbuild -q --release -p gvnix-cli --bin gvnix --target "$T" --config "$("$flags" config "$T")"
fi
[ "$build" = 0 ] || "$flags" check "$BIN"
file "$BIN" | grep -qE 'statically linked|static-pie linked' || { echo "build-distro: $BIN is not static" >&2; exit 1; }
file "$BIN" | grep -q "$elf" || { echo "build-distro: $BIN is not an $ARCH binary" >&2; exit 1; }
if [ -z "$LISTBIN" ]; then
  [ "$(uname -m)" = "$machine" ] || { echo "build-distro: an $ARCH binary does not run here: give --list-bin (a gvnix of the same commit for $(uname -m))" >&2; exit 2; }
fi
SHA="$(git rev-parse --short=12 HEAD)"
[ -z "$(git status --porcelain --untracked-files=no)" ] || SHA="${SHA}-dirty"
SUF=""; [ "$ARCH" = amd64 ] || SUF="-$ARCH"   # file names: amd64 keeps the CI's names
R="$OUT/gvnix-distro-$SHA$SUF.rootfs"
H="$OUT/gvnix-distro-$SHA$SUF.home"   # /home: copied with --chown (its entries get the owner)
rm -rf "$R" "$H"; mkdir -p "$R" "$H/app"
cd "$R"
mkdir -p usr/bin etc/ssl/certs etc/gvnix var/lib/gvnix tmp root proc dev sys run
chmod 1777 tmp; chmod 0700 root
ln -s usr/bin bin; ln -s usr/bin sbin; ln -s bin usr/sbin
# llvm-strip reads every architecture; binutils' strip only the host's
if command -v llvm-strip >/dev/null; then llvm-strip --strip-all -o usr/bin/gvnix "$BIN"; else strip --strip-all -o usr/bin/gvnix "$BIN"; fi
chmod 0755 usr/bin/gvnix
RUN="${LISTBIN:-$R/usr/bin/gvnix}"
apps="$("$RUN" --list)"   # an assignment, so set -e stops on a failure (a `for` over $(...) would not)
[ "$(printf '%s\n' $apps | wc -l)" -ge 50 ] || { echo "build-distro: '$RUN --list' gave too few applets" >&2; exit 1; }
for a in $apps; do
  [ "$a" = demo ] && continue          # the API's example applet
  ln -s gvnix "usr/bin/$a"
done
ln -s gvnix usr/bin/sh                 # the shell (M7): `podman run -it IMAGE sh`, /bin/sh scripts
cat > etc/passwd <<'EOF'
root:x:0:0:root:/root:/usr/bin/false
nobody:x:65534:65534:nobody:/:/usr/bin/false
app:x:1000:1000:app:/home/app:/usr/bin/false
EOF
cat > etc/group <<'EOF'
root:x:0:
nogroup:x:65534:
app:x:1000:
EOF
VER="$("$RUN" --version 2>/dev/null | head -1 || true)"
VERNUM="$(printf '%s' "$VER" | sed -n 's/^gvnix \([0-9][^ ]*\).*/\1/p')"   # "gvnix 0.1.0 (applet API …)" → 0.1.0
cat > etc/os-release <<EOF
NAME="gvnix-distro"
ID=gvnix
VERSION_ID="0.1-dev"
PRETTY_NAME="gvnix-distro 0.1-dev ($SHA)"
BUILD_ID="$SHA"
GVNIX_VERSION="$VER"
EOF
# policies (02 §9.4a): the allow-all default in force, the restricted sample beside the docs;
# root's and not group-writable whatever the umask, or gvnix refuses to run
mkdir -p etc/gvnix/policies usr/share/gvnix/examples
cp "$ROOT/docs/examples/policies/default.policy.json" etc/gvnix/policies/
cp "$ROOT/docs/examples/policies/restricted.policy.json" "$ROOT/docs/examples/policies/README.md" usr/share/gvnix/examples/
chmod 0755 etc etc/gvnix etc/gvnix/policies usr usr/share usr/share/gvnix usr/share/gvnix/examples
chmod 0644 etc/gvnix/policies/default.policy.json usr/share/gvnix/examples/*
cp -L /etc/ssl/certs/ca-certificates.crt etc/ssl/certs/ca-certificates.crt
chmod 0644 etc/passwd etc/group etc/os-release etc/ssl/certs/ca-certificates.crt
chown -R "$(id -u):$(id -g)" . 2>/dev/null || true
cd "$OUT"
cat > "gvnix-distro-$SHA$SUF.Containerfile" <<EOF
FROM scratch
COPY gvnix-distro-$SHA$SUF.rootfs/ /
COPY --chown=1000:1000 gvnix-distro-$SHA$SUF.home/ /home/
ENV PATH=/usr/bin TMPDIR=/tmp HOME=/root
LABEL org.opencontainers.image.title="gvnix-distro" org.opencontainers.image.revision="$SHA"
LABEL org.opencontainers.image.version="$VERNUM" org.opencontainers.image.licenses="GPL-3.0-or-later"
LABEL org.opencontainers.image.description="GNU-compatible commands with typed rows, SQL and policy, in one static binary; FROM scratch"
CMD ["/usr/bin/gvnix", "--list"]
EOF
# where the source is (GPL-3.0: the image's source must be public): set by `make publish-image`
if [ -n "${GVNIX_IMAGE_SOURCE:-}" ]; then
    sed -i "/^CMD /i LABEL org.opencontainers.image.source=\"$GVNIX_IMAGE_SOURCE\" org.opencontainers.image.documentation=\"$GVNIX_IMAGE_SOURCE#readme\"" "gvnix-distro-$SHA$SUF.Containerfile"
fi
# rootless podman maps our uid to 0 in the image: files are root-owned, /home/app the app's
if [ -n "$TAG" ]; then tags=(-t "$TAG"); elif [ -n "$SUF" ]; then TAG="localhost/gvnix-distro:$SHA$SUF"; tags=(-t "$TAG"); else TAG="localhost/gvnix-distro:$SHA"; tags=(-t "$TAG" -t localhost/gvnix-distro:latest); fi
podman build -q --no-cache --platform "linux/$ARCH" -f "gvnix-distro-$SHA$SUF.Containerfile" "${tags[@]}" "$OUT" >/dev/null
echo "image:   ${tags[*]}" | sed 's/-t //g'
if [ "$save" = 1 ]; then
  rm -f "gvnix-distro-$SHA$SUF.oci.tar"
  podman save -q --format oci-archive -o "gvnix-distro-$SHA$SUF.oci.tar" "$TAG"
  echo "archive: $OUT/gvnix-distro-$SHA$SUF.oci.tar ($(du -h "gvnix-distro-$SHA$SUF.oci.tar" | cut -f1))"
fi
echo "size:    $(podman image inspect --format '{{.Size}}' "$TAG") bytes uncompressed;" \
  "gvnix $(stat -c %s "$R/usr/bin/gvnix") bytes stripped; CA bundle $(stat -c %s "$R/etc/ssl/certs/ca-certificates.crt") bytes;" \
  "$(find "$R/usr/bin" -type l | wc -l) applet links"
