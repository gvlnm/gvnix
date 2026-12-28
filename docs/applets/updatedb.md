# `updatedb` — Applet Spec Card

| Key | Value |
|---|---|
| Owner | Qwen |
| Milestone | M5.7 |
| Kind | Effect |
| Input | None |
| Output | Rows |
| Compatible with (`gnu_ref`) | plocate 1.1.19 |
| Upstream (`upstream`) | fresh |
| Platforms | Linux in the pilot (others build; `Unsupported` at run time: the database is the core's sqlite snapshot file, Linux only for now) |
| `bounded_memory` | false |
| Input ports (`AppletMeta.inputs`) | none |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Build a `locate` database: walk a tree (default `/`) and store every path with its stat
fields (01 M5.7, N5). The reference is plocate 1.1.19's `updatedb` (Ubuntu 24.04's): its
options, its `/etc/updatedb.conf`, its prune rules and its order of paths. The database is
**not** plocate's format: it is the core's snapshot file (`gvnix_applet_api::snapshot`,
api-0.104), a plain sqlite file of `gvnix.locate@1` rows keyed by `path`, so two weekly
databases compare with `gvnix snapshot diff OLD NEW` and `locate --sql` queries the fields.

**Per user, no privilege (owner, 2026-11-30).** Run by a user, it stores only what that
user can read: it walks as the user, so a directory the user cannot read is not entered.
No setuid or setgid. Run as root it writes the system's database (§2, `-o` default); the
root-run query service that serves it to users is the core's (later, 01 M5.7 "System
`locate`"), not this applet's.

## 1.1 Upstream reuse (08 §1.1)

- **Source:** none in Rust. plocate's `updatedb.cpp`, `conf.cpp`, `bind-mount.cpp` (a
  C++ port of mlocate's updatedb) are the behaviour: read them and measure them, never
  assume. Fresh code over `ctx.fs()` (`open_dir`, `metadata`); `UPSTREAM.md` says so.
- **Tests:** none to port (plocate's tests are for its own index).

## 2. Flags — in scope

| Flag | Meaning / notes |
|---|---|
| `-U, --database-root PATH` | the tree to store (default `/`) |
| `-o, --output FILE` | the database to write. **Default (gvnix):** `snapshot::locate_dir(place)/<week>.sqlite`, `<week>` = `snapshot::week_name(now)` (`2026-W49`): the user's place (`$GVNIX_HOME/locate`), or the system's (`/var/lib/gvnix/locate`) when run as root (euid 0) |
| `-e, --add-prunepaths PATHS` | also omit these paths (space-separated) |
| `--add-single-prunepath PATH` | also omit this one path (may contain spaces) |
| `-n, --add-prunenames NAMES` | also omit directories with these names |
| `-f, --add-prunefs FS` | also omit these file system types |
| `--prunepaths`, `--prunenames`, `--prunefs` | replace the configured lists |
| `--prune-bind-mounts FLAG` | `yes`/`no` (`1`/`0`, measure the spellings plocate takes) |
| `-l, --require-visibility FLAG` | accepted (`yes`/`no`/`1`/`0`); no effect: a user's database holds only what the user could read, and the system's is served by the core |
| `-b, --block-size SIZE` | accepted, no effect (plocate's index detail); a bad SIZE is refused as plocate refuses it |
| `-v, --verbose` | print each path as it is stored, in plocate's order |
| `-h, --help`, `-V, --version` | plocate's texts, with `updatedb` (measure `--version`'s first line; say gvnix's version after it as other applets do) |
| `--keep N` (gvnix) | weekly databases kept in the place (default 4, `0` refused like a bad number) |
| `--plain N` (gvnix) | of those, the newest N stay plain sqlite (default 2; `0` allowed: every week compressed, the new one too) |

**Weekly housekeeping (owner, 2026-11-30, option A).** After a successful write to the
default output (never with `-o`), in the place's locate dir, counting weeks from the newest
(`snapshot::weeks` lists them oldest first): the first `--plain` stay `<week>.sqlite`; the rest up to `--keep` are
compressed if not yet (`snapshot::compress`: `<week>.sqlite.zst`, the plain file removed);
beyond `--keep` they are deleted (`.sqlite` or `.sqlite.zst`). A `--plain` larger than
`--keep` keeps `--keep` weeks, all plain. No cron job: `updatedb` itself is the weekly job.
Readers (`locate`, `gvnix snapshot diff`) decompress a compressed week to a temporary file
(0.06 s for a 25 MB database, measured), so the newest weeks open without it. A failed
housekeeping step (an unwritable dir) is a warning, exit status unchanged: the new database
was written.

`/etc/updatedb.conf` is read as plocate reads it (`PRUNE_BIND_MOUNTS`, `PRUNEFS`,
`PRUNENAMES`, `PRUNEPATHS`; quoting, comments, unknown keys, a missing file): measure.
`GVNIX_UPDATEDB_CONF` names another file (tests).

**Indexes (owner, 2026-12-02).** The core builds them once, after the last row (`snapshot::Writer::finish`): today `dirpaths`, each directory's full path once with a unique index, which the `rows` view reads (measured on /usr, 260k rows: about 3x faster scans, +3.4 MB, about 0.7 s). `GVNIX_SNAPSHOT_INDEXES=off` (or `0`, `no`) skips them, for a cron run that values time over query speed. Attributes (`size`, `mtime`, `uid`, `mode`) are not indexed: api-0.111 to 0.163 did, which doubled the file (158 bytes for each entry of /usr, now 85) and saved at most 0.14 s in 4.2 million entries.

## 3. Flags — out of scope (pilot)

None known; measure every option plocate's `getopt_long` accepts and refuse any you do not
implement with `UsageError::unsupported`. plocate's `-d`/`--debug-pruning` if it exists:
measure.

## 4. Schema

`gvnix.locate@1`, one row per stored path, in the database's order:

| Field | Type | Cost |
|---|---|---|
| `path` | Path | Free |
| `name` | Path | Free (base name) |
| `depth` | U64 | Free (0 for the root's entries… measure what plocate stores for the root itself) |
| `kind` | Str | Free (`file`, `dir`, `symlink`, … as find's `kind`) |
| `size`, `mode`, `uid`, `gid`, `inode`, `nlink` | U64/Mode | Stat |
| `mtime`, `ctime` | Time | Stat |
| `target` | Path | Stat (symlinks) |

Write each row to the snapshot file **and** emit it (`out`); the text formatter prints
nothing unless `-v` (then the path, as plocate prints it). So `updatedb --sql "SELECT
count(*)"` counts what was stored.

The file: `snapshot::Writer::create(path, Meta { applet: "updatedb", schema:
"gvnix.locate@1", key: ["path"], command, created, .. }, fields)`, `add(row)` per path,
`finish()` at the end (renamed into place: a reader sees the old week or the new one; a
failed run leaves no file and the old one stands).

### 4.1 Field activation (`present` mask)

All, always (the file stores them).

### 4.2 Plan lowering / 4.3 Pushdown

None.

## 5. Actions

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| always | `updatedb.read` | Read | `Path(root)` |
| always | `updatedb.write` | Write | `Path(output file)` |
| the default output (housekeeping) | `updatedb.prune` | Delete | `Path(locate dir)` |

## 6. Platform notes

Linux only in the pilot (`snapshot::Writer` is an error elsewhere: print `updatedb: <the
message>`, exit 1). The five `src/platform/` files are mandatory (04 §6). File system
types for `PRUNEFS` come from the mount table (`ctx` mount helpers; `mount_for_path`):
measure plocate's matching (case-insensitive?).

## 7. Pitfalls (plocate behaviours to match; measured in the reference image)

1. **Order** (measured 2026-11-30): a directory's entries sorted by bytes (`B`, `Z`, `_u`,
   `a`), all of them first, then each subdirectory in that order, depth first. `locate`
   prints in the stored order, so this is visible in every `locate` output.
2. Prune rules: `-n .git` omits `/work/t/.git` and everything under it (measured: no
   `objects` match); `-e /work/t/deep` the same for a path. Is the pruned directory itself
   stored? Measure.
3. The root (`-U /work/t`): is `/work/t` itself a row? Measure (`locate -d db /work/t$`
   with `-r`).
4. Symlinks are stored, not followed; a dangling one too.
5. An unreadable directory (run as a non-root user in the container: `setpriv
   --reuid=65534 --regid=65534 --clear-groups`): plocate's updatedb as non-root — its
   message and exit status; gvnix stores the directory itself and nothing under it.
6. Exit status 0 on success, 1 on errors (measure a missing `-U`, an unwritable `-o`).

## 8. Required golden cases

Text and errors goldens build into a temporary file (`-o out.db`) over a fixture tree and
check the database with `record_files`-style reads or a following `gvnix snapshot show`
pipeline case; `-v` output is the text check. The comparison with plocate is G5's
`locatediff` (its `updatedb N` blocks compare plocate's updatedb and gvnix's, run on the
same tree).

| Case id | What it covers | Suite |
|---|---|---|
| `updatedb-verbose` | `-v`: every path, plocate's order | text |
| `updatedb-prunenames` | `-n` | text |
| `updatedb-prunepaths` | `-e` and `--add-single-prunepath` | text |
| `updatedb-conf` | `GVNIX_UPDATEDB_CONF` with each key | text |
| `updatedb-sql` | `--sql "SELECT count(*)"` | structured |
| `updatedb-weekly` | default output under `GVNIX_HOME`: `<week>.sqlite` (with `GVNIX_TEST_NOW`) | text |
| `updatedb-keep` | `--keep 2` with four old weeks: two left, the oldest two deleted | text |
| `updatedb-compress` | defaults with three old weeks: the new and the newest old one plain, the other two `.sqlite.zst` | text |
| `updatedb-plain` | `--plain 0` (all compressed) and `--plain 5 --keep 3` (three, all plain) | text |
| `updatedb-unreadable` | a directory the user cannot read (fixture mode 000; skip as root) | errors |

The scaffold also generates the standard cases below; fill them in, don't delete them:

- errors (G8): `updatedb-err-usage`, `updatedb-auth-denied`, plus one `updatedb-actions-<n>` case per row of §5
- structured (G6): `updatedb-jsonl`, `updatedb-describe`, `updatedb-sql-1`, `updatedb-sql-2`, `updatedb-select`, `updatedb-route`, `updatedb-unknown-field`
- pipeline (G7): `updatedb-middle-stage`, `updatedb-early-close`, `updatedb-bounded-mem` (n/a: `bounded_memory` false), `updatedb-pipefail`, `updatedb-cancel`, `updatedb-panic-isolation`


Generated stdin rows run with: `-U . -o edge.db`

(G9's `edge-stdin-*` rows: a bare `updatedb` indexes `/`, so they walk the row's own scratch directory; their input is still on stdin, which updatedb does not read.)

## 9. GNU differential matrix (G5)

`cargo xtask locatediff updatedb` with `applets/updatedb/tests/locatediff.yaml`: each
case's `updatedb:` arguments build one database per side on the harness's tree
(`xtask/src/locatediff.rs` `TREE`), and its `args:` run `locate -d DB` on both. Model:
`tests/locatediff/locate.yaml`. Every in-scope option with a visible effect (`-n`, `-e`,
`--add-single-prunepath`, `-f`, `--prune*`, `-v` as a `updatedb:` case whose stdout is
compared), `differ=0`. The `updatedb N` blocks compare both updatedb runs too.

## 10. Benchmarks (G10)

- `updatedb -U` a 200k-entry tree (corpus `tree-200k`, `-l 0`): the wall time against
  plocate's updatedb is **recorded, not gated** (`wall_recorded_only: true`; owner,
  2026-12-01): plocate stores names and stats nothing, gvnix stores §4's stat fields of every
  path (one dirfd-relative `statx` per entry, read per opened directory) plus the snapshot
  layout its diffs use, so the two do different work; updatedb runs in the background, not
  per lookup. Peak RSS still gates (≤ 2× plocate + 8 MiB). Baseline at api-0.106 + 127ec4f9
  (the reference host, reference container): gvnix 653 ms / 10.8 MiB against plocate 217 ms / 149 MiB
  (x3.02 wall, x0.07 RSS). Making it faster is 01 §5 F20.

## 11. Allowed extra dependencies

None beyond `gvnix-applet-api` and its re-exports (the snapshot writer, `week_name`,
`locate_dir`, `compress`, `weeks` are `gvnix_applet_api::snapshot`; the database file is
format 2, each directory stored once: nothing for the applet to do, `Writer::add` takes full
paths).

## 12. Gate checklist

Copy this into the PR. Every box must be checked (or marked n/a/waived exactly as stated here).

| Gate | Applies | Status |
|---|---|---|
| G0 Spec ready | required | [ ] |
| G1 Build (Linux + check Win/macOS) | required | [ ] |
| G2 Lint & conventions | required | [ ] |
| G3 Unit tests + ≥85% coverage | required | [ ] |
| G4 Golden text | required | [ ] |
| G5 GNU compatibility (locatediff; no upstream tests) | required | [ ] |
| G6 Structured / SQL / routing | required | [ ] |
| G7 Pipeline & threading | required | [ ] |
| G8 Errors, exit codes, actions, auth | required | [ ] |
| G9 Robustness & fuzz (600 s) | required | [ ] |
| G10 Performance & memory | required | [ ] |
| G11 Docs | required | [ ] |
| G12 Review (Claude) | required | [ ] |
