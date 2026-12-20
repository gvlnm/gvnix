# `stty` changelog

## 0.1.0 — unreleased

- Initial implementation from the spec card `docs/applets/stty.md`: the displays (`-a`,
  `-g`, the changed-only default), the setting words of card §2 with GNU's table and
  checking pass, `-F DEVICE`, `rows`/`cols`/`size`, and the §3 refusals. Terminals only
  through `RunCtx::terminal`; `--version` is the core's text (api-0.137).