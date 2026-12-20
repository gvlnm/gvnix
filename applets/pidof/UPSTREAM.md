# `pidof` upstream reuse record (08 §1.1)

Upstream: **fresh over `ctx.processes()`**, as docs/applets/pidof.md §1.1 says. There is a
uutils/procps `pidof` — `vendor/uutils-procps/src/uu/pidof/src/pidof.rs` @
`7d9faf8e9d47f3bcedfed857d14cc4d63dc5b61c` (main) — but it follows **procps'** `pidof`, which is
not the program Ubuntu runs (Ubuntu's `/usr/bin/pidof` is sysvinit's `killall5` hard link). It was
read for structure — what a `pidof` has to hold, which process fields the match needs — and not
for behaviour. The behaviour is sysvinit-utils 3.08's `src/killall5.c`
(`main_pidof`, `readproc`, `match_program`, `pidof`), read in `target/scratch/sysvinit-3.08` and
measured case by case in the pinned reference image (`tests/gnu-ref/Dockerfile`,
`sysvinit-utils=3.08-6ubuntu3`); the measurements are `applets/pidof/tests/procdiff.yaml`.

Where uutils and sysvinit disagree, sysvinit won, as the card instructs. The visible ones:
uutils has a `-w` (workers/kernel threads), `-S`/`--separator`, `-t` (threads), `--check-root` and
long options, none of which sysvinit's optstring `qhco:d:sxzn` contains; it matches argv[0]'s
basename for equality where killall5 compares the 15-byte kernel name with `same_prefix_15`; and
its `-x` rejects a script started through its interpreter (`/bin/sh script`), which killall5 finds
(procdiff cases `scripts`, `scripts-sh`, `scripts-path`).

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `command` (the option table) | `pidof.rs::uu_app` | fresh | the table is a transcription of killall5's optstring `qhco:d:sxzn` plus gvnix's shared options; uutils declares `-w`/`-t`/`-S`/`--check-root` and long forms that sysvinit's `pidof` has no equivalent of, and its `-n` is commented out where killall5 takes it |
| `walk`, `parse` | `pidof.rs::uumain` | fresh | the order to reproduce is killall5's loop (`while ((opt = getopt(…)) != EOF) switch (opt)`) with `opterr = 0`: an unknown option exits there, `-h` exits 0 inside the loop, an option may follow an operand. `ArgMatches` cannot answer "the first byte of `-d`'s value" or "every `-o` occurrence in order" without the walk; `args.rs`'s header says what each piece is for, and CONTRACT_REQUEST.md asks for the two API facts that would let it go |
| `omit`, `atoi` | `pidof.rs::parse_omit_pid` | fresh (killall5's `atoi`) | uutils parses a `usize` and reports an error; killall5 splits each `-o` argument on `,;:`, turns `%PPID` into `getppid()`, runs the rest through `atoi` and treats anything below 1 — which is what unparsable text gives — as "illegal omit pid value", reports it and carries on. Measured: `-o abc sleep`, `-o 0 sleep`, `-o 19abc sleep`, `-o %ppid sleep` all find the process (procdiff `omit-illegal`, `omit-zero`, `omit-digits-and-garbage`, `omit-lowercase-ppid`) |
| `match_program` (the four operand shapes) | `pidof.rs::match_process_name` | fresh (killall5's `match_program`) | uutils compares `argv[0]`'s file name to the operand and stops there. killall5 has four cases — a path operand against the exe link (`Path::Full`, with the "any process whose exe ends with this name" fallback when the link cannot be read), a bare name against the exe's basename (`Path::Basename`), the exe-basename-only case reachable off Linux/Android (`Path::ExeBasename`), and `Path::Miss` against a realpath — and the fallback is how both sides answer `/sbin/kthreadd` (`matcher.rs`, procdiff `kernel-thread`, NOTES.md known difference 3) |
| the 15-byte name rule | `pidof.rs::match_process_name` (`starts_with(&process.name())`) | adapted | same idea (`same_prefix_15`), taken from killall5's `match_program`/`statname` rather than from uutils: the kernel's `comm` truncates, so a name match is a prefix test in both directions. uutils applies it only inside its `-x` branch |
| the `-x` script gate | `pidof.rs::match_process_name` (`match_scripts`) | fresh (killall5's) | killall5 asks whether `statname` equals `argv[1]`'s basename and then matches the operand against `argv[1]` (killall5.c:841-850), which is how a script run as `/bin/sh /tmp/backup.sh` is found under `backup.sh` and under its path. uutils refuses that case (its `starts_with` reads the interpreter's name instead); procdiff `scripts-path` pins sysvinit's answer |
| `search`, `scanned` | `pidof.rs::collect_matched_pids` | fresh | the plan (`plan.rs`) decides the order — one `MatchArm` per operand, in the order given, `single` ending one operand's search — and the rows come from `ctx.processes()` read once with the `Want` the query asks for. uutils filters its own `ProcessInformation` list, which is procps' shape with its own pid ordering (newest-first is killall5's `/proc` walk order, and `-s` means "one per operand" here, not "one in total") |
| the zombie rule | `pidof.rs::collect_matched_pids` (`with_workers`) | fresh | killall5 drops `Z` where it builds the list (`readproc`'s `!list_dz_processes && state == 'Z' → return`) and `-z` lifts that clause; uutils instead hides kernel threads behind `-w`, a flag sysvinit's `pidof` does not have. `-z`'s ordering (the zombie between its live siblings) is `matcher::scanned`'s |
| the text (`PdText`) | `pidof.rs::uumain`'s join | fresh | `fmt = "%d"`, `sep` written between records, one trailing newline unless the separator is NUL, and `-q` wrapping only the `printf` (killall5.c:1066-1079). uutils joins with a space in a `println!`, so `-d ''` and `-q` under `--emit` have no uutils counterpart to copy |
| `describe`, `manifest`, `actions`, `plan`, `schema`, `run` | none | fresh (gvnix-native) | the typed half: `proc.pidof@1`, `pidof.read`, the `--sql`/`--select`/`--port` surface |

## Excluded upstream tests

`cargo xtask upstream pidof --tests` finds 13 tests in
`vendor/uutils-procps/tests/by-util/test_pidof.rs`. None is portable: each one drives uutils' own
binary through `uutests::new_ucmd!()` and asserts the procps-shaped option set or a live `/proc`
(gvnix's fixture and procdiff cases below are the coverage instead). Every one is listed with what
replaces it.

| Test | Reason |
|---|---|
| `test_no_args` | asserts exit 1 and no output, which is also killall5's answer; ours is procdiff `err-no-operand` (live) and golden `pidof-err-no-operand` |
| `test_invalid_arg` | `--definitely-invalid` is a long option, and sysvinit's `pidof` has none: the live comparison is procdiff `err-long`/`err-long-abbrev`, the gvnix shape is golden `pidof-err-long` |
| `test_find_init` | `#[ignore]` upstream ("fails in CI"): it depends on the host having a process named `init`. The fixture case is golden `pidof-name`, the live one procdiff `name` |
| `test_find_kthreadd_only_with_w_flag` | `-w` (workers) is not an option sysvinit's `pidof` has; kernel threads are found by their `comm` with no flag at all. Procdiff `kernel-thread` (both sides in one container, so one `/proc`), goldens `pidof-kernel-thread` and `pidof-kernel-thread-path` |
| `test_no_pid_found` | same assertion, but on uutils' harness; procdiff `none`, goldens `pidof-none`/`pidof-quiet-none` |
| `test_quiet` | uses `-w`; `-q`'s contract here (no bytes, status still says whether it matched) is procdiff `quiet`/`quiet-none` and goldens `pidof-quiet`, `pidof-quiet-none`, `pidof-jsonl-quiet` (which has no uutils equivalent: `-q` does not suppress gvnix's rows) |
| `test_check_root_accepted` | `--check-root` is uutils' long spelling of `-c`, which docs/applets/pidof.md §3 puts out of scope; gvnix declares and refuses it (golden `pidof-refused-c`) |
| `test_single_shot` | asserts one pid *per repeated operand* over `kthreadd -w`; killall5's `-s` is one per operand without `-w`. Procdiff `single`, `single-after`, `single-two-operands`; golden `pidof-single`, `pidof-single-several` |
| `test_omit_pid` | `-o=1000`/`--omit-pid=1000` are uutils' long forms and inline values; sysvinit takes `-o 1000` only. Procdiff `omit`, `omit-list`, `omit-twice`, `omit-missing-value`; goldens `pidof-omit`, `pidof-omit-negative` and the `pidof-omit-*` edge set |
| `test_omit_pid_ppid` | the one port-shaped test, and it asserts the runner's own pid is found and then omitted — uutils' process rules, and a live `/proc` that depends on the harness's pid. Ours is procdiff `omit`/`omit-lowercase-ppid` (live, in the container) and goldens `pidof-omit-ppid`, `pidof-omit-lowercase-ppid` over the fixture |
| `test_separator` | `-S` and `--separator` do not exist in sysvinit's `pidof`; `-d`'s value is its first byte. Procdiff `delim`, `delim-attached`, `delim-two-chars`, `delim-empty` (NUL), `delim-space`, `delim-dash`; goldens `pidof-sep`, `pidof-separator-dash`, `pidof-delim-nul` |
| `test_threads` | `-t` (threads) is uutils' own; sysvinit's `pidof` lists processes only. Out of scope: a `-t` here is an unknown option and so is killall5's silent exit 1 (procdiff `err-option` family) |
| `test_script` | the `-x` half is the rule uutils gets differently (above): its second assertion is that a script started as `/bin/sh path` is *not* found, which the reference contradicts. Procdiff `scripts`, `scripts-sh`, `scripts-path`, `scripts-cluster`; goldens `pidof-script`, `pidof-script-without-x`, `pidof-script-path` |

## Upstream bugs found

None in sysvinit 3.08. Two differences from uutils' `pidof` are recorded above (the `-x`
interpreter case and the four-way path match); they are not bugs in what uutils means to be, and
this applet does not follow them.
