# The Windows preview: a .zip with gvnix.exe, the icon for the taskbar and a README, cross-built with
# zig (`cargo install cargo-zigbuild`, zig on PATH) and llvm-rc. Not signed.
WIN_TARGET = x86_64-pc-windows-gnu
WIN_NAME = gvnix-$(VERSION)-windows-x86_64
WIN_DIR ?= $(or $(CARGO_TARGET_DIR),target)
WIN_RES = $(abspath $(WIN_DIR))/windows-res
WIN_SRC = crates/gvnix-tray/windows
# one program at a time: each gets its own icon and version from its .res file
win_build = PATH="$(HOME)/.local/bin:$(PATH)" CARGO_TARGET_DIR=$(WIN_DIR) CFLAGS="$$(tools/image/release-flags.sh cflags)" \
	$(CARGO) zigbuild -q --release -p $(1) --bin $(2) $(3) --target $(WIN_TARGET) \
	--config "$$(tools/image/release-flags.sh config $(WIN_TARGET))" \
	--config 'target.$(WIN_TARGET).rustflags=["-Clink-arg=$(WIN_RES)/$(2).res"]'

.PHONY: windows windows-store
windows: ## the Windows programs (x86_64, unsigned) and their .zip in dist/
	rustup target add $(WIN_TARGET)
	CARGO=$(CARGO) $(WIN_SRC)/resources.sh $(VERSION) $(WIN_RES)
	$(call win_build,gvnix-cli,gvnix,--features desktop)
	$(call win_build,gvnix-tray,gvnix-tray,)
	rm -rf dist/$(WIN_NAME) dist/$(WIN_NAME).zip
	mkdir -p dist/$(WIN_NAME)
	cp $(WIN_DIR)/$(WIN_TARGET)/release/gvnix.exe $(WIN_DIR)/$(WIN_TARGET)/release/gvnix-tray.exe dist/$(WIN_NAME)/
	tools/image/release-flags.sh check dist/$(WIN_NAME)/*.exe
	sed 's/@VERSION@/$(VERSION)/; s/$$/\r/' $(WIN_SRC)/README.txt > dist/$(WIN_NAME)/README.txt
	sed 's/$$/\r/' COPYING > dist/$(WIN_NAME)/LICENSE.txt
	cd dist && zip -q -X -r $(WIN_NAME).zip $(WIN_NAME)
	ls -l dist/$(WIN_NAME).zip

# The three names are in Partner Center under "Product identity"; without them the package is good
# for tests only.
STORE_IDENTITY ?= gvnix.test
STORE_PUBLISHER ?= CN=00000000-0000-0000-0000-000000000000
STORE_PUBLISHER_NAME ?= gvnix test
windows-store: windows ## the Microsoft Store package (.msix, unsigned: the Store signs it) in dist/
	$(CARGO) run -q -p gvnix-tray --example ico $(WIN_RES)/store.ico 44 50 150
	python3 $(WIN_SRC)/store/package.py $(VERSION) dist/$(WIN_NAME) $(WIN_RES)/store.ico dist/$(WIN_NAME).msix \
	  --identity "$(STORE_IDENTITY)" --publisher "$(STORE_PUBLISHER)" --publisher-name "$(STORE_PUBLISHER_NAME)"
	ls -l dist/$(WIN_NAME).msix
