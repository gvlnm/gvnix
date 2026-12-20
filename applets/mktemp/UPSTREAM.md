# `mktemp` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/mktemp` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69`
(tag 0.12.0; `vendor/uutils-coreutils/src/uu/mktemp`). Reference: GNU coreutils 9.4
(`gvnix-gnu-ref:02f2fcaa4b95`, and the unpacked `coreutils-9.4.tar.xz`, whose
`src/mktemp.c`, `lib/tempname.c`, `lib/basename-lgpl.c` and `lib/filenamecat-lgpl.c` are
cited by line below).

Commands used: `cargo xtask upstream mktemp --tests`, `cargo xtask uutils-tests mktemp`
(47 upstream tests, 47 ported, 0 excluded, 0 unaccounted), `cargo xtask gnu-diff mktemp`
(174 cases, all identical), `cargo xtask gnu-run mktemp -- …`,
`cargo xtask golden mktemp --record-from-gnu …`.

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `command()` | `src/uu/mktemp/src/mktemp.rs:457-526` (`uu_app`) | **reused with the option table adapted** (08 §1.1 approach 3) | Kept: every id (`directory`, `dry-run`, `quiet`, `suffix`, `tmpdir`, `p`, `t`, `template`), the short/long spellings, `--suffix`'s `SUFF` value name, `-p`'s `num_args(1)`, `--tmpdir`'s `num_args(0..=1) + require_equals + overrides_with(p)` (the optional value and the last-wins rule are glibc's, `mktemp.c:52`, `:186-190`), `-t`, and `infer_long_args(true)`. Changed: GNU's English help text (no `uucore::translate!`, 04 §1); GNU's `long_options` order (`mktemp.c:46-56`) so the core's glibc ambiguity list matches (measured `--d` → `possibilities: '--directory' '--dry-run'`); `.version(META.version)` (clap debug-asserts it); `disable_help_flag/disable_version_flag` with `--help` as `ArgAction::Help` and `-V`/`--version` as one `ArgAction::Version` (GNU's optstring is `"dp:qtuV"`, `mktemp.c:169`: no `-h`, and `-V` is an undocumented version alias, `mktemp.c:197-199`); `allow_hyphen_values(true)` on `-p` and `--suffix` (see "Upstream bugs found" 4); the TEMPLATE positional takes any number of values so that `parse()` answers GNU's `too many templates` (see 5). |
| `Options` and `options_from` (`src/upstream/mktemp.rs`) | `src/uu/mktemp/src/mktemp.rs:90-176` | **reused with the environment adapted** (approach 2) | Same fields and the same rules (`tmpdir: Option<_>` is GNU's `use_dest_dir`; an empty `-p`/`--tmpdir` value means unset; no TEMPLATE means `tmp.XXXXXXXXXX` and implies `--tmpdir`; `-t` puts `$TMPDIR` above `-p`, everything else the reverse). Changed lines, each marked `// gvnix:`: `env::var_os(TMPDIR_ENV_VAR)` → `ParseCtx::env` (04 §7 forbids `std::env`; `parse()` is given the stage environment for exactly this, api-0.24), `PathBuf`/`OsString` → bytes (GNU reads, creates and quotes a TEMPLATE as bytes), and `get_tmpdir_env_or_default`'s `env::temp_dir()` → the literal `/tmp` GNU uses (`mktemp.c:270`, `:284`). |
| `DEFAULT_TEMPLATE`, `FALLBACK_TMPDIR` | `mktemp.rs:28`, `:39` | **verbatim** | Same values; GNU's are `default_template` (`mktemp.c:37`) and the `"/tmp"` of `:270`/`:284`. |
| `get_tmpdir_env_or_default` | `mktemp.rs:645-659` | **adapted** | Same rule (an empty `$TMPDIR` is no `$TMPDIR`); reached directly instead of through `env::temp_dir()`, which is `std::env` (04 §7). |
| `OptionalPathBufParser` | `mktemp.rs:355-380` | **not used** | Its whole job is "empty value means unset", which `options_from` applies in one place — `parse()` also needs to know whether either option was *present* at all (GNU sets `use_dest_dir` even for `-p ''`, `mktemp.c:178`, `:184`), and the value must stay an `OsString` to be quoted and concatenated as bytes. |
| `find_last_contiguous_block_of_xs` | `mktemp.rs:205-222` | **not used** | The reference counts the X's that end immediately before the suffix: `x_count = count_consecutive_X_s (template, suffix - template)` (`mktemp.c:104-111`, `:240`), where `suffix` is `strrchr (template, 'X') + 1` (`mktemp.c:238-246`). Our `count_consecutive_x_s` is that function; it agrees with upstream's result in every case we can construct, and it is 2 lines instead of 18 with a `&str`-only signature. Kept as a difference in kind, not behaviour. |
| `Params` / `Params::from` | `mktemp.rs:180-352` | **fresh** | Upstream splits the path into `directory`/`prefix`/`suffix` and re-joins them; GNU keeps one buffer and rewrites the X's in place, and its *messages* are about that text. The checks and their order are GNU's (`mktemp.c:222-297`), and the two gnulib helpers it depends on (`last_component`, `mfile_name_concat`) are ported from the 9.4 source (`lib/basename-lgpl.c:29-69`, `lib/filenamecat-lgpl.c:47-90`) — Rust's `Path` would rewrite `a//b`, `./x` and a trailing `/` (see "Upstream bugs found" 6). The positional rules are pinned by `tests/golden/text.yaml` rows `mktemp-template-double-slash`, `mktemp-template-dot-slash` and by `args::tests::concatenation_is_gnulibs`. |
| `dry_exec`, `exec`, `make_temp_file`, `make_temp_dir` | `mktemp.rs:528-643` | **fresh** | All four are I/O through the `tempfile` crate and `std::fs` — neither is available (04 §1, 04 §7); the contract is `ctx.fs()`. `src/run.rs` follows `lib/tempname.c:125-271` instead: `try_file` = `open (O_RDWR\|O_CREAT\|O_EXCL, 0600)` → `WriteOpts { exclusive: true, mode: Some(0o600), .. }`; `try_dir` = `mkdir (tmpl, 0700)` → `create_dir(p, Some(0o700), false)`; `try_nocreate` = `lstat`, EEXIST if the name exists → `fs.metadata(p, false)`; the retry loop and its `TMP_MAX` bound are `lib/tempname.c:198-271`. |
| random name | `dry_exec`'s `SmallRng` + `% 62` (`mktemp.rs:545-560`), `tempfile`'s `rand_bytes` | **the core's `gnu::mktemp_suffix` + `ctx.secure_u64()`** | 04 §4 lists `gnu::mktemp_suffix` as the shared helper; api-0.49 gives the stage the operating system's CSPRNG, which no seed replaces. The review of 0.1.0 required that: `ctx.rng()` is a seeded SplitMix64 with an invertible output function, so one 10-character name reveals its state and `GVNIX_SEED` made every name a known quantity. GNU does the same thing (`random_bits` calls `getrandom`, `lib/tempname.c:92-97`). No new dependency. Same 62-letter alphabet as `lib/tempname.c:150-152`; the rejection of draws above the last multiple of 62^10 is gnulib's `BIASED_MIN` (`lib/tempname.c:225-226`, and `mktemp_suffix` at `crates/gvnix-applet-api/src/gnu/suffix.rs:208-234`). |
| `MkTempError` variants and their strings | `mktemp.rs:52-79` | **not used** | Every message is the reference's, built where the reference builds it: `with --suffix, template %s must end in X` (`mktemp.c:225-230`), `invalid suffix %s, contains directory separator` (`:236-239`), `too few X's in template %s` (`:241`), `invalid template, %s, contains directory separator` (`:252`), `invalid template, %s; with --tmpdir, it may not be absolute` (`:266-269`), `failed to create file/directory via template %s` (`:293`, `:303`), `write error` (`:320`). All quoted with GNU's `quote()` (‘…'), and the I/O ones carry the errno/code (04 §8). |
| `uumain`'s `POSIXLY_CORRECT` test | `mktemp.rs:406-414` | **adapted** (`args::parse`) | glibc stops option parsing at the first operand with `POSIXLY_CORRECT`; upstream reproduces it by requiring the TEMPLATE to be the last word, which is what `parse()` does with `ParseCtx::args` (04 §8, api-0.3). Measured both rows (`mktemp-err-posixly-correct`, `…-ok`). |
| `uumain`'s remove-after-write-error | `mktemp.rs:432-449` | **adapted** (`run::run`) | Same rule; ours triggers on the flush too, because our output is buffered — see "Behaviour notes" below. |
| `mktemp()` (the library entry point) | `mktemp.rs:662-676` | **not used** | An applet has one entry point (`AppletImpl::run`); nothing in the tree calls a `mktemp()` library function. |

## Excluded upstream tests

**None.** All 47 test functions of
`vendor/uutils-coreutils/tests/by-util/test_mktemp.rs` are ported into
`tests/uutils.rs` under their upstream names (`cargo xtask uutils-tests mktemp`:
`47 upstream tests, 47 ported, 0 excluded, 0 unaccounted`). The ports differ from
upstream only in the imports (`uutests` → `gvnix_test`; no `tempfile` dev-dependency, so
upstream's `tempdir()` becomes a subdirectory of the test scenario's own) and where
upstream's expectation is not the pinned GNU's — each such place carries `// gvnix:` in the
test and appears below.

## Upstream bugs found

Each item says what upstream's code does (with its line), what the pinned reference does
(measured, with the command), and where the ported test or a golden case pins our answer.

1. **`too few X's` quotes the TEMPLATE without the `--suffix`.** Upstream
   (`mktemp.rs:252-261`) strips the option's suffix out of the message:
   `mktemp --suffix=X aXX` → `mktemp: too few X's in template 'aXX'`. The reference
   appends the suffix first (`mktemp.c:231-236`) and quotes the result
   (`:241`): `mktemp: too few X's in template ‘aXXX’` — measured with
   `cargo xtask gnu-run mktemp -- --suffix=X aXX`. Pinned by the golden case
   `mktemp-err-suffix-count` and by the ported `test_too_few_xs_suffix{,_directory}`.
2. **The order of the two template checks.** Upstream tests the X count
   (`mktemp.rs:250-261`) before the suffix separator (`:318-321`), so `mktemp aXX/b`
   answers `too few X's in template 'aXX/b'`. The reference tests the suffix first
   (`mktemp.c:250-255` before `:240-241`) and answers
   `mktemp: invalid suffix ‘/b’, contains directory separator` — measured with
   `cargo xtask gnu-run mktemp -- aXX/b`; pinned by `mktemp-err-check-order` and by the
   `gnu-diff` row `["aXX/b"]`.
3. **A TEMPLATE that is not valid UTF-8 is refused.** Upstream converts the argument with
   `to_str()` and fails with `InvalidTemplate("template contains invalid UTF-8")`
   (`mktemp.rs:228-242`) — its own `test_non_utf8_template` asserts that failure. The
   reference is byte-based end to end (`count_consecutive_X_s`, `gen_tempname_len`):
   `mktemp $'a\377bXXX'` creates `a\377b7Gf` and exits 0 (measured in the container with
   `od -c`; also `-p $'d\377ir'`, `--suffix $'x\377'`, and the non-UTF-8 forms in
   `test_non_utf8_tmpdir_*`). We keep the bytes and create the file; the ported
   `test_non_utf8_template` asserts the reference's behaviour, and
   `tests/golden/text.yaml::mktemp-name-non-ascii` plus the `gnu-diff` rows
   `["aÿbXX"]` pin the quoting.
4. **`-p` and `--suffix` refuse a value that starts with `-`.** Upstream's table has no
   `allow_hyphen_values` (`mktemp.rs:494-513`), so clap answers
   `error: a value is required for '-p <DIR>' but none was supplied`. glibc takes the next
   word as the value of an option that requires one, however it looks:
   `mktemp -p -d fXXX` creates `-d/fXXX` (measured:
   `cargo xtask gnu-run mktemp -- -p -d fXXX` → `-d/fXXX`), and `--suffix -x aXXX`
   appends `-x`. We set `allow_hyphen_values(true)` on both options (04 §2), pinned by
   `args::tests::an_option_value_may_start_with_a_dash` and the `gnu-diff` rows
   `["-p", "-d", "fXXX"]`, `["--suffix", "-x", "aXXXb"]`.
5. **`too many templates` is left to clap.** Upstream maps clap's `TooManyValues`
   (`mktemp.rs:405-413`) to a usage error; with `POSIXLY_CORRECT` it must also detect an
   option *after* the TEMPLATE. Our table declares the positional as `num_args(0..)` and
   `parse()` counts, so both paths reach GNU's message, quoting and exit code 1
   (`mktemp.c:205-210`). Measured for `["aXXX","bXXX"]`, `["--tmpdir","sub","fXXX"]` and
   the two `POSIXLY_CORRECT` rows; pinned by `mktemp-err-usage-two-templates`,
   `mktemp-err-usage-tmpdir-word`, `mktemp-err-posixly-correct`.
6. **The path is rebuilt from `parent()`/`file_name()`.** `exec()`
   (`mktemp.rs:622-643`) returns `Path::new(dir).join(created.file_name())`, and
   `Params::from` (`:283-313`) computes `directory`/`prefix` with `Path::parent` and
   `file_name`. Rust's `Path` collapses repeated separators and normalises `.`
   components, GNU's C code does not: `mktemp -p .// fXXX` prints `./fXXX` and
   `mktemp 'sub//fXXX'` prints `sub//fXXX` with the double separator (measured in the
   container, `probe4.sh`/`probe2.sh`). We build the name by editing the path bytes at
   `x_start` (the same positions `lib/tempname.c:228-237` computes), and the golden cases
   `mktemp-p-dir-with-slashes`, `mktemp-template-double-slash` and
   `mktemp-template-dot-slash` pin it.
7. **An error record's quoting.** Upstream's `MkTempError` strings use uucore's
   `Quotable` (`'…'`); the reference uses `quote()` (‘…') in every diagnostic — see
   the ported `test_tmpdir_absolute_path`, `test_template_path_separator`,
   `test_prefix_template_with_path_separator`, `test_suffix_path_separator`,
   `test_suffix_must_end_in_x`, `test_suffix_empty_template`,
   `test_nonexistent_tmpdir_env_var`, `test_nonexistent_dir_prefix`, and the recorded
   `errors.yaml` rows.

## Behaviour notes (not upstream bugs)

- **`-p`/`--tmpdir` last-wins across the two ids** relies on clap's `overrides_with`, the
  same mechanism upstream uses (`mktemp.rs:511`); `options_model` in
  `src/upstream/mktemp.rs` pins both orders, and `mktemp-p-then-tmpdir` /
  `mktemp-tmpdir-then-p` pin them against the reference.
- **The failed-write cleanup.** Upstream removes the created name when printing it fails
  (`mktemp.rs:432-449`), which its `set_stdout(/dev/full)` tests observe. Our writes go
  through a buffered output, so the failure of a full stdout appears at the flush, not at
  `bytes()`: `run()` flushes after the name line (where GNU calls `close_stream (stdout)`,
  `mktemp.c:331`) and then takes the error, removes the file, and reports it — or stays
  silent under `-q`. Measured against the reference in `probe6.sh` (all four forms,
  including `-q` and `-u`), and pinned by the two ported `test_write_error_removes_*`
  tests.
