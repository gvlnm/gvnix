# `install` changelog

## 0.1.3 — paths with `\` on Windows

- On Windows, `-d` and `-D` make every directory of a path that is written with `\`; they failed.
- There, a path that is written with `\` goes on with `\` (`C:\a\b`); it was a mix (`C:\a/b`).
- No change on Linux and macOS.

## 0.1.2 — `-D` keeps the directories it makes open

* `install -D` and `install -d` make each directory, and put the file, relative to the open
  directory above it. Another user who swaps one of the new directories for a symbolic link
  can no longer redirect the file, its backup, its mode, its owner or its times
  (CVE-2026-35356 in uutils; GNU install 9.4 has this race too). A link that was there before is
  still followed, as in GNU. `-s` still gives the strip program a path.
* The same holds when another directory or file is put at the name, not a link: the owner, the
  mode and the times go to the file or directory that was made, and a parent that is not the one
  just made is an error. An existing target directory is entered once, for all files.
* Parent directories are 0755 whatever the umask, as GNU's are; a default ACL and the setgid bit
  of the parent still count. They were 0700 under `umask 077`.

## 0.1.1 — regression tests for the uutils CVEs

Rows of `docs/etc/cve1.md` planted as permanent tests (job 381, for 0.1.1); no behaviour
changed — gvnix 0.1.0 already answered both rows like GNU 9.4 (probed against the reference
container before the tests were written).

* CVE-2026-35355 (unlink, then create without O_EXCL): golden
  `cve-2026-35355-new-file-mode-600` (the copy and its exit status, recorded from GNU)
  and unit test `cve_2026_35355_a_new_file_lands_at_the_requested_600` (a new file lands
  at exactly the `-m 600` mode). The O_EXCL ordering itself is a race: listed for the
  syscall harness (docs/etc/cve1.md step 2).
* GHSA (advisory without a CVE), `--backup` must not destroy the source: golden
  `ghsa-install-backup-must-not-destroy-source` (`install -b f~ f` refused with GNU's
  `backing up 'f' might destroy source;  'f~' not copied`, exit 1, both files left with
  their content). The unit test `backup_would_destroy_source_is_refused` already pinned
  the refusal; the golden adds GNU's exact words and the untouched source.

## 0.1.0 — unreleased

- Initial implementation.
