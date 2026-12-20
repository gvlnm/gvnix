# `sync` changelog

## 0.1.0 — unreleased

- Initial implementation (spec card `docs/applets/sync.md`, GNU coreutils 9.4, uutils
  `src/uu/sync` @ `dc1efd89`): with no FILE, `fs::sync_all_filesystems()` (`sync(2)`);
  with FILEs, `AuthFs::open_for_sync` (api-0.123) and `SyncHandle::sync_all`/`sync_data`/
  `sync_file_system` (`fsync`/`fdatasync`/`syncfs`, chosen by `-d`/`-f`); `-d`/`-f`
  refusals and the missing-FILE error in GNU's text and `quoteaf` quoting; actions
  `sync.all` (Write, no FILE) and `sync.file` (Read, `Path(each FILE)`, `mode` attr);
  schema `gvnix.text@1`.