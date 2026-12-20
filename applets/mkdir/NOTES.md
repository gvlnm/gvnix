# `mkdir` notes

Reference: GNU coreutils 9.4 in `gvnix-gnu-ref:02f2fcaa4b95`, and the unpacked
`coreutils-9.4.tar.xz` sources cited by file and line. Everything not cited is
**measured** with `cargo xtask gnu-run mkdir -- …` or
`cargo xtask golden mkdir --record-from-gnu <id>`.

## Known differences from GNU

One, for the in-scope options (`-p`, `-m`, `-v`):

- **`mkdir -p` of a path longer than `PATH_MAX`.** GNU walks the operand with
  `mkancesdirs`/`savewd` and `chdir`s into every ancestor it makes, so the name it hands
  `mkdir(2)` is one component long: 450 components of 10 bytes (4949 characters) succeed.
  The core's `AuthFs` is path-based (`create_dir` hands the whole path to `mkdir(2)`,
  `crates/gvnix-applet-api/src/fs.rs:232`), so we stop at the kernel's limit: 370 of the
  450 components are made, then `mkdir: cannot create directory ‘…’: File name too long`,
  rc 1. Measured with a differential script (its two `long` rows, not shipped);
  how far we get depends on the length of the working directory — 363 components in the
  review's run. A `mkdirat`-shaped (directory-handle) API in the core would fix it; that
  is a core follow-up (Claude), and this applet does not work around it: no `chdir`, no
  `unsafe` outside `platform/` (04 §7).

Everything else matches:

- `cargo xtask gnu-diff mkdir`: 73 argument vectors, 73 identical (stdout, normalized
  stderr, exit code).
- `cargo xtask golden mkdir --suite text` / `--suite errors`: every expectation recorded
  from the reference (50 + 39 cases, including the `--rows path` pass of G4).
- `cargo xtask uutils-tests mkdir`: 44 ported upstream tests pass, which are the ones that
  can `stat` the result and set the umask (`-m` modes, `-p` parent modes, setgid
  inheritance, default ACLs, umask 0…026 in `test_umask_compliance`).
- The review's differential script (not shipped): 50 `-m` specs ×
  8 umasks × 3 parents = 1200 cases: output, rc and the final mode) and
  `…/paths.sh` (56 path, symlink and permission cases): 0 differ, except the two
  `PATH_MAX` rows above.

## Deliberate deviations (approved by Claude)

1. **`--help` / `--version` print gvnix's text.** The option list is clap's rendering of
   GNU's table, in GNU's `long_options` order (`src/mkdir.c:39-48`), so the ambiguity
   messages match (`--ve` → "possibilities: --verbose, --version", a gnu-diff row). The
   behaviour matches: both end option processing and exit 0.
2. **`-Z`, `--context` and their abbreviations are refused** (`UsageError::unsupported`,
   card §3). GNU accepts them: with no SELinux/SMACK kernel `-Z` does nothing and
   `--context=X` prints `mkdir: warning: ignoring --context; it requires an
   SELinux/SMACK-enabled kernel` (`src/mkdir.c:225-249`) and carries on. The same applies
   to `--c`, which glibc resolves to `--context`: measured, GNU then reports
   `missing operand`, we report the refusal. Refusing the abbreviation is deliberate — it
   is the same out-of-scope option.
3. **The mode is set with a `chmod` after `mkdir(2)`, not by shaping the umask.** GNU sets
   `umask (umask_value & ~mode)` around the creation (`src/mkdir.c:283-303`); an applet
   may not change process-global state (04 §7), and `AuthFs::create_dir`
   (`crates/gvnix-applet-api/src/fs.rs:232`) passes the mode to `mkdir(2)`, which always
   removes the run's umask bits. So `run::set_leaf_mode` reaches the mode GNU would have
   ended with through `AuthFs::set_mode` (`fs.rs:307`) — which is *also* what GNU does
   whenever the bits differ (`lib/mkdir-p.c:167-196`, `lib/dirchownmod.c:115-124`), and
   `run::final_mode` decides whether that `chmod` happens, and with what argument, exactly
   as those lines do. The end state is the same; the directory is briefly visible with
   fewer permissions than requested, never more.
4. **Parents made by `-p` are `chmod`ed only when the umask blocks `u+w`/`u+x`.** GNU
   shapes the umask to `umask_value & ~(S_IWUSR|S_IXUSR)` for ancestors
   (`src/mkdir.c:284`, `make_ancestor`), which cannot be done here. Creating with
   `a=rwx` and adding back only the blocked `u+w`/`u+x` gives the same bits, and leaves
   anything the platform gave the new directory (an inherited setgid, a default ACL)
   untouched — the case `test_mkdir_parent_inherits_setgid` and the two ACL tests check.
5. **A few messages name paths with errno numbers we build ourselves.** `mkdir ""` must
   report ENOENT and a non-directory ancestor ENOTDIR; those are
   `io::Error::from_raw_os_error(2 / 13 / 17 / 20)` with the names as constants, as
   `applets/find/src/run.rs:979` does. GNU gets them from the failed `mkdir`/`chdir`
   themselves; the bytes are identical (golden cases `mkdir-err-empty-operand`,
   `mkdir-err-file-as-parent`, `mkdir-err-permission-unsearchable`).

## Open questions for review

1. **`-m`, the special bits, and what the platform gives back** — settled in review round
   1, written down because the first reading of it was wrong. `make_dir_parents` restricts
   the mode passed to `mkdir(2)` when the *mask* changes a setuid/setgid bit *or* the
   *mode* has the sticky bit (`lib/mkdir-p.c:121-128`); `dirchownmod` chmods **only when
   `((dir_mode ^ mode) | indeterminate) & mode_bits` is non-zero**
   (`lib/dirchownmod.c:115`) and then sets `mode | (dir_mode & CHMOD_MODE_BITS &
   ~mode_bits)` (`:117-118`). Every measurement follows from that once `dir_mode` is taken
   to be what `stat` reports (`:66,70`) rather than what was asked for: on this kernel
   `mkdir(2)` under an ordinary parent *drops* the setuid and setgid bits of its mode
   argument (measured: `python3 -c 'os.mkdir (p, 0o2755)'` → `755`), and under a `2775`
   parent it *adds* `g+s`. So `-m +t` → `1755` (the mask names only `o+t`, so the write
   bits the creation dropped stay off), `-m g-s` → `755`, `-m 'a=rwx,+t'` → `1777`,
   `-m u+s` → `4777` (the mask has `u+s` and the new directory lacks it, so the `chmod`
   runs), `-m g+s` → `2777` under an ordinary parent but `2755` under a `2775` one (there
   the bit is already present, `2755 ^ 2777 & 2000` is `0`, and GNU does not `chmod`).
   `src/run.rs::leaf_mode`/`final_mode` are those lines with the core's `mode_bits`; the
   rows are unit-tested in `mode_matrix_is_the_reference`, `applied_mode_is_the_reference`
   and `a_setgid_parent_passes_its_bit_and_the_mask_decides`, and end to end by
   `modes.sh` (1200 cases, 0 differ).
2. **`CONTRACT_REQUEST.md` §1 — granted as api-0.48.** `gnu::parse_gnu_mode_bits`
   (`crates/gvnix-applet-api/src/gnu/mode.rs:74`, `GnuMode::mode_bits`) returns gnulib's
   `mode_adjust` mask. It is *not* the five-bit mask this applet re-derived — `+`/`-`
   clauses contribute the bits they actually change, `=` every bit it does not preserve —
   and that is why 104 of the 1200 `-m` cases were wrong. The applet now calls the core;
   the re-derivation and the "restricted only when …" heuristic are gone.
3. **Default ACLs and `-m` (still unmeasured).** Without `-m` nothing is ever chmoded
   (`mode_bits` is 0, so `preserve` is true), and an inherited default ACL decides the
   mode exactly as it does for GNU (the ported `test_mkdir_acl` and
   `test_mkdir_acl_inheritance_with_restrictive_mask` pass). With `-m`, the requested mode
   is applied with `chmod`, which rewrites the ACL's mask entry — GNU does the same
   whenever the specification names those bits (`lib/dirchownmod.c:115-118`), and
   `final_mode` skips the `chmod` exactly where GNU does. The one combination where a
   difference could still show is a specification that names the sticky bit and no write
   bit *under a default ACL* (`-m +t d` in a directory with a default ACL): not measurable
   here, because the reference image has no `setfacl`. Flagging it rather than guessing;
   `test_mkdir_acl*` covers the rest.
4. **`mkdir -p` through an ancestor that cannot be entered.** GNU's `chdir` uses the
   effective uid; `AuthFs::access(p, Access::Exec)` uses `access(2)`, i.e. the real ids
   (api-0.42). Identical unless the process is setuid. The behaviour itself is GNU's:
   `mkdir d; chmod 0 d; mkdir -p d/e` → `mkdir: cannot create directory ‘d’: Permission
   denied` (golden `mkdir-err-permission-unsearchable`).
5. **Windows.** The card's §6 says mode on Windows is unsupported ("ignored with a warning
   in windows.rs"). Nothing is emitted: the reference is Linux, `AuthFs::create_dir`'s
   mode and `set_mode` are platform no-ops there, and an invented warning string has
   nothing to be compared with. `src/platform/{windows,unsupported}.rs` carry
   `path_from_bytes`/`path_prefix` with `unsafe` + `// SAFETY:` (allowed only in
   `platform/`, 04 §7) because the ancestor walk cuts an operand at a component boundary,
   and `OsStr` byte access is platform-specific; `linux.rs`/`unix.rs` do it with
   `std::os::unix::ffi::OsStrExt` instead. `cargo check` for
   `x86_64-pc-windows-msvc`, `x86_64-pc-windows-gnu` and `aarch64-apple-darwin` is clean
   (G1).
6. **G10 (waived by the card §10) — recorded timing for information.**
   `cargo xtask bench mkdir`, release static binary, hyperfine in the reference container
   (2026-11-16, review round 1 — the row is unchanged code except for the mode path):

   (the same numbers as the G10 row of `GATES.md`, run 2026-11-16)

   | row | wall | peak RSS |
   |---|---|---|
   | `mkdir -p bench-1` | 0.61 ms vs GNU 0.72 ms (×0.84) | 5376 KiB vs GNU 1792 KiB |
   | `mkdir -p bench-a/b/c/d/e` | 0.68 ms vs GNU 0.66 ms (×1.02) | 5376 KiB vs GNU 2048 KiB |
   | `mkdir -pv -m 700 bench-v/w/x/y/z` | 0.64 ms vs GNU 0.69 ms (×0.92) | 5376 KiB vs GNU 1792 KiB |

   The rows use `-p` because hyperfine repeats the command in one directory; a bare
   `mkdir NAME` would measure the `File exists` path from the second run on. `mkdir` reads
   no input, so memory is bounded by the operand list, and the `-v` rows are streamed
   (G7's `mkdir-bounded-mem` keeps a 1 GiB unread edge under the RSS cap; G9's
   `edge-huge` rows are within the same bound).

## Notes for the reviewer

- `tests/gnu-diff.yaml` uses `operand: false`, one empty input: `mkdir` reads no port, and
  the "exists" paths are produced by the rows themselves (naming the same operand twice,
  or `.`, `..`, `/`).
- `-v` output is emitted as rows and rendered by `text::MkdirText`; G4's `[rows path]`
  pass (GVNIX_TEST_FORCE_ROWS) is part of the 50 passing text cases, so both renderings are
  the same bytes.
- The announce quotes with `QuoteStyle::ShellEscapeAlways` (GNU's `quoteaf`,
  `src/mkdir.c:115`), the errors with `QuoteStyle::Locale` (GNU's `quote()`,
  `lib/mkdir-p.c:200`) — that is why `created directory 'a b'` and
  `cannot create directory ‘a b’` differ, both measured.
