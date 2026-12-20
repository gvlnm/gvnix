# `uname` notes

## Known differences from GNU

None for in-scope behaviour on the pilot platform (Linux, x86_64). Everything observable was
recorded from, or compared with, the pinned GNU coreutils 9.4 in the reference container:

- 20 golden text cases and 15 errors cases (`--record-from-gnu`): every flag of spec card §2
  alone, the long forms, the obsolescent aliases `--sysname`/`--release`, unambiguous
  abbreviations (`--operating`, `--hardware`, `--re`, `--a`), `-a` with and without `-p`,
  the fixed print order (`-mrs` → s, r, m), repeated flags, `--` ending option parsing, and
  the message text + exit code of every rejected argument (`-x`, `-h`, `-V`, `-A`,
  `--definitely-invalid`, `--i`, the ambiguous `--k`/`--h`, `--kernel-name=x`,
  `extra operand ‘x’`);
- a 35-row GNU differential matrix, all flags and combinations (`-a -p`, `-a -i`, `-n -a`,
  `-snrvmpio`) plus the usage paths: **35/35 identical** (stdout, normalized stderr, exit
  code). `operand: false` with one input, because `uname` reads no input and every operand is
  the same `extra operand` error, which is one row rather than eight corpus runs;
- 9 pipeline cases (a stage that reads no port in the middle of a chain, an unread upstream
  edge, early close, pipefail with and without, cancellation, panic isolation), each also run
  through the row path by G7;
- the generated edge suite (46 cases, all pass, including the `edge-huge` rows) and 600 s of
  fuzzing on two targets;
- 12 of the 14 upstream uutils tests ported, the 2 excluded ones listed in UPSTREAM.md.

Two GNU behaviours are worth stating explicitly because they are easy to get wrong, and both
are pinned by name:

- **`-p` and `-i` are not `unknown` here.** Upstream uutils prints `unknown` for both (it
  "never determine[s] either one"), and spec card §4 used to document the fields as
  "`unknown` on most Linux" — amended in api-0.12 to "the machine on the pinned GNU;
  unknown on unpatched GNU". The pinned GNU (Ubuntu carries Debian's
  `80_fedora_sysinfo.patch`) sets both elements to `uname().machine`, so
  `cargo xtask gnu-run uname -- -a` prints **eight** fields and `-p`/`-i` print `x86_64`:
  the differential matrix and the `uname-a`/`uname-p`/`uname-i` golden cases pin that.
  GNU's *unpatched* `-a` rule — omit `-p`/`-i` when they are `unknown`, print them when
  named — is implemented too and unit-tested at the value layer
  (`upstream::uname::tests::a_omits_an_unknown_processor_and_hardware_platform`), because
  spec card §7 pitfall 2 asks for it. It needs no test fake: it is `Output::new` on
  `Values`.
- **`-o` is a build-time constant, like GNU's.** `HOST_OPERATING_SYSTEM` is fixed by
  coreutils' configure (`"GNU/" + sysname` for a glibc build). We answer `GNU/Linux` from
  `platform::operating_system()` for a `target_env = "gnu"` build and `Linux` otherwise. A
  musl-built `gvnix` on Linux would therefore print `Linux`, which is what a musl-built GNU
  prints; this is untested here because the pilot links glibc.

One difference exists only on a platform the pilot does not run:

- On an **i686** Linux host whose `/proc/cpuinfo` says `AuthenticAMD`, the Debian patch makes
  GNU's `-p` answer `athlon`; we answer the machine string (`i686`). Reading `/proc/cpuinfo`
  would mean opening a file, and the applet's action has no resources (spec card §5) and the
  pilot is x86_64, where the branch is unreachable. `-i`'s rewrite of `i?86` → `i386` **is**
  implemented, and unit-tested.

## Deliberate deviations (approved by Claude)

- `uname --help` and `uname --version` print gvnix's text (`args::help_text()` renders
  `command()`, which carries GNU's usage line and GNU's wording for every option row;
  `version_text()` is a `uname (gvnix 0.1.0)` banner, as in the `echo`/`sleep`/`dirname`
  applets), not GNU's bytes. G11 asks for the in-scope options to be listed, not for GNU's
  wording, and the two calls whose bytes would be that text are kept out of the G5 matrix.
  Their **recognition** is GNU's: long options only (`-h`/`-V` are `invalid option`),
  unambiguous abbreviations (`--he`, `--ver`, `--v`) work, `--h` is ambiguous with GNU's
  list, `--help=x` is `option '--help' doesn't allow an argument`, and `--help`/`--version`
  end option processing (api-0.4), so `uname x --help` exits 0. All of that is pinned in the
  errors suite and the unit tests.
- `--help`/`--version` are described as text output (`Schema::text()`, `OutputKind::Bytes`)
  rather than rows, because GNU prints its own text and exits — accepted in review, and the
  same shape `cat` uses.
- `-A/--all-labeled` (uutils-only, not in GNU 9.4) is **not declared** in `command()`, so
  `uname -A` is GNU's `invalid option -- 'A'` (golden `uname-err-all-labeled`). Declaring it
  and answering `UsageError::unsupported` could not match GNU there. The two upstream tests
  that exercise it are excluded with that reason.

## Resolved by api-0.12 (this branch's CONTRACT_REQUEST.md, made by Claude)

Both requests were accepted and are implemented in the core, so `CONTRACT_REQUEST.md` is
deleted and the applet-side workarounds are gone:

1. **`RunCtx::uname()`** (`Sys::uname`, `UtsName` in the prelude) plus the **core's**
   `GVNIX_TEST_UNAME` test hook — `"<sysname> <nodename> <release> <version…> <machine>"`,
   five words, only the version may contain blanks. The applet no longer declares the
   syscall itself (no FFI anywhere in `src/`), has no `parse_fake`, and the golden cases now
   pass the five-word form; `-p`, `-i` and `-o` are derived from those values by this
   applet's platform policy, exactly as on a real system, so no recorded expectation changed.
   `testing::run_env` (also new in api-0.12) lets the unit tests drive the real `run()`,
   `describe()` and formatter with that hook set.
2. **The reference container runs with `--hostname gvnix-ref`**, so the GNU and gvnix sides of
   `xtask gnu-diff` agree on `uname -n`. The four rows that had been left out of
   `tests/gnu-diff.yaml` (`-n`, `--nodename`, `-a`, `--all`) are back, plus `-an -p`,
   `-a -i`, `-snrvmpio` and `-n -a`: 35/35 identical.

## M5: projection pushdown (spec card §4.3)

**Three masks, and which decides what** — the shape is `wc`'s (see its NOTES, "three
masks"), and the invariant is the same: only the published mask reaches the rows.

| The mask | Where it comes from | What it decides |
|---|---|---|
| the flags' | `args::UnameOptions::wants` (§4.1) | `text::UnameText`'s print mask: the bytes of every `uname` call, and nothing else |
| the published mask | `plan::present_fields(a, req)` = the flags' fields ∪ `req.fields` (names outside this schema are dropped: the core reports them) | the schema of the rows, and what `RowBuilder::set` accepts |
| the mask `run()` fills | `schema::present_of(io.out().schema())` — read back from the core, so it *is* the published one | which fields the row carries |

`Need::All` (no query) and `Need::AllPlus` (a `WHERE`/`ORDER BY`/`LIMIT`, which keeps the
producer's schema) both contain the flags' fields, so the only way the published mask is
wider than the flags is a query — and the only way text and rows differ is that wider mask.
`Output::new` therefore takes the field list, not the options: the `-a` rule that drops an
`unknown` `-p`/`-i` still keys on `opts.all`, so a pushed-down `processor` on such a system
is `Null` in the row and absent from the text, exactly as with its flag. A `SELECT` or
`--select` writes its own schema, which the core renders tab-separated: `uname --select
nodename,machine` prints the two values and never touches `UnameText`. Filter pushdown stays
`None`: there is no work before the row to skip (`ctx.uname()` is one syscall, and it is the
source of all eight fields).

## G10 (waived) — one timing, for information

`cargo xtask bench uname` (hyperfine, 10 runs, inside the reference container, release
build; G10 is waived by spec card §10 — the rows exist because the gate has no waived
state):

| Case | gvnix wall | GNU wall | ratio | gvnix RSS | GNU RSS |
|---|---|---|---|---|---|
| `uname` | 0.59 ms | 0.50 ms | ×1.19 | 3072 KiB | 1792 KiB |
| `uname -a` | 0.60 ms | 0.50 ms | ×1.20 | 3072 KiB | 1536 KiB |
| `uname -mrs` | 0.59 ms | 0.50 ms | ×1.18 | 3072 KiB | 1536 KiB |

Everything here is process start-up: `uname` does one syscall and writes one line, and there
is no data whose size it could scale with. The 1 GiB of the G7.3 pipeline case does not
reach the applet (it reads no port) and RSS stays flat (`uname-bounded-mem`, limit 64 MiB).

## Open questions for review

None outstanding. The four this branch had were answered in review and are recorded above
(nodename in G5 → fixed by api-0.12; spec card §4's `-p`/`-i` docs → amended by Claude;
`-A` → left undeclared as proposed; `describe` for `--help`/`--version` as `Bytes` →
accepted).

Two from the 0.1.1 round, both about the contract rather than this applet (PR.md states them
in full): whether a `projection_pushdown` stage publishes exactly `req.fields` or that plus
what its arguments show — this card says "plus" (`docs/applets/uname.md:72`), `ls` says
exactly (`applets/ls/src/plan.rs:96-107`), and nothing in the core checks either — and
whether `gvnix help <name> --schema <args>` should describe with the query's requirements
instead of `Requirements::default()` (`crates/gvnix-cli/src/query.rs:196-201`), which is the
one place pushdown stays invisible from the CLI.
