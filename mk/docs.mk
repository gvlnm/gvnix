# README.md: generated from the applets' pages, the catalog and the versions.
.PHONY: readme
readme: ## README.md from the pages (relative links)
	python3 tools/release/readme.py > README.md.new && mv README.md.new README.md
