# gvnix: `make help` lists the targets. Each part of the work keeps its targets in a fragment,
# mk/*.mk, included here (owner 2026-12-09); every target calls cargo, `cargo xtask` or a
# script, so `make -n TARGET` shows exactly what it would run.
.DEFAULT_GOAL := help
SHELL := /bin/bash
CARGO ?= cargo
# the workspace's version ([workspace.package] in Cargo.toml; every crate inherits it)
VERSION := $(shell sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)

-include mk/*.mk

.PHONY: help
help: ## this list
	@grep -hE '^[a-zA-Z_-]+:.*## ' $(MAKEFILE_LIST) | sort | \
	    awk -F':.*## ' '{ printf "  make %-14s %s\n", $$1, $$2 }'
