# `pwd` notes

Measurements: GNU coreutils 9.4 in the pinned reference image `gvnix-gnu-ref:72a9779a6837`,
2026-12-02 (job 154) and 2026-12-07 (job 166, the option-order rows below), the reference host
(`/usr/bin/pwd` there agrees with the host's 9.4).

## Known differences from GNU

1. **Deleted working directory.** GNU 9.4 run in a directory whose entry has been
   removed: stderr ``pwd: couldn't find directory entry in ‘..’ with matching i-node``,
   exit 1, empty stdout (measured, container and host; host GNU 9.4 uses its full
   `argv[0]` as the program name there, an `xargs`-ism, not a behaviour). `gvnix pwd`
   prints `.` and exits 0: when `getcwd(3)` fails, the core hands the stage the
   relative directory `.` (`crates/gvnix-cli/src/lib.rs:440`), and the applet must read
   the directory from `RunCtx::cwd` (04 §6) — it cannot tell the failed lookup from a
   stage the core pointed at `.` deliberately. This is a core-side gap, not an applet
   one; the excluded upstream test `test_deleted_dir` documents it (UPSTREAM.md). No
   golden case pins it: a golden case runs in its own existing directory, and the run
   harness cannot delete its own stage cwd.

Everything else below was measured equal.

## Measurements behind the behaviour

- Last of `-L`/`-P` wins, both orders, short and long forms alike:
  `-P -L` prints `$PWD`, `-L -P` prints the resolved path, `-P --logical` prints
  `$PWD`. A cluster takes its last letter (`-PL` acts as the `-L` that came later).
- `$PWD` validity (`-L`): `strace` shows `newfstatat(AT_FDCWD, "$PWD")` and
  `newfstatat(AT_FDCWD, ".")` with no `getcwd` for a good `$PWD`; a bad one (missing,
  relative, containing `.`/`..`) falls through to `getcwd`. Silently in both cases —
  the fallback prints nothing on stderr (pitfall 2).
- `POSIXLY_CORRECT` (any value, set at all — `pwd.c:226` uses `getenv(...) != NULL`):
  the no-option form becomes `-L`; an explicit `-P` overrides it.
- Operands (`pwd.c:236-239`): `pwd x y` prints the directory, warns once
  (`pwd: ignoring non-option arguments`), exit 0.
- **The optstring is `"LP"`, not `"+LP"`**, so glibc permutes: an option word after an
  operand is still an option, and the operand list is what is left over. The evidence is
  the behaviour, measured in the reference image with `cargo xtask gnu-run pwd`,
  2026-12-07 (the C source of 9.4 is not in this tree, so no line is quoted for it):

  | vector | GNU 9.4 |
  |---|---|
  | `x --help` | the help, exit 0 |
  | `x -L` | the logical mode, plus the operand warning, exit 0 |
  | `x -q` | `invalid option -- 'q'`, exit 1, no warning line |
  | `x --bogus` | `unrecognized option '--bogus'`, exit 1 |
  | `x --logical=y` | `option '--logical' doesn't allow an argument`, exit 1 |
  | `x y -- -L` | the physical mode, one warning for both operands, exit 0 |

  Job 154 read a `+` that is not in `pwd.c` into `Command::trailing_var_arg` and so
  turned the first five rows into operands — `x --help` printed the directory with a
  warning and exit 0. `trailing_var_arg` stays, but as what it is here: the permissive
  half, which only keeps clap from refusing operand words that look like options.
- The vendored uutils port reads the same environment variable the other way round at
  `vendor/uutils-coreutils/src/uu/pwd/src/pwd.rs:120-125`: it selects the *mode*
  (`matches.get_flag(OPT_LOGICAL) || env::var("POSIXLY_CORRECT").is_ok()`), and its
  clap builder neither permutes nor stops, which is why upstream's tests cannot pin
  these orders and this applet's scan has to.
- `POSIXLY_CORRECT` is also what makes glibc *stop* its option loop at the first
  operand, the only case in which an option word after an operand becomes one:
  `POSIXLY_CORRECT=1 pwd x --help` prints the directory with the warning and exits 0
  (measured). Both halves are in the `text` suite (`pwd-option-after-operand`,
  `pwd-posixly-correct-operand-then-help`), and the `envs` rows of
  `tests/gnu-diff.yaml` run the whole differential matrix both ways: 704 cases,
  704 identical (2026-12-07).
- Usage errors: `pwd --x` → `pwd: unrecognized option '--x'` + `Try 'pwd --help' for
  more information.`, exit 1; `pwd -q` likewise with `invalid option -- 'q'`.
- Long options accept unambiguous abbreviations (`--log`, `--phys`), as
  `infer_long_args` and glibc's `getopt_long` both do.
- The golden `pwd-logical` case needs `$PWD` to name the stage's directory, which a
  golden case cannot know (the case directory is a fresh temp dir). `/proc/self/cwd`
  is the stage's own directory *through a link* on Linux, and `stat`-equal to `.`
  (checked on the host and in the reference image, 2026-12-02), so
  `env: PWD=/proc/self/cwd` pins the logical form byte-exactly on both sides of G4.

## Why the scan reads the line (`src/args.rs`)

The core validates the vector before `parse()` sees it, and its option check stops at
the first operand (04 §2: a `trailing_var_arg` command is the lenient half of the
`OptTable` model). `POSIXLY_CORRECT` flips the other half, and `parse()` is handed the
words — the environment reaches only the scan, which gets the whole `ParseCtx`. So the
`Command` stays permissive, the scan walks the words in command-line order, and
`parse()` settles a `--help`/`--version` against the first bad option by which of them
stands earlier, as glibc's loop reaches them. Three glibc messages therefore come from
the applet rather than the core, and only for words *after* an operand:
`invalid option -- 'q'`, `unrecognized option '--bogus'`, `option '--logical' doesn't
allow an argument`. Each is pinned by a golden case and by a matrix row; the same word
before an operand is still refused by the core, so none of the three is duplicated.

One question for the owner, in the shape of `basename`'s PR.md question 1: should the
core model the optstring (the spec card carries it) instead of the `trailing_var_arg`
marker? Then this scan's message table and these three messages could go, and
`dirname`, `tr`, `cut` and `uniq`, whose optstrings differ in exactly this `+`, get
their option words checked by the core too.

## Deliberate deviations (approved by Claude)

None.

## Help and version text

`--help` reproduces GNU 9.4's `usage()`/help text byte for byte (measured; the usage
line names the tool as `pwd`, matching GNU's `program_name` when invoked as `pwd`).
`--version` names gvnix, not FSF — the shared applet convention (as `echo`, `realpath`,
`dirname`), so the `--version` row is `skip_gnu` where it appears.

## Open questions for review

- Whether the core's cwd fallback (Known differences 1) should become a startup
  error. Not applet-side; for the owner.
