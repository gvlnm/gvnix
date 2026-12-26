//! procps's columns (`src/ps/output.c`, `format_array`): the key, header, width, alignment,
//! the `proc.process@1` fields each one reads, and its `pr_*` formatting.

use crate::text::RunState;
use gvnix_applet_api::gnu::{Tz, format_gnu_time};
use gvnix_applet_api::prelude::*;
use gvnix_applet_api::procs::PROCESS;

/// The `PID` cell of the row in hand: the group pid on a thread row, its own pid else
/// (`RunState::tgid`, set by `run()` beside every row).
fn pid_cell(v: &View<'_>, st: &RunState) -> String {
    if st.tgid != 0 {
        st.tgid.to_string()
    } else {
        v.u("pid").to_string()
    }
}

/// procps's `CF_*` justification.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Right,
    Left,
    /// `CF_USER`: left, and too long a name ends in `+` (or shows the number).
    User,
    /// `CF_UNLIMITED`: the last column takes the rest of the line.
    Unlimited,
    /// `CF_WCHAN`: left, cut to the column.
    Wchan,
}

/// One column.
pub struct Col {
    pub key: &'static str,
    pub header: &'static str,
    pub width: usize,
    /// `PIDMAX`: at least as wide as the digits of `kernel.pid_max`.
    pub pidmax: bool,
    pub align: Align,
    /// The fields of `proc.process@1` it reads (the presence mask, card §4.1).
    pub fields: &'static [&'static str],
    pub fmt: fn(&View<'_>, &RunState) -> String,
}

impl Col {
    /// The cell's text. What this system does not have is `?` for the terminal and `-` for the
    /// rest, never a 0 that would be read as a value; so is a user that may not be asked for.
    pub fn cell(&self, v: &View<'_>, st: &RunState) -> String {
        let here = PlatformSet::current();
        let s = PROCESS::schema();
        let known = |n: &str| {
            s.field_id(n)
                .and_then(|i| s.fields.get(i as usize))
                .is_none_or(|f| f.platforms.contains(here))
        };
        match self.fields.first() {
            Some(&"tty") if !known("tty") => "?".into(),
            Some(f) if !known(f) => "-".into(),
            Some(f @ (&"uid" | &"user" | &"euid" | &"euser")) if v.is_null(f) => "-".into(),
            _ => (self.fmt)(v, st),
        }
    }
}

impl std::fmt::Debug for Col {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.key)
    }
}

/// A row's values by field name.
pub struct View<'a> {
    pub row: &'a RowRef<'a>,
}

impl View<'_> {
    fn v(&self, name: &str) -> &Value {
        self.row.get_named(name).unwrap_or(&Value::Absent)
    }
    pub fn u(&self, name: &str) -> u64 {
        match self.v(name) {
            Value::U64(n) => *n,
            Value::I64(n) => *n as u64,
            _ => 0,
        }
    }
    pub fn i(&self, name: &str) -> i64 {
        match self.v(name) {
            Value::I64(n) => *n,
            Value::U64(n) => *n as i64,
            Value::Time(n) | Value::Dur(n) => *n,
            _ => 0,
        }
    }
    pub fn f(&self, name: &str) -> f64 {
        match self.v(name) {
            Value::F64(n) => *n,
            _ => 0.0,
        }
    }
    pub fn s(&self, name: &str) -> String {
        match self.v(name) {
            Value::Str(s) => s.to_string(),
            Value::Bytes(b) => String::from_utf8_lossy(b).into_owned(), // lint: allow(lossy) display text, escaped below
            Value::U64(n) => n.to_string(),
            _ => String::new(),
        }
    }
    pub fn is_null(&self, name: &str) -> bool {
        matches!(self.v(name), Value::Null | Value::Absent)
    }
    /// `args`, escaped and joined by blanks (procps `escape_str` over the command line).
    pub fn args(&self) -> String {
        let Value::List(l) = self.v("args") else {
            return String::new();
        };
        let parts: Vec<String> = l
            .iter()
            .map(|a| match a {
                Value::Str(s) => s.to_string(),
                Value::Bytes(b) => String::from_utf8_lossy(b).into_owned(), // lint: allow(lossy) display text, escaped below
                _ => String::new(),
            })
            .collect();
        parts.join(" ")
    }
}

/// procps `escape_str`: control characters print as `?`.
pub fn escape(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_control() { '?' } else { c })
        .collect()
}

fn cmdline(v: &View<'_>) -> String {
    // procps `read_unvectored`: the arguments joined by blanks, a newline is a blank too;
    // then `escape_str` (other control characters print as `?`)
    let a = v.args().replace('\n', " ");
    if !a.is_empty() {
        return escape(&a);
    }
    // procps's readproc: an empty command line shows `[comm]`, a zombie's with `<defunct>`
    let comm = escape(&v.s("comm"));
    if v.s("state") == "Z" {
        format!("[{comm}] <defunct>")
    } else {
        format!("[{comm}]")
    }
}

/// `pr_time`: `[DD-]HH:MM:SS` of CPU time.
fn time(v: &View<'_>, _: &RunState) -> String {
    let t = (v.i("cputime").max(0) / 1_000_000_000) as u64;
    let (ss, mm, hh, dd) = (t % 60, (t / 60) % 60, (t / 3600) % 24, t / 86_400);
    if dd > 0 {
        format!("{dd}-{hh:02}:{mm:02}:{ss:02}")
    } else {
        format!("{hh:02}:{mm:02}:{ss:02}")
    }
}

/// `pr_etime`: `[[DD-]HH:]MM:SS` of the time since the process started (0.1.6).
fn etime(_: &View<'_>, st: &RunState) -> String {
    let t = st.elapsed;
    let (ss, mm, hh, dd) = (t % 60, (t / 60) % 60, (t / 3600) % 24, t / 86_400);
    let mut out = String::new();
    if dd > 0 {
        out.push_str(&format!("{dd}-"));
    }
    if dd > 0 || hh > 0 {
        out.push_str(&format!("{hh:02}:"));
    }
    out.push_str(&format!("{mm:02}:{ss:02}"));
    out
}

/// `pr_bsdtime`: `M:SS`, minutes 3 wide.
fn bsdtime(v: &View<'_>, _: &RunState) -> String {
    let u = (v.i("cputime").max(0) / 1_000_000_000) as u64;
    format!("{:3}:{:02}", u / 60, u % 60)
}

/// The calendar day of an instant, in the zone of **that instant**: its epoch days, shifted
/// by `Tz::offset_at` (api-0.92). One offset for every instant (the pilot's `offset_secs`)
/// is wrong across a zone's own change: the two days being compared are then read with
/// different clocks. procps compares the two `localtime(3)` structs' `tm_yday`; the shifted
/// day number is the same test.
pub fn local_day(tz: Tz, ns: i64) -> i64 {
    let secs = ns.div_euclid(1_000_000_000);
    (secs + i64::from(tz.offset_at(secs))).div_euclid(86_400)
}

/// Which of procps's three `pr_stime` forms prints a start time: the same local day is
/// `HH:MM`, the same year `MonDD`, an earlier year `YYYY` (`output.c`: `tm_yday`,
/// `tm_year`). Both instants are asked in their own zone, at their own instant.
fn stime_format(tz: Tz, now_ns: i64, start_ns: i64) -> &'static str {
    let year = |ns: i64| format_gnu_time("%Y", ns, tz);
    if year(start_ns) != year(now_ns) {
        "%Y"
    } else if local_day(tz, start_ns) != local_day(tz, now_ns) {
        "%b%d"
    } else {
        "%H:%M"
    }
}

/// `pr_stime`: `HH:MM` today, `MonDD` this year, `YYYY` before.
fn stime(v: &View<'_>, st: &RunState) -> String {
    let start = v.i("start");
    format_gnu_time(stime_format(st.tz, st.now_ns, start), start, st.tz)
}

/// `pr_lstart`: the start in full, procps's `DEFAULT_LSTART_FORMAT`.
fn lstart(v: &View<'_>, st: &RunState) -> String {
    format_gnu_time("%a %b %e %H:%M:%S %Y", v.i("start"), st.tz)
}

/// `pr_start`: `ctime()` from character 11 while the start is under a day old (`HH:MM:SS`),
/// and from character 4 after that (`  Mon DD`), 8 wide. procps patches the `ctime()`
/// blanks at 8 and 11 to `0` first, which is what `%d` writes; the seconds are read at the
/// start's own instant, so the zone decides them (api-0.92).
fn start(v: &View<'_>, st: &RunState) -> String {
    let secs = v.i("start").div_euclid(1_000_000_000);
    let s = format_gnu_time("%a %b %d %H:%M:%S %Y", v.i("start"), st.tz);
    let part = |at: usize, n: usize| s.chars().skip(at).take(n).collect::<String>();
    if secs + 86_400 > st.now_ns.div_euclid(1_000_000_000) {
        part(11, 8)
    } else {
        format!("  {}", part(4, 6))
    }
}

/// `pr_bsdstart`: `ctime()` from character 4 (over a day ago) or 10, 6 wide.
fn bsdstart(v: &View<'_>, st: &RunState) -> String {
    bsdstart_at(st.tz, st.now_ns, v.i("start"))
}

/// `pr_bsdstart`'s text for one pair of instants. procps decides the form from **whole
/// seconds**, never from a fraction: it truncates each instant first — `start_seconds =
/// boot_time + start_ticks / Hertz` and `seconds_since_1970 = time(NULL)`, both integers —
/// and takes the date form when `seconds_since_1970 - start_seconds > 86400` (`output.c`).
/// A day's boundary is therefore one second wide: with a start at 1000.9 s and now at
/// 87401.0 s procps sees 86401 and prints `Mar  7`; the difference of the nanosecond
/// instants is 86400.1, and truncating *that* would keep the clock form for a second. Same
/// whole seconds as `fn start` (`pr_start`) and `local_day` compare.
fn bsdstart_at(tz: Tz, now_ns: i64, start_ns: i64) -> String {
    let ago = (now_ns.div_euclid(1_000_000_000) - start_ns.div_euclid(1_000_000_000)).max(0);
    let s = if ago > 86_400 {
        format_gnu_time("%b %e", start_ns, tz)
    } else {
        format!(" {}", format_gnu_time("%H:%M", start_ns, tz))
    };
    s.chars().take(6).collect()
}

/// `pr_pcpu`: tenths, `99.9` at most as `a.b`, then whole numbers.
fn pcpu(v: &View<'_>, _: &RunState) -> String {
    let x = (v.f("pcpu") * 10.0 + 1e-9).floor() as u64;
    if x > 999 {
        format!("{}", x / 10)
    } else {
        format!("{}.{}", x / 10, x % 10)
    }
}

/// `pr_c`: whole percent, at most 99.
fn c(v: &View<'_>, _: &RunState) -> String {
    let x = ((v.f("pcpu") + 1e-9).floor() as u64).min(99);
    format!("{x:2}")
}

/// `pr_pmem`: tenths, at most 99.9.
fn pmem(v: &View<'_>, _: &RunState) -> String {
    let x = ((v.f("pmem") * 10.0 + 1e-9).floor() as u64).min(999);
    format!("{:2}.{}", x / 10, x % 10)
}

/// `pr_stat`: the state and its BSD flags.
fn stat(v: &View<'_>, _: &RunState) -> String {
    let mut s = v.s("state");
    let nice = v.i("nice");
    if nice < 0 {
        s.push('<');
    }
    if nice > 0 {
        s.push('N');
    }
    if v.u("locked") > 0 {
        s.push('L');
    }
    if v.u("sid") == v.u("pid") {
        s.push('s');
    }
    if v.u("threads") > 1 {
        s.push('l');
    }
    if v.i("tpgid") >= 0 && v.i("tpgid") as u64 == v.u("pgid") {
        s.push('+');
    }
    s
}

/// `pr_nice`: `-` for the real-time and deadline classes.
fn nice(v: &View<'_>, _: &RunState) -> String {
    match v.u("policy") {
        0 | 3 => v.i("nice").to_string(),
        _ if v.is_null("policy") => v.i("nice").to_string(),
        _ => "-".into(),
    }
}

/// A user or group name (`do_pr_name`); the number when it has none.
fn name_of(v: &View<'_>, field: &str) -> String {
    escape(&v.s(field))
}

macro_rules! col {
    ($key:literal, $hdr:literal, $w:literal, $pm:literal, $al:ident, [$($f:literal),*], $fmt:expr) => {
        Col {
            key: $key,
            header: $hdr,
            width: $w,
            pidmax: $pm,
            align: Align::$al,
            fields: &[$($f),*],
            fmt: $fmt,
        }
    };
}

/// The columns `ps` knows, by procps key; aliases are separate rows, as in `format_array`.
pub static COLS: &[Col] = &[
    col!("pid", "PID", 5, true, Right, ["pid"], pid_cell),
    // The thread ids of `ps -L`/`-T`/`H` and `-o lwp,spid,tid` (0.1.4). A thread row's
    // `pid` is the thread's own id (api-0.114), so each reads it directly; without
    // `-L`/`-T`/`H` a row is the process, whose main thread id is its pid.
    // procps: `CF_RIGHT|CF_PIDMAX`, 4 wide.
    col!("lwp", "LWP", 4, true, Right, ["pid"], |v, _| v
        .u("pid")
        .to_string()),
    col!("spid", "SPID", 4, true, Right, ["pid"], |v, _| v
        .u("pid")
        .to_string()),
    col!("tid", "TID", 4, true, Right, ["pid"], |v, _| v
        .u("pid")
        .to_string()),
    col!("ppid", "PPID", 5, true, Right, ["ppid"], |v, _| v
        .u("ppid")
        .to_string()),
    col!("pgid", "PGID", 5, true, Right, ["pgid"], |v, _| v
        .u("pgid")
        .to_string()),
    col!("pgrp", "PGRP", 5, true, Right, ["pgid"], |v, _| v
        .u("pgid")
        .to_string()),
    col!("sid", "SID", 5, true, Right, ["sid"], |v, _| v
        .u("sid")
        .to_string()),
    col!("sess", "SESS", 5, true, Right, ["sid"], |v, _| v
        .u("sid")
        .to_string()),
    col!("tpgid", "TPGID", 5, true, Right, ["tpgid"], |v, _| v
        .i("tpgid")
        .to_string()),
    col!("tname", "TTY", 8, false, Left, ["tty"], |v, _| tty(v)),
    col!("tty", "TT", 8, false, Left, ["tty"], |v, _| tty(v)),
    col!("tt", "TT", 8, false, Left, ["tty"], |v, _| tty(v)),
    col!("uid", "UID", 5, false, Right, ["euid"], |v, _| v
        .u("euid")
        .to_string()),
    col!("euid", "EUID", 5, false, Right, ["euid"], |v, _| v
        .u("euid")
        .to_string()),
    col!("ruid", "RUID", 5, false, Right, ["uid"], |v, _| v
        .u("uid")
        .to_string()),
    col!("gid", "GID", 5, false, Right, ["egid"], |v, _| v
        .u("egid")
        .to_string()),
    col!("egid", "EGID", 5, false, Right, ["egid"], |v, _| v
        .u("egid")
        .to_string()),
    col!("rgid", "RGID", 5, false, Right, ["gid"], |v, _| v
        .u("gid")
        .to_string()),
    col!(
        "uid_hack",
        "UID",
        8,
        false,
        User,
        ["euser"],
        |v, _| name_of(v, "euser")
    ),
    col!("user", "USER", 8, false, User, ["euser"], |v, _| name_of(
        v, "euser"
    )),
    col!("euser", "EUSER", 8, false, User, ["euser"], |v, _| name_of(
        v, "euser"
    )),
    col!("uname", "USER", 8, false, User, ["euser"], |v, _| name_of(
        v, "euser"
    )),
    col!("ruser", "RUSER", 8, false, User, ["user"], |v, _| name_of(
        v, "user"
    )),
    col!(
        "group",
        "GROUP",
        8,
        false,
        User,
        ["egroup"],
        |v, _| name_of(v, "egroup")
    ),
    col!("egroup", "EGROUP", 8, false, User, ["egroup"], |v, _| {
        name_of(v, "egroup")
    }),
    col!("rgroup", "RGROUP", 8, false, User, ["group"], |v, _| {
        name_of(v, "group")
    }),
    col!("c", "C", 2, false, Right, ["pcpu"], c),
    col!("pcpu", "%CPU", 4, false, Right, ["pcpu"], pcpu),
    col!("%cpu", "%CPU", 4, false, Right, ["pcpu"], pcpu),
    col!("pmem", "%MEM", 4, false, Right, ["pmem"], pmem),
    col!("%mem", "%MEM", 4, false, Right, ["pmem"], pmem),
    col!("vsz", "VSZ", 6, false, Right, ["vsz"], |v, _| (v.u("vsz")
        / 1024)
        .to_string()),
    col!("vsize", "VSZ", 6, false, Right, ["vsz"], |v, _| (v
        .u("vsz")
        / 1024)
        .to_string()),
    col!("rss", "RSS", 5, false, Right, ["rss"], |v, _| (v.u("rss")
        / 1024)
        .to_string()),
    col!("rssize", "RSS", 5, false, Right, ["rss"], |v, _| (v
        .u("rss")
        / 1024)
        .to_string()),
    col!("rsz", "RSZ", 5, false, Right, ["rss"], |v, _| (v.u("rss")
        / 1024)
        .to_string()),
    col!("sz", "SZ", 5, false, Right, ["vsz"], |v, st| (v.u("vsz")
        / st.page_size.max(1))
    .to_string()),
    col!("psr", "PSR", 3, false, Right, ["psr"], |v, _| v
        .u("psr")
        .to_string()),
    col!("nlwp", "NLWP", 4, false, Right, ["threads"], |v, _| v
        .u("threads")
        .to_string()),
    col!("thcount", "THCNT", 5, false, Right, ["threads"], |v, _| v
        .u("threads")
        .to_string()),
    col!("lstart", "STARTED", 24, false, Right, ["start"], lstart),
    col!("start", "STARTED", 8, false, Right, ["start"], start),
    col!("stime", "STIME", 5, false, Right, ["start"], stime),
    col!("start_time", "START", 5, false, Right, ["start"], stime),
    col!("bsdstart", "START", 6, false, Right, ["start"], bsdstart),
    col!("time", "TIME", 8, false, Right, ["cputime"], time),
    col!("cputime", "TIME", 8, false, Right, ["cputime"], time),
    col!("bsdtime", "TIME", 6, false, Right, ["cputime"], bsdtime),
    col!("etime", "ELAPSED", 11, false, Right, ["start"], etime),
    col!("etimes", "ELAPSED", 7, false, Right, ["start"], |_, st| st
        .elapsed
        .to_string()),
    col!(
        "args",
        "COMMAND",
        27,
        false,
        Unlimited,
        ["args", "comm", "state"],
        |v, _| cmdline(v)
    ),
    col!(
        "cmd",
        "CMD",
        27,
        false,
        Unlimited,
        ["args", "comm", "state"],
        |v, _| cmdline(v)
    ),
    col!(
        "command",
        "COMMAND",
        27,
        false,
        Unlimited,
        ["args", "comm", "state"],
        |v, _| cmdline(v)
    ),
    col!("comm", "COMMAND", 15, false, Unlimited, ["comm"], |v, _| {
        escape(&v.s("comm"))
    }),
    col!(
        "ucmd",
        "CMD",
        15,
        false,
        Unlimited,
        ["comm"],
        |v, _| escape(&v.s("comm"))
    ),
    col!(
        "ucomm",
        "COMMAND",
        15,
        false,
        Unlimited,
        ["comm"],
        |v, _| escape(&v.s("comm"))
    ),
    col!(
        "exe",
        "EXE",
        27,
        false,
        Unlimited,
        ["exe"],
        |v, _| if v.is_null("exe") {
            "-".into()
        } else {
            escape(&v.s("exe"))
        }
    ),
    col!(
        "stat",
        "STAT",
        4,
        false,
        Left,
        [
            "state", "nice", "locked", "sid", "pid", "threads", "pgid", "tpgid"
        ],
        stat
    ),
    col!("s", "S", 1, false, Left, ["state"], |v, _| v.s("state")),
    col!("state", "S", 1, false, Left, ["state"], |v, _| v.s("state")),
    col!("f", "F", 1, false, Right, ["flags"], |v, _| format!(
        "{:o}",
        (v.u("flags") >> 6) & 7
    )),
    col!("flag", "F", 1, false, Right, ["flags"], |v, _| format!(
        "{:o}",
        (v.u("flags") >> 6) & 7
    )),
    col!("flags", "F", 1, false, Right, ["flags"], |v, _| format!(
        "{:o}",
        (v.u("flags") >> 6) & 7
    )),
    col!("pri", "PRI", 3, false, Right, ["priority"], |v, _| (39
        - v.i("priority"))
    .to_string()),
    col!("opri", "PRI", 3, false, Right, ["priority"], |v, _| (60
        + v.i("priority"))
    .to_string()),
    col!("priority", "PRI", 3, false, Right, ["priority"], |v, _| v
        .i("priority")
        .to_string()),
    col!("ni", "NI", 3, false, Right, ["nice", "policy"], nice),
    col!("nice", "NI", 3, false, Right, ["nice", "policy"], nice),
    col!("addr_1", "ADDR", 1, false, Left, [], |_, _| "-".into()),
    col!("addr", "ADDR", 4, false, Right, [], |_, _| "-".into()),
    col!(
        "wchan",
        "WCHAN",
        6,
        false,
        Wchan,
        ["wchan", "state"],
        |v, _| {
            let w = v.s("wchan");
            if w.is_empty() || v.s("state") == "Z" {
                "-".into()
            } else {
                w
            }
        }
    ),
];

fn tty(v: &View<'_>) -> String {
    if v.is_null("tty") {
        "?".into()
    } else {
        v.s("tty")
    }
}

pub fn find(key: &str) -> Option<&'static Col> {
    COLS.iter().find(|c| c.key == key)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    /// The pinned zone files every golden and differential run gets (`xtask`'s `TZDIR`).
    const TZDIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../vendor/tzdata/2026f");

    fn zone(name: &str) -> Tz {
        Tz::from_env(Some(OsStr::new(name)), Some(OsStr::new(TZDIR)))
    }

    /// `pr_stime`'s three forms are chosen from the two local times. New York springs
    /// forward on 2026-03-08 at 07:00 UTC, so `now` sits in EDT and the two starts, a
    /// minute apart across local midnight, sit in EST: an hour of offset between them.
    const NOW: i64 = 1_772_971_200; // 2026-03-08 12:00 UTC = 08:00 EDT
    const BEFORE: i64 = 1_772_945_940; // 2026-03-08 04:59 UTC = Mar 7 23:59 EST
    const AFTER: i64 = 1_772_946_060; // 2026-03-08 05:01 UTC = Mar 8 00:01 EST

    fn ns(secs: i64) -> i64 {
        secs * 1_000_000_000
    }

    #[test]
    fn stime_reads_each_instant_in_its_own_zone_across_a_dst_change() {
        let ny = zone("America/New_York");
        assert_eq!(ny.offset_at(NOW), -14_400, "EDT at `now`");
        assert_eq!(ny.offset_at(BEFORE), -18_000, "EST before the change");

        // The start just after local midnight is on today: `HH:MM`. The one just before it
        // is yesterday: `MonDD`, and it is the *start's* offset that says so.
        assert_eq!(local_day(ny, ns(AFTER)), local_day(ny, ns(NOW)));
        assert_ne!(local_day(ny, ns(BEFORE)), local_day(ny, ns(NOW)));
        assert_eq!(stime_format(ny, ns(NOW), ns(AFTER)), "%H:%M");
        assert_eq!(
            format_gnu_time(stime_format(ny, ns(NOW), ns(BEFORE)), ns(BEFORE), ny),
            "Mar07"
        );

        // One offset for every instant — the pilot's `tz_offset`, taken at `now` — moves the
        // Mar 7 start into Mar 8 and prints it as a time of today.
        let one = Tz::fixed(ny.offset_at(NOW));
        assert_eq!(local_day(one, ns(BEFORE)), local_day(one, ns(NOW)));
        assert_eq!(stime_format(one, ns(NOW), ns(BEFORE)), "%H:%M");
        assert_eq!(format_gnu_time("%H:%M", ns(BEFORE), one), "00:59");
    }

    /// A zone with no DST still decides by its own clock: Kolkata is +0530, so 19:00 UTC is
    /// already the next day there. UTC (what an unread zone name fell back to) calls the two
    /// instants the same day.
    #[test]
    fn stime_uses_a_half_hour_zone_offset_too() {
        let (now, start) = (1_781_546_400, 1_781_550_000); // 2026-06-15 18:00 / 19:00 UTC
        let kk = zone("Asia/Kolkata");
        assert_eq!(kk.offset_at(now), 19_800);
        assert_eq!(
            format_gnu_time(stime_format(kk, ns(now), ns(start)), ns(start), kk),
            "Jun16"
        );
        assert_eq!(stime_format(Tz::utc(), ns(now), ns(start)), "%H:%M");
    }

    /// `pr_bsdstart`'s day boundary is procps's **whole seconds**, not the truncated
    /// difference of the nanosecond instants. The review's differential (70 of 3570
    /// listings, all at now = start + 86400 s, all a row whose start ticks fell in the
    /// previous whole second) hit exactly this: procps compares `time(NULL) - (boot_time +
    /// start_ticks / Hertz)`, both truncated integers, so 87401 - 1000 = 86401 is over a
    /// day and the date form prints; `(87401.0 - 1000.9)` truncated is 86400, the clock.
    #[test]
    fn bsdstart_compares_whole_seconds_across_the_day_boundary() {
        // start 1000.9 s, now 87401.0 s.
        assert_eq!(
            bsdstart_at(Tz::utc(), 87_401_000_000_000, 1_000_900_000_000),
            "Jan  1",
            "86401 whole seconds: the date form, `ctime()` from character 4"
        );
        // The boundary itself: start 1000.0 s, now 87400.9 s — 86400 whole seconds is not
        // over a day, so the clock form still prints.
        assert_eq!(
            bsdstart_at(Tz::utc(), 87_400_900_000_000, 1_000_000_000_000),
            " 00:16",
            "86400 whole seconds: the clock form, `ctime()` from character 10"
        );
        // The same second in a real zone, read at the start's own instant: a start at
        // 2026-03-08 04:59 UTC is Mar 7 23:59 EST, which procps shows as `Mar  7` a whole
        // second after a day and as ` 23:59` up to it.
        let ny = zone("America/New_York");
        assert_eq!(bsdstart_at(ny, ns(BEFORE + 86_401), ns(BEFORE)), "Mar  7");
        assert_eq!(bsdstart_at(ny, ns(BEFORE + 86_400), ns(BEFORE)), " 23:59");
    }

    #[test]
    fn the_zone_files_are_the_pinned_ones() {
        // A wrong `TZDIR` here would quietly make every zone test above read UTC.
        assert!(
            std::path::Path::new(TZDIR)
                .join("America/New_York")
                .is_file(),
            "{TZDIR}"
        );
        assert!(!zone("America/New_York").is_fixed());
    }
}
