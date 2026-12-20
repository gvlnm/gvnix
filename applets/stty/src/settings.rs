//! GNU `stty`'s setting mechanics, as data and pure functions.
//!
//! The mode table ([`MODE_INFO`]) and the control-character table ([`CONTROL_INFO`]) are
//! GNU's `mode_info` / `control_info` (coreutils `src/stty.c:205-430`): the names, their
//! order and the `SANE_SET`/`SANE_UNSET`/`REV`/`OMIT` attributes are GNU's.
//! The bits, the mask and the control-character slot of each name come from the core
//! ([`term_flag`], [`term_char`]), never from `libc` here (card `docs/applets/stty.md` §1).
//!
//! What is *not* here is the terminal: opening it, `tcgetattr`, `tcsetattr` and the window
//! size are the core's (`gvnix_applet_api::term`). This module only decides what a setting
//! word means and how it changes a [`TermSettings`].

use gvnix_applet_api::term::{TERM_DISABLED, TermField, TermSettings, term_char, term_flag};

// GNU's `mode_info` attribute bits (stty.c:205). GNU's `NO_SETATTR` (16) marks `extproc`
// only where `TIOCEXT` exists; glibc does not define it, so the Linux table has no
// NO_SETATTR entry (stty.c:348's `#elif defined EXTPROC` branch) and neither does this.
pub const SANE_SET: u8 = 1;
pub const SANE_UNSET: u8 = 2;
pub const REV: u8 = 4;
pub const OMIT: u8 = 8;

/// Which `termios` member a mode belongs to, and whether it is a GNU combination (`raw`,
/// `nl`, `sane`, …) that has no single bit.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ModeType {
    Control,
    Input,
    Output,
    Local,
    Combination,
}

/// One row of GNU's `mode_info` table.
#[derive(Debug)]
pub struct ModeInfo {
    pub name: &'static str,
    pub mtype: ModeType,
    pub flags: u8,
}

const fn mode(name: &'static str, mtype: ModeType, flags: u8) -> ModeInfo {
    ModeInfo { name, mtype, flags }
}

/// GNU's `mode_info[]` (stty.c:205-386), in its order. The bits, mask and slot of every
/// non-combination name resolve through the core's [`term_flag`]; combinations are handled
/// by [`set_mode`]. `OMIT` rows are never displayed (GNU's `display_changed` skips them);
/// `REV` marks the ones a leading `-` may clear.
pub const MODE_INFO: &[ModeInfo] = &[
    // control
    mode("parenb", ModeType::Control, REV),
    mode("parodd", ModeType::Control, REV),
    mode("cmspar", ModeType::Control, REV),
    mode("cs5", ModeType::Control, 0),
    mode("cs6", ModeType::Control, 0),
    mode("cs7", ModeType::Control, 0),
    mode("cs8", ModeType::Control, 0),
    mode("hupcl", ModeType::Control, REV),
    mode("hup", ModeType::Control, REV | OMIT),
    mode("cstopb", ModeType::Control, REV),
    mode("cread", ModeType::Control, SANE_SET | REV),
    mode("clocal", ModeType::Control, REV),
    mode("crtscts", ModeType::Control, REV),
    // input
    mode("ignbrk", ModeType::Input, SANE_UNSET | REV),
    mode("brkint", ModeType::Input, SANE_SET | REV),
    mode("ignpar", ModeType::Input, REV),
    mode("parmrk", ModeType::Input, REV),
    mode("inpck", ModeType::Input, REV),
    mode("istrip", ModeType::Input, REV),
    mode("inlcr", ModeType::Input, SANE_UNSET | REV),
    mode("igncr", ModeType::Input, SANE_UNSET | REV),
    mode("icrnl", ModeType::Input, SANE_SET | REV),
    mode("ixon", ModeType::Input, REV),
    mode("ixoff", ModeType::Input, SANE_UNSET | REV),
    mode("tandem", ModeType::Input, REV | OMIT),
    mode("iuclc", ModeType::Input, SANE_UNSET | REV),
    mode("ixany", ModeType::Input, SANE_UNSET | REV),
    mode("imaxbel", ModeType::Input, SANE_SET | REV),
    mode("iutf8", ModeType::Input, SANE_UNSET | REV),
    // output
    mode("opost", ModeType::Output, SANE_SET | REV),
    mode("olcuc", ModeType::Output, SANE_UNSET | REV),
    mode("ocrnl", ModeType::Output, SANE_UNSET | REV),
    mode("onlcr", ModeType::Output, SANE_SET | REV),
    mode("onocr", ModeType::Output, SANE_UNSET | REV),
    mode("onlret", ModeType::Output, SANE_UNSET | REV),
    mode("ofill", ModeType::Output, SANE_UNSET | REV),
    mode("ofdel", ModeType::Output, SANE_UNSET | REV),
    mode("nl1", ModeType::Output, SANE_UNSET),
    mode("nl0", ModeType::Output, SANE_SET),
    mode("cr3", ModeType::Output, SANE_UNSET),
    mode("cr2", ModeType::Output, SANE_UNSET),
    mode("cr1", ModeType::Output, SANE_UNSET),
    mode("cr0", ModeType::Output, SANE_SET),
    mode("tab3", ModeType::Output, SANE_UNSET),
    mode("tab2", ModeType::Output, SANE_UNSET),
    mode("tab1", ModeType::Output, SANE_UNSET),
    mode("tab0", ModeType::Output, SANE_SET),
    mode("bs1", ModeType::Output, SANE_UNSET),
    mode("bs0", ModeType::Output, SANE_SET),
    mode("vt1", ModeType::Output, SANE_UNSET),
    mode("vt0", ModeType::Output, SANE_SET),
    mode("ff1", ModeType::Output, SANE_UNSET),
    mode("ff0", ModeType::Output, SANE_SET),
    // local
    mode("isig", ModeType::Local, SANE_SET | REV),
    mode("icanon", ModeType::Local, SANE_SET | REV),
    mode("iexten", ModeType::Local, SANE_SET | REV),
    mode("echo", ModeType::Local, SANE_SET | REV),
    mode("echoe", ModeType::Local, SANE_SET | REV),
    mode("crterase", ModeType::Local, REV | OMIT), // GNU's alias of echoe (stty.c:323)
    mode("echok", ModeType::Local, SANE_SET | REV),
    mode("echonl", ModeType::Local, SANE_UNSET | REV),
    mode("noflsh", ModeType::Local, SANE_UNSET | REV),
    mode("xcase", ModeType::Local, SANE_UNSET | REV),
    mode("tostop", ModeType::Local, SANE_UNSET | REV),
    mode("echoprt", ModeType::Local, SANE_UNSET | REV),
    mode("prterase", ModeType::Local, REV | OMIT), // GNU's alias of echoprt (stty.c:335)
    mode("echoctl", ModeType::Local, SANE_SET | REV),
    mode("ctlecho", ModeType::Local, REV | OMIT), // GNU's alias of echoctl (stty.c:339)
    mode("echoke", ModeType::Local, SANE_SET | REV),
    mode("crtkill", ModeType::Local, REV | OMIT), // GNU's alias of echoke (stty.c:343)
    mode("flusho", ModeType::Local, SANE_UNSET | REV),
    mode("extproc", ModeType::Local, SANE_UNSET | REV),
    // combinations (never displayed: OMIT)
    mode("evenp", ModeType::Combination, REV | OMIT),
    mode("parity", ModeType::Combination, REV | OMIT),
    mode("oddp", ModeType::Combination, REV | OMIT),
    mode("nl", ModeType::Combination, REV | OMIT),
    mode("cooked", ModeType::Combination, REV | OMIT),
    mode("raw", ModeType::Combination, REV | OMIT),
    mode("pass8", ModeType::Combination, REV | OMIT),
    mode("litout", ModeType::Combination, REV | OMIT),
    mode("cbreak", ModeType::Combination, REV | OMIT),
    mode("decctlq", ModeType::Combination, REV | OMIT),
    mode("tabs", ModeType::Combination, REV | OMIT),
    mode("lcase", ModeType::Combination, REV | OMIT),
    mode("LCASE", ModeType::Combination, REV | OMIT),
    mode("ek", ModeType::Combination, OMIT),
    mode("sane", ModeType::Combination, OMIT),
    mode("crt", ModeType::Combination, OMIT),
    mode("dec", ModeType::Combination, OMIT),
];

/// One row of GNU's `control_info` table: a control-character name and the value `sane`
/// restores it to. Its `termios` slot resolves through the core's [`term_char`]. `min` and
/// `time` are last, as GNU requires.
#[derive(Debug)]
pub struct ControlInfo {
    pub name: &'static str,
    pub saneval: u8,
}

const fn cc(name: &'static str, saneval: u8) -> ControlInfo {
    ControlInfo { name, saneval }
}

/// GNU's `control_info[]` (stty.c:387-430) for Linux. `dsusp` and `status` are not on
/// Linux; `flush` and `discard` share the `VDISCARD` slot (GNU shows only `discard`).
pub const CONTROL_INFO: &[ControlInfo] = &[
    cc("intr", 3),
    cc("quit", 28),
    cc("erase", 127),
    cc("kill", 21),
    cc("eof", 4),
    cc("eol", 0),
    cc("eol2", 0),
    cc("swtch", 0),
    cc("start", 17),
    cc("stop", 19),
    cc("susp", 26),
    cc("rprnt", 18),
    cc("werase", 23),
    cc("lnext", 22),
    cc("flush", 15),
    cc("discard", 15),
    cc("min", 1),
    cc("time", 0),
];

/// The `termios` slot of a control-character name, through the core. `None` if the core
/// does not know the name — impossible for `CONTROL_INFO`'s names, which
/// `tables_are_gnu_order` asserts resolve; callers skip such a name rather than guess a
/// slot.
pub fn cc_slot(name: &str) -> Option<usize> {
    term_char(name)
}

// ---------------------------------------------------------------------------
// GNU's integer parser: `integer_arg` (stty.c:2363) = `xnumtoumax(s, 0, 0, max, "bB", …)`.
// ---------------------------------------------------------------------------

/// `INT_MAX / 2`, GNU's cut-off between `ERANGE` and `EOVERFLOW` (`xdectoint.c`).
const INT_MAX_HALF: u128 = 1_073_741_823;
const ERANGE_TEXT: &str = "Numerical result out of range";
const EOVERFLOW_TEXT: &str = "Value too large for defined data type";

/// Why an integer argument was rejected, and the `strerror` text GNU appends (if any).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IntArgError {
    /// `None` for a malformed number (no errno text), `Some` for an out-of-range value.
    pub errno: Option<&'static str>,
}

/// GNU's `integer_arg`: base 0 (`0x` hex, `0b`/`0B` binary, leading `0` octal), no
/// negative, the `b`/`B` suffixes (×512, ×1024), and GNU's overflow errno. The caller
/// renders `invalid integer argument: ‘raw’[: errno]`.
pub fn integer_arg(raw: &[u8], max: u64) -> Result<u64, IntArgError> {
    let invalid = || IntArgError { errno: None };
    let (mut value, i) = match radix(raw) {
        Radix::Val(v, e) => (v, e),
        Radix::Neg => return Err(invalid()),
        Radix::NoDigits => {
            // `xstrtol`: no digits, but a single valid suffix means 1 (`b` -> 512).
            let rest = skip_ws(raw);
            match raw.get(rest).copied() {
                Some(b'b') | Some(b'B') => (1_u128, rest),
                _ => return Err(invalid()),
            }
        }
    };
    let rest = &raw[i..];
    if let Some(&c) = rest.first() {
        let mult: u128 = match c {
            b'b' => 512,
            b'B' => 1024,
            _ => return Err(invalid()),
        };
        value = value.saturating_mul(mult);
        if rest.len() > 1 {
            // trailing junk after a valid suffix
            return Err(invalid());
        }
    }
    if value > max as u128 {
        return Err(IntArgError {
            errno: Some(if value > INT_MAX_HALF {
                EOVERFLOW_TEXT
            } else {
                ERANGE_TEXT
            }),
        });
    }
    Ok(value as u64)
}

enum Radix {
    /// A leading `-`: the arguments are unsigned, so this is invalid.
    Neg,
    NoDigits,
    Val(u128, usize),
}

fn is_ws(b: u8) -> bool {
    b == b' ' || (0x09..=0x0d).contains(&b)
}

/// The index of the first non-whitespace byte.
fn skip_ws(s: &[u8]) -> usize {
    let mut i = 0;
    while i < s.len() && is_ws(s[i]) {
        i += 1;
    }
    i
}

fn hex_val(b: u8) -> u128 {
    if b.is_ascii_digit() {
        u128::from(b - b'0')
    } else {
        u128::from((b | 0x20) - b'a') + 10
    }
}

/// glibc `strtol` base 0: optional whitespace and `+`, then `0x`/`0X` hex, `0b`/`0B`
/// binary (only when a binary digit follows), a leading `0` octal, else decimal. A leading
/// `-` is [`Radix::Neg`]. Returns the value and the index just past the last digit.
fn radix(s: &[u8]) -> Radix {
    let mut i = skip_ws(s);
    if i < s.len() && s[i] == b'-' {
        return Radix::Neg;
    }
    if i < s.len() && s[i] == b'+' {
        i += 1;
    }
    let (radix, prefix) = if i + 1 < s.len() && s[i] == b'0' {
        match s[i + 1] | 0x20 {
            b'x' if s.get(i + 2).is_some_and(u8::is_ascii_hexdigit) => (16, 2),
            b'b' if s.get(i + 2).is_some_and(|&c| c == b'0' || c == b'1') => (2, 2),
            _ => (8, 1),
        }
    } else {
        (10, 0)
    };
    let start = i;
    i += prefix;
    let mut value: u128 = 0;
    while i < s.len() {
        let d = s[i];
        let dv = if d.is_ascii_digit() {
            u128::from(d - b'0')
        } else if d.is_ascii_alphabetic() {
            hex_val(d)
        } else {
            break;
        };
        if dv >= radix {
            break;
        }
        value = value.saturating_mul(radix).saturating_add(dv);
        i += 1;
    }
    if i == start {
        Radix::NoDigits
    } else {
        Radix::Val(value, i)
    }
}

// ---------------------------------------------------------------------------
// GNU's `visible` (stty.c:2310): the printable form of a control character.
// ---------------------------------------------------------------------------

pub fn visible(ch: u8) -> String {
    if ch == TERM_DISABLED {
        return "<undef>".to_string();
    }
    let mut out = String::new();
    if ch >= 32 {
        if ch < 127 {
            out.push(ch as char);
        } else if ch == 127 {
            out.push_str("^?");
        } else {
            out.push_str("M-");
            if ch >= 128 + 32 {
                if ch < 128 + 127 {
                    out.push((ch - 128) as char);
                } else {
                    out.push_str("^?");
                }
            } else {
                out.push((ch - 128 + 64) as char);
            }
        }
    } else {
        out.push('^');
        out.push((ch + 64) as char);
    }
    out
}

// ---------------------------------------------------------------------------
// Card §3: what 0.1 refuses, never accepts silently.
// ---------------------------------------------------------------------------

/// GNU's `speeds[]` names (stty.c:2184): a bare word that names a baud. Setting one is
/// out of scope (card §3), so it is refused rather than applied.
pub const BAUD_NAMES: &[&str] = &[
    "0", "50", "75", "110", "134", "134.5", "150", "200", "300", "600", "1200", "1800", "2400",
    "4800", "9600", "19200", "38400", "exta", "extb", "57600", "115200", "230400", "460800",
    "500000", "576000", "921600", "1000000", "1152000", "1500000", "2000000", "2500000", "3000000",
    "3500000", "4000000",
];

/// Whether `word` names a baud GNU would set (card §3: refused).
pub fn is_baud_name(word: &str) -> bool {
    BAUD_NAMES.contains(&word)
}

/// GNU's `baud_to_value` (stty.c:2264): the number `speed N` and the speed displays print.
/// On Linux every `B*` constant is the baud itself, and the aliases (`134.5`->134,
/// `exta`->19200, `extb`->38400) duplicate entries an earlier row already matched, so the
/// first-match value is the baud for every known speed and 0 for any other.
pub fn baud_value(speed: u32) -> u64 {
    const VALUES: &[u32] = &[
        0, 50, 75, 110, 134, 150, 200, 300, 600, 1200, 1800, 2400, 4800, 9600, 19200, 38400, 57600,
        115200, 230400, 460800, 500000, 576000, 921600, 1000000, 1152000, 1500000, 2000000,
        2500000, 3000000, 3500000, 4000000,
    ];
    if VALUES.contains(&speed) {
        u64::from(speed)
    } else {
        0
    }
}

/// The combinations 0.1 implements (card §2); every other `Combination` row of
/// [`MODE_INFO`] is a §3 refusal.
pub fn is_supported_combo(name: &str) -> bool {
    matches!(name, "raw" | "cooked" | "cbreak" | "nl" | "ek" | "sane")
}

// ---------------------------------------------------------------------------
// Validation for the checking pass (no terminal).
// ---------------------------------------------------------------------------

/// Whether `word` is a valid `-g` recoverable string. GNU tries `recover_mode` as the last
/// resort for an unmatched word; validation needs no terminal, only a throwaway settings of the
/// right control-character width (`NCCS` is 32 on Linux).
pub fn is_recoverable(word: &[u8]) -> bool {
    let mut mode = throwaway_mode();
    recover_mode(word, &mut mode)
}

/// `NCCS`, the control-character slot count, on Linux.
pub const NCCS_LINUX: usize = 32;

/// A settings with the right control-character width but no terminal behind it: enough for the
/// pure validation the checking pass does (`recover_mode`, `set_control_char`).
fn throwaway_mode() -> TermSettings {
    TermSettings {
        cc: vec![0; NCCS_LINUX],
        ..TermSettings::default()
    }
}

/// Validate a control-character value without a terminal (GNU's checking pass). `Err` is the
/// integer error GNU prints for `min`/`time` or a numeric value outside `0..=255`.
pub fn check_control_char(info: &ControlInfo, val: &[u8]) -> Result<(), IntArgError> {
    let mut mode = throwaway_mode();
    set_control_char(&mut mode, info, val)
}

// ---------------------------------------------------------------------------
// The setting mechanics: GNU's `set_mode` / `set_control_char` / `sane_mode`.
// ---------------------------------------------------------------------------

fn bit(name: &str) -> u64 {
    term_flag(name).map(|(_, b, _)| b).unwrap_or(0)
}

/// Whether `-MODE` is valid for this row: GNU's `REV` flag (`stty.c:1490`).
pub fn mode_reversible(info: &ModeInfo) -> bool {
    info.flags & REV != 0
}

/// GNU's `set_mode` (stty.c:1488) for the modes 0.1 implements. A `-MODE` whose table row
/// has no `REV` is refused by the caller before this runs.
pub fn set_mode(mode: &mut TermSettings, info: &ModeInfo, reversed: bool) {
    if info.mtype != ModeType::Combination {
        let Some((field, bits, mask)) = term_flag(info.name) else {
            // Unreachable: every non-combination MODE_INFO name resolves through the core
            // (tables_are_gnu_order).
            return;
        };
        let cur = mode.field(field);
        *mode.field_mut(field) = if reversed {
            cur & !mask & !bits
        } else {
            (cur & !mask) | bits
        };
        return;
    }
    match info.name {
        "nl" => {
            if reversed {
                let icrnl = bit("icrnl");
                let inlcr = bit("inlcr");
                let igncr = bit("igncr");
                *mode.field_mut(TermField::Input) =
                    (mode.field(TermField::Input) | icrnl) & !inlcr & !igncr;
                let onlcr = bit("onlcr");
                let ocrnl = bit("ocrnl");
                let onlret = bit("onlret");
                *mode.field_mut(TermField::Output) =
                    (mode.field(TermField::Output) | onlcr) & !ocrnl & !onlret;
            } else {
                let icrnl = bit("icrnl");
                *mode.field_mut(TermField::Input) &= !icrnl;
                let onlcr = bit("onlcr");
                *mode.field_mut(TermField::Output) &= !onlcr;
            }
        }
        "ek" => {
            if let Some(slot) = cc_slot("erase") {
                mode.cc[slot] = 127; // CERASE
            }
            if let Some(slot) = cc_slot("kill") {
                mode.cc[slot] = 21; // CKILL
            }
        }
        "sane" => sane_mode(mode),
        "cbreak" => {
            let icanon = bit("icanon");
            if reversed {
                *mode.field_mut(TermField::Local) |= icanon;
            } else {
                *mode.field_mut(TermField::Local) &= !icanon;
            }
        }
        "raw" | "cooked" => {
            // GNU: `cooked` when the name starts with 'r' and is reversed, or with 'c' and
            // is not; `raw` otherwise. `-raw` and `cooked` are the same (card §2).
            let first = info.name.as_bytes()[0];
            let cooked = (first == b'r' && reversed) || (first == b'c' && !reversed);
            if cooked {
                let b = bit("brkint") | bit("ignpar") | bit("istrip") | bit("icrnl") | bit("ixon");
                *mode.field_mut(TermField::Input) |= b;
                *mode.field_mut(TermField::Output) |= bit("opost");
                *mode.field_mut(TermField::Local) |= bit("isig") | bit("icanon");
            } else {
                *mode.field_mut(TermField::Input) = 0;
                *mode.field_mut(TermField::Output) &= !bit("opost");
                *mode.field_mut(TermField::Local) &= !(bit("isig") | bit("icanon") | bit("xcase"));
                if let Some(slot) = cc_slot("min") {
                    mode.cc[slot] = 1;
                }
                if let Some(slot) = cc_slot("time") {
                    mode.cc[slot] = 0;
                }
            }
        }
        _ => {}
    }
}

/// GNU's `set_control_char` (stty.c:1694), in its exact order: `min`/`time` are always an
/// integer; an empty or single-character argument is the character itself (so `erase 5` sets the
/// character `5`, i.e. 53, not the value 5); `undef`/`^-` disable; `^X` is control-X (`^?` is
/// 127, otherwise `X & ~0140`); anything else is an integer (0..=255).
pub fn set_control_char(
    mode: &mut TermSettings,
    info: &ControlInfo,
    val: &[u8],
) -> Result<(), IntArgError> {
    let Some(slot) = cc_slot(info.name) else {
        // Unreachable: the core knows every CONTROL_INFO name (tables_are_gnu_order).
        return Err(IntArgError { errno: None });
    };
    let v = if info.name == "min" || info.name == "time" {
        integer_arg(val, 255)? as u8
    } else if val.is_empty() || val.len() == 1 {
        val.first().copied().unwrap_or(TERM_DISABLED)
    } else if val == b"^-" || val == b"undef" {
        TERM_DISABLED
    } else if val[0] == b'^' {
        if val[1] == b'?' { 127 } else { val[1] & !0o140 }
    } else {
        integer_arg(val, 255)? as u8
    };
    mode.cc[slot] = v;
    Ok(())
}

/// GNU's `sane_mode` (stty.c:2273): every control character to its `sane` value (on Linux
/// `VMIN != VEOF`, so `min`/`time` are included), then every `SANE_SET` mode set and every
/// `SANE_UNSET` mode cleared.
pub fn sane_mode(mode: &mut TermSettings) {
    for info in CONTROL_INFO {
        if let Some(slot) = cc_slot(info.name) {
            mode.cc[slot] = info.saneval;
        }
    }
    for info in MODE_INFO {
        if info.mtype == ModeType::Combination {
            continue;
        }
        let Some((field, bits, mask)) = term_flag(info.name) else {
            continue; // unreachable, as in set_mode
        };
        if info.flags & SANE_SET != 0 {
            let cur = mode.field(field);
            *mode.field_mut(field) = (cur & !mask) | bits;
        } else if info.flags & SANE_UNSET != 0 {
            let cur = mode.field(field);
            *mode.field_mut(field) = cur & !mask & !bits;
        }
    }
}

// ---------------------------------------------------------------------------
// The `-g` recoverable string: GNU's `display_recoverable` / `recover_mode`.
// ---------------------------------------------------------------------------

/// The number of control-character slots (`NCCS`), as the core reads them.
fn nccs(mode: &TermSettings) -> usize {
    mode.cc.len()
}

/// GNU's `display_recoverable` (stty.c:2105): `iflag:oflag:cflag:lflag:cc0:…:ccN`, lower
/// case, no leading zeros, newline-terminated by the caller.
pub fn format_recoverable(mode: &TermSettings) -> String {
    let mut s = format!(
        "{:x}:{:x}:{:x}:{:x}",
        mode.iflag, mode.oflag, mode.cflag, mode.lflag
    );
    for &c in &mode.cc {
        s.push_str(&format!(":{c:x}"));
    }
    s
}

/// GNU's `recover_mode` (stty.c:2147): parse a [`format_recoverable`] string back into
/// `mode`. `false` if any part is not a plain lower/upper-case hex word of the right width.
pub fn recover_mode(arg: &[u8], mode: &mut TermSettings) -> bool {
    let mut it = arg.split(|&b| b == b':');
    let mut flag = [0_u64; 4];
    for f in flag.iter_mut() {
        // GNU's struct termios flags are 32 bits: a wider word is `invalid argument`.
        match it.next().and_then(parse_hex_word) {
            Some(v) if v <= u32::MAX as u64 => *f = v,
            _ => return false,
        }
    }
    mode.iflag = flag[0];
    mode.oflag = flag[1];
    mode.cflag = flag[2];
    mode.lflag = flag[3];
    let want = nccs(mode);
    let rest: Vec<&[u8]> = it.collect();
    if rest.len() != want {
        return false;
    }
    for (i, word) in rest.into_iter().enumerate() {
        match parse_hex_word(word) {
            Some(v) if v <= u8::MAX as u64 => mode.cc[i] = v as u8,
            _ => return false,
        }
    }
    true
}

/// A word of GNU `recover_mode`'s `strtoul (s, 16)`: leading whitespace, an optional
/// sign — a minus negates, so only `-0` survives the caller's fit checks — and the
/// `0x`/`0X` prefix base 16 takes with it. Overflow is not a conversion here (`strtoul`
/// answers it with `ERANGE`, and negating `ULONG_MAX` would land back in range); a
/// non-hex byte stops the conversion, and anything after it is trailing junk.
fn parse_hex_word(w: &[u8]) -> Option<u64> {
    let mut w = w;
    while let Some(&b) = w.first() {
        if matches!(b, b' ' | b'\t' | b'\n' | b'\x0b' | b'\x0c' | b'\r') {
            w = &w[1..];
        } else {
            break;
        }
    }
    let mut neg = false;
    if let Some(&b) = w.first() {
        if b == b'+' {
            w = &w[1..];
        } else if b == b'-' {
            neg = true;
            w = &w[1..];
        }
    }
    if w.len() >= 2 && w[0] == b'0' && matches!(w[1], b'x' | b'X') {
        w = &w[2..];
    }
    if w.is_empty() {
        return None;
    }
    let mut v: u64 = 0;
    for &b in w {
        let d = match b {
            b'0'..=b'9' => u64::from(b - b'0'),
            b'a'..=b'f' => u64::from(b - b'a') + 10,
            b'A'..=b'F' => u64::from(b - b'A') + 10,
            _ => return None,
        };
        v = v.checked_mul(16)?.checked_add(d)?;
    }
    if neg {
        v = v.wrapping_neg();
    }
    Some(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(raw: &[u8], max: u64) -> u64 {
        integer_arg(raw, max).unwrap()
    }
    fn errno(raw: &[u8], max: u64) -> Option<&'static str> {
        integer_arg(raw, max).err().and_then(|e| e.errno)
    }

    #[test]
    fn integer_base0() {
        assert_eq!(ok(b"80", 255), 80);
        assert_eq!(ok(b"0x50", 255), 80);
        assert_eq!(ok(b"0X1F", 255), 31);
        assert_eq!(ok(b"0b1", 255), 1);
        assert_eq!(ok(b"0B1", 255), 1);
        assert_eq!(ok(b"010", 255), 8);
        assert_eq!(ok(b"0", 255), 0);
        assert_eq!(ok(b"00", 255), 0);
        assert_eq!(ok(b" 12", 255), 12);
        assert_eq!(ok(b"+12", 255), 12);
    }

    #[test]
    fn integer_suffixes() {
        // 'b' -> x512, 'B' -> x1024; a bare suffix means 1.
        assert_eq!(ok(b"1b", 4096), 512);
        assert_eq!(ok(b"1B", 4096), 1024);
        assert_eq!(ok(b"b", 4096), 512);
        assert_eq!(ok(b"B", 4096), 1024);
        assert_eq!(ok(b"0b", 255), 0); // 0 parsed, 'b' suffix x512 -> 0
    }

    #[test]
    fn integer_errors() {
        // malformed: no errno text
        assert_eq!(errno(b"x", 255), None);
        assert_eq!(errno(b"-1", 255), None);
        assert_eq!(errno(b"1k", 255), None);
        assert_eq!(errno(b"1_0", 255), None);
        assert_eq!(errno(b"09", 255), None);
        assert_eq!(errno(b"0x", 255), None);
        assert_eq!(errno(b"1bx", 255), None);
        // out of range: ERANGE up to INT_MAX/2, EOVERFLOW above
        assert_eq!(errno(b"256", 255), Some(ERANGE_TEXT));
        assert_eq!(errno(b"300", 255), Some(ERANGE_TEXT));
        assert_eq!(errno(b"1b", 255), Some(ERANGE_TEXT)); // 512 > 255
        assert_eq!(errno(b"1073741823", 255), Some(ERANGE_TEXT));
        assert_eq!(errno(b"1073741824", 255), Some(EOVERFLOW_TEXT));
        assert_eq!(errno(b"99999999999999999999999", 255), Some(EOVERFLOW_TEXT));
    }

    #[test]
    fn visible_forms() {
        assert_eq!(visible(TERM_DISABLED), "<undef>");
        assert_eq!(visible(3), "^C");
        assert_eq!(visible(127), "^?");
        assert_eq!(visible(32), " ");
        assert_eq!(visible(126), "~");
        assert_eq!(visible(128), "M-@");
        assert_eq!(visible(160), "M- ");
        assert_eq!(visible(255), "M-^?");
    }

    #[test]
    fn tables_are_gnu_order() {
        // `min` and `time` are last, as GNU requires.
        assert_eq!(CONTROL_INFO.last().unwrap().name, "time");
        assert_eq!(CONTROL_INFO[CONTROL_INFO.len() - 2].name, "min");
        // every control-info name resolves through the core
        for c in CONTROL_INFO {
            assert!(term_char(c.name).is_some(), "{}", c.name);
        }
        // every non-combination mode resolves through the core
        for m in MODE_INFO {
            if m.mtype != ModeType::Combination {
                assert!(term_flag(m.name).is_some(), "{}", m.name);
            }
        }
    }

    #[test]
    fn baud_values() {
        assert_eq!(baud_value(38400), 38400);
        assert_eq!(baud_value(0), 0);
        assert_eq!(baud_value(134), 134);
        assert_eq!(baud_value(12345), 0); // unknown: GNU's baud_to_value returns 0
    }

    #[test]
    fn combos_split_by_scope() {
        for m in MODE_INFO {
            if m.mtype == ModeType::Combination && !is_supported_combo(m.name) {
                // The §3 list (docs/applets/stty.md) is exactly the refused combos.
                assert!(
                    matches!(
                        m.name,
                        "evenp"
                            | "parity"
                            | "oddp"
                            | "pass8"
                            | "litout"
                            | "decctlq"
                            | "tabs"
                            | "lcase"
                            | "LCASE"
                            | "crt"
                            | "dec"
                    ),
                    "{}",
                    m.name
                );
            }
        }
    }

    #[test]
    fn recoverable_round_trip() {
        let mut m = TermSettings {
            iflag: 0x500,
            oflag: 0x5,
            cflag: 0xbf,
            lflag: 0x8a3b,
            cc: vec![
                3, 0x1c, 0x7f, 0x15, 4, 0, 1, 0, 17, 19, 26, 0, 18, 15, 23, 22, 0,
            ],
            ..TermSettings::default()
        };
        m.cc.resize(32, 0);
        let s = format_recoverable(&m);
        assert!(s.starts_with("500:5:bf:8a3b:3:1c:7f:15:4:0:1:0:11:13:1a:0:12:f:17:16:0"));
        // `recover_mode` parses into a mode whose `cc` is already the terminal's width.
        let mut back = TermSettings {
            cc: vec![0; nccs(&m)],
            ..TermSettings::default()
        };
        assert!(recover_mode(s.as_bytes(), &mut back));
        assert_eq!(back, m);
        assert!(!recover_mode(b"nonsense", &mut back));
        // a wrong number of control characters is invalid
        assert!(!recover_mode(b"500:5:bf:8a3b:3:1c", &mut back));
    }

    #[test]
    fn set_mode_plain_rows() {
        let echo = MODE_INFO.iter().find(|m| m.name == "echo").unwrap();
        let (field, bits, mask) = term_flag("echo").unwrap();
        let mut m = throwaway_mode();
        set_mode(&mut m, echo, false);
        assert_eq!(m.field(field) & mask, bits & mask);
        set_mode(&mut m, echo, true);
        assert_eq!(m.field(field) & bits, 0);
    }

    #[test]
    fn set_mode_combinations() {
        let combo = |name: &str| MODE_INFO.iter().find(|m| m.name == name).unwrap();
        // nl: icrnl on, onlcr on; the reverse turns them off.
        let mut m = throwaway_mode();
        let (fin, icrnl, _) = term_flag("icrnl").unwrap();
        let (fout, onlcr, _) = term_flag("onlcr").unwrap();
        set_mode(&mut m, combo("nl"), true);
        assert_eq!(m.field(fin) & icrnl, icrnl);
        assert_eq!(m.field(fout) & onlcr, onlcr);
        set_mode(&mut m, combo("nl"), false);
        assert_eq!(m.field(fin) & icrnl, 0);
        assert_eq!(m.field(fout) & onlcr, 0);
        // ek: erase 127, kill 21.
        let mut m = throwaway_mode();
        set_mode(&mut m, combo("ek"), false);
        assert_eq!(m.cc[cc_slot("erase").unwrap()], 127);
        assert_eq!(m.cc[cc_slot("kill").unwrap()], 21);
        // cbreak: icanon off; -cbreak: on.
        let mut m = throwaway_mode();
        let (floc, icanon, _) = term_flag("icanon").unwrap();
        set_mode(&mut m, combo("cbreak"), false);
        assert_eq!(m.field(floc) & icanon, 0);
        set_mode(&mut m, combo("cbreak"), true);
        assert_eq!(m.field(floc) & icanon, icanon);
        // raw: icanon off, min 1, time 0; cooked: icanon on; -raw is cooked too (§2).
        let mut m = throwaway_mode();
        set_mode(&mut m, combo("raw"), false);
        assert_eq!(m.field(floc) & icanon, 0);
        assert_eq!(m.cc[cc_slot("min").unwrap()], 1);
        assert_eq!(m.cc[cc_slot("time").unwrap()], 0);
        set_mode(&mut m, combo("cooked"), false);
        assert_eq!(m.field(floc) & icanon, icanon);
        set_mode(&mut m, combo("raw"), true);
        assert_eq!(m.field(floc) & icanon, icanon);
        // sane: every control character to its sane value.
        let mut m = throwaway_mode();
        m.cc[cc_slot("erase").unwrap()] = 8;
        set_mode(&mut m, combo("sane"), false);
        let erase = CONTROL_INFO.iter().find(|c| c.name == "erase").unwrap();
        assert_eq!(m.cc[cc_slot("erase").unwrap()], erase.saneval);
    }

    #[test]
    fn set_control_char_branches() {
        let info = |name: &str| CONTROL_INFO.iter().find(|c| c.name == name).unwrap();
        let slot = |name: &str| cc_slot(name).unwrap();
        let mut m = throwaway_mode();
        // min/time: always an integer.
        set_control_char(&mut m, info("min"), b"3").unwrap();
        assert_eq!(m.cc[slot("min")], 3);
        assert!(set_control_char(&mut m, info("min"), b"x").is_err());
        assert!(set_control_char(&mut m, info("time"), b"300").is_err());
        // A single character is the character itself.
        set_control_char(&mut m, info("erase"), b"5").unwrap();
        assert_eq!(m.cc[slot("erase")], b'5');
        // undef and ^- disable.
        set_control_char(&mut m, info("erase"), b"undef").unwrap();
        assert_eq!(m.cc[slot("erase")], TERM_DISABLED);
        set_control_char(&mut m, info("erase"), b"^-").unwrap();
        assert_eq!(m.cc[slot("erase")], TERM_DISABLED);
        // ^X is control-X; ^? is 127.
        set_control_char(&mut m, info("erase"), b"^A").unwrap();
        assert_eq!(m.cc[slot("erase")], 1);
        set_control_char(&mut m, info("erase"), b"^?").unwrap();
        assert_eq!(m.cc[slot("erase")], 127);
        // Anything else is an integer 0..=255.
        set_control_char(&mut m, info("erase"), b"255").unwrap();
        assert_eq!(m.cc[slot("erase")], 255);
        assert!(set_control_char(&mut m, info("erase"), b"256").is_err());
        // An empty value disables.
        set_control_char(&mut m, info("erase"), b"").unwrap();
        assert_eq!(m.cc[slot("erase")], TERM_DISABLED);
    }

    #[test]
    fn sane_mode_sets_ccs_and_flags() {
        let mut m = throwaway_mode();
        m.iflag = 0xffff;
        m.lflag = 0;
        sane_mode(&mut m);
        for c in CONTROL_INFO {
            if let Some(s) = cc_slot(c.name) {
                assert_eq!(m.cc[s], c.saneval, "{}", c.name);
            }
        }
        // icanon is SANE_SET, so sane turns it on.
        let (field, icanon, _) = term_flag("icanon").unwrap();
        assert_ne!(m.field(field) & icanon, 0);
    }

    #[test]
    fn mode_reversible_rows() {
        let find = |name: &str| MODE_INFO.iter().find(|m| m.name == name).unwrap();
        assert!(mode_reversible(find("echo")));
        assert!(mode_reversible(find("parenb")));
        assert!(!mode_reversible(find("cs8")));
        assert!(!mode_reversible(find("nl0")));
    }

    #[test]
    fn recoverable_validation() {
        // A well-formed string validates; anything else is an invalid argument.
        let good = format_recoverable(&throwaway_mode());
        assert!(is_recoverable(good.as_bytes()));
        assert!(!is_recoverable(b"nonsense"));
        assert!(!is_recoverable(b"500:5:bf:8a3b"));
        // A control character that is not a plain hex word, or too wide for a uchar.
        let mut parts: Vec<String> = good.split(':').map(String::from).collect();
        parts[5] = "zz".into();
        assert!(!is_recoverable(parts.join(":").as_bytes()));
        parts[5] = String::new();
        assert!(!is_recoverable(parts.join(":").as_bytes()));
        parts[5] = "1ff".into();
        assert!(!is_recoverable(parts.join(":").as_bytes()));
    }

    #[test]
    fn recover_mode_words_are_strtoul_base16() {
        // G12 #5: GNU's `recover_mode` reads each word with `strtoul (s, 16)`: leading
        // whitespace, an optional sign (a minus negates, so only `-0` survives the fit
        // checks) and the `0x`/`0X` prefix base 16 takes with it. A flag must fit 32
        // bits, a control character 8; anything else is `invalid argument ‘ARG’` + the
        // Try line at parse time.
        let good = format_recoverable(&throwaway_mode());
        let word = |pre: &str, flag: &str| -> String {
            let mut parts: Vec<String> = good.split(':').map(String::from).collect();
            parts[0] = format!("{pre}{flag}");
            parts.join(":")
        };
        let mut m = throwaway_mode();
        // Accepted by GNU: the prefix and the sign the C parser takes.
        for (w, want) in [
            (word("", "0x500"), 0x500_u64),
            (word("", "0X500"), 0x500),
            (word(" ", "500"), 0x500),
            (word("\t", "500"), 0x500),
            (word("+", "500"), 0x500),
            (word("-", "0"), 0),
        ] {
            assert!(
                recover_mode(w.as_bytes(), &mut m),
                "{w} must parse (GNU accepts it)"
            );
            assert_eq!(m.iflag, want, "{w}");
        }
        // Refused by GNU: wider than 32 bits (strtoul's own wrap or ERANGE), and a
        // negated flag other than -0.
        for w in [
            word("", "ffffffffff"),
            word("", "100000000"),
            word("-", "1"),
            word("-", "500"),
            // A sign with no digits, and a bare `0x` with none, are not conversions.
            word("-", ""),
            word("", "0x"),
        ] {
            assert!(
                !recover_mode(w.as_bytes(), &mut m),
                "{w} must be refused (GNU gives invalid argument)"
            );
        }
    }

    #[test]
    fn check_control_char_validation() {
        let info = |name: &str| CONTROL_INFO.iter().find(|c| c.name == name).unwrap();
        assert!(check_control_char(info("erase"), b"^M").is_ok());
        assert!(check_control_char(info("erase"), b"5").is_ok());
        assert!(check_control_char(info("min"), b"3").is_ok());
        assert!(check_control_char(info("min"), b"300").is_err());
        assert!(check_control_char(info("erase"), b"256").is_err());
    }
}
