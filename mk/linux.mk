# Linux binaries for the release page (owner 2026-12-12: Linux and WSL users without Docker).
# x86_64: static glibc, the flags of tools/image/build-distro.sh (what CI tests and the image
# ships). arm64: static musl, cross-built with zig as for the arm64 image.
LINUX_X86 = dist/gvnix-$(VERSION)-linux-x86_64
LINUX_ARM = dist/gvnix-$(VERSION)-linux-arm64
LINUX_FLAGS = target.x86_64-unknown-linux-gnu.rustflags=["-C", "relocation-model=static", "-C", "target-feature=+crt-static", "-C", "link-arg=-Wl,--wrap=__register_frame_info", "-C", "link-arg=-Wl,--wrap=__deregister_frame_info"]
RELEASE_FLAGS = tools/image/release-flags.sh
LINUX_TARGET_DIR ?= $(or $(CARGO_TARGET_DIR),target)

.PHONY: linux
linux: ## the Linux binaries (x86_64 glibc, arm64 musl; both static) and their tar.gz in dist/
	rustup target add aarch64-unknown-linux-musl
	CFLAGS="$$($(RELEASE_FLAGS) cflags)" $(CARGO) build -q --release -p gvnix-cli --bin gvnix --target x86_64-unknown-linux-gnu --config '$(LINUX_FLAGS)' --config "$$($(RELEASE_FLAGS) config x86_64-unknown-linux-gnu)"
	PATH="$(HOME)/.local/bin:$(PATH)" CFLAGS="$$($(RELEASE_FLAGS) cflags)" $(CARGO) zigbuild -q --release -p gvnix-cli --bin gvnix --target aarch64-unknown-linux-musl --config "$$($(RELEASE_FLAGS) config aarch64-unknown-linux-musl)"
	mkdir -p $(LINUX_X86) $(LINUX_ARM)
	cp $(LINUX_TARGET_DIR)/x86_64-unknown-linux-gnu/release/gvnix $(LINUX_X86)/gvnix
	cp $(LINUX_TARGET_DIR)/aarch64-unknown-linux-musl/release/gvnix $(LINUX_ARM)/gvnix
	$(RELEASE_FLAGS) check $(LINUX_X86)/gvnix $(LINUX_ARM)/gvnix
	file $(LINUX_X86)/gvnix | grep -q 'x86-64.*statically linked'
	file $(LINUX_ARM)/gvnix | grep -q 'ARM aarch64.*statically linked'
	tar -C dist -czf $(LINUX_X86).tar.gz $(notdir $(LINUX_X86))
	tar -C dist -czf $(LINUX_ARM).tar.gz $(notdir $(LINUX_ARM))
	ls -l dist/*.tar.gz
