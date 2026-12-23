# Changelog

What changed for users of gvnix. Each command has its own version and a detailed
`applets/NAME/CHANGELOG.md`; `gvnix NAME --gvnix-version` prints the version you have.

## 0.1.1 (not released yet)

### New

- **`retry` 0.3.0 tells "not yet" from "failed for good".** `--retry-on LIST` and
  `--stop-on LIST` name the exit statuses to wait on and the ones to give up on. A final
  failure ends the wait at once with the command's own status; running out of tries or time
  exits 124.
- **`retry --capture`** puts each attempt's output into its row: `stdout`, `stderr` and
  `truncated`, the last 64 KiB of each (`--capture-max` changes that). Off by default, because
  output can hold secrets. Every row also has `ended` beside `started`.
- **`ps -o etime` and `-o etimes`**: how long a process has been running, as procps prints it.

### Fixed

- **`gvnix serve`** no longer refuses a command with "4 commands are running already" when one
  of the four has just ended.
- **Policy rules with `actions` or `applets` and `paths` now apply to files found during a
  walk.** In 0.1.0 a rule against deleting under `/srv/backups` stopped
  `rm /srv/backups/x`, but not `rm -r /srv` or `find /srv -delete`. The sample
  `restricted.policy.json` uses such rules. Rules written with `class` were not affected. If you
  rely on a policy of this kind, update.
- `find … -exec COMMAND {} +` exits 1 when COMMAND cannot be started, as GNU find does; it
  printed the message but exited 0.

### Security tests

- Nineteen commands have regression tests for the security bugs published for uutils
  coreutils in 2026: `comm cp cut env expr install ln mkdir mkfifo mktemp rm rmdir sort split
  tail touch tr uniq wc`. They needed no change to gvnix.
  [LIMITATIONS §15](docs/LIMITATIONS.md) says what is not tested yet.

### For applet authors

- API 0.149: a child's output can be captured (`spawn_gvnix_captured`,
  `spawn_external_captured`, `ExternalChild::wait_captured`). Nothing to change in existing
  applets.
- API 0.148: the policy fix above. Applets need no change.

## 0.1.0 (2026-12-20)

The first release: one binary with GNU-compatible Unix commands that can also pass typed rows.

- The commands are listed in the [README](README.md#the-commands). Their text output, messages
  and exit statuses follow GNU, procps-ng, iproute2 and the other originals, and are tested
  against them.
- `--sql`, `--select` and typed output (JSON lines, CSV and others) on every command that has
  rows; `gvnix help sql`.
- Named output ports, with files, S3, MQTT and NATS as targets (S3, MQTT and NATS are previews).
- `--snapshot` and `--diff`: what changed since last time.
- Policy files and an audit log.
- `gvnix sh`, and `gvnix serve`, a local page to try commands in.
- Linux on x86-64 and arm64, a container image, and a macOS preview.

[LIMITATIONS](docs/LIMITATIONS.md) lists what does not work yet.
