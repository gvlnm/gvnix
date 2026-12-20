# `locate` — Applet Spec Card

| Key | Value |
|---|---|
| Owner | Qwen |
| Milestone | M5.7 |
| Kind | Source |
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

Find paths in a database `updatedb` built (01 M5.7, N5). The reference is plocate 1.1.19,
Ubuntu 24.04's `locate`: its options, matching rules, messages and exit statuses. The
database is gvnix's (`updatedb`'s `gvnix.locate@1` rows in the core's snapshot file,
`gvnix_applet_api::snapshot::read`), so its fields are queryable: `locate --sql "WHERE size
> 1G AND mtime > now() - 7d" /data`.

**Which database.** `-d DBPATH` names files (plocate's rules for several `-d` and for `:`
lists: measure). Without `-d`: the newest weekly database in the user's place
(`snapshot::weeks(snapshot::locate_dir(User))`, `.sqlite.zst` read transparently). The
system's database is served only by the core's root-run query service (later, 01 M5.7
"System `locate`"): until it exists, `locate` uses the user's database and does not read
`/var/lib/gvnix/locate`. No database: `locate: no database: run 'gvnix updatedb' first`
(exit 1). A database older than 8 days is used with one warning naming its age (01 M5.7;
`--quiet`-style suppression: none, plocate has no such warning).

## 1.1 Upstream reuse (08 §1.1)

- **Source:** none in Rust. plocate's `plocate.cpp`, `parse_trigrams.cpp` (pattern rules),
  `needle.cpp` (matching) are the behaviour: read them and measure, never assume. Fresh
  code: the database is read with `snapshot::read`, matching uses the core's
  `PosixRegex` for `-r`/`--regex` and a glob matcher for patterns with `*?[` (`ctx`'s
  fnmatch, or find's: measure plocate's flags; `*` crosses `/`, measured).
- **Tests:** none to port.

## 2. Flags — in scope

| Flag / operand | Meaning / notes |
|---|---|
| `PATTERN…` | every pattern must match (AND, measured). Without `*?[`: a substring of the path (of the base name with `-b`). With them: a glob that must match the whole path (or base name): `*.rs` matches, `Docs/*` does not (measured) |
| `-b, --basename` | match the base name only |
| `-w, --wholename` | match the whole path (the default) |
| `-c, --count` | print the number of matches (after `-l`: `-c -l 2` printed 2) |
| `-d, --database DBPATH` | the database(s); see §1 |
| `-i, --ignore-case` | case-insensitive (measure non-ASCII: `-i ÜNÏ`) |
| `-l, --limit N` | stop after N matches; `0` or not a number: `Error: limit must be a strictly positive number.` exit 1 (measured) |
| `-0, --null` | NUL after each path instead of newline |
| `-N, --literal` | no quoting at a terminal (§7.3) |
| `-r, --regexp` | BRE, unanchored |
| `--regex` | ERE, unanchored |
| `-e, --existing` | accepted by plocate (not in its help): measure what it does (a dangling symlink was still printed with `-e`) and do the same |
| `--help`, `--version` | plocate's texts with `locate` (measure; gvnix's version after `--version`'s first line as other applets do) |

## 3. Flags — out of scope (pilot)

`-S`/`--statistics` (mlocate's) is not plocate's: plocate says `invalid option -- 'S'`, exit
1: do the same (getopt's message, not `unsupported`). Measure every other option plocate's
`getopt_long` accepts and refuse the ones you do not implement with
`UsageError::unsupported`.

## 4. Schema

The database's rows, `gvnix.locate@1` (updatedb.md §4: `path`, `name`, `depth`, `kind`,
`size`, `mode`, `uid`, `gid`, `inode`, `nlink`, `mtime`, `ctime`, `target`), the matching
ones, in the database's order. Text: the path and `\n` (`\0` with `-0`); `-c`: one row
`{count}` of its own schema `gvnix.locate.count@1` and the number.

### 4.1 Field activation (`present` mask)

All stored fields, always (they are read from the file).

### 4.2 Plan lowering / 4.3 Pushdown

Lowering: `opaque`. **Filter pushdown (api-0.111, owner 2026-12-02): required.** `describe()`
declares `Supports { filter_pushdown: FilterSupport::Fields(&["kind", "depth", "size",
"mode", "uid", "gid", "mtime", "ctime", "inode", "nlink"]) }` (every stored field but the
paths), and `run()` reads each database with
`snapshot::read_filtered(path, &schema, io.early_filter())`, never `snapshot::read`: the
`--sql` terms on those fields become the read's SQLite `WHERE`, served by the database's
attribute indexes (`updatedb`'s file has them on size, mtime, ctime, uid, gid, mode). The
query stage still applies the whole `WHERE`, so the output is the same; a structured golden
case shows a filtered query (`locate-sql-pushdown`: `--sql "WHERE size > 1000"`).

## 5. Actions

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| always | `locate.read` | Read | `Path(each database file)` |

## 6. Platform notes

Linux only in the pilot (`snapshot::read` is an error elsewhere: print `locate: <the
message>`, exit 1). The five `src/platform/` files are mandatory (04 §6).

## 7. Pitfalls (plocate behaviours to match; measured in the reference image, 2026-11-30)

1. Exit status 0 when something matched (or `-c` printed), 1 for no match, for errors, for
   a bad option (`locate: invalid option -- 'Z'`, getopt's), and for no pattern
   (`plocate: no pattern to search for specified`: gvnix prints `locate:`; locatediff
   reads `plocate:` as `locate:`).
2. A missing database: `/work/g0.db: No such file or directory`, no program name, exit 1
   (measured).
3. At a terminal plocate quotes names (as `ls` does) unless `-N`: measure with `script -qc`
   (a name with a space, a newline, non-ASCII); the core's quoting (`quote_name`, api-0.71)
   has `ls`'s styles.
4. `-b src` matched `/work/t/link-to-src` (substring of the base name); `-b *.rs` matched
   both `.rs` files (a glob on the base name).
5. A name with a newline prints as is (no `-0`); `star*name` as a pattern is a glob, so it
   does not match the file `star*name`'s full path (measured: no match). Measure `\*`.
6. Order: the database's (updatedb.md §7.1).

## 8. Required golden cases

Text and errors goldens read a database the test builds first (a `pipeline:` case
`updatedb -U tree -o db.sqlite __p__ …` is not a sequence: use a fixture database
committed under `tests/fixtures/` written by `gvnix updatedb` from a fixture tree, with its
build command in a comment). They are `skip_gnu` (plocate cannot read it); the comparison
with plocate is G5's `locatediff`.

| Case id | What it covers | Suite |
|---|---|---|
| `locate-substring` | a plain pattern | text |
| `locate-and` | two patterns | text |
| `locate-glob` | `*.rs`, anchored | text |
| `locate-basename` | `-b` | text |
| `locate-icase` | `-i` | text |
| `locate-count` | `-c`, `-c -l` | text |
| `locate-limit` | `-l` | text |
| `locate-null` | `-0` | text |
| `locate-regex` | `-r` and `--regex` | text |
| `locate-default-db` | no `-d`: the newest week under `GVNIX_HOME` | text |
| `locate-no-db` | no database at all | errors |
| `locate-sql` | `--sql "WHERE size > 0"` over the fixture database | structured |
| `locate-sql-pushdown` | `--sql "WHERE size > 1000"` read through `read_filtered` (§4.3) | structured (skip_gnu) |

The scaffold also generates the standard cases below; fill them in, don't delete them:

- errors (G8): `locate-err-usage`, `locate-auth-denied`, plus one `locate-actions-<n>` case per row of §5
- structured (G6): `locate-jsonl`, `locate-describe`, `locate-sql-1`, `locate-sql-2`, `locate-select`, `locate-route`, `locate-unknown-field`
- pipeline (G7): `locate-middle-stage`, `locate-early-close`, `locate-bounded-mem` (n/a: `bounded_memory` false), `locate-pipefail`, `locate-cancel`, `locate-panic-isolation`

## 9. GNU differential matrix (G5)

`cargo xtask locatediff locate` with `applets/locate/tests/locatediff.yaml` (start from
the core's `tests/locatediff/locate.yaml`, 30 cases, self-check 0 different): every flag
alone and in pairs, glob and regex forms, the tree's odd names, the error cases.
`differ=0`.

## 10. Benchmarks (G10)

- A 200k-path database, `locate PATTERN`: ≤ 1 s wall (plocate's trigram index is faster
  still: the relative check is waived for 0.1.0, the absolute one is required).

## 11. Allowed extra dependencies

None beyond `gvnix-applet-api` and its re-exports.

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
