# `mkdir` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/mkdir` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69`
(tag 0.12.0; `vendor/uutils-coreutils/src/uu/mkdir`). Reference: GNU coreutils 9.4
(`gvnix-gnu-ref`, and the unpacked `coreutils-9.4.tar.xz` sources cited below —
`src/mkdir.c`, `lib/mkdir-p.c`, `lib/mkancesdirs.c`, `lib/dirchownmod.c`,
`lib/modechange.c`).

Commands used: `cargo xtask upstream mkdir --tests`, `cargo xtask uutils-tests mkdir`,
`cargo xtask gnu-diff mkdir` (71 rows, all identical), `cargo xtask gnu-run mkdir -- …`,
and the review's two differential scripts (not shipped).

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `options` (argument ids) | `src/uu/mkdir/src/mkdir.rs` (`mod options`) | **verbatim** | Same ids, so `command()`/`parse()` read as upstream's. Added `HELP`/`VERSION` (upstream gets them from clap). |
| `command()` | `src/uu/mkdir/src/mkdir.rs` (`uu_app`) | **reused with the I/O adapted** (08 §1.1 approach 3) | Kept: option names, short/long spellings, `allow_hyphen_values` on `-m`, `--context`'s value, the `dirs` positional with `num_args(1..)`, `infer_long_args(true)`, `-Z`. Changed: GNU's English help text instead of `translate!` (no uucore), GNU's `long_options` order (`mkdir.c:39-48`) for the core's glibc ambiguity messages, `disable_help_flag/disable_version_flag` + `--help`/`--version` as `ArgAction::Help/Version` (GNU's optstring is `"pm:vZ"`, so `-h`/`-V` are invalid options — measured), `args_override_self(true)` instead of upstream's `overrides_with(PARENTS)` (same effect for all options), `.version(META.version)` (clap debug-asserts it), and **no `.required(true)` on the operands** — see "Upstream bugs found". |
| `parse()` | `uumain` (the option part) | **adapted** | Same flags and values; `parse_gnu_mode` (the core) instead of `uucore::mode::parse_chmod`; GNU's `missing operand` (`mkdir.c:257-261`) produced here; `-Z`/`--context` refused (card §3). |
| `ancestor_prefixes` (`src/upstream/mkdir.rs`) | `create_dir`'s "First pass: collect all parent directories" loop | **reused with the I/O adapted** | Kept iterative (upstream's stated reason: no stack overflow on deep nesting). Changed: it yields byte offsets into the operand instead of `PathBuf`s, and skips `.`/`..` components, because the *text* of each prefix is what GNU reports and announces (`lib/mkancesdirs.c:98`, `110-112`, and the `'\0'` isolation at line 106) — measured: `mkdir -p -v a//b` reports `'a'`, `mkdir -p -v //a/b` reports `'//a'`. Rust's `Path::parent` re-writes separators and drops the `x` of `x/.`, which changes the bytes. |
| `make_one` / `make_target` / `ancestor_exists` (`src/run.rs`) | `mkdir`, `create_dir`, `create_single_dir` | **fresh** (the order and the errors follow GNU) | Upstream tests `path.exists()` first and then creates, and reports `<path>: File exists` from *its own* strings; GNU instead attempts `mkdir(2)` per prefix and derives the failure from the kernel plus a follow-up `stat`/`chdir` (`lib/mkdir-p.c:130-166`, `lib/mkancesdirs.c:113-133`). The observable differences are the error's path and errno: `mkdir -p f/g` with `f` a file names `‘f’`, not `‘f/g’` (measured), a `.hidden` component is skipped rather than attempted, and `-p` on an existing leaf must not be announced or re-chmodded. See also "Upstream bugs found". |
| mode of the target (`leaf_mode`, `final_mode`, `src/run.rs`) | `get_mode` + `create_single_dir`'s `shaped_umask` | **fresh, using the core's `parse_gnu_mode_bits` (api-0.48)** | Upstream parses with `uucore::mode::parse_chmod(0o777, …)` and applies the mode by setting the *process umask* with `rustix` (`UmaskGuard`) — an applet may not change process-global state (04 §7) and `AuthFs::create_dir` applies the run's umask, so the mode is set with `set_mode` afterwards, exactly as GNU does when the bits differ. The restriction of the creation, the condition of the `chmod` and its argument are GNU's (`lib/mkdir-p.c:121-138`, `lib/dirchownmod.c:115-118`), not upstream's, and they need gnulib's `mode_bits` mask; the applet takes it from the core and every row is pinned by measured tables in `src/run.rs` (36+5 mode rows, gnulib's own `mode_bits` values) and by the review's 1200-case differential. |
| mode of the parents (`parent_mode`) | `create_single_dir`'s `is_parent` branch | **adapted** | Same rule — the parents get `a=rwx - umask` forced up to `u+wx` (`mkdir.c:284`, `make_ancestor`) — implemented as "put back only the `u+w`/`u+x` the umask took", so a mode the platform gave the new directory (an inherited setgid, a default ACL) is left alone. Upstream achieves it by shaping the umask. |
| verbose line (`text::MkdirText`) | `create_single_dir`'s `writeln!(stdout(), …)` | **adapted** | Same text and `quoteaf` quoting (`mkdir.c:110-116`); written as a row rendered by the `TextFormatter` (04 §9), not `stdout!`. |
| error records (`Maker::fail`) | `USimpleError::new(1, translate!("mkdir-error-cannot-create-directory", …))` | **adapted** | GNU's wording and quoting: `quote()` (‘x’) not `maybe_quote()` (`mkdir-p.c:200`), and the record carries errno/code (04 §8) — upstream's `File exists`/`cannot create directory` strings come from its own i18n and differ in quoting. |
| `Config` struct | `Config` | **not used** | Its fields (`set_security_context`, `context`) are out of scope (card §3); the rest live in `MkdirArgs`. |
| `UmaskGuard`, `create_dir_with_mode` | `mkdir.rs` | **not used** | Process umask and `std::fs`: forbidden (04 §7); `ctx.fs()` is the contract. |
| `dir_strip_dot_for_creation` (uucore) | used by upstream's `mkdir()` | **not used** | It rewrites `foo/.` to `foo`, which changes the error text: GNU reports `mkdir: cannot create directory ‘z/.’: No such file or directory` for `mkdir z/.` (measured), and upstream's own version reports `‘z’`. |

## Excluded upstream tests

| Test | Reason |
|---|---|
| `test_version_no_path` | Asserts the *uutils* version banner (`mkdir (uutils coreutils) …`) and the multicall-binary argv[0] handling. `--version` is in scope but its text is gvnix's, not uutils' or GNU's (04 §8/G11 wording may differ; see NOTES.md). The option itself is pinned by `--version` rows in `tests/gnu-diff.yaml`'s comment, by `args::tests::help_lists_every_option`, and by the `errors` suite. |
| `test_selinux` | Out of scope option `-Z` (card §3): refused with `UsageError::unsupported`, not half-implemented (08 §2). |
| `test_selinux_invalid` | Out of scope option `--context` (card §3), same. |
| `test_snippet_points_at_the_bad_operator` | Upstream-only feature: `#[cfg(feature = "feat_diagnostics")]` terminal diagnostics with a source snippet and a caret column. The reference prints one line (`mkdir: invalid mode ‘u+rw?x’`, measured), which is what we print; there is no caret to place. |
| `test_snippet_points_into_the_second_clause` | Same (caret column). |
| `test_plain_message_when_stderr_is_a_pipe` | Same: upstream checks that its caret report disappears when stderr is a pipe; gvnix has no caret report. The message with a piped stderr is pinned by the golden cases and by gnu-diff (the runner pipes stderr). |

## Upstream bugs found

1. **`test_no_arg` / `.required(true)` on the operands.** Upstream declares the `dirs`
   positional required, so `mkdir` with no operand answers clap's
   `error: the following required arguments were not provided:`. The reference answers
   `mkdir: missing operand` + `Try 'mkdir --help' for more information.` with exit 1
   (measured: `cargo xtask gnu-run mkdir`), which is also what GNU's source does
   (`src/mkdir.c:257-261`). Ported as `tests/uutils.rs::test_no_arg` with the reference's
   expectation and the `// gvnix:` marker; the same note exists in `applets/sleep`
   (its `uu_app` keeps the requirement too).
2. **`dir_strip_dot_for_creation` reports `x/.` under the wrong name**
   (`src/uucore/src/lib/features/fs.rs:623-632`). Upstream rewrites an operand ending in
   `/.` or `/./` to the path without it (and runs it through `components()`, which also
   collapses other separators), so `mkdir z/.` reports
   `cannot create directory 'z': No such file or directory`. The reference keeps the operand
   as typed: `mkdir: cannot create directory ‘z/.’: No such file or directory` (measured:
   `cargo xtask gnu-run mkdir -- z/.`), because `make_dir_parents` truncates the operand
   only while walking *ancestors* (`lib/mkancesdirs.c:106`) and the target keeps its text.
   We do not use that helper; `ancestor_prefixes` walks the bytes, and the behaviour is
   pinned by the golden cases `mkdir-p-final-dot`, `mkdir-p-final-dotdot` and
   `mkdir-p-trailing-slash` (recorded from the reference).
3. **Quoting of error messages.** Upstream uses `path.maybe_quote()` (ASCII `'…'` for
   `File exists`) and `path.display()` for `cannot create directory`; the reference uses
   `quote()` (‘…') for both (`lib/mkdir-p.c:200`, measured:
   `mkdir: cannot create directory ‘a b’: File exists`). The ported `test_empty_argument`
   and `test_mkdir_inside_inexistent_dir` carry the reference's bytes with `// gvnix:`.
