# `nproc` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/nproc` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag `0.12.0`; `vendor/uutils-coreutils/src/uu/nproc`). Behaviour reference: GNU coreutils 9.4

Upstream `nproc.rs` is 134 lines: `uumain` (24 lines: read two OpenMP variables, pick a
count, subtract, clamp, print), `omp_num_threads`, `uu_app`, `num_cpus_all`,
`cgroups2_quota`, `available_parallelism`. The **shape** is reused whole — one function that
turns `(counts, OMP_NUM_THREADS, OMP_THREAD_LIMIT, --all, --ignore)` into the number, and a
run that prints it once. Its *sources of numbers* are not: `available_parallelism` and
`cgroups2_quota` are exactly what spec card §6 forbids, because GNU 9.4 never consults a
cgroup quota (measured: `docker --cpus 2` changed upstream's number and GNU printed 32). So
the arithmetic is `src/upstream/nproc.rs` — upstream's, with GNU's OpenMP grammar and the
core's `RunCtx::cpus()` underneath it — and everything else is the contract's scaffolding.

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `uumain`'s counting → `upstream::nproc::number` | `src/uu/nproc/src/nproc.rs` | **adapted** | same computation and the same order of steps (`--all` picks a different source, `OMP_NUM_THREADS` replaces the affinity count, `OMP_THREAD_LIMIT` caps, `--ignore` subtracts, the result never falls below 1). Changed: the counts come from `RunCtx::cpus()` (api-0.107) instead of the `libc`/`std::thread` calls 04 §7 forbids in an applet; the cap is applied **before** the subtraction, which is GNU's order and not upstream's (see "Upstream behaviour that differs from GNU" 2); a `u64` saturating subtract instead of `clamp(1, limit)`, because GNU's `MAX (1, n - ignore)` has no upper clamp of its own |
| `uumain`'s print → `run::run` | same | **adapted** | `stdout().write_all(format!("{cores}\n"))` becomes `io.out().line_with(text, b'\n')`, so the same code answers `--emit jsonl` with one `{line: …}` row (04 §9) and a closed downstream is `Flow::Stop` → `Ok(Status::OK)` rather than `EPIPE` as an error |
| `strip_errno` + `USimpleError::new(1, …)` on a failed write | same | **not copied** | `StageIo` reports the write failure itself (04 §4); an applet that turns its own output error into a message would double it |
| `omp_num_threads` → `upstream::nproc::omp_var` + `omp_number` | same | **adapted** | the `,` split (first field only) and the `> 0` rule are upstream's, and so is saturating a too-large value to `u64::MAX`. Changed: `s.trim().parse::<usize>()` accepts `+42`, `1 2` and a no-break space, none of which GNU accepts; `omp_number` takes C whitespace and ASCII digits only, which is what GNU's `xstrtoumax`/`strtoumax` pair does (all 19 cases in `omp_numbers_are_gnu_grammar` are measured, `text.yaml`'s OMP rows are recorded from GNU) |
| `env::var("OMP_THREAD_LIMIT")` (inline in `uumain`) → `omp_var(ctx, "OMP_THREAD_LIMIT")` | same | **adapted** | upstream parses it with `str::parse` (so `2,4` is unparsable → no cap); GNU caps at 2 (measured, `text.yaml: nproc-omp-limit-comma`), i.e. it reads the variable with the same first-field rule as `OMP_NUM_THREADS`. Read through `ctx.env`, since 04 §7 forbids `std::env` in an applet |
| `available_parallelism` (with its `#[cfg(target_os = "linux")]` cgroup branch) | same | **not copied** | spec card §6: the affinity mask and `_SC_NPROCESSORS_CONF` only. 04 §7 also puts the syscalls, `/proc`, `/sys` and `#[cfg]` outside an applet's `src/` except `src/platform/`; the core does the reading and `RunCtx::cpus()` hands over the pair |
| `cgroups2_quota` (reads `/sys/fs/cgroup/cpus.max`) | same | **not copied** | out of scope (spec card §6), and it is the *reason* upstream's number can differ from GNU's; see "Upstream behaviour that differs from GNU" 1 |
| `num_cpus_all` (`sysconf(_SC_NPROCESSORS_CONF)`) → the second element of `RunCtx::cpus()` | same | **adapted** | the same `sysconf` name, read by the core. Upstream's non-Unix `available_parallelism` fallback is not copied; `PlatformSet::ALL` is honoured by the core's own platform code |
| `OPT_ALL`, `OPT_IGNORE` (names and ids) | same | **verbatim** | `mod options` in `src/args.rs` keeps both ids, so `command()`/`parse()` read as upstream's |
| `uu_app()` → `args::command()` | same | **adapted** | same two options, same `value_name("N")`, same `default_value("0")`, same `infer_long_args(true)`. Changed: `--help`/`--version` are declared as GNU's long-only options with clap's automatic `-h`/`-V` disabled (GNU 9.4's `nproc` has **no** short options; `uname`/`dirname` set the pattern); `--ignore`'s value is taken as bytes and validated by us, because GNU's message is `invalid number: ‘x’` and its exit code is 1, not clap's; GNU's option order in `long_options` so glibc's ambiguity wording matches; the hidden no-operand positional so an operand becomes GNU's `extra operand ‘x’` |
| `--help` / `--version` text (`help_template`, `crate_version!`, fluent `translate!`) | same | **fresh** (`help_text`, `version_text`) | the banner names gvnix and the license lines are gvnix's, as in `echo`/`dirname`; G11 asks for every in-scope option to be listed, not GNU's bytes. Recorded as a known difference in `NOTES.md` |
| `src/uu/nproc/src/main.rs` | same | not needed | the multicall binary is the core's dispatcher |
| upstream `#[test]`s inside `src/uu/nproc` | none exist | n/a | all 7 of its tests live in `tests/by-util/test_nproc.rs` |
| unit tests for the arithmetic | none upstream | **fresh**, in `src/upstream/nproc.rs` | G3 item 4: the counting is the applet's whole logic, so `omp_numbers_are_gnu_grammar`, `omp_var_takes_the_first_comma_field` and `trim_and_space_rules_are_c_ones` test it directly against measured GNU answers |

## Excluded upstream tests

| Test | Reason |
|---|---|

None. All 7 upstream test functions in `tests/by-util/test_nproc.rs` are ported to
`tests/uutils.rs` under their upstream names and pass: `cargo xtask uutils-tests nproc` →
"7 upstream tests, 7 ported, 0 excluded, 0 unaccounted", 7 passed, 0 failed.

Each ported run pins `GVNIX_TEST_CPUS="4 8"` instead of reading the machine's count, which is
what lets an assertion be `stdout_only("2\n")` rather than "parse as `u8`, assert `> 0`" and
"compare with a second run". Upstream's `u8` parse would also panic on any box with more than
255 processors; the hook makes the tests independent of the runner's CPU set (spec card §6).

## Adapted upstream tests

| Test | What changed, and why |
|---|---|
| `test_nproc_ignore` | one assertion, its last: upstream expects `--ignore=99999999999999999999` to **succeed** and print `1`. GNU 9.4 refuses the number itself — `nproc: invalid number: ‘999…9’: Value too large for defined data type`, exit 1 — so the port asserts that (measured; `errors.yaml: nproc-err-ignore-overflow`, and spec card §7 pitfall 4). The clamp upstream meant to exercise is still tested, at `--ignore=18446744073709551615`, the largest value GNU accepts. See "Upstream behaviour that differs from GNU" 3 |
| `test_nproc_omp_limit` | no assertion changed, but its three "compare with a `--all` run" expectations became absolute: under the hook a plain run prints the *available* count (4) and `--all` the *configured* one (8), which is GNU's distinction (spec card §6) and one upstream cannot see on a machine where the two are equal |
| `test_nproc_all_omp` | same: `--all` is `8\n` and `OMP_NUM_THREADS=incorrectnumber` falls back to `4\n`, the available count, not a second hand |

## Upstream behaviour that differs from GNU

Not bugs in the sense of a crash, but four places where upstream's 0.12.0 `nproc` prints
something other than the pinned GNU 9.4, and gvnix follows GNU. Every GNU side below was
measured in the reference image (`cargo xtask gnu-run nproc -- …`, and the `env:`-carrying
cases through `cargo xtask golden nproc --record-from-gnu`).

1. **A cgroup quota changes upstream's count; GNU never looks at one.** `available_parallelism`
   adds the `/sys/fs/cgroup` `cpu.max` quota to the affinity count, so under `docker --cpus 2`
   upstream prints 2 and GNU prints the host's 32 (spec card §6, measured there). `--all` is
   the same story: upstream reads `_SC_NPROCESSORS_CONF` (as GNU does) but its non-Linux
   branch and its affinity fallback go through `available_parallelism`.
2. **The cap comes after the subtraction.** `uumain` computes
   `cores.saturating_sub(ignore).clamp(1, limit)`, so `OMP_NUM_THREADS=42
   OMP_THREAD_LIMIT=2 nproc --ignore=1` is `41.clamp(1,2)` = **2**. GNU caps first
   (`min(42,2) - 1`) and prints **1** — recorded, not reasoned: `text.yaml:
   nproc-omp-limit-caps-before-ignore` holds GNU's own bytes. The same order is crossed with
   the rest of the argument space by `tests/gnu-diff.yaml`, whose
   `envs:` cross every row with `{OMP_NUM_THREADS: 3, OMP_THREAD_LIMIT: 2}` and
   `{OMP_NUM_THREADS: 9, OMP_THREAD_LIMIT: 3}` against the `--ignore=` rows: 378 cases,
   0 different.
3. **An overflowing `--ignore` is accepted.** `uu_app`'s `value_parser` maps
   `IntErrorKind::PosOverflow` to `usize::MAX`, so `--ignore=99999999999999999999` prints 1;
   GNU's `xstrtoumax` reports `ERANGE` inside `invalid number: …` and exits 1. The same
   difference covers `--ignore=-1`, `--ignore=1K` and `--ignore=0x10`, where upstream's
   message is clap's (`error: invalid value '…' for '--ignore <N>'`, exit 2) and GNU's is
   `invalid number: …`, exit 1 — all three are rows in `tests/gnu-diff.yaml` and cases in
   `tests/golden/errors.yaml`.
4. **`OMP_NUM_THREADS`'s grammar is Rust's, not C's.** `s.trim().parse::<usize>()` accepts a
   leading `+` (`+42` → 42) and trims Unicode whitespace (a no-break space around the digits
   is trimmed, `1_2`-style separators are not, and interior ASCII space survives `trim` only
   when it is at the ends). GNU skips only C whitespace and takes only digits: `+42` is
   *unset* for GNU, so the count falls back to the affinity one. `omp_number` implements
   GNU's rule, case by case in `omp_numbers_are_gnu_grammar`.

## Upstream bugs found

None reported upstream: the four differences above are all "upstream chose a different
behaviour", each visible in its source, and each already noted in the spec card's §6/§7 or in
this file. `+42` (item 4) and the `--ignore` overflow message (item 3) are the two a reader
might call outright bugs against upstream's own "GNU-compatible" claim; they are not tested
upstream either way.

One note for the spec card: §2's in-scope list says "`-a`, `--all`". GNU 9.4's `nproc` has no
short options at all — `nproc -a` is `invalid option -- 'a'`, exit 1 — and upstream declares
`--all` long-only too. The implementation follows GNU (measured, `errors.yaml:
nproc-err-no-short-all`, and `-a` is a row of `tests/gnu-diff.yaml`); the card's `-a` is a
typo for `--all`. Reported in the job reply rather than silently changed in the card.
