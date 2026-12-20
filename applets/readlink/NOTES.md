# `readlink` notes

## Known differences from GNU

None. Every case of the text (126), structured (20), pipeline (28) and errors (47) suites,
the 81 edge cases (the 35 written ones plus the generated `edge-huge` rows), all 210 rows of
the GNU differential matrix and the 22 ported uutils tests match the pinned GNU coreutils
9.4 in the reference container — including its option rules (one `getopt` loop, so
`-f`/`-e`/`-m` and `-q`/`-s`/`-v` are each three assignments to one variable and the **last**
occurrence in argv order wins), the `missing operand` text and its Try line, the `quotef`
quoting of an operand name in a message, the errno behind every failing operand (`EINVAL`
for "not a link", `ENOENT`, `ENOTDIR`, `EACCES`, `ELOOP`), and the terminator `-n`/`-z`
choose. The counts are the ones the last CI record reports: the text and
pipeline suites are counted twice there, once over the applet's text fast path and once with
`GVNIX_TEST_FORCE_ROWS=1` over the row path (04 §9.1), and the edge count includes the rows
`xtask/src/edge.rs` generates (docs/05 §G9).

Behaviours measured against GNU because spec card §7 does not fully spell them out, pinned
by cases:

- `-q`/`-s` describe the *default*: a plain `readlink FILE` on a non-link prints nothing and
  exits 1, and `-v` is what turns the per-operand message on. The last of `-q`/`-s`/`-v` in
  argv order wins, in a cluster too (`text.yaml:readlink-v-quiet-last`,
  `readlink-v-quiet-first`, `readlink-quiet-silent-cluster`, `readlink-silent`;
  `errors.yaml:readlink-err-verbose-after-quiet`).
- `-n` with more than one operand warns once on stderr
  (`readlink: ignoring --no-newline with multiple arguments`) and then terminates each name
  normally; with `-z` also given the names are still NUL-terminated
  (`text.yaml:readlink-n-two-operands`, `readlink-n-two-one-fails`, `readlink-n-cluster`,
  `errors.yaml:readlink-err-newline-warning-and-failure`).
- `-n` wins over `-z` for a single operand: `readlink -n -z l` prints the target with no
  terminator at all (`text.yaml:readlink-n-z`, `readlink-z-n-cluster`, and the ported
  `test_delimiters`).
- `-f` on a *dangling* link succeeds — the last component need not exist — while `-e` on the
  same link fails (`text.yaml:readlink-f-dangling`, `readlink-v-e-dangling`); `-f` fails
  silently when a *parent* is missing (pitfall 3, `edge.yaml:readlink-edge-chain-through-missing-f`).
- `-m` never fails on a cycle or on a missing prefix where `-f` reports
  `Too many levels of symbolic links` (`edge.yaml:readlink-edge-cycle-f`, `-cycle-m`,
  `-chain-through-missing-m`; `text.yaml:readlink-v-loop`, `readlink-m-loop`).
- A trailing slash asserts a directory: `-e dl/` answers with the directory behind the link
  (pitfall 4) while `f/` where `f` is a plain file gives `Not a directory`
  (`text.yaml:readlink-e-trailing-slash-of-link`, `readlink-f-trailing-slash`,
  `edge.yaml:readlink-edge-trailing-slashes-of-file`).
- Options are read after operands (GNU's optstring `efmnqsvz` has no `+`), `--` ends them,
  and a unique long abbreviation works while an ambiguous one is glibc's error listing the
  possibilities in `longopts` declaration order (04 §2;
  `text.yaml:readlink-options-after-operand`, `readlink-double-dash`,
  `errors.yaml:readlink-err-ambiguous-c`, `readlink-err-ambiguous-canonicalize`).

## Deliberate deviations (approved by Claude)

None. Two things are recorded rather than pinned byte for byte, the way `realpath` records
them:

- `readlink --help` and `--version` print gvnix's text — the core renders `command()`, whose
  usage line, option rows, help strings and row order are GNU's `usage()` order
  (`display_order`, while the *declaration* order stays GNU's `longopts` order for the core's
  ambiguity message) — not GNU's bytes. The golden rows for them pin only the exit code and
  the parts that are GNU's; recognition of `--help`/`--version` (including that they end
  option processing, api-0.4) and the rejection of `-h`/`-V` are pinned by
  `errors.yaml:readlink-err-no-short-help`, `-no-short-version`, `-help-ends-options`,
  `-version-ends-options`.
- A case whose answer contains the case directory states it with `stdout_regex`: the two
  sides of a comparison run in *different* directories (`/work/cN` in the reference
  container, a host temporary directory for the gvnix side), `normalize_stderr` rewrites a
  case directory in stderr and nothing rewrites stdout (06 §4). That is why
  `text.yaml:readlink-f-dot`, `-mode-last-wins` and the `-m`/`-f` rows use a regex, and why
  the GNU differential matrix takes its mode rows over names under `/` (see the header of
  `tests/gnu-diff.yaml`).

## Platform notes (spec card §6)

Canonicalization is the core's `AuthFs::canonicalize` — `CanonMode::{AllButLast, Existing,
Missing}` for `-f`, `-e`, `-m` — and the plain mode is `AuthFs::read_link`, so the errno GNU
reports is the OS's own and every path a stage touches goes through the policy-checked file
system (`--actions`, `--dry-run`, `auth_policy`; `errors.yaml:readlink-auth-denied`,
`readlink-auth-denied-mode`). The message of a failing operand is `StageIo::soft_error`, which
formats the `errno` the api handed back in GNU's `readlink: '<name>': <strerror>` shape
(04 §8). `src/platform/` is therefore still the scaffold's stub — `pub fn _none()` in each of
the four OS files, kept because the card's §6 and 04 §6 require the five files even when empty
(`realpath` has the `errno` numbers and the `OsString`/bytes conversions there because it
resolves paths itself). This applet makes no OS call of its own.

Windows: the applet compiles for the Windows targets (G1 checks both) and the platform files
provide those conversions, but no Windows behaviour is claimed or tested. What is not
covered there:

- the golden cases whose `files:` block makes a symbolic link — creating one on Windows needs
  the `SeCreateSymbolicLinkPrivilege` (or Developer Mode), so those fixtures cannot be built
  there. Every non-canonicalizing behaviour of this command is about links, so that half of
  the suite is Unix-only by construction.
- `tests/uutils.rs`: `test_canonicalize_symlink_before_parentdir` and `test_delimiters` are
  `#[cfg(unix)]`, `test_readlink_non_utf8_paths` is `#[cfg(target_os = "linux")]` (it builds
  the name with `OsStr::from_bytes`, which is Unix-only), and upstream's `#[cfg(windows)]`
  expectation arms were left out of the port — the file's header says so.
- separator handling, `\\?\` prefixes and drive-relative names are the core resolver's
  business, not this applet's (04 §7); nothing here adds a Windows-specific rule (spec card §6).

## Timing (spec card §10)

`benches/bench.yaml` has two rows: the card's "a 20-component path through links" and a
20-operand row. A bench case cannot build a fixture (there is no setup hook in
`benches/bench.yaml`, and no corpus item in `xtask/src/corpus.rs` is a link chain — the
corpus set is the core's to define), so the chain is `/proc/self/root` repeated six times
plus `usr/share`: 20 components, of which 12 hops are real symlinks (`self` → the pid's
directory, `root` → `/`), resolving to `/usr/share`. Measured with
`cargo xtask gnu-run readlink -- -f <that path>` → `/usr/share`, exit 0 (same for `-m`). The
second row resolves one real corpus file (`{corpus:tree}/sub/deeper/c`) as 20 operands, so
the row times the operand loop rather than a single process start; `realpath` §10 recorded
the same reasoning for dropping its noisy single-path row.

## Open questions for review

None.
