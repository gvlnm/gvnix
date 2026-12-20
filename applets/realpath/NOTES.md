# `realpath` notes

## Known differences from GNU

None for in-scope behaviour. Every case in the text suite, the errors suite, the pipeline
suite and the edge suite (generated cases included), all 140 rows of the GNU differential
matrix, and all 29 ported uutils tests match the pinned GNU coreutils 9.4 in the reference
container — including its option rules (optstring `"eLmPqsz"`, so options are read after
operands too; `--` ends them; unique long abbreviations; `-h`/`-V` rejected), the glibc
wording and exit 1 of every usage error, the quoting of operand names in messages
(`''`, `"it's"`, `'tab'$'\t''here'`), and the exact errno reported for a failing operand
(`ENOENT`, `ENOTDIR`, `EACCES`, `ELOOP`, `ENAMETOOLONG`). The counts are in `GATES.md`.

Behaviour that was checked against GNU because the spec card's §7 pitfalls do not fully
spell it out, and is pinned by cases:

- `-m` follows symbolic links (it drops existence requirements only): `-m l/x` → `<cwd>/f/x`.
- `-s` still asks the file system when the operand *asserts* a directory: `-s l/` →
  `Not a directory` (`canonicalize.c:72-95` + `:417-426`).
- `-L` sets `CAN_NOLINKS` **and** the logical flag; `-s` sets `CAN_NOLINKS` and clears
  logical; `-P` clears both (`realpath.c:202-213`). So `-L -s` is plain `-s`, `-s -L` is
  `-L`, and `-e -L` runs the second pass with `-e` still in force.
- A failing `--relative-to`/`--relative-base` is fatal: the message is printed, nothing is
  written for any operand, and the exit code is 1 (`realpath.c:243-270`). `-q` does not
  silence it — `-q` only suppresses the per-operand messages.
- With `-e`, `--relative-to=FILE` where FILE is not a directory gives `Not a directory`
  with the option's own text quoted, exit 1 (`realpath.c:248-249`).
- `--relative-to` stops applying when it is not under `--relative-base` (`realpath.c:260-269`).
- A symlink cycle is reported only after 20 link hops and only when the same
  (parent directory, remaining text) pair is seen twice; `-m` walks past it instead of
  failing (`canonicalize.c:338-364`) — `-m loop1` prints the path.
- `//` and `///` are the root (glibc has `DOUBLE_SLASH_IS_DISTINCT_ROOT` false), and `..`
  above the root stays at the root.

## Deliberate deviations (approved by Claude)

- `realpath --help` and `--version` print gvnix's text, not GNU's bytes: `help_text()`
  renders `command()`, whose usage line, option rows and help strings are GNU's
  (`realpath.c:69-88`) — including the order of the `--help` rows, which is GNU's
  `usage()` order (via clap `display_order`) rather than the `longopts` declaration order
  the core's ambiguity messages need (04 §2). Two cosmetic differences remain: GNU prints
  `--relative-to=DIR` where clap prints `--relative-to <DIR>`, GNU shows
  `-s, --strip, --no-symlinks` where clap shows `-s, --strip … [alias: --no-symlinks]`,
  and clap puts a blank line between the usage line and the description. The two golden
  rows for `--help`/`--version` therefore pin only stderr and the exit code, which *are*
  GNU's; recognition of `--help`/`--version` (including ending option processing there,
  api-0.4) and the rejection of `-h`/`-V` are pinned by `errors.yaml`.
- `-E`/`--canonicalize`, which the vendored uutils implementation defines
  (`realpath.rs:176-182`), is **not** declared: GNU 9.4's `longopts` has no such entry and
  `cargo xtask gnu-run realpath -- -E x` → `invalid option -- 'E'`. It is therefore refused
  by the core's glibc check like any other unknown option
  (`errors.yaml:realpath-err-not-an-option-E`), and the two upstream tests that use it are
  excluded (UPSTREAM.md).
- How the tests state an absolute answer. `realpath` prints absolute paths, and the two
  sides of a comparison run in *different* case directories (`/work/cN` in the reference
  container, a host temporary directory for the gvnix side). `normalize_stderr` rewrites a
  case directory in stderr, but nothing rewrites stdout. So:
  - a golden case whose stdout contains the case directory states it with
    `expect: { stdout_regex: … }` (06 §4, the device added for output that is random in
    part), anchoring each row with `[^\n]` so one row per operand is still pinned, and
    keeping every other byte of the answer as recorded from GNU;
  - every row of the `tests/gnu-diff.yaml` matrix takes its answer `--relative-to=.`, the
    one form whose bytes are the same on both sides;
  - the pipeline suite resolves absolute paths that exist in both environments
    (`/usr/bin/…`, `/tmp/…`) or makes the answer relative.
  No behaviour is hidden by this: the same flags and the same path shapes are compared.
- `realpath` is not a `VERBATIM_ARGS` applet, so the gvnix options (04 §8) are recognised
  anywhere in its arguments (`realpath f --emit jsonl`). As with every non-verbatim applet,
  an operand that happens to spell a reserved name belongs to the core: `realpath -- --sql`
  is the file `--sql`, while `realpath --sql x` is a query.
- Inside a gvnix pipeline, a downstream stage that stops reading is not an error: the applet
  returns `Ok(Status::OK)` on `Flow::Stop` (`realpath-early-close`). Standalone, a stdout
  whose reader went away gives 141, as SIGPIPE does for GNU `realpath`.
- Windows: the applet compiles for the Windows targets (G1) and its platform files carry
  the errno numbers and the byte/OsString conversion it needs, but no Windows behaviour is
  claimed or tested — spec card §6 defers `\\?\` prefixes, and the two upstream
  `#[cfg(windows)]` expectations are left out. The resolver treats only `/` as a separator,
  which is what GNU does on POSIX (`ISSLASH`, `canonicalize.c:41-45`).

## Timing (spec card §10: G10 waived, one timing recorded for information)

`cargo xtask bench realpath` at this branch's tip, inside the reference container, with the
release binary built the way G10 builds it (static, non-PIE,
`--target x86_64-unknown-linux-gnu`). Three runs, in order, with the host's load average
when each ran (`uptime`, the host is shared):

| load avg | `realpath-one-path` (`/tmp/gvnix-realpath-bench.txt`) | `realpath-20-paths` (`-m`, 20 names) | peak RSS (gvnix / GNU) |
|---|---|---|---|
| 6–7 | 0.62 ms vs 0.51 ms (×1.24) | 0.74 ms vs 0.61 ms (×1.21) | 5376 / 1792 KiB |
| 13–18 | 0.82 ms vs 0.71 ms (×1.15) | 0.91 ms vs 0.67 ms (×1.34) | 5376 / 1792 KiB |
| 17–19 (a local `gate` run) | 1.08 ms vs 0.72 ms (**×1.50**, max 1.5) | 1.29 ms vs 1.03 ms (×1.26) | 5376 / 1792 KiB |
| 15 (the hub's CI run of `c6c0ef3`) | 1.34 ms vs 0.86 ms (**×1.57 → G10 FAIL**) | 1.14 ms vs 0.87 ms (×1.31) | 5376 / 1792 KiB |
| 19–20 (after dropping the first row) | — | 0.92 ms vs 0.67 ms (×1.37) | 5376 / 1536 KiB |

An earlier `cargo xtask gate realpath` at load 5.7–7.5 reported G10 **FAIL** with
`realpath-one-path ×1.45` and `realpath-20-paths ×1.70`. Both rows' numbers across those
runs are in the table: the single-path row measures two process starts and nothing else
(`realpath` has one operand and no data), and its ratio ranged ×1.15–×1.57 on the same
binary, which is why it is not in `benches/bench.yaml` — the 20-operand row, which does
per-argument work, stayed within the threshold in every run (×1.21–×1.37). The spec card
waives G10 for this applet in any case.

For the record, in the same container at load 15, `gvnix dirname` vs GNU `dirname` measured
×1.11 while `gvnix realpath` vs GNU `realpath` measured ×1.3: the applet is not slower to
start than its neighbours; the number is what the machine is doing at that second.

One measurement caveat for the reviewer, so the rows can be compared with the merged
applets': while this branch is unmerged, `xtask` benchmarks `target/…/gvnix-dev`, which links
every applet in the tree, not the `gvnix` binary. That is why peak RSS reads 5376 KiB here
where the merged applets' `GATES.md` show 3072 KiB — `cargo xtask bench dirname` at this
commit reports 5376 KiB and ×1.88 for `dirname-many`, while its own committed report says
3072 KiB and ×1.24. Same machine, same minute, different binary.

## Open questions for review

- **The core's `AuthFs::canonicalize(p, CanonMode)` is not used, and cannot be.** The task
  prompt suggests resolving with it; it has no knob for how symbolic links are resolved, so
  `-s`/`-L` are not expressible, and it answers differently from the pinned GNU in cases
  that are `realpath`'s whole subject. Measured with a temporary `--core-canon` flag
  (removed again) that called `ctx.fs().canonicalize(p, CanonMode::AllButLast)`
  (`gvnix-applet-api/src/fs.rs:332` → `canon_lenient` fs.rs:347) in a directory holding `l`
  (a symlink to a file) and no `nonexistent`:

  | operand | GNU (`cargo xtask gnu-run realpath -- l/`) | core helper |
  |---|---|---|
  | `l/` | `Not a directory`, exit 1 | `/work/l`, exit 0 |
  | `l/..` | `Not a directory`, exit 1 | `/work`, exit 0 |
  | `nonexistent/.` | `No such file or directory`, exit 1 | `/work/nonexistent`, exit 0 |
  | `loop1` (→`loop2`→`loop1`) | `errno = ELOOP` | the same text from `io::Error::other` (fs.rs:371-372), so `raw_os_error()` is `None`: `--err_Loop="errno = 'ELOOP'" --port Loop=file:x` left the record on stderr and wrote no `x` |

  So the applet ports GNU's `canonicalize_filename_mode_stk` (`lib/canonicalize.c:172-448`)
  into `src/canonicalize.rs` and calls `ctx.fs()` (`metadata`, `read_link`) for every
  system call, which keeps the policy checks and the errnos. `CONTRACT_REQUEST.md` asks
  whether the core wants to own that algorithm instead (it would be shared by `realpath`,
  `readlink -f`, `ln`, `mv`, and `find -samefile`); nothing here waits for it. If the
  reviewer prefers the applet to call the core helper for the three modes it does support
  and a private resolver only for `-s`/`-L`, say so and I will change it — but the four
  rows above would then differ per flag.
- **`--select lineno` on a source that never presents `lineno`.** `describe()` sets the mask
  to `{line}` (spec card §4.1), and `realpath-jsonl`/`realpath-select` pin that `lineno` is
  absent from the rows. But `realpath -m /a/b --select lineno,line --emit csv` succeeds and
  numbers the rows, because the core numbers a text stream at its own boundary. That is
  `dirname`'s situation too (its USAGE.md §4 shows it). Confirming that this is the
  intended reading of §4.1 ("what your arguments make present" vs what the core may add for
  a consumer), so the applet keeps declaring `line` only.
- **`Action::files` rather than `Action::paths`.** Spec card §5 says `Path(each operand)`,
  and for `realpath` `-` is a file name, not the stage input (it reads no port), so
  `actions()` uses `Action::files` (04 §5: `paths` skips `-`, `files` keeps it) and also
  lists the `--relative-to`/`--relative-base` directories, which the run reads before any
  operand is printed. Pinned by `errors.yaml:realpath-actions-1`,
  `realpath-actions-dash` and `realpath-actions-flags`; `realpath-auth-denied` shows the
  policy stops the whole run (exit 126, nothing written). If the catalog wants only operands
  as resources, dropping the option paths is a one-line change.
- **Tooling, not a contract change.** `cargo xtask bench` reports
  `realpath-one-path: benchmark did not run: ` with an empty message when hyperfine refuses
  a command that exits non-zero — the first version of my `benches/bench.yaml` used paths
  whose *parent* does not exist, which GNU exits 1 for; the diagnostic should carry
  hyperfine's stderr. And, as `dirname` NOTES.md reported: `cargo xtask gnu-run` cannot pass
  a non-UTF-8 argument (it panics in `std::env::args()` before GNU runs), so
  non-UTF-8 operands could not be recorded from GNU; they are covered by the generated
  `edge-name-invalid-utf8` case (which runs the raw bytes through a shell glob) and by the
  ported `test_realpath_non_utf8_paths`.
- **Docs drift, noticed while writing `USAGE.md`.** For a text source that declares only
  `line`, `--emit 'fmt:{lineno} …'` is refused (`field 'lineno' is not computed with these
  arguments`) even though `--select lineno` works. `applets/dirname/USAGE.md` §4 shows the
  `fmt:{lineno}` form, which no longer runs; this page therefore shows
  `--select lineno,line --emit 'fmt:…'`, which does.
