use gvnix_applet_api::prelude::*;
use gvnix_applet_api::term::{TermField, TermSettings, TermTarget};

use crate::args::{self, Display, Output, Spec, SttyArgs};
use crate::settings::{
    self, MODE_INFO, ModeType, OMIT, REV, SANE_SET, SANE_UNSET, baud_value, format_recoverable,
    integer_arg, recover_mode, set_control_char, set_mode,
};

/// GNU's `run` (stty.c:1289–end): `--help`/`--version` print and exit 0; the display gate
/// prints and exits 0; the applying pass changes the terminal and verifies. Errors are
/// `RunError`s, which the core prints as `stty: <message>` with `FAILURE_EXIT` (1).
pub fn run(a: &SttyArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    if let Some(d) = a.display {
        let text = match d {
            Display::Help => args::help_text().to_string(),
            Display::Version => args::version_text(),
        };
        let _ = io.out().bytes(text.as_bytes());
        return Ok(io.status());
    }

    // `quotef` (stty.c:1704): the device in messages, GNU's shell-escape quoting — the
    // core's port of gnulib's `quotearg` (api-0.71): bare when the name is safe,
    // `'…'` when it holds anything else (measured: `/dev/null` bare, `standard input`
    // quoted — the space). Not the locale's quotes: those are `quote()`'s, for settings.
    let dev = match &a.device {
        Some(p) => quote_name(p.as_os_str(), QuoteStyle::ShellEscape),
        None => quote_name(
            std::ffi::OsStr::new("standard input"),
            QuoteStyle::ShellEscape,
        ),
    };

    // G12 round 2 + round 3: GNU's checking pass prints the `line`-above-255 warnings
    // (stty.c:1251, no `checking` guard) in argument order *before* the device is opened,
    // so they print even when the device then fails — `stty line 256 </dev/null`: the
    // warning, then the ENOTTY line, exit 1 (measured). The applying pass warns once more
    // per `line` word. On a parse error the pass's warnings go out with the error via
    // `UsageError::earlier` (api-0.81), in parse.
    for w in &a.checking_warnings {
        let _ = io.err().line(format!("stty: {w}").as_bytes());
    }

    let term = ctx
        .terminal(match &a.device {
            Some(p) => TermTarget::Device(Path::new(p)),
            None => TermTarget::Stdin {
                stage_reads_terminal: a.stdin_tty,
            },
        })
        .map_err(|e| term_err(e, &dev))?;
    let mut mode = term.get().map_err(|e| term_err(e, &dev))?;

    if a.show() {
        let body = match a.output {
            Output::All => {
                let mut d = Disp::new(a.wrap_cols);
                display_all(&mut d, &mode, &term, &dev)?;
                d.take()
            }
            // GNU's `display_recoverable` ends with `putchar ('\n')` (stty.c:2105).
            Output::Recoverable => {
                let mut s = format_recoverable(&mode).into_bytes();
                s.push(b'\n');
                s
            }
            Output::Changed => {
                let mut d = Disp::new(a.wrap_cols);
                display_changed(&mut d, &mode);
                d.take()
            }
        };
        let _ = io.out().bytes(&body);
        return Ok(io.status());
    }

    apply(&a.operands, &term, &mut mode, io, &dev)?;
    Ok(io.status())
}

/// An I/O error on the terminal: `stty: 'X': <strerror>`. Only a refusal by the policy
/// (no raw errno — the core's refusals and the test fence carry none) is `Denied`
/// (exit 126), like every other refusal the core's `AuthFs` makes; the OS's has an
/// errno, and GNU answers it `stty: DEVICE: <strerror>`, exit 1 (`-F /dev/tty1` for a
/// normal user: `stty: locked: Permission denied`).
fn term_err(e: std::io::Error, dev: &str) -> RunError {
    if e.kind() == std::io::ErrorKind::PermissionDenied && e.raw_os_error().is_none() {
        return RunError::Denied(e.to_string());
    }
    RunError::Other(format!("{dev}: {}", error_text(&e)))
}

// ---------------------------------------------------------------------------
// GNU's applying pass (`apply_settings`, stty.c:1098), minus the checking it
// already did in parse: the effects on the terminal.
// ---------------------------------------------------------------------------

fn apply(
    operands: &[OsString],
    term: &gvnix_applet_api::term::Terminal<'_>,
    mode: &mut TermSettings,
    io: &mut StageIo,
    dev: &str,
) -> Result<(), RunError> {
    // GNU's tcsetattr_options: `drain` waits for transmission (`TCSADRAIN`), `-drain`
    // applies at once (`TCSANOW`).
    let mut drain = true;
    // GNU's `require_set_attr`: a setting was given, so tcsetattr runs at the end.
    let mut require = false;
    let mut k = 0;
    while k < operands.len() {
        let w = operands[k].as_encoded_bytes();
        let next = operands.get(k + 1).map(|o| o.as_encoded_bytes());
        match args::analyze(w, next, false).map_err(run_err)? {
            Spec::Drain(reversed) => drain = !reversed,
            Spec::Mode(info, reversed) => {
                set_mode(mode, info, reversed);
                require = true;
            }
            Spec::Control(info, val) => {
                set_control_char(mode, info, &val)
                    .map_err(|e| RunError::Other(int_error(&val, &e)))?;
                require = true;
                k += 1; // the value word is consumed with its name
            }
            Spec::Rows => {
                let v = value_word(next, i32::MAX as u64)?;
                k += 1;
                let (_, cols) = win_size(term, dev, false)?;
                term.set_size(trunc16(v), cols)
                    .map_err(|e| term_err(e, dev))?;
            }
            Spec::Cols => {
                let v = value_word(next, i32::MAX as u64)?;
                k += 1;
                let (rows, _) = win_size(term, dev, false)?;
                term.set_size(rows, trunc16(v))
                    .map_err(|e| term_err(e, dev))?;
            }
            Spec::Size => {
                // display_window_size, non-verbose (stty.c:2029): "rows cols".
                let (rows, cols) = win_size(term, dev, false)?;
                let _ = io.out().line(format!("{rows} {cols}").as_bytes());
            }
            Spec::Line => {
                let v = value_word(next, u64::MAX)?;
                k += 1;
                // stty.c:1240: c_line is a uchar. GNU warns `invalid line discipline ‘V’`
                // (stty.c:1251) — `line` has no `checking` guard, so the checking pass
                // warned too (args.rs: `checking_warnings`, printed in `run` before the
                // device is opened, even when it then fails) — and keeps the wrap: the
                // truncated value is what gets set, exit 0. This is the applying pass's
                // copy: one line here.
                let line = v as u8;
                if u64::from(line) != v {
                    let warn = format!(
                        "stty: invalid line discipline {}",
                        args::quote(next.unwrap_or(b""))
                    );
                    let _ = io.err().line(warn.as_bytes());
                }
                mode.line = line;
                require = true;
            }
            Spec::Speed => {
                // display_speed, non-verbose (stty.c:2050): the baud on a line of its own.
                let (i, o) = mode.speeds();
                let (i, o) = (i.unwrap_or(0), o.unwrap_or(0));
                let text = if i == 0 || i == o {
                    format!("{}", baud_value(o))
                } else {
                    format!("{} {}", baud_value(i), baud_value(o))
                };
                let _ = io.out().line(text.as_bytes());
            }
            Spec::Recoverable => {
                recover_mode(w, mode);
                require = true;
            } // ispeed/ospeed and bare bauds are refused in parse (card §3); analyze never
              // returns them here.
        }
        k += 1;
    }

    if require {
        term.set(mode, drain).map_err(|e| term_err(e, dev))?;
        // stty.c:1338: the kernel may take only part of a request — read back and compare.
        let now = term.get().map_err(|e| term_err(e, dev))?;
        if !eq_mode(mode, &now) {
            return Err(RunError::Other(format!(
                "{dev}: unable to perform all requested operations"
            )));
        }
    }
    Ok(())
}

/// The value word of a `rows`/`cols`/`line` setting, consumed with its name. `analyze`
/// refused a missing value before the run, so `None` is unreachable; the error keeps the
/// function total instead of panicking.
fn value_word(next: Option<&[u8]>, max: u64) -> Result<u64, RunError> {
    let val = next.ok_or_else(|| RunError::Other("missing value word".into()))?;
    let v = integer_arg(val, max).map_err(|e| RunError::Other(int_error(val, &e)))?;
    Ok(v)
}

/// C's narrowing of a `long` into `ws_row`/`ws_col` (`unsigned short`).
fn trunc16(v: u64) -> u16 {
    (v & 0xffff) as u16
}

/// GNU's `get_win_size` on the target fd (stty.c:1744): `EINVAL` (no size information)
/// yields a zeroed window in the setting paths; the display paths treat it as GNU does
/// (nothing printed for `-a`; an error for `size`). `other` selects the message.
fn win_size(
    term: &gvnix_applet_api::term::Terminal<'_>,
    dev: &str,
    setting_path: bool,
) -> Result<(u16, u16), RunError> {
    match term.size() {
        Ok(s) => Ok(s),
        Err(e) if e.raw_os_error() == Some(libc_einval()) && setting_path => Ok((0, 0)),
        Err(e) => Err(term_err(e, dev)),
    }
}

/// Linux's `EINVAL` (22).
fn libc_einval() -> i32 {
    22
}

/// `stty: invalid integer argument: ‘X’[: errno]` as a `RunError` (no `Try` line: the
/// core prints `RunError`s bare).
fn int_error(raw: &[u8], e: &settings::IntArgError) -> String {
    let what = args::quote(raw);
    match e.errno {
        Some(errno) => format!("invalid integer argument: {what}: {errno}"),
        None => format!("invalid integer argument: {what}"),
    }
}

/// A `UsageError` from `analyze` in the applying pass: `apply` only runs after the
/// checking pass accepted every word, so this is a core-internal mismatch; report the
/// same message GNU would.
fn run_err(e: UsageError) -> RunError {
    RunError::Other(e.message)
}

/// GNU's `eq_mode` (stty.c:1149): flags, line discipline, control characters and both
/// speeds.
fn eq_mode(a: &TermSettings, b: &TermSettings) -> bool {
    a.iflag == b.iflag
        && a.oflag == b.oflag
        && a.cflag == b.cflag
        && a.lflag == b.lflag
        && a.line == b.line
        && a.cc == b.cc
        && a.speeds() == b.speeds()
}

// ---------------------------------------------------------------------------
// GNU's display routines: `wrapf` (stty.c:2085), `display_changed` (:1929),
// `display_all` (:1980).
// ---------------------------------------------------------------------------

/// GNU's `wrapf`: wraps at `max_col` (screen_columns), the space-before rule of
/// stty.c:2085 and the `current_col` bookkeeping every display routine keeps.
struct Disp {
    max_col: usize,
    col: usize,
    out: Vec<u8>,
}

impl Disp {
    fn new(max_col: usize) -> Disp {
        Disp {
            max_col,
            col: 0,
            out: Vec::new(),
        }
    }

    fn take(self) -> Vec<u8> {
        self.out
    }

    /// `wrapf (fmt, ...)`: a newline when the message would overrun `max_col`, else a
    /// space, then the message. GNU counts bytes (`vasprintf`'s `buflen`) and breaks
    /// when `max_col - current_col <= buflen` (stty.c:2085): a message that fits the
    /// remaining columns exactly goes to the next line.
    fn wrapf(&mut self, s: &str) {
        if self.col > 0 {
            if self.max_col.saturating_sub(self.col) <= s.len() {
                self.out.push(b'\n');
                self.col = 0;
            } else {
                self.out.push(b' ');
                self.col += 1;
            }
        }
        self.out.extend_from_slice(s.as_bytes());
        self.col += s.len();
    }

    /// `putchar ('\n'); current_col = 0;`
    fn nl(&mut self) {
        self.out.push(b'\n');
        self.col = 0;
    }
}

/// The bit of a mode name through the core (the card's `term_flag`). The name is one of
/// ours and the core knows it (`tables_are_gnu_order`); the caller skips `None`.
fn term_bit(name: &str) -> Option<u64> {
    gvnix_applet_api::term::term_flag(name).map(|(_, bits, _)| bits)
}

fn term_flag(name: &str) -> Option<(TermField, u64, u64)> {
    gvnix_applet_api::term::term_flag(name)
}

/// `display_changed` (stty.c:1929): speeds, `line`, the control characters that differ
/// from `stty sane`, `min`/`time` when not canonical, then the mode deviations.
fn display_changed(d: &mut Disp, mode: &TermSettings) {
    display_speed(d, mode, true);
    d.wrapf(&format!("line = {};", mode.line));
    d.nl();

    let mut empty_line = true;
    for c in settings::CONTROL_INFO {
        if c.name == "min" {
            break; // VMIN == VEOF is false on Linux, but min/time print below anyway
        }
        let Some(slot) = settings::cc_slot(c.name) else {
            continue; // unreachable: the core knows every CONTROL_INFO name
        };
        if mode.cc[slot] == c.saneval {
            continue; // same as `stty sane`
        }
        if c.name == "flush" {
            continue; // stty.c:1933: the VFLUSHO deprecated alias
        }
        // `swtch`: VSWTCH == VSUSP is false on Linux (VSWTCH is not defined there); GNU
        // prints both when they differ.
        d.wrapf(&format!(
            "{} = {};",
            c.name,
            settings::visible(mode.cc[slot])
        ));
        empty_line = false;
    }

    if let Some(icanon) = term_bit("icanon") {
        if (mode.lflag & icanon) == 0 {
            if let (Some(m), Some(t)) = (settings::cc_slot("min"), settings::cc_slot("time")) {
                // stty.c:1954: the trailing `\n` is part of the message; `current_col` counts it.
                d.wrapf(&format!("min = {}; time = {};\n", mode.cc[m], mode.cc[t]));
            }
        } else if !empty_line {
            d.nl();
        }
    }
    d.col = 0;

    let mut empty_line = true;
    let mut prev_type = ModeType::Control;
    for info in MODE_INFO {
        if info.flags & OMIT != 0 {
            continue;
        }
        if info.mtype != prev_type {
            if !empty_line {
                d.nl();
                empty_line = true;
            }
            prev_type = info.mtype;
        }
        let Some((field, bits, mask)) = term_flag(info.name) else {
            continue; // combinations have no bits (and are OMIT)
        };
        let mask = if mask != 0 { mask } else { bits };
        if (mode.field(field) & mask) == bits {
            if info.flags & SANE_UNSET != 0 {
                d.wrapf(info.name);
                empty_line = false;
            }
        } else if info.flags & (SANE_SET | REV) == (SANE_SET | REV) {
            d.wrapf(&format!("-{}", info.name));
            empty_line = false;
        }
    }
    if !empty_line {
        d.nl();
    }
}

/// `display_speed` (stty.c:2050). `fancy`: `speed N baud;` on the line; else the bare
/// number(s) on a line of their own.
fn display_speed(d: &mut Disp, mode: &TermSettings, fancy: bool) {
    let (i, o) = mode.speeds();
    let (i, o) = (i.unwrap_or(0), o.unwrap_or(0));
    let msg = if i == 0 || i == o {
        if fancy {
            format!("speed {} baud;", baud_value(o))
        } else {
            // GNU's `wrapf ("%lu\n", …)`: the newline is part of the message.
            format!("{}\n", baud_value(o))
        }
    } else if fancy {
        format!(
            "ispeed {} baud; ospeed {} baud;",
            baud_value(i),
            baud_value(o)
        )
    } else {
        format!("{} {}\n", baud_value(i), baud_value(o))
    };
    d.wrapf(&msg);
    if !fancy {
        d.col = 0;
    }
}

/// `display_all` (stty.c:1980): the verbose display — every setting, GNU's words.
fn display_all(
    d: &mut Disp,
    mode: &TermSettings,
    term: &gvnix_applet_api::term::Terminal<'_>,
    dev: &str,
) -> Result<(), RunError> {
    display_speed(d, mode, true);
    // display_window_size (fancy): on `EINVAL` nothing prints (stty.c:2035).
    match term.size() {
        Ok((rows, cols)) => {
            d.wrapf(&format!("rows {rows}; columns {cols};"));
        }
        Err(e) if e.raw_os_error() == Some(libc_einval()) => {}
        Err(e) => return Err(term_err(e, dev)),
    }
    d.wrapf(&format!("line = {};", mode.line));
    d.nl();
    for c in settings::CONTROL_INFO {
        if c.name == "min" {
            break;
        }
        let Some(slot) = settings::cc_slot(c.name) else {
            continue; // unreachable: the core knows every CONTROL_INFO name
        };
        if c.name == "flush" {
            continue; // stty.c:1993: the VFLUSHO deprecated alias
        }
        d.wrapf(&format!(
            "{} = {};",
            c.name,
            settings::visible(mode.cc[slot])
        ));
    }
    // VEOF == VMIN is false on Linux, so min/time always print (stty.c:2003).
    if let (Some(m), Some(t)) = (settings::cc_slot("min"), settings::cc_slot("time")) {
        d.wrapf(&format!("min = {}; time = {};", mode.cc[m], mode.cc[t]));
    }
    if d.col != 0 {
        d.nl();
    }
    d.col = 0;

    let mut prev_type = ModeType::Control;
    for info in MODE_INFO {
        if info.flags & OMIT != 0 {
            continue;
        }
        if info.mtype != prev_type {
            d.nl(); // stty.c:2010: a blank line between groups, always
            prev_type = info.mtype;
        }
        let Some((field, bits, mask)) = term_flag(info.name) else {
            continue;
        };
        let mask = if mask != 0 { mask } else { bits };
        if (mode.field(field) & mask) == bits {
            d.wrapf(info.name);
        } else if settings::mode_reversible(info) {
            d.wrapf(&format!("-{}", info.name));
        }
    }
    d.nl();
    Ok(())
}

#[cfg(test)]
mod tests {
    use gvnix_applet_api::testing::{Pty, run_env};

    use crate::Stty;

    #[test]
    fn wrapf_breaks_when_the_message_fits_exactly() {
        // GNU's wrapf (stty.c:2085) breaks when `max_col - current_col <= buflen`: a
        // message that fits the remaining columns exactly goes to the next line, and
        // a line the display left exactly full takes the next word on its own line.
        let mut d = super::Disp::new(50);
        d.wrapf(&"x".repeat(48));
        d.wrapf("ab"); // 50 - 48 = 2 <= 2: a newline, not a space
        assert_eq!(
            String::from_utf8(d.take()).unwrap(),
            format!("{}\nab", "x".repeat(48))
        );
        // One column of slack: the same message joins the line (50 - 47 = 3 > 2).
        let mut d = super::Disp::new(50);
        d.wrapf(&"x".repeat(47));
        d.wrapf("ab");
        assert_eq!(
            String::from_utf8(d.take()).unwrap(),
            format!("{} ab", "x".repeat(47))
        );
        // One column too few: a newline, as before.
        let mut d = super::Disp::new(50);
        d.wrapf(&"x".repeat(49));
        d.wrapf("ab");
        assert_eq!(
            String::from_utf8(d.take()).unwrap(),
            format!("{}\nab", "x".repeat(49))
        );
        // Column 0: no separator before the first word of a line.
        let mut d = super::Disp::new(50);
        d.wrapf("ab");
        assert_eq!(String::from_utf8(d.take()).unwrap(), "ab");
    }

    fn pty_args(p: &Pty, args: &[&str]) -> gvnix_applet_api::testing::RunOutput {
        let mut full = vec!["-F", p.path()];
        full.extend_from_slice(args);
        run_env::<Stty>(&full, b"", &[p.env()])
    }

    #[test]
    fn line_warning_prints_even_when_the_device_fails() {
        // G12 round 3: GNU's checking pass warns before the device is opened, so the
        // warning prints even when opening then fails (measured: `stty line 256
        // </dev/null` -> warning, ENOTTY line, exit 1).
        // Stdin is a pipe: the warning, then the ENOTTY line.
        let out = run_env::<Stty>(&["line", "256"], b"", &[]);
        assert_eq!(out.code, 1);
        assert_eq!(
            String::from_utf8_lossy(&out.stderr),
            "stty: invalid line discipline ‘256’\n\
             stty: 'standard input': Inappropriate ioctl for device\n"
        );
        // `-F /dev/null` (the fence admits it): the warning, then ENOTTY for the device.
        let out = run_env::<Stty>(
            &["-F", "/dev/null", "line", "256"],
            b"",
            &[("GVNIX_TEST_TERM_ONLY", "/dev/null")],
        );
        assert_eq!(out.code, 1);
        assert_eq!(
            String::from_utf8_lossy(&out.stderr),
            "stty: invalid line discipline ‘256’\n\
             stty: /dev/null: Inappropriate ioctl for device\n"
        );
        // A missing device alike: the warning, then the open error.
        let out = run_env::<Stty>(
            &["-F", "/no/such/device", "line", "256"],
            b"",
            &[("GVNIX_TEST_TERM_ONLY", "/no/such/device")],
        );
        assert_eq!(out.code, 1);
        assert_eq!(
            String::from_utf8_lossy(&out.stderr),
            "stty: invalid line discipline ‘256’\n\
             stty: /no/such/device: No such file or directory\n"
        );
    }

    #[test]
    fn option_between_setting_and_value_is_refused_on_a_pty() {
        // G12 round 3: `stty intr -F PTY ^X` — the option between the setting and its
        // value blanks the value slot: GNU refuses with `missing argument`, the terminal
        // is unchanged (measured). Same for a numeric setting (`rows`).
        let p = Pty::new();
        let before = p.settings();
        let out = run_env::<Stty>(&["intr", "-F", p.path(), "^X"], b"", &[p.env()]);
        assert_eq!(out.code, 1);
        assert_eq!(
            String::from_utf8_lossy(&out.stderr),
            "stty: missing argument to ‘intr’\nTry 'stty --help' for more information.\n"
        );
        assert_eq!(p.settings(), before, "the terminal must be unchanged");
        let out = run_env::<Stty>(&["rows", "-F", p.path(), "5"], b"", &[p.env()]);
        assert_eq!(out.code, 1);
        assert_eq!(
            String::from_utf8_lossy(&out.stderr),
            "stty: missing argument to ‘rows’\nTry 'stty --help' for more information.\n"
        );
        assert_eq!(p.settings(), before, "the terminal must be unchanged");
        // And the same command line without the hole works: `-F PTY intr ^X` sets VINTR.
        let out = run_env::<Stty>(&["-F", p.path(), "intr", "^X"], b"", &[p.env()]);
        assert_eq!(out.code, 0);
        let intr = gvnix_applet_api::term::term_char("intr").unwrap();
        assert_eq!(p.settings().cc[intr], 0x18); // ^X
    }

    #[test]
    fn term_err_separates_policy_from_os() {
        use gvnix_applet_api::RunError;
        // A policy refusal carries no errno: `Denied`, exit 126.
        let e = std::io::Error::new(std::io::ErrorKind::PermissionDenied, "policy");
        assert!(
            matches!(super::term_err(e, "dev"), RunError::Denied(_)),
            "policy refusal must stay Denied"
        );
        // The OS's PermissionDenied has errno 13: GNU's `stty: DEVICE: <strerror>`,
        // exit 1 — `-F locked` (mode 0000) is the common real one.
        let e = std::io::Error::from_raw_os_error(13);
        match super::term_err(e, "locked") {
            RunError::Other(m) => assert_eq!(m, "locked: Permission denied"),
            other => panic!("{other:?}"),
        }
        // And a quoted device, as `run` builds it.
        let e = std::io::Error::from_raw_os_error(2);
        match super::term_err(e, "'/dev/nope'") {
            RunError::Other(m) => assert_eq!(m, "'/dev/nope': No such file or directory"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn changed_display_on_a_pty() {
        let p = Pty::new();
        // GNU's default: no args prints the settings changed from their defaults
        // (stty.c:1312 `output_type = changed`, stty.c:1414 `noargs`).
        let out = pty_args(&p, &[]);
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let text = String::from_utf8_lossy(&out.stdout);
        // speeds, line and the deviations from `stty sane` all print (stty.c:1929).
        assert!(text.contains("speed"), "{text}");
        assert!(text.contains("line = "), "{text}");
        assert!(text.ends_with('\n'), "{text}");
    }

    #[test]
    fn control_chars_on_a_pty() {
        let p = Pty::new();
        // `erase 5`: the character `5` (53), not the value 5.
        let out = pty_args(&p, &["erase", "5"]);
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let erase = gvnix_applet_api::term::term_char("erase").unwrap();
        assert_eq!(p.settings().cc[erase], b'5');
        // `min 3` is an integer.
        let out = pty_args(&p, &["min", "3"]);
        assert_eq!(out.code, 0);
        let min = gvnix_applet_api::term::term_char("min").unwrap();
        assert_eq!(p.settings().cc[min], 3);
        // A value out of range dies in the checking pass, GNU's message, exit 1.
        let out = pty_args(&p, &["erase", "300"]);
        assert_eq!(out.code, 1);
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(err.contains("invalid integer argument"), "{err}");
    }

    #[test]
    fn line_and_drain_on_a_pty() {
        let p = Pty::new();
        let out = pty_args(&p, &["line", "0"]);
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        // `line 300` narrows to a uchar: GNU warns and keeps the wrap (stty.c:1240), and
        // the kernel then refuses the line discipline.
        let out = pty_args(&p, &["line", "300"]);
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(err.contains("invalid line discipline"), "{err}");
        // G12 #4 + round 2: the warning carries the quoted value and prints twice — the
        // checking pass's copy in argument order (args.rs `checking_warnings`, printed by
        // `run` before the device is opened), then the applying pass's copy — and the
        // truncated value is what gets set (exit 0).
        let out = pty_args(&p, &["line", "256"]);
        assert_eq!(
            String::from_utf8_lossy(&out.stderr),
            "stty: invalid line discipline ‘256’\nstty: invalid line discipline ‘256’\n",
            "code {}",
            out.code
        );
        assert_eq!(out.code, 0);
        assert_eq!(p.settings().line, 0);
        // Round 2: the warnings of the whole line come out in the checking pass's order
        // first, then again in the applying pass's (GNU's apply_settings runs twice).
        let out = pty_args(&p, &["line", "256", "line", "300"]);
        assert_eq!(
            String::from_utf8_lossy(&out.stderr),
            "stty: invalid line discipline ‘256’\nstty: invalid line discipline ‘300’\n\
             stty: invalid line discipline ‘256’\nstty: invalid line discipline ‘300’\n",
            "code {}",
            out.code
        );
        // A checking-pass error carries the warnings before it via `earlier` (api-0.81):
        // the warning, then the card §3 refusal at `9600`, exit 1.
        let out = pty_args(&p, &["line", "256", "9600"]);
        assert_eq!(out.code, 1);
        assert_eq!(
            String::from_utf8_lossy(&out.stderr),
            "stty: invalid line discipline ‘256’\n\
             stty: ‘9600’: setting the line speed is not supported in gvnix 0.1\n",
            "code {}",
            out.code
        );
        // `drain`/`-drain` never clear GNU's `noargs` (stty.c:1122): with no other
        // setting they still print the changed display.
        let out = pty_args(&p, &["drain"]);
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(text.contains("speed"), "{text}");
        let out = pty_args(&p, &["-drain"]);
        assert_eq!(out.code, 0);
        assert!(!out.stdout.is_empty());
    }

    #[test]
    fn recoverable_apply_on_a_pty() {
        let p = Pty::new();
        let out = pty_args(&p, &["-g"]);
        assert_eq!(out.code, 0);
        let save = String::from_utf8_lossy(&out.stdout).trim().to_string();
        let before = p.settings();
        // The saved string is a setting: applying it restores the same settings.
        let out = pty_args(&p, &[&save]);
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(p.settings(), before);
        // A malformed recoverable string is an invalid argument.
        let out = pty_args(&p, &["nonsense"]);
        assert_eq!(out.code, 1);
    }

    #[test]
    fn speed_display_on_a_pty() {
        let p = Pty::new();
        let out = pty_args(&p, &["speed"]);
        assert_eq!(
            out.code,
            0,
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let text = String::from_utf8_lossy(&out.stdout);
        // The baud on a line of its own (stty.c:2050), even when the kernel reports none.
        assert!(text.ends_with('\n'), "{text}");
        assert!(text.trim().parse::<u64>().is_ok(), "{text}");
    }

    #[test]
    fn rows_out_of_range_on_a_pty() {
        let p = Pty::new();
        // `rows`/`cols` parse their integer only in the applying pass, so the error is a
        // `RunError`: GNU's message, exit 1, no Try line.
        let out = pty_args(&p, &["rows", "x"]);
        assert_eq!(out.code, 1);
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(err.contains("invalid integer argument"), "{err}");
        // Above INT_MAX: GNU's `xnumtoumax` dies with EOVERFLOW above INT_MAX/2.
        let out = pty_args(&p, &["rows", "3000000000"]);
        assert_eq!(out.code, 1);
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(
            err.contains("Value too large for defined data type"),
            "{err}"
        );
    }
}
