# Credits

## People

- **GSS Mahadevan**, project owner: the idea, the design decisions, the priorities, and every
  call on what ships.

## AI agents

gvnix was built by AI coding agents under the owner's direction, every change held to the
same gates (differential tests against the real GNU and procps tools, ported upstream tests,
fuzzing, benchmarks, docs) before it merged.

- **Claude** (Anthropic, through Claude Code), the master agent: the architecture, the core
  runtime and the applet contract, the shell, the playground page, the CI and release
  tooling, the specifications the other agents worked from, and the review and merge of
  every applet.
- **Qwen3.8** and **Qwen4-35B** (Qwen, open-weight models run locally), the worker agents:
  most of the commands, each built from a specification card, then reviewed by Claude until
  its gates passed, plus test sweeps and documentation examples.

## Code from other projects

Code derived from GNU coreutils and other projects is credited in the files concerned and in
[THIRD-PARTY.md](THIRD-PARTY.md).
