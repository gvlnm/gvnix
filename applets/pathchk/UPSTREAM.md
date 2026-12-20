# `pathchk` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/pathchk` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/pathchk`, vendored 2026-12-06)

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `Mode` + flag mapping | `src/pathchk.rs` (`enum Mode`, `uumain`) | adapted | upstream's names and mapping kept; `Copy` added for the operand loop; `uses_fs()` is fresh (spec card §1/§2: `-p`/`--portability` touch no file system, so the action list and the run skip the FS branch) |
| `check_path` | `src/pathchk.rs` (`check_path`) | adapted | same shape (per-name, mode dispatch), body follows GNU 9.4's `validate_file_name` order; divergences 1–5 below |
| `check_default` (FS branch) | `src/pathchk.rs` (`check_default`) | adapted | `std::fs` → `AuthFs::metadata(follow=false)` + `AuthFs::statfs` (spec card §1: never `std::fs`); GNU's message wording and the ENOENT limits rule (pitfall 3) |
| `check_basic` (`-p`) | `src/pathchk.rs` (`check_basic`) | adapted | GNU's order: empty name, then portable characters over all components, then name limit, then component limit; upstream checked lengths per component first |
| `check_extra` (`-P`) | `src/pathchk.rs` (`check_extra`) | adapted | GNU's order: empty name, then leading-`-` per component — before the FS check (upstream ran `check_default` first) |
| `check_fs_lengths` | fresh | fresh | GNU's rule without `-p`: limits are checked only for a name the lookup could not resolve (ENOENT), with the file system's `name_max`; upstream checked lengths before the lookup |
| `check_posix_lengths` | `src/pathchk.rs` (inline in `check_basic`) | adapted | split out; limit 255 (GNU), not upstream's 256 |
| `first_unportable`, `quote_char` | `src/pathchk.rs` (inline) | adapted | upstream's set kept (`A-Za-z0-9._-`); per-component scan (the `/` separators are never checked — measured: `-p a/b/c` is silent); GNU's `quoteaf`/`quote` quoting (spec card §7) |
| `components`, `os_at`, `deepest_dir_name_max`, `dashed_component_name` | fresh | fresh | GNU walks the bytes itself; `deepest_dir_name_max` returns `Option<usize>` (unsupported platform: no constant to check against, nothing guessed) |
| `help_text` / `version_text` | fresh | fresh | GNU 9.4's `--help` bytes verbatim; `--version` gvnix-branded (the `b2sum`/`basename` convention) |
| option table (`args::command`) | `src/pathchk.rs` (`uu_app`) | adapted | GNU 9.4's options in GNU's order; `+` semantics via `trailing_var_arg` (api-0.4); no `-h`/`-V` (GNU has none, measured); no `--posix`/`--posix-special` (GNU does not have them, measured) |

## Divergences from upstream (GNU wins, spec card §1.1)

All five are marked `// gvnix:` in `src/upstream/pathchk.rs` and were measured with
`cargo xtask gnu-run pathchk -- …` against the pinned reference (GNU coreutils 9.4):

1. **Empty-name refusal first.** `-p`/`-P`/`--portability` with an empty operand report
   `empty file name` before any other check (upstream's `check_path` agrees; kept).
2. **`-P`'s leading-`-` check comes before the file-system check.** Upstream ran
   `check_default` first, so `-P /etc/passwd/-x` reported `Not a directory`; GNU
   reports `leading '-' in a component of file name '/etc/passwd/-x'` (measured).
3. **`-p`'s character check comes before any length check, over all components.**
   Upstream checked lengths per component first; GNU reports the first non-portable
   character even when a later component is too long (measured: `-p` with 15 a's and
   `é` reports `é`).
4. **The `-p` name limit is 255, not upstream's 256.** GNU refuses a 256-character
   name with `limit 255 exceeded by length 256 of file name '…'` (measured); the card
   (§2) says 255. Upstream's `POSIX_PATH_MAX = 256` is wrong against the pinned GNU.
5. **Without `-p`, the limits are checked only for a name that does not exist** (the
   ENOENT branch), and never when it exists; upstream checked lengths before the
   lookup and also ran the lookup in `-p` mode. Measured, and spec card §7 pitfall 3.

Also different, but not a check-order matter: the messages are GNU's wording (upstream
uses uucore's, some with different text); the file system is reached only through
`AuthFs` (upstream uses `std::fs` directly, which the card forbids, §1); and upstream's
`-p` mode ends with a `check_searchable` `lstat` of the whole name, while GNU's `-p`
touches no file system at all (card §2; measured: `pathchk -p /etc/passwd/x` exits 0,
upstream would report `Not a directory`).

## Excluded upstream tests

| Test | Reason |
|---|---|
| (none — all nine upstream tests are ported) | |

## Upstream bugs found

1. `POSIX_PATH_MAX = 256` — GNU 9.4 refuses a 256-character name (`limit 255
   exceeded by length 256`); the card (§2) pins 255. Upstream would accept what GNU
   refuses.
2. `check_path` runs `check_default` before the `-P` leading-`-` check, so
   `pathchk -P /etc/passwd/-x` reports the file-system error instead of GNU's
   `leading '-'` message (measured against the pinned GNU).
3. `check_basic` checks each component's length before the portable-character check,
   so `pathchk -p <15 a's>é` reports the length where GNU reports `é` (measured).
4. The default mode checks the length limits before the lookup, so an existing file
   with a >255-character component is refused; GNU looks the name up first and is
   silent when it exists (spec card §7 pitfall 3, measured).
5. `-p` mode ends with a `check_searchable` `lstat` of the whole name (and reports
   anything it finds), while GNU's `-p` touches no file system (card §2; measured:
   `pathchk -p /etc/passwd/x` exits 0, upstream reports `Not a directory`).