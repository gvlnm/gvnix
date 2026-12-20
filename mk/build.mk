# Build, test, lint, and an applet's gates.
.PHONY: build test lint gate
build: ## the release binary, target/release/gvnix
	$(CARGO) build --release -p gvnix-cli
test: ## every crate's and applet's tests
	$(CARGO) test --workspace
lint: ## rustfmt, clippy, the option tables
	$(CARGO) fmt --all --check
	$(CARGO) clippy --workspace --all-targets -- -D warnings
	$(CARGO) xtask sync-applets --check
gate: ## an applet's gates: make gate APPLET=seq [STAGE=fast|deep|all]
	@test -n "$(APPLET)" || { echo "usage: make gate APPLET=name [STAGE=fast|deep|all]" >&2; exit 2; }
	$(CARGO) xtask gate $(APPLET) --stage $(or $(STAGE),fast)
