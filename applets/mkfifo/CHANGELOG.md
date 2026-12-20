# `mkfifo` changelog

## 0.1.0 — unreleased

- Initial implementation (spec card `docs/applets/mkfifo.md`, GNU coreutils 9.4,
  uutils `src/uu/mkfifo` @ `dc1efd89`): operands `NAME…` made through
  `AuthFs::mknod(path, FileKind::Fifo, …, 0)` (api-0.87); `-m/--mode=MODE` from `a=rw`
  under the run's umask, exact bits via `set_mode` after the creation; `-Z`/`--context`
  refused (out of scope, card §3); GNU's error text and `quoteaf` quoting; action
  `mkfifo.create` (Write); schema `gvnix.text@1`.