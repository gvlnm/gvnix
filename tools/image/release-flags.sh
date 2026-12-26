#!/bin/bash
# What we publish must not name the folders of the machine that built it.
#   release-flags.sh config TARGET   a value for `cargo --config`: rustc writes short paths. It adds
#                                    to other `rustflags` of the target given with `--config`.
#   release-flags.sh cflags          the same for C code (CFLAGS)
#   release-flags.sh check FILE...   fails when a program still names this home or checkout
set -eu
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
HOME_DIR="${HOME%/}"
CARGO_DIR="${CARGO_HOME:-$HOME_DIR/.cargo}"
case "${1:-}" in
  config)
    # rustc uses the last one that fits
    printf 'target.%s.rustflags=["--remap-path-prefix=%s=/build", "--remap-path-prefix=%s/registry/src=/crates", "--remap-path-prefix=%s=gvnix"]\n' \
      "$2" "$HOME_DIR" "$CARGO_DIR" "$ROOT" ;;
  cflags)
    printf -- '-ffile-prefix-map=%s=/build -ffile-prefix-map=%s/registry/src=/crates -ffile-prefix-map=%s=gvnix\n' \
      "$HOME_DIR" "$CARGO_DIR" "$ROOT" ;;
  check)
    shift; bad=0
    for f in "$@"; do
      for p in "$HOME_DIR/" "$ROOT/"; do
        if LC_ALL=C grep -aqF -- "$p" "$f"; then
          echo "release-flags: $f names a folder of this machine:" >&2
          LC_ALL=C grep -aoE -- "$p[A-Za-z0-9_./-]{0,80}" "$f" | sort -u | head -5 >&2
          bad=1
        fi
      done
    done
    exit $bad ;;
  *) sed -n '2,8p' "$0" >&2; exit 2 ;;
esac
