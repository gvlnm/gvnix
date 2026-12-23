# `mkfifo` changelog

## 0.1.1 — regression tests for the uutils CVEs

- docs/etc/cve1.md CVE-2026-35341 (an existing file: uutils went on to chmod it): the
  golden `cve-2026-35341-existing-file-refused` (errors) — EEXIST, exit 1, the file's
  content untouched — and `src/run.rs::an_existing_file_is_refused_and_left_alone`,
  which also pins the mode (a golden cannot stat a file).
- CVE-2026-35352 (`-m` gave the FIFO the umask's mode, then chmoded by path): the golden
  `cve-2026-35352-mode-exact-777` (text); the exact bits were already pinned by
  `src/run.rs::mode_is_exact_with_m` (incl. `777`).
- Zellic (cve1.md): `mkfifo -m` with special bits, as GNU — the golden
  `zellic-mkfifo-special-bits` (errors, `-m 4755`) and `src/run.rs::
  special_bit_modes_are_refused` (nothing left behind the refusal).

No behaviour change: every row was probed as already GNU-identical on 0.1.0
(docs/etc/cve1.md); these tests make it permanent.

## 0.1.0 — unreleased

- Initial implementation (spec card `docs/applets/mkfifo.md`, GNU coreutils 9.4,
  uutils `src/uu/mkfifo` @ `dc1efd89`): operands `NAME…` made through
  `AuthFs::mknod(path, FileKind::Fifo, …, 0)` (api-0.87); `-m/--mode=MODE` from `a=rw`
  under the run's umask, exact bits via `set_mode` after the creation; `-Z`/`--context`
  refused (out of scope, card §3); GNU's error text and `quoteaf` quoting; action
  `mkfifo.create` (Write); schema `gvnix.text@1`.