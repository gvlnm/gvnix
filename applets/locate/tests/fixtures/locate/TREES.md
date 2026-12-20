# The fixture trees behind `locate`'s golden suites

Both committed databases were written by `gvnix updatedb` over trees that live here as a
description, not as directories: `git` prints a path holding a backslash, a newline or a
byte above 0x80 in quoted form, and the repository's push rules match those quoted names,
so the odd names cannot be committed. The databases can, and they are what every case
reads. This is what made them.

| tree | created at | database | clock |
|---|---|---|---|
| `t` | `/tmp/lfx/t` | `db/2026-W01.sqlite` — 41 rows | `GVNIX_TEST_NOW=2026-01-01T00:00:00Z` |
| `t-old` | `/tmp/lfxold/t` | `db-old/2025-W01.sqlite` — 3 rows | `GVNIX_TEST_NOW=2025-01-01T00:00:00Z` |

```sh
gvnix updatedb -U /tmp/lfx/t    -o db/2026-W01.sqlite     # 2026-01-01 clock
gvnix updatedb -U /tmp/lfxold/t -o db-old/2025-W01.sqlite # 2025-01-01 clock
```

Files are 0 bytes and `664`, directories `775`, symlink targets as named. Every entry's
mtime alternates between seven days and two days before its tree's clock, in the order the
rows are listed, which is what gives `mtime`/`ctime` their values and the eight-day
staleness warning something to fire on; `t-old`'s entries are 70 days old, which is what
`locate-n-stale` answers from. Rebuild with `mkdir`/`ln`/`touch -d` in listed order. Names
below are printed as `git ls-files` would print them: `\n` is a newline byte, `\x` a byte
of a UTF-8 sequence.

## `t` — 41 rows, the whole surface of the applet

| kind | name | target |
|---|---|---|
| dir | `.git` |  |
| dir | `.git/objects` |  |
| file | `.git/objects/ab12` |  |
| file | `.hidden` |  |
| dir | `B` |  |
| file | `B/z` |  |
| dir | `Docs` |  |
| file | `Docs/Readme.md` |  |
| dir | `Docs/sub` |  |
| file | `Docs/sub/notes.txt` |  |
| file | `Z` |  |
| file | `_u` |  |
| dir | `a` |  |
| file | `a/1` |  |
| file | `back\\slash` |  |
| dir | `big` |  |
| file | `big/data.bin` |  |
| file | `big/small.bin` |  |
| file | `br[ack]et` |  |
| link | `dangling` | `/nonexistent` |
| dir | `deep` |  |
| dir | `deep/a` |  |
| dir | `deep/a/b` |  |
| dir | `deep/a/b/c` |  |
| dir | `deep/a/b/c/d` |  |
| file | `deep/a/b/c/d/leaf` |  |
| link | `link-to-src` | `src` |
| file | `new\nline` |  |
| dir | `node_modules` |  |
| dir | `node_modules/x` |  |
| file | `node_modules/x/index.js` |  |
| file | `q?mark` |  |
| dir | `sp ace` |  |
| file | `sp ace/a b` |  |
| dir | `src` |  |
| file | `src/Main.RS` |  |
| file | `src/lib.rs` |  |
| file | `src/main.rs` |  |
| file | `star*name` |  |
| dir | `\xc3n\x6e` |  |
| file | `\xc3n\x6e/f\x2fl\xc3` |  |

The top-level entries are the interesting ones: `B`, `Z`, `_u` pin the C-locale case order
(`Z` before `_u` before `a`); `Docs`/`Readme.md` and `src`/`main.rs`/`Main.RS`/`lib.rs` are
the `-i`, `-b` and `-w` pair; `star*name`, `q?mark`, `br[ack]et` and `back\slash` are what
a pattern containing `*`, `?`, `[` and `\` has to survive; `new\nline` and `sp ace/a b` are
`-0`, `-N` and the quoting rules; `Ünï`/`fïlé` are non-ASCII with a case pair; `.hidden` and
`.git/objects/ab12` are the hidden names, `node_modules/x/index.js` the pruned one (absent:
it is below `t`'s prune floor in the committed run); `deep/a/b/c/d/leaf` is `depth`;
`link-to-src` is a symlink to a directory and `dangling` to nothing, which is what `-e`
decides between; `big/data.bin` (2048 bytes) and `big/small.bin` (512) are `size`.

## `t-old` — 3 rows, the older week

Three entries, none of them odd-named, so this one is a `mkdir -p /tmp/lfxold/t/reports`
away: `old-only.txt`, `reports/` and `reports/2025.txt`, all 70 days old at its clock.

| kind | name | target |
|---|---|---|
| file | `old-only.txt` |  |
| dir | `reports` |  |
| file | `reports/2025.txt` |  |

Placed beside `db/` in the same `$GVNIX_HOME/locate`, this is the two-week default search:
`locate-default-db` counts 41, so it took the newer file, and `locate-default-db-ignores-system`
is the same question with the system place full. Alone, it is `locate-n-stale`'s eight-day
warning and exit 1 from `-l 1`.

## Not a tree

`db/exists.sqlite` is not an `updatedb` output either: it is the `-e` fixture, written by
`cargo test -p applet-locate write_the_existing_fixture -- --ignored` (the generator is an
`#[ignore]`d unit test in `src/run.rs`). Its three rows hold *case-relative* paths —
`e/kept.txt`, `e/removed.txt`, `e/dangling` — because a golden case's work directory is a
fresh scratch directory no committed file can name, and `-e` `lstat()`s the stored bytes:
a relative path resolves against the case's own directory, so the case decides what is
there (`locate-existing` leaves `e/removed.txt` out — deleted after the database was built;
`locate-existing-dangling` materialises `e/dangling` as a dangling symlink).

`junk/truncated.sqlite` is the first 200 bytes of `db/2026-W01.sqlite`; `junk/notadb.sqlite`
is 256 bytes of `0x5a`; `junk/wrongschema.sqlite` is a well-formed snapshot of *another*
applet (`coreutils.df@1`, two fields, one row — generator `write_the_wrongschema_fixture` in
`src/run.rs`). They feed the §7.2 database complaints, whose measurements are in
`tests/locatediff.yaml`'s `notadb`, `corrupt` and `err-dir` cases and `errors.yaml`'s
`locate-err-db-notadb`, `locate-err-db-truncated` and `locate-err-db-wrong-schema`.
