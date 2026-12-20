# `stty` — Applet Spec Card

> Source of truth for scope. Read together with [08-qwen-applet-playbook.md](../08-qwen-applet-playbook.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Qwen |
| Milestone | M5.8 |
| Kind | Effect |
| Input | None |
| Output | text rows |
| Compatible with (`gnu_ref`) | GNU coreutils 9.4 |
| Upstream (`upstream`) | fresh |
| Platforms | Linux |
| `bounded_memory` | true |
| Input ports (`AppletMeta.inputs`) | none |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Show and change a terminal's settings: the kernel's line settings for it (echo, line editing, what Ctrl-C does, what Enter sends) and its window size. The command that gets a user going again when a program that crashed left the terminal in raw mode (`stty sane`, typed blind and ended with Ctrl-J), and that scripts use to read a password without echo (`old=$(stty -g); stty -echo; read p; stty "$old"`).

**Scope for 0.1 (owner 2026-12-08): "need not be fully compatible with all bells and whistles of venerable GNU stty, but keep something [so] users can keep going".** What is in §2 matches GNU 9.4 exactly; what is in §3 is refused with a clear message, never accepted silently.

- **The core does the terminal** (api-0.136, `gvnix_applet_api::term`, read its module doc): `ctx.terminal(TermTarget::Stdin { stage_reads_terminal })` (pass `ParseCtx::stdin_tty`, carried from `parse()` into the args, as `applets/tty`) or `ctx.terminal(TermTarget::Device(path))` for `-F`; then `get()`, `set(&settings, drain)`, `size()`, `set_size(rows, cols)`. Never `libc`, never `std::os`.
- **Names come from the core:** `term_flag(name) -> Option<(TermField, bits, mask)>` (every GNU mode name and alias: `echo`, `icrnl`, `cs8`, `hup`, …) and `term_char(name) -> Option<usize>` (`intr`, `erase`, …, `min`, `time`). GNU's per-mode attributes (which are reversible with `-`, which `sane` sets or clears, which are omitted from the display) and the display order are GNU's `mode_info` and `control_info` tables (stty.c lines 205-430): copy those attributes into the applet as data, the bits come from the core. A name the core does not know on this platform is not a mode (GNU's `#ifdef`s).
- **Arguments are GNU's own two-pass scan,** not getopt: `-echo` is a setting, not an option. Parse `ctx.args` yourself (template: `applets/expr`, which takes its operands raw from `ParseCtx::args`). GNU 9.4 `stty.c` `main` (lines 1280-1420) is the reference: `-a`/`--all`, `-g`/`--save`, `-F DEVICE`/`--file=DEVICE` anywhere, `--help`, `--version`; everything else is a setting.
- **Reference source:** GNU coreutils 9.4 `src/stty.c`, in the unpacked GNU 9.4 tree. Code translated from it is GPL-3.0-or-later like gvnix; credit it per 08 §2.
- **Testing on a terminal:** golden cases with `pty: true` (06: a fresh pseudo-terminal as stdin, and a last line `[pty] SETTINGS ROWS COLS` showing what the command left), and the GNU comparison `applets/stty/tests/procdiff.yaml` with `pty: true` per case (start from the core's draft `tests/procdiff/stty.yaml`). Unit tests use `gvnix_applet_api::testing::Pty` with `-F`.
- **Never touch a real terminal.** Every runner case and every in-process run is fenced (`GVNIX_TEST_TERM_ONLY`, api-0.136). When you try things by hand, only ever on a terminal you made: `script -qec 'gvnix stty …' /dev/null`, never `-F /dev/pts/N` or `/dev/tty*` of anything you did not create; someone may be typing there.

## 1.1 Upstream reuse (08 §1.1)

- **Source:** none vendored (uutils' `stty` is not in `vendor/`): write it from GNU 9.4's `stty.c`, which defines the behaviour. `UPSTREAM.md` says so.
- **Tests:** no upstream test file; `UPSTREAM.md` says so. GNU's own `tests/stty/*.sh` need a terminal and root-free `/dev/tty`; port what applies as `pty: true` goldens or procdiff cases, and list the rest with the reason.

## 2. Flags — in scope

Implement **all** of these exactly as GNU does, unless the row says otherwise.

| Flag / operand | Meaning / notes |
|---|---|
| `-a, --all` | every setting, GNU's `display_all` layout (wrapped at the terminal's width, §7.9) |
| `-g, --save` | the settings as one line `stty` itself reads back (`iflag:oflag:cflag:lflag:cc0:…:cc31`, lower-case hex) |
| `-F, --file=DEVICE` | work on DEVICE instead of stdin (opened by the core) |
| `--help`, `--version` | `--help`: GNU's text; `--version`: the core's text, `gvnix_applet_api::version_text(&META)` (08 §2, api-0.137: the reference's version; yours is `--gvnix-version`); never write one |
| no setting | GNU's `display_changed`: the speed and `line`, then the control characters and the modes that differ from GNU's defaults |
| `[-]MODE` | every single mode the core names (§1), `-` to clear one marked reversible in GNU's table: control `parenb parodd cmspar cs5-cs8 hupcl/hup cstopb cread clocal crtscts`; input `ignbrk brkint ignpar parmrk inpck istrip inlcr igncr icrnl ixon ixoff/tandem iuclc ixany imaxbel iutf8`; output `opost olcuc ocrnl onlcr onocr onlret ofill ofdel nl0 nl1 cr0-cr3 tab0-tab3 bs0 bs1 vt0 vt1 ff0 ff1`; local `isig icanon iexten echo echoe/crterase echok echonl noflsh xcase tostop echoprt/prterase echoctl/ctlecho echoke/crtkill flusho extproc` |
| `CHAR VALUE` | the control characters `intr quit erase kill eof eol eol2 swtch start stop susp rprnt werase lnext discard` (and the old name `flush`); VALUE as GNU: `^X`, `^?`, `^-` or `undef` (disabled), one literal character, or an integer (decimal, `0x` hex, `0` octal, at most 255) |
| `min N`, `time N` | `VMIN`, `VTIME` (0-255) |
| `sane` | GNU's `sane_mode`: every mode GNU marks "set in sane mode" set, every one marked "unset" cleared, the control characters to GNU's defaults (not `min`/`time`) |
| `raw`, `-raw`, `cooked`, `-cooked` | GNU's combinations (`set_mode`, stty.c), exactly: `-raw` and `cooked` are the same |
| `cbreak`, `-cbreak` | `-icanon` / `icanon` |
| `nl`, `-nl` | GNU's combinations |
| `ek` | `erase` and `kill` to GNU's defaults |
| `rows N`, `cols N`, `columns N` | the window size (the other dimension kept) |
| `size` | prints `ROWS COLUMNS` |
| `speed` | prints the speed (`38400`), never changes it |
| `line N` | the line discipline |
| `[-]drain` | wait (default) or not for pending output before applying the settings; GNU counts it as an option, so `stty -drain` alone shows the settings as `stty` does |

## 3. Flags — out of scope (0.1)

Refused, never accepted silently: `stty: ‘ARG’: setting the line speed is not supported in gvnix 0.1` (or `‘ARG’: … is not supported in gvnix 0.1` with the setting's name), exit 1, nothing changed (check the whole command line before setting anything, as GNU does with its invalid arguments). Each is a golden case in `errors.yaml` (`skip_gnu`) and a line in NOTES.md.

| Not in 0.1 | Why |
|---|---|
| setting a speed: `N` (`9600`), `ispeed N`, `ospeed N` | serial lines; owner: not needed to keep going |
| `evenp`, `parity`, `oddp` (and `-…`), `pass8`, `litout` (and `-…`) | parity and 8-bit combinations of serial lines |
| `tabs`, `-tabs`, `decctlq`, `-decctlq`, `lcase`, `LCASE` (and `-…`), `crt`, `dec` | old terminal combinations |

## 4. Schema

Text schema `gvnix.text@1` → `{ line: Str|Bytes, lineno: U64 }` via `Schema::text()`. No custom fields.

### 4.1 Field activation (`present` mask)

| When | Fields present |
|---|---|
| always | line |

### 4.2 Plan lowering

`opaque`.

### 4.3 Pushdown support

None.

## 5. Actions

`manifest()` must list every distinct action below; `actions()` must implement exactly this mapping. Each row needs a G3 unit test and a G8 golden case.

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| always | `stty.read` | Read | `Path(DEVICE)` with `-F`, else none |
| any setting given | `stty.set` | Write | `Path(DEVICE)` with `-F`, else none (the core checks stdin's terminal by its name when it sets) |

The core checks opening `-F DEVICE` as a Read and every change as a Write of the terminal's path (api-0.136); a G8 case shows a policy refusing it.

## 6. Platform notes

Linux only in 0.1: elsewhere the core's terminal calls are `Unsupported`; the applet reports `stty: 'standard input': <the error>` (exit 1) and NOTES.md says so.

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (GNU behaviours to match; measured with GNU coreutils 9.4 on a fresh pseudo-terminal, 2026-12-08)

1. **Not a terminal:** `stty: 'standard input': Inappropriate ioctl for device`, exit 1 (stdout empty), for every form, `-g` and `-a` included. In a gvnix pipeline the stage that reads a pipe is not on a terminal (`echo | stty` → that error).
2. **`-F DEVICE`** that cannot be opened or is not a terminal: `stty: DEVICE: <strerror>` (`-F /dev/null` → `Inappropriate ioctl for device`), exit 1. A second `-F`: `stty: only one device may be specified`, exit 1.
3. **A word that is no setting:** `stty: invalid argument ‘WORD’` + `Try 'stty --help' for more information.`, exit 1; an unknown long option is the same message (`‘--foo’`).
4. **A setting without its value** (`erase`, `rows`, `min`): `stty: missing argument to ‘erase’` + the Try line, exit 1.
5. **Integers:** `stty: invalid integer argument: ‘x’` (no Try line), exit 1; `min 300`: `stty: invalid integer argument: ‘300’: Numerical result out of range`.
6. **`-a` with `-g`:** `stty: the options for verbose and stty-readable output styles are` / `mutually exclusive` (two lines, as GNU wraps it), exit 1. **An output style with settings** (`-g echo`): `stty: when specifying an output style, modes may not be set`, exit 1.
7. **All or nothing, then verify:** every argument is checked before anything is set; settings are applied in order to one copy and set once; then the settings are read again, and if the terminal did not take them all: `stty: 'standard input': unable to perform all requested operations`, exit 1 (GNU's `eq_mode` comparison).
8. **No setting** on a fresh pseudo-terminal prints `speed 38400 baud; line = 0;` / `-brkint -imaxbel` (GNU's defaults differ from the kernel's in those two); after `raw`: `min = 1; time = 0;`, `-brkint -icrnl -imaxbel`, `-opost`, `-isig -icanon`.
9. **`-a`** wraps at the terminal's own width (GNU's `screen_columns`: the window size of the terminal worked on, then `COLUMNS`, then 80); its first line is `speed 38400 baud; rows 24; columns 80; line = 0;`.
10. **`-g`** on a fresh pseudo-terminal: `500:5:bf:8a3b:3:1c:7f:15:4:0:1:0:11:13:1a:0:12:f:17:16:0:0:0:0:0:0:0:0:0:0:0:0:0:0:0:0`; that exact form as the only argument restores it (`stty "$(stty -g)"`); any other colon form (`1:2:3`) is an invalid argument.
11. **`-raw` and `cooked`** set `brkint ignpar istrip icrnl ixon opost isig icanon` (and the `eof`/`eol` rule of GNU's `set_mode`): after `stty raw; stty -raw`, `istrip` is on, as GNU.
12. **`intr ^-`** and **`intr undef`** disable it (`intr = <undef>;`); `erase ^H` is shown `erase = ^H;`; a character above 127 is shown `M-…` (GNU's `visible`).
13. **`size`** prints `24 80`; **`speed`** prints `38400`; **`rows 50 cols 100`** changes both, and prints nothing.

When in doubt: `cargo xtask procdiff stty` (the matrix runs GNU and gvnix each on a fresh terminal). GNU's output wins.

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id). Record the expected output from GNU (`--record-from-gnu`) for the cases without a terminal; the `pty: true` cases are `skip_gnu`, their expected output (including the `[pty]` line) taken from GNU on a fresh terminal (`cargo xtask procdiff stty` with `PROCDIFF_SHOW=1` prints it).

| Case id | What it covers | Suite |
|---|---|---|
| `stty-not-a-tty` | pitfall 1 (no pty; recorded from GNU) | text |
| `stty-show-changed` | pitfall 8, no setting (`pty`) | text |
| `stty-show-all` | pitfall 9 (`pty`) | text |
| `stty-save` | pitfall 10 (`pty`) | text |
| `stty-restore` | pitfall 10: `stty <raw's -g line>` leaves raw's settings (`pty`) | text |
| `stty-raw` | `raw` (`pty`) | text |
| `stty-raw-then-sane` | `raw -echo sane` ends sane (`pty`) | text |
| `stty-cooked` | pitfall 11 (`pty`) | text |
| `stty-echo-off` | `-echo`, the password case (`pty`) | text |
| `stty-erase-ctrl-h` | pitfall 12 (`pty`) | text |
| `stty-intr-undef` | pitfall 12, both spellings (`pty`) | text |
| `stty-min-time` | `min 5 time 2` (`pty`) | text |
| `stty-size` | pitfall 13 (`pty`) | text |
| `stty-set-size` | pitfall 13 (`pty`) | text |
| `stty-speed` | pitfall 13 (`pty`) | text |
| `stty-bad-setting` | pitfall 3 (`pty`) | errors |
| `stty-missing-arg` | pitfall 4 (`pty`) | errors |
| `stty-bad-integer` | pitfall 5, both messages (`pty`) | errors |
| `stty-all-and-save` | pitfall 6, both messages (`pty`) | errors |
| `stty-device-missing` | pitfall 2 (`-F /no/such/device`) | errors |
| `stty-device-not-terminal` | pitfall 2 (`-F /dev/null`) | errors |
| `stty-speed-not-supported` | §3: `9600` refused, nothing changed (`pty`, `skip_gnu`) | errors |
| `stty-parity-not-supported` | §3: `evenp` refused (`pty`, `skip_gnu`) | errors |
| `stty-policy-refuses-set` | §5: `GVNIX_TEST_POLICY: deny` refuses `-echo` (exit 126, as `chmod-auth-denied`); the `[pty]` line shows nothing changed (`pty`, `skip_gnu`) | errors |
| `stty-pipe-not-a-tty` | pitfall 1 in a gvnix pipeline | pipeline |

The scaffold also generates the standard cases (errors, structured, pipeline, edge); fill them in, don't delete them.

## 9. GNU differential matrix (G5)

`cargo xtask procdiff stty` must report `0 different`. `applets/stty/tests/procdiff.yaml`, every case `pty: true`:
- no setting, `-a`, `-g`, `size`, `speed`;
- **every** mode of §2 set and cleared, each one alone and then shown with no setting (one case per mode and sign);
- every control character with `^X`, `^?`, `undef`, a literal character and an integer;
- `sane`, `raw`, `-raw`, `cooked`, `-cooked`, `cbreak`, `-cbreak`, `nl`, `-nl`, `ek`, `min`/`time`, `rows`/`cols`/`columns`, `line`, `drain`/`-drain`;
- restoring a `-g` line taken after `raw`;
- every error of §7 that does not need a missing device.

Not in it: §3's refusals (GNU accepts them). Also `cargo xtask gnu-diff stty` on the golden set.

## 10. Benchmarks (G10)

Default thresholds: wall time ≤ 1.5× GNU (gvnix's measured start-up deducted, 05 §G10), peak RSS ≤ 2× GNU + 8 MiB.

- `stty -g`: start-up bound. There is no terminal in the bench, so both sides answer pitfall 1 with exit 1, and hyperfine stops on a non-zero status: write it as `applets/tty`'s row does, a one-stage pipeline `stty -g || true` on both sides (`gvnix_stages`/`gnu_stages`).

## 11. Allowed extra dependencies

None beyond `gvnix-applet-api` and its re-exports.

## 12. Gate checklist

Copy this into the PR. Every box must be checked (or marked n/a/waived exactly as stated here).

| Gate | Applies | Status |
|---|---|---|
| G0 Spec ready | required | [ ] |
| G1 Build (Linux + check Win/macOS) | required | [ ] |
| G2 Lint & conventions | required | [ ] |
| G3 Unit tests + ≥85% coverage | required | [ ] |
| G4 Golden text | required | [ ] |
| G5 GNU & uutils compatibility (procdiff 0 different; upstream: none) | required | [ ] |
| G6 Structured / SQL / routing | required | [ ] |
| G7 Pipeline & threading | required | [ ] |
| G8 Errors, exit codes, actions, auth | required | [ ] |
| G9 Robustness & fuzz (600 s) | required | [ ] |
| G10 Performance & memory | required | [ ] |
| G11 Docs | required | [ ] |
| G12 Review (Claude) | required | [ ] |
