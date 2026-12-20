//! ss's column layout (`render_*`, `field_*`, `out()`), its per-socket line, and the
//! `TextFormatter` that prints them.
//!
//! ss buffers every socket as one token per column, sizes each column to its widest token
//! (`render_calc_width`, ss.c:1211) and then replays the tokens with their left delimiters
//! and alignment padding (`render`, ss.c:1306). When stdout is not a terminal the screen
//! width is `-1` and the second pass (wrapping and spreading spacing over the line) is
//! skipped: every column stays at its content width. That is the case a pipe, a golden and
//! `cargo xtask netdiff` all run in, and it is what [`render`] implements.

use std::io::{self, Write};
use std::sync::{Arc, Mutex};

use gvnix_applet_api::prelude::*;

/// ss's `SS_*` state numbers (`enum` in ss.c:230, and the kernel's TCP state numbers, which
/// is what [`gvnix_sys::net::SockInfo::state`] holds).
pub mod state_bits {
    pub const ESTABLISHED: u8 = 1;
    pub const SYN_SENT: u8 = 2;
    pub const SYN_RECV: u8 = 3;
    pub const FIN_WAIT1: u8 = 4;
    pub const FIN_WAIT2: u8 = 5;
    pub const TIME_WAIT: u8 = 6;
    pub const CLOSE: u8 = 7;
    pub const CLOSE_WAIT: u8 = 8;
    pub const LAST_ACK: u8 = 9;
    pub const LISTEN: u8 = 10;
    pub const CLOSING: u8 = 11;
    /// `SS_ALL` (ss.c:263).
    pub const ALL: u32 = (1 << 12) - 1;
    /// `SS_CONN` (ss.c:264): all but LISTEN, CLOSE, TIME_WAIT and SYN_RECV.
    pub const CONN: u32 =
        ALL & !((1 << LISTEN) | (1 << CLOSE) | (1 << TIME_WAIT) | (1 << SYN_RECV));
}

const COL_MAX: usize = 10;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Align {
    Left,
    Right,
}

/// `struct column`'s `align`, `header` and `ldelim` (ss.c:160-171).
const COLUMNS: [(Align, &str, &str); COL_MAX] = [
    (Align::Left, "Netid", ""),
    (Align::Left, "State", " "),
    (Align::Left, "Recv-Q", " "),
    (Align::Left, "Send-Q", " "),
    (Align::Right, "Local Address:", " "),
    (Align::Left, "Port", ""),
    (Align::Right, "Peer Address:", " "),
    (Align::Left, "Port", ""),
    (Align::Left, "Process", ""),
    (Align::Left, "", ""),
];

/// One socket as ss buffered it: one token per column.
#[derive(Clone, Debug, Default)]
pub struct Tokens {
    pub t: [String; COL_MAX],
}

impl Tokens {
    pub fn new() -> Tokens {
        Tokens::default()
    }
}

/// What `run()` fills in and the formatter renders. ss prints the `-s` summary with
/// `printf` before the table, so it goes out as bytes ahead of the rows.
#[derive(Clone, Debug, Default)]
pub struct RunState {
    pub lines: Vec<Tokens>,
    /// The inode of the socket each line was laid out for, same order as `lines`.
    pub keys: Vec<u64>,
    pub header: bool,
    pub disabled: [bool; COL_MAX],
    pub failed: bool,
}

/// `run()`'s state, shared with the formatter (wc's pattern, 04 Â§9: `text_formatter` is
/// given only the invocation).
#[derive(Clone, Default, Debug)]
pub struct Shared(Arc<Mutex<RunState>>);

impl Shared {
    pub fn set(&self, s: RunState) {
        *self.0.lock().unwrap_or_else(|p| p.into_inner()) = s;
    }
    pub fn get(&self) -> RunState {
        self.0.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }
    pub fn take(&self) -> RunState {
        self.0.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }
}

/// The formatter: the rows are the sockets `run()` already laid out, in order.
pub struct SsText {
    st: Shared,
    lines: Vec<Tokens>,
    header: bool,
    disabled: [bool; COL_MAX],
    /// The laid-out lines still to print, each with the inode it was laid out for.
    pool: Vec<(u64, Tokens)>,
    filled: bool,
    /// Whether a table is printed at all: `-h`/`-V` print only their text, and `-s` alone
    /// prints only the summary (`if (do_summary && do_default && argc == 0) exit(0)`,
    /// ss.c:5737) — no header either. A table with no sockets still prints its header.
    table: bool,
}

impl SsText {
    pub fn new(a: &crate::args::SsArgs) -> SsText {
        SsText {
            st: a.state.clone(),
            lines: Vec::new(),
            header: true,
            disabled: [false; COL_MAX],
            pool: Vec::new(),
            filled: false,
            table: a.display.is_none() && !(a.summary && !a.kinds.any() && a.operands.is_empty()),
        }
    }
}

impl TextFormatter for SsText {
    /// Called when no row ever reached the formatter — an empty dump, or a plan that dropped
    /// every row. The header the footer prints is still ss's: `-H` and the columns ss hides
    /// (`Netid` for one database, `State` for one state) apply to it exactly as they do to a
    /// table with sockets in it.
    fn header(&mut self, _w: &mut TextWriter<'_>) -> io::Result<()> {
        let g = self.st.get();
        self.header = g.header;
        self.disabled = g.disabled;
        Ok(())
    }

    /// A row takes the line laid out for its own socket, matched by `inode` (ip's ifindex
    /// keying). Pairing by position instead would print a prefix of the dump: the plan's
    /// `WHERE` drops rows before they reach the formatter, so the k-th row it keeps is not
    /// the k-th line `run()` laid out.
    fn row(&mut self, r: &RowRef, _w: &mut TextWriter<'_>) -> io::Result<()> {
        let g = self.st.get();
        self.header = g.header;
        self.disabled = g.disabled;
        if !self.filled {
            self.pool = g
                .keys
                .iter()
                .copied()
                .zip(g.lines.iter().cloned())
                .collect();
            self.filled = true;
        }
        let inode = match r.get_named("inode") {
            Some(Value::U64(n)) => Some(*n),
            _ => None,
        };
        if let Some(p) = line_for(&self.pool, inode) {
            self.lines.push(self.pool.remove(p).1);
        }
        Ok(())
    }

    fn header_without_rows(&self) -> bool {
        self.table
    }

    fn footer(&mut self, w: &mut TextWriter<'_>) -> io::Result<()> {
        let g = self.st.get();
        if g.failed || !self.table {
            return Ok(());
        }
        w.write_all(&render(self.header, &self.disabled, &self.lines))
    }
}

/// Which of the laid-out `pool` lines belongs to a row: the line keyed by its `inode`, and
/// for a row that carries no inode at all — ss's own bug, not the plan's choice — the next
/// line, which is what positional pairing would have printed. No line at all when there is
/// none left to take: a run that laid out nothing (`-h`, `-V`: their output is the display
/// text, which the core then hands the formatter as rows that are not sockets) has no line
/// to give, and indexing one anyway was the `remove(0)` panic on an empty `Vec`.
fn line_for(pool: &[(u64, Tokens)], inode: Option<u64>) -> Option<usize> {
    match inode {
        Some(n) => pool.iter().position(|(k, _)| *k == n),
        None if pool.is_empty() => None,
        None => Some(0),
    }
}

/// `render_calc_width`'s first pass and `render`: widths from content, then the tokens with
/// their delimiters and padding.
pub fn render(header: bool, disabled: &[bool; COL_MAX], lines: &[Tokens]) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::new();
    // `render_into` only ever appends to a `Vec` here, so it cannot fail; the write that
    // can (the stage's) is the caller's own, and reports its own error.
    let _ = render_into(header, disabled, lines, &mut out);
    out
}

fn render_into(
    header: bool,
    disabled: &[bool; COL_MAX],
    lines: &[Tokens],
    w: &mut dyn Write,
) -> io::Result<()> {
    let mut max_len = [0usize; COL_MAX];
    if header {
        for (c, (_, h, _)) in COLUMNS.iter().enumerate() {
            if !disabled[c] {
                max_len[c] = max_len[c].max(h.len());
            }
        }
    }
    for l in lines {
        for c in 0..COL_MAX {
            if !disabled[c] {
                max_len[c] = max_len[c].max(l.t[c].len());
            }
        }
    }
    let mut width = [0usize; COL_MAX];
    let mut first = true;
    for c in 0..COL_MAX {
        if disabled[c] {
            continue;
        }
        width[c] = if !first && max_len[c] != 0 {
            max_len[c] + COLUMNS[c].2.len()
        } else {
            max_len[c]
        };
        if width[c] != 0 {
            first = false;
        }
    }

    let cols: Vec<usize> = (0..COL_MAX).filter(|c| !disabled[*c]).collect();
    if header {
        let hcells: Vec<String> = COLUMNS.iter().map(|(_, h, _)| h.to_string()).collect();
        print_line(&cols, &width, &hcells, w)?;
    }
    for l in lines {
        print_line(&cols, &width, &l.t, w)?;
    }
    Ok(())
}

fn print_line(
    cols: &[usize],
    width: &[usize; COL_MAX],
    cells: &[String],
    w: &mut dyn Write,
) -> io::Result<()> {
    let mut started = false;
    for &c in cols {
        let (align, _, ldelim) = COLUMNS[c];
        let mut printed = 0usize;
        if started {
            w.write_all(ldelim.as_bytes())?;
            printed += ldelim.len();
        }
        started = true;
        let tok = &cells[c];
        if width[c] != 0 && align == Align::Right {
            let s = width[c] as i64 - tok.len() as i64 - printed as i64;
            if s > 0 {
                write_spaces(w, s as usize)?;
            }
        }
        w.write_all(tok.as_bytes())?;
        printed += tok.len();
        if width[c] != 0 && align == Align::Left {
            let s = width[c] as i64 - printed as i64;
            if s > 0 {
                write_spaces(w, s as usize)?;
            }
        }
    }
    w.write_all(b"\n")
}

fn write_spaces(w: &mut dyn Write, n: usize) -> io::Result<()> {
    for _ in 0..n {
        w.write_all(b" ")?;
    }
    Ok(())
}

/// ss's `print_ms_timer` (ss.c:1490): `1234ms`, `12sec`, `1min30sec`, `10min`.
pub fn ms_timer(timeout: u32) -> String {
    let secs = (timeout / 1000) as i64;
    let minutes = secs / 60;
    let mut secs = secs % 60;
    let mut msecs = (timeout % 1000) as i64;
    let mut buf = String::new();
    if minutes != 0 {
        msecs = 0;
        buf.push_str(&format!("{minutes}min"));
        if minutes > 9 {
            secs = 0;
        }
    }
    if secs != 0 {
        if secs > 9 {
            msecs = 0;
        }
        buf.push_str(&format!("{secs}{}", if msecs != 0 { "." } else { "sec" }));
    }
    if msecs != 0 {
        buf.push_str(&format!("{msecs:03}ms"));
    }
    buf
}

/// C's `%g` with its default precision (6 significant digits), which is how `tcp_stats_print`
/// prints every time and rate.
pub fn g(x: f64) -> String {
    g_prec(x, 6)
}

/// C's `%g` with `p` significant digits: `%e` when the exponent leaves that range, else
/// fixed digits with trailing zeros cut.
pub fn g_prec(x: f64, p: usize) -> String {
    if x == 0.0 || !x.is_finite() {
        return if x == 0.0 { "0".into() } else { "inf".into() };
    }
    let e = x.abs().log10().floor() as i32;
    if e < -4 || e >= p as i32 {
        // `%e` with `p - 1` decimals, in C's exponent form: a sign and two digits
        // (`1.23457e+07`).
        let s = format!("{x:.prec$e}", prec = p - 1);
        let Some((m, ex)) = s.split_once('e') else {
            return s;
        };
        let (sign, digits) = match ex.strip_prefix('-') {
            Some(d) => ('-', d),
            None => ('+', ex),
        };
        return format!("{m}e{sign}{:02}", digits.parse::<i32>().unwrap_or(0));
    }
    let dec = (p as i32 - 1 - e).max(0) as usize;
    let mut s = format!("{x:.dec$}");
    if s.contains('.') {
        while s.ends_with('0') {
            s.pop();
        }
        if s.ends_with('.') {
            s.pop();
        }
    }
    s
}

/// `sprint_bw` (ss.c:1560-ish): a bit rate as the plain number `%.0f` under `-n`, else
/// with a `T`, `G`, `M` or `k` suffix and a `%.3g` mantissa (`88.8G`).
pub fn bw(bits: f64, numeric: bool) -> String {
    if numeric {
        return format!("{bits:.0}");
    }
    let (v, suf) = if bits >= 1e12 {
        (bits / 1e12, "T")
    } else if bits >= 1e9 {
        (bits / 1e9, "G")
    } else if bits >= 1e6 {
        (bits / 1e6, "M")
    } else if bits >= 1e3 {
        (bits / 1e3, "k")
    } else {
        (bits, "")
    };
    format!("{}{}", g_prec(v, 3), suf)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(vals: [&str; COL_MAX]) -> Tokens {
        Tokens {
            t: vals.map(String::from),
        }
    }

    fn out(header: bool, disabled: [bool; COL_MAX], lines: &[Tokens]) -> String {
        String::from_utf8(render(header, &disabled, lines)).expect("utf-8")
    }

    fn pool(inodes: &[u64]) -> Vec<(u64, Tokens)> {
        inodes
            .iter()
            .map(|i| (*i, line([i.to_string().as_str(); COL_MAX])))
            .collect()
    }

    /// The pairing `row()` does: a row gets the line laid out for its own inode, a row with
    /// no inode gets the next one, and nothing gets no line. The last is not a detail: with
    /// `ss -h --sql …` the run laid out no lines at all, and the old `Some(0)` fallback took
    /// `remove(0)` out of an empty `Vec` — `ss: internal error: removal index (is 0) should
    /// be < len (is 0)`, exit 70, instead of the usage text.
    #[test]
    fn a_row_gets_the_line_laid_out_for_its_inode_and_nothing_gets_no_line() {
        let p = pool(&[7, 9]);
        assert_eq!(line_for(&p, Some(9)), Some(1));
        assert_eq!(line_for(&p, Some(7)), Some(0));
        // An inode that was never laid out (the plan dropped its row) matches no line.
        assert_eq!(line_for(&p, Some(11)), None);
        // No inode: positional, the next line still in the pool.
        assert_eq!(line_for(&p, None), Some(0));
        // Nothing laid out at all: no line, and so no removal.
        assert_eq!(line_for(&[], None), None);
        assert_eq!(line_for(&[], Some(7)), None);
    }

    /// The rule, measured against `/usr/bin/ss -tln` on the same host: `Netid` hidden by
    /// `-t`, one `LISTEN` row, and the two lines iproute2 printed for it (both 65 columns).
    #[test]
    fn a_listening_row_measures_iproute2s_line() {
        let mut disabled = [false; COL_MAX];
        disabled[0] = true;
        let l = line([
            "",
            "LISTEN",
            "0     ",
            "4096  ",
            "127.0.0.1:",
            "35357",
            "0.0.0.0:",
            "*",
            "",
            "",
        ]);
        let s = out(true, disabled, &[l]);
        let mut ls = s.lines();
        assert_eq!(
            ls.next().expect("header"),
            "State  Recv-Q Send-Q Local Address:Port  Peer Address:PortProcess"
        );
        assert_eq!(
            ls.next().expect("row"),
            "LISTEN 0      4096       127.0.0.1:35357      0.0.0.0:*          "
        );
    }

    /// All five kinds on: every column is in the line, and the row is as long as the header.
    #[test]
    fn header_and_rows_are_padded_to_content() {
        let l = line([
            "tcp",
            "ESTAB",
            "0     ",
            "0     ",
            "10.0.0.1:",
            "22",
            "0.0.0.0:",
            "*",
            "",
            "",
        ]);
        let s = out(true, [false; COL_MAX], &[l]);
        let mut ls = s.lines();
        let h = ls.next().expect("header");
        let r = ls.next().expect("row");
        assert_eq!(
            h,
            "Netid State Recv-Q Send-Q Local Address:Port Peer Address:PortProcess"
        );
        assert_eq!(r.len(), h.len());
        assert_eq!(
            r.chars().filter(|c| *c != ' ').collect::<String>(),
            "tcpESTAB0010.0.0.1:220.0.0.0:*"
        );
    }

    #[test]
    fn ms_timer_formats_like_ss() {
        assert_eq!(ms_timer(0), "");
        assert_eq!(ms_timer(512), "512ms");
        assert_eq!(ms_timer(1000), "1sec");
        assert_eq!(ms_timer(1500), "1.500ms");
        assert_eq!(ms_timer(60_000), "1min");
        assert_eq!(ms_timer(90_000), "1min30sec");
        assert_eq!(ms_timer(600_000), "10min");
    }

    #[test]
    fn g_matches_c_g_formatting() {
        assert_eq!(g(0.0), "0");
        assert_eq!(g(1.0), "1");
        assert_eq!(g(0.057), "0.057");
        assert_eq!(g(1.234567), "1.23457");
        assert_eq!(g(3000.0), "3000");
        assert_eq!(g(123456.0), "123456");
        assert_eq!(g(1234567.0), "1.23457e+06");
    }

    /// `sprint_bw`: `%g` with three digits and a multiplier suffix, or `%.0f` under `-n`.
    #[test]
    fn bandwidth_formats_like_iproute2() {
        assert_eq!(bw(44_394_576_271.0, true), "44394576271");
        assert_eq!(bw(44_394_576_271.0, false), "44.4G");
        assert_eq!(bw(147_574_000_000.0, false), "148G");
        assert_eq!(bw(999.4, false), "999");
        assert_eq!(bw(2.5e12, false), "2.5T");
        assert_eq!(bw(61_000.0, false), "61k");
    }

    /// `%g` with the precision ss passes for rates, against C's rounding.
    #[test]
    fn g_prec_cuts_to_the_given_digits() {
        assert_eq!(g_prec(88.78915, 3), "88.8");
        assert_eq!(g_prec(0.00012, 3), "0.00012");
        assert_eq!(g_prec(12345.0, 3), "1.23e+04");
    }
}
