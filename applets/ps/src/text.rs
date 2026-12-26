//! `ps`'s text: procps's `show_one_proc` (`src/ps/output.c`), the layout that lets a wide
//! value steal from the next column's padding and makes the last column take the rest of
//! the line.

use crate::cols::{Align, Col, View};
use gvnix_applet_api::gnu::Tz;
use gvnix_applet_api::prelude::*;
use std::io;
use std::sync::{Arc, Mutex};

/// procps `OUTBUF_SIZE`: the line limit when nothing narrower applies.
pub const OUTBUF_SIZE: usize = 2 * 64 * 1024;

/// What `run()` learns before the first row and the formatter needs (wc's `TextWidth`
/// pattern, 04 §9: `text_formatter` is given only the invocation).
#[derive(Clone, Debug, Default)]
pub struct RunState {
    pub now_ns: i64,
    pub tz: Tz,
    pub pid_digits: usize,
    pub page_size: u64,
    /// `run()` stopped with an error: no header either.
    pub failed: bool,
    /// The group pid of the row being formatted, `0` for an ordinary one.
    ///
    /// `-L`/`-T`/`H` (0.1.4) prints one row per thread, whose `ProcInfo::pid` is the
    /// thread's own id (api-0.114), but procps shows the **group's** pid in the `PID`
    /// column (card §7.8). The schema carries no thread id, so `run()` sets this beside
    /// each row and the `PID` column reads it here, while `lwp`/`spid`/`tid` read the
    /// row's own pid. The formatter runs inside `emit` (04 §9), so the cell is always
    /// the row being formatted.
    pub tgid: u32,
    /// Seconds since the row's process started, as procps's `TIME_ELAPSED` reads it (0.1.6):
    /// `boot_tics` = `/proc/uptime` × hertz, truncated, then `(boot_tics - start_time) /
    /// hertz` truncated, and 0 when the process is not older than that. Set by `run()`
    /// beside every row, as `tgid` is (the row carries the start as an instant, not ticks).
    pub elapsed: u64,
}

#[derive(Clone, Debug, Default)]
pub struct Shared(Arc<Mutex<RunState>>);

impl Shared {
    pub fn set(&self, s: RunState) {
        *self.0.lock().unwrap_or_else(|p| p.into_inner()) = s;
    }
    pub fn get(&self) -> RunState {
        self.0.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }
}

/// The column widths after `PIDMAX`.
fn width(c: &Col, st: &RunState) -> usize {
    if c.pidmax {
        c.width.max(st.pid_digits)
    } else {
        c.width
    }
}

/// procps `check_header_width` (`src/ps/output.c:2116-2165`): the line runs to the first
/// multiple of the terminal width that is at least `total` — the sum of the columns' widths
/// plus one separating space each, a **last** `CF_UNLIMITED` column counted as 3 (its
/// declared 27 is a suggestion procps drops for the total), the first column counting no
/// leading space. When the fixed columns do not fit, a `-f`/`-l`/`u` line runs past the
/// width to that multiple (measured 2026-12-07: `-efl` total 82 → 100 at 50, 160 at 80;
/// `aux` total 70 → 74 at 70, because the header is not cut).
///
/// procps also gives a `CF_SIGNAL` column its full 16-character width in the total
/// (`SIGNAL_NAME_WIDTH`); gvnix has no signal column, so that case is not ported.
pub fn active_cols(screen_cols: usize, cols: &[&'static Col], st: &RunState) -> usize {
    let mut total = 0usize;
    let mut was_normal = 0usize;
    for (k, col) in cols.iter().enumerate() {
        let w = width(col, st);
        let last = k + 1 == cols.len();
        total += if last && matches!(col.align, Align::Unlimited) {
            3
        } else {
            w
        };
        total += was_normal;
        was_normal = 1;
    }
    let mut i = 1usize;
    loop {
        let ac = screen_cols.saturating_mul(i);
        if ac >= total || ac >= OUTBUF_SIZE / 2 {
            return ac;
        }
        i += 1;
    }
}

/// One line: `cells` are the column texts. `header` says they are the header names: a
/// header cell is written whole (procps `show_one_proc(NULL, fmt)` formats the name with
/// `snprintf(outbuf, OUTBUF_SIZE, "%s", fmt->name)`, never `max_rightward`), but the last
/// column still loses it when the line has run out of room (`outbuf[1] = '\0'`).
pub fn line(
    cols: &[&'static Col],
    cells: &[String],
    st: &RunState,
    active_cols: usize,
    header: bool,
) -> String {
    let mut out = String::new();
    let mut correct = 0usize; // where we should be
    let mut actual = 0usize; // where we are
    let mut dospace = 0usize;
    let n = cols.len();
    for (k, (col, cell)) in cols.iter().zip(cells).enumerate() {
        let last = k + 1 == n;
        let w = width(col, st);
        let tmpspace;
        let max_rightward = if !last {
            tmpspace = 0;
            w
        } else {
            let t = correct as isize - actual as isize;
            if t < 1 {
                tmpspace = dospace;
                active_cols.saturating_sub(actual + tmpspace)
            } else {
                tmpspace = t as usize;
                active_cols.saturating_sub(correct.max(actual))
            }
        };
        let max_rightward = max_rightward.min(OUTBUF_SIZE - 1);
        // the text, cut where procps cuts it
        let mut text: String = cell.clone();
        let cells_of = |s: &str| s.chars().count();
        match col.align {
            Align::Unlimited | Align::Wchan => {
                if !header && cells_of(&text) > max_rightward {
                    text = text.chars().take(max_rightward).collect();
                }
                if active_cols.saturating_sub(actual + tmpspace) < 1 {
                    text = text.chars().take(1).collect();
                }
            }
            Align::User => {
                if !header && cells_of(&text) > max_rightward && max_rightward >= 1 {
                    text = text.chars().take(max_rightward - 1).collect::<String>() + "+";
                }
            }
            _ => {}
        }
        let amount = cells_of(&text);
        let leftpad = match col.align {
            Align::Right => w.saturating_sub(amount),
            _ => 0,
        };
        let mut space = (correct as isize - actual as isize + leftpad as isize).max(0) as usize;
        if (correct as isize - actual as isize + leftpad as isize) < 1 {
            space = dospace;
        }
        out.extend(std::iter::repeat_n(' ', space));
        out.push_str(&text);
        if last {
            out.push('\n');
            break;
        }
        actual += space + amount;
        correct += w + 1;
        dospace = 1;
    }
    out
}

/// The text of a `ps` run.
pub struct PsText {
    cols: Vec<&'static Col>,
    headers: Vec<String>,
    show_header: bool,
    /// The terminal width (`PsArgs::columns`); the line runs to `active_cols()` of it.
    screen_cols: usize,
    state: Shared,
}

impl PsText {
    pub fn new(a: &crate::args::PsArgs) -> PsText {
        PsText {
            cols: a.cols.iter().map(|(c, _)| *c).collect(),
            headers: a.cols.iter().map(|(_, h)| h.clone()).collect(),
            // procps: no header line when every column's header is empty (`-o pid=`)
            show_header: a.headers && a.cols.iter().any(|(_, h)| !h.is_empty()),
            screen_cols: a.columns,
            state: a.state.clone(),
        }
    }

    pub fn header_line(&self) -> String {
        let st = self.state.get();
        let ac = active_cols(self.screen_cols, &self.cols, &st);
        line(&self.cols, &self.headers, &st, ac, true)
    }

    pub fn row_line(&self, r: &RowRef<'_>) -> String {
        let st = self.state.get();
        let v = View { row: r };
        let cells: Vec<String> = self.cols.iter().map(|c| c.cell(&v, &st)).collect();
        let ac = active_cols(self.screen_cols, &self.cols, &st);
        line(&self.cols, &cells, &st, ac, false)
    }
}

impl TextFormatter for PsText {
    fn shown_fields(&self) -> Vec<&str> {
        // the first is what the column shows, the rest what it is worked out from
        let first = |c: &&'static Col| c.fields.first().copied();
        self.cols.iter().filter_map(first).collect()
    }

    fn header(&mut self, w: &mut TextWriter<'_>) -> io::Result<()> {
        if self.show_header {
            w.write_all(self.header_line().as_bytes())?;
        }
        Ok(())
    }

    fn row(&mut self, r: &RowRef<'_>, w: &mut TextWriter<'_>) -> io::Result<()> {
        w.write_all(self.row_line(r).as_bytes())
    }

    /// procps prints the header even when no process is selected (`show_one_proc(-1)`).
    fn header_without_rows(&self) -> bool {
        !self.state.get().failed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cols::find;

    fn st() -> RunState {
        RunState {
            pid_digits: 7,
            page_size: 4096,
            ..Default::default()
        }
    }

    fn l(keys: &[&str], cells: &[&str]) -> String {
        let cols: Vec<&'static Col> = keys.iter().map(|k| find(k).unwrap()).collect();
        let cells: Vec<String> = cells.iter().map(|s| s.to_string()).collect();
        line(&cols, &cells, &st(), OUTBUF_SIZE, false)
    }

    #[test]
    fn the_default_header_is_procps() {
        assert_eq!(
            l(
                &["pid", "tname", "time", "ucmd"],
                &["PID", "TTY", "TIME", "CMD"]
            ),
            "    PID TTY          TIME CMD\n"
        );
        assert_eq!(
            l(
                &["pid", "tname", "time", "ucmd"],
                &["1921", "?", "00:00:00", "perl"]
            ),
            "   1921 ?        00:00:00 perl\n"
        );
    }

    #[test]
    fn aux_and_l_layouts() {
        assert_eq!(
            l(
                &[
                    "user",
                    "pid",
                    "pcpu",
                    "pmem",
                    "vsz",
                    "rss",
                    "tname",
                    "stat",
                    "start_time",
                    "bsdtime",
                    "args"
                ],
                &[
                    "USER", "PID", "%CPU", "%MEM", "VSZ", "RSS", "TTY", "STAT", "START", "TIME",
                    "COMMAND"
                ]
            ),
            "USER         PID %CPU %MEM    VSZ   RSS TTY      STAT START   TIME COMMAND\n"
        );
        assert_eq!(
            l(
                &[
                    "user",
                    "pid",
                    "pcpu",
                    "pmem",
                    "vsz",
                    "rss",
                    "tname",
                    "stat",
                    "start_time",
                    "bsdtime",
                    "args"
                ],
                &[
                    "root",
                    "1",
                    "0.0",
                    " 0.0",
                    "23112",
                    "14328",
                    "?",
                    "Ss",
                    "09:35",
                    "  0:13",
                    "/sbin/init"
                ]
            ),
            "root           1  0.0  0.0  23112 14328 ?        Ss   09:35   0:13 /sbin/init\n"
        );
        assert_eq!(
            l(
                &[
                    "f", "s", "uid", "pid", "ppid", "c", "opri", "ni", "addr_1", "sz", "wchan",
                    "tname", "time", "ucmd"
                ],
                &[
                    "F", "S", "UID", "PID", "PPID", "C", "PRI", "NI", "ADDR", "SZ", "WCHAN", "TTY",
                    "TIME", "CMD"
                ]
            ),
            "F S   UID     PID    PPID  C PRI  NI ADDR SZ WCHAN  TTY          TIME CMD\n"
        );
    }

    /// The invocation the pty measurements used, with this test's `ParseCtx`.
    fn parse_on(
        words: &[&str],
        size: Option<(u16, u16)>,
        columns: Option<&str>,
    ) -> crate::args::PsArgs {
        let mut c = ParseCtx {
            args: words.iter().map(|s| std::ffi::OsString::from(*s)).collect(),
            stdout_tty: true,
            term_size: size,
            ..Default::default()
        };
        if let Some(v) = columns {
            c.env.insert("COLUMNS".into(), v.into());
        }
        let m = crate::args::command()
            .get_matches_from(std::iter::once("ps").chain(words.iter().copied()));
        crate::args::parse(&m, &c).expect("parse never fails")
    }

    /// The length of one rendered line (without its `\n`).
    fn len_of(a: &crate::args::PsArgs, cells: &[String], header: bool) -> usize {
        let cols: Vec<&'static Col> = a.cols.iter().map(|(c, _)| *c).collect();
        let st = st();
        let ac = active_cols(a.columns, &cols, &st);
        line(&cols, cells, &st, ac, header)
            .trim_end_matches('\n')
            .chars()
            .count()
    }

    /// procps-ng 4.0.4 measured on ptys 2026-12-07 (job 240; `script -qc 'stty cols N
    /// rows 24; env -u COLUMNS ps …'`, max line length): a `-f`/`-l`/`u` line runs past a
    /// terminal narrower than its fixed columns, to the first multiple of the width that
    /// covers them (`check_header_width`), and the header is never cut.
    #[test]
    fn a_narrow_terminal_lets_fixed_formats_run_to_the_next_multiple() {
        let long = "x".repeat(300);
        let efl = [
            "4", "S", "root", "1", "0", "0", "80", "0", "-", "6339", "-", "Dec04", "?", "00:05:05",
        ];
        let aux = [
            "root", "1", "0.0", " 0.0", "23112", "14328", "?", "Ss", "09:35", "  0:13",
        ];
        let efl_hdr = [
            "F", "S", "UID", "PID", "PPID", "C", "PRI", "NI", "ADDR", "SZ", "WCHAN", "STIME",
            "TTY", "TIME", "CMD",
        ];
        let aux_hdr = [
            "USER", "PID", "%CPU", "%MEM", "VSZ", "RSS", "TTY", "STAT", "START", "TIME", "COMMAND",
        ];
        // a header: the names as strings; a data row: the fixed cells, then a command
        // line long enough to be cut
        let cells =
            |parts: &[&str]| -> Vec<String> { parts.iter().copied().map(str::to_string).collect() };
        let row = |parts: &[&str]| -> Vec<String> {
            cells(parts).into_iter().chain([long.clone()]).collect()
        };

        // 50x24, `ps -efl`: procps 100 (total 82 → 2×50); header "…TIME CMD" is 82.
        let a = parse_on(&["-efl"], Some((50, 24)), None);
        assert_eq!(len_of(&a, &row(&efl), false), 100);
        assert_eq!(len_of(&a, &cells(&efl_hdr), true), 82);

        // 50x24, `ps aux`: procps 100 (total 70 → 2×50), header 74.
        let a = parse_on(&["aux"], Some((50, 24)), None);
        assert_eq!(len_of(&a, &row(&aux), false), 100);
        assert_eq!(len_of(&a, &cells(&aux_hdr), true), 74);

        // 120x24 with COLUMNS=70, `ps -efl`: procps 140 (2×70).
        let a = parse_on(&["-efl"], Some((120, 24)), Some("70"));
        assert_eq!(len_of(&a, &row(&efl), false), 140);

        // 120x24 with COLUMNS=70, `ps aux`: procps 74 — the data stops at 70, the header
        // "COMMAND" is written whole and runs past it.
        let a = parse_on(&["aux"], Some((120, 24)), Some("70"));
        assert_eq!(len_of(&a, &row(&aux), false), 70);
        assert_eq!(len_of(&a, &cells(&aux_hdr), true), 74);

        // No terminal size (TIOCGWINSZ says 0x0): the width is 80, `ps -efl` → 160.
        let a = parse_on(&["-efl"], None, None);
        assert_eq!(len_of(&a, &row(&efl), false), 160);

        // `ps -eo pid,args`: the fixed part is 11, so the line is exactly the width —
        // already right before this change and still.
        let a = parse_on(&["-eo", "pid,args"], Some((50, 24)), None);
        assert_eq!(len_of(&a, &row(&["1"]), false), 50);
        let a = parse_on(&["-eo", "pid,args"], Some((120, 24)), Some("70"));
        assert_eq!(len_of(&a, &row(&["1"]), false), 70);
    }

    /// The total `check_header_width` sums, per format (job 240): `-efl` 82, `aux` 70,
    /// `-eo pid,args` 11 — the values the multiples above are taken of.
    #[test]
    fn the_totals_are_procps_sums() {
        let efl = parse_on(&["-efl"], Some((50, 24)), None);
        let aux = parse_on(&["aux"], Some((50, 24)), None);
        let pa = parse_on(&["-eo", "pid,args"], Some((50, 24)), None);
        let st = st();
        let total = |a: &crate::args::PsArgs| -> usize {
            let cols: Vec<&'static Col> = a.cols.iter().map(|(c, _)| *c).collect();
            // active_cols(1, …) is the smallest multiple of 1 ≥ total: the total itself.
            active_cols(1, &cols, &st)
        };
        assert_eq!(total(&efl), 82);
        assert_eq!(total(&aux), 70);
        assert_eq!(total(&pa), 11);
    }
}
