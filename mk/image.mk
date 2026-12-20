# The FROM-scratch container image: gvnix as the whole userland (rootless podman).
IMAGE ?= localhost/gvnix-distro
TARGET_DIR ?= $(or $(CARGO_TARGET_DIR),target)
# amd64: glibc, static (build-distro's flags; what CI tests and docs/COMPARISON.md measures).
# arm64: musl, cross-built with zig (`cargo install cargo-zigbuild`, zig on PATH). musl's
# allocator makes directory walks 1.5-2x slower than glibc's (measured 2026-12-09); fine on a Mac.
AMD64_BIN = $(TARGET_DIR)/x86_64-unknown-linux-gnu/release/gvnix
ZIG_PATH = $(HOME)/.local/bin:$(HOME)/.cargo/bin:$(PATH)
.PHONY: image image-multiarch
image: ## the image for this machine, $(IMAGE):$(VERSION) (and an OCI tar)
	tools/image/build-distro.sh --tag $(IMAGE):$(VERSION)
# Owner 2026-12-09: x86-64 (Linux, WSL, Docker on Windows) and arm64 (Macs) under one name. The
# arm64 tree gets its applet list from the amd64 binary of the same commit: no emulation.
image-multiarch: ## $(IMAGE):$(VERSION) as one manifest list: linux/amd64 + linux/arm64
	rustup target add aarch64-unknown-linux-musl
	tools/image/build-distro.sh --arch amd64 --tag $(IMAGE):$(VERSION)-amd64 --no-save
	PATH="$(ZIG_PATH)" tools/image/build-distro.sh --arch arm64 --list-bin $(AMD64_BIN) --tag $(IMAGE):$(VERSION)-arm64 --no-save
	if podman manifest exists $(IMAGE):$(VERSION); then podman manifest rm $(IMAGE):$(VERSION); fi
	podman manifest create $(IMAGE):$(VERSION)
	podman manifest add $(IMAGE):$(VERSION) containers-storage:$(IMAGE):$(VERSION)-amd64
	podman manifest add $(IMAGE):$(VERSION) containers-storage:$(IMAGE):$(VERSION)-arm64
	podman manifest inspect $(IMAGE):$(VERSION) | grep -E '"(architecture|os)"'
