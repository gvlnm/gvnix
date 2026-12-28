//! `ps`'s arguments: procps's three grammars over the raw words (`ctx.args`).
//!
//! procps parses its own command line (`src/ps/parser.c`), not with getopt: UNIX options
//! (`-ef`, `-p 1,2`), BSD options (a word without a dash: `aux`), and GNU long options
//! (`--sort -rss`). The core's getopt model does not apply, so `command()` takes every word
//! as one hyphen-friendly operand list and `parse()` walks them. A mistake is procps's
//! `error: …` text and usage block on stderr, exit 1, with no `ps:` prefix: `parse()` keeps it
//! and `run()` prints it (as `nl` does for the errors GNU prints without a Try line).

use crate::cols::{self, Col};
use gvnix_applet_api::prelude::*;
use std::ffi::OsString;

/// procps's usage block after every syntax error (`help.c`, the short form).
pub const USAGE_TAIL: &str = "\nUsage:\n ps [options]\n\n Try 'ps --help <simple|list|output|threads|misc|all>'\n  or 'ps --help <s|l|o|t|m|a>'\n for additional help text.\n\nFor more details see ps(1).\n";

/// Which processes (procps `select.c`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Select {
    /// `-e`, `-A`, BSD `ax`.
    pub all: bool,
    /// BSD `a`: lift "only yours".
    pub bsd_a: bool,
    /// BSD `x`: lift "must have a terminal".
    pub bsd_x: bool,
    /// Lists, OR'ed: `-p`, `--pid`, a bare number.
    pub pids: Vec<u32>,
    pub ppids: Vec<u32>,
    /// `-u` effective users, `-U` real users (numbers or names, resolved at run time).
    pub euids: Vec<String>,
    pub ruids: Vec<String>,
    /// `-C` command names.
    pub comms: Vec<String>,
}

impl Select {
    pub fn has_list(&self) -> bool {
        !(self.pids.is_empty()
            && self.ppids.is_empty()
            && self.euids.is_empty()
            && self.ruids.is_empty()
            && self.comms.is_empty())
    }
}

/// One `--sort` key: a column and its direction.
#[derive(Clone, Debug)]
pub struct SortKey {
    pub col: &'static Col,
    pub desc: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

#[derive(Clone, Debug)]
pub struct PsArgs {
    pub select: Select,
    /// The columns, in order; each with the header the user gave (`-o pid=ID`) or its own.
    pub cols: Vec<(&'static Col, String)>,
    pub sort: Vec<SortKey>,
    pub headers: bool,
    /// BSD syntax was used: BSD defaults and BSD selection (procps `prefer_bsd_defaults`).
    pub bsd: bool,
    /// One row per thread (`-L`, `-T`, BSD `H`): after selection each process is replaced
    /// by its threads, read one by one from `/proc/<pid>/task/<tid>/` (api-0.114).
    pub threads: bool,
    pub display: Option<Display>,
    /// A syntax error, printed by `run()` as procps prints it.
    pub error: Option<String>,
    /// The terminal width (procps `set_screen_size`): `COLUMNS`, else on a terminal its
    /// size when both columns and rows are set (`ParseCtx::term_size`, api-0.129), else
    /// 80; unlimited when stdout is not a terminal. The line runs to `text::active_cols`
    /// of it — a multiple that covers the format's fixed columns (0.1.5).
    pub columns: usize,
    /// `TZ` (UTC or a fixed offset, as `ls`).
    pub tz: gvnix_applet_api::gnu::Tz,
    /// Filled by `run()` for the text formatter.
    pub state: crate::text::Shared,
}

pub fn command() -> clap::Command {
    // (the lint's rule; ps declares no long options of its own: parse() reads the words)
    clap::Command::new("ps")
        .infer_long_args(true)
        .about("Report a snapshot of the current processes.")
        .disable_help_flag(true)
        .disable_version_flag(true)
        .arg(
            clap::Arg::new("words")
                .num_args(0..)
                .allow_hyphen_values(true)
                .trailing_var_arg(true)
                .value_parser(clap::value_parser!(OsString))
                .help(
                    "procps options: UNIX (-ef, -p LIST, -o FORMAT), BSD (aux), GNU (--sort KEYS)",
                ),
        )
}

/// The format flags (procps `format_flags`); `-F` is `-f` plus the `F` modifier.
#[derive(Default)]
struct Fmt {
    f: bool,
    l: bool,
    big_f: bool,
    bsd_u: bool,
    /// `-L`: one row per thread, with the `lwp` column (card §2).
    lwp: bool,
    /// `-T`: one row per thread, with the `spid` column (card §2).
    spid: bool,
    /// BSD `H`: one row per thread, the format's own columns (card §2, §7.8).
    bsd_h: bool,
    list: Vec<(&'static Col, String)>,
}

pub fn parse(_m: &clap::ArgMatches, c: &ParseCtx) -> Result<PsArgs, UsageError> {
    let mut a = PsArgs {
        select: Select::default(),
        cols: Vec::new(),
        sort: Vec::new(),
        headers: true,
        bsd: false,
        threads: false,
        display: None,
        error: None,
        columns: screen_cols(c),
        // the run's zone, read as glibc does (`TZ`, `TZDIR`, `/etc/localtime`): zone files,
        // POSIX rule strings, glibc's fallbacks (api-0.92; 04 §Helpers' `Tz` row). procps
        // asks the same of its libc (`localtime(3)` in `pr_*`).
        tz: c.tz(),
        state: crate::text::Shared::default(),
    };
    // procps `arg_parse`: a command line that fails is read again as BSD words (`-f` is
    // then BSD `f`); if that fails too, the first error is the one printed.
    let fresh = a.clone();
    if let Err(e) = walk(&c.args, &mut a, false) {
        let mut b = fresh;
        if walk(&c.args, &mut b, true).is_ok() {
            return Ok(b);
        }
        a.error = Some(e);
    }
    Ok(a)
}

fn screen_cols(c: &ParseCtx) -> usize {
    let max = crate::text::OUTBUF_SIZE;
    if let Some(n) = c
        .env_str("COLUMNS")
        .and_then(|v| v.parse::<usize>().ok())
        .filter(|&n| n > 0 && n < max)
    {
        return n;
    }
    if !c.stdout_tty {
        return max;
    }
    match c.term_size {
        // procps takes TIOCGWINSZ only when both are set (measured: 120x0 is 80)
        Some((cols, rows)) if cols > 0 && rows > 0 => usize::from(cols).min(max - 1),
        _ => 80,
    }
}

fn err<T>(m: impl Into<String>) -> Result<T, String> {
    Err(m.into())
}

/// A comma- or blank-separated list (procps `parse_list`).
fn list(v: &str) -> Vec<String> {
    v.split([',', ' ', '\t'])
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

fn pid_list(v: &str) -> Result<Vec<u32>, String> {
    let l = list(v);
    if l.is_empty() {
        return err("process ID list syntax error");
    }
    // procps `parse_pid`: not a number is a syntax error, 0 or past 2^31-1 out of range
    l.iter()
        .map(|p| match p.parse::<u64>() {
            Ok(n) if (1..=0x7fff_ffff).contains(&n) => Ok(n as u32),
            Ok(_) => Err("process ID out of range".to_string()),
            Err(_) => Err("process ID list syntax error".to_string()),
        })
        .collect()
}

fn walk(words: &[OsString], a: &mut PsArgs, force_bsd: bool) -> Result<(), String> {
    let mut fmt = Fmt::default();
    // procps `w_count`: `w` and `-w` anywhere
    let mut wide = 0usize;
    let text = |k: usize| words.get(k).map(|w| w.to_string_lossy().into_owned()); // lint: allow(lossy) procps options are ASCII
    let mut i = 0;
    while let Some(w) = text(i) {
        i += 1;
        // procps `arg_type`: what a word is from its first characters
        let b = w.as_bytes();
        let letter = |c: Option<&u8>| c.is_some_and(|c| c.is_ascii_alphabetic());
        let digit = |c: Option<&u8>| c.is_some_and(|c| c.is_ascii_digit());
        let garbage = match b.first() {
            Some(c) if c.is_ascii_alphanumeric() => false,
            Some(b'+') => return err(format!("option '{w}' is not supported by gvnix yet")),
            Some(b'-') if letter(b.get(1)) => false,
            Some(b'-') if digit(b.get(1)) => {
                return err(format!("option '{w}' is not supported by gvnix yet"));
            }
            Some(b'-') if b.get(1) == Some(&b'-') => !letter(b.get(2)),
            _ => true,
        };
        if garbage {
            return err("garbage option");
        }
        if let Some(long) = w.strip_prefix("--") {
            let (name, inline) = match long.split_once('=') {
                Some((n, v)) => (n.to_string(), Some(v.to_string())),
                None => (long.to_string(), None),
            };
            let mut value = |msg: &str| -> Result<String, String> {
                if let Some(v) = &inline {
                    return Ok(v.clone());
                }
                let v = text(i).ok_or_else(|| msg.to_string())?;
                i += 1;
                Ok(v)
            };
            match name.as_str() {
                "help" => {
                    a.display = Some(Display::Help);
                    return Ok(());
                }
                "version" => {
                    a.display = Some(Display::Version);
                    return Ok(());
                }
                "pid" => a
                    .select
                    .pids
                    .extend(pid_list(&value("list of process IDs must follow --pid")?)?),
                "ppid" => a
                    .select
                    .ppids
                    .extend(pid_list(&value("list of process IDs must follow --ppid")?)?),
                "user" => a
                    .select
                    .euids
                    .extend(list(&value("list of effective users must follow --user")?)),
                "User" => a
                    .select
                    .ruids
                    .extend(list(&value("list of real users must follow --User")?)),
                "format" => format_list(
                    &value("format specification must follow --format")?,
                    &mut fmt,
                )?,
                "sort" => sort_list(&value("long sort specification must follow --sort")?, a)?,
                "no-headers" | "no-heading" | "noheaders" | "noheading" => a.headers = false,
                "cols" | "columns" | "width" => {
                    let msg = "number of columns must follow --cols, --width, or --columns";
                    a.columns = match value(msg)?.parse::<usize>() {
                        Ok(n) if n > 0 => n.min(crate::text::OUTBUF_SIZE),
                        _ => return err(msg),
                    };
                }
                "forest" | "deselect" | "context" | "headers" | "lines" | "rows" | "group"
                | "Group" | "sid" | "tty" | "cumulative" | "info" | "signames" | "quick-pid" => {
                    return err(format!("option '--{name}' is not supported by gvnix yet"));
                }
                _ => return err("unknown gnu long option"),
            }
            continue;
        }
        if let Some(opts) = w.strip_prefix('-').filter(|_| !force_bsd) {
            if opts.is_empty() {
                return err("unsupported SysV option");
            }
            let chars: Vec<char> = opts.chars().collect();
            let mut k = 0;
            while k < chars.len() {
                let ch = chars[k];
                k += 1;
                // its value: the rest of the word, or the next word
                let mut arg = |msg: &str| -> Result<String, String> {
                    let rest: String = chars[k..].iter().collect();
                    k = chars.len();
                    if !rest.is_empty() {
                        return Ok(rest);
                    }
                    let v = text(i).ok_or_else(|| msg.to_string())?;
                    i += 1;
                    Ok(v)
                };
                match ch {
                    'e' | 'A' => a.select.all = true,
                    'f' => fmt.f = true,
                    'F' => fmt.big_f = true,
                    'l' => fmt.l = true,
                    'w' => wide += 1,
                    'L' => fmt.lwp = true,
                    'T' => fmt.spid = true,
                    'p' => a
                        .select
                        .pids
                        .extend(pid_list(&arg("list of process IDs must follow -p")?)?),
                    'u' => a
                        .select
                        .euids
                        .extend(list(&arg("list of users must follow -u")?)),
                    'U' => a
                        .select
                        .ruids
                        .extend(list(&arg("list of real users must follow -U")?)),
                    'C' => a
                        .select
                        .comms
                        .extend(list(&arg("list of command names must follow -C")?)),
                    'o' => format_list(&arg("format specification must follow -o")?, &mut fmt)?,
                    'V' => {
                        a.display = Some(Display::Version);
                        return Ok(());
                    }
                    'a' | 'd' | 'g' | 'G' | 'H' | 'j' | 'm' | 'M' | 'N' | 'O' | 'P' | 'q' | 's'
                    | 't' | 'x' | 'y' | 'Z' | 'c' => {
                        return err(format!("option '-{ch}' is not supported by gvnix yet"));
                    }
                    _ => return err("unsupported SysV option"),
                }
            }
            continue;
        }
        // a bare number is a pid list (procps: BSD `p` without the `p`)
        if w.chars().next().is_some_and(|c| c.is_ascii_digit()) {
            a.select.pids.extend(pid_list(&w)?);
            a.bsd = true; // procps: a BSD word, so BSD defaults
            continue;
        }
        a.bsd = true;
        let word = if force_bsd {
            w.strip_prefix('-').unwrap_or(&w).to_string()
        } else {
            w.clone()
        };
        for ch in word.chars() {
            // BSD `o`, `p` and `U` take the next word
            let mut next = |msg: &str| -> Result<String, String> {
                let v = text(i).ok_or_else(|| msg.to_string())?;
                i += 1;
                Ok(v)
            };
            match ch {
                'a' => a.select.bsd_a = true,
                'x' => a.select.bsd_x = true,
                'u' => fmt.bsd_u = true,
                'H' => fmt.bsd_h = true,
                'w' => wide += 1,
                'o' => format_list(&next("format specification must follow o")?, &mut fmt)?,
                'p' => a
                    .select
                    .pids
                    .extend(pid_list(&next("list of process IDs must follow p")?)?),
                'U' => a
                    .select
                    .euids
                    .extend(list(&next("list of users must follow U")?)),
                'f' | 'e' | 'c' | 'h' | 'j' | 'l' | 'm' | 'n' | 'O' | 'r' | 's' | 'S' | 't'
                | 'T' | 'v' | 'X' | 'Z' | 'g' | 'k' | 'L' | 'M' | 'q' => {
                    return err(format!("option '{ch}' is not supported by gvnix yet"));
                }
                _ => return err("unsupported option (BSD syntax)"),
            }
        }
    }
    if a.select.bsd_a && a.select.bsd_x {
        a.select.all = true;
    }
    // procps: once is at least 132 columns, twice has no limit; also over `--cols`
    a.columns = match wide {
        0 => a.columns,
        1 => a.columns.max(132),
        _ => crate::text::OUTBUF_SIZE,
    };
    a.threads = fmt.lwp || fmt.spid || fmt.bsd_h;
    a.cols = choose_format(fmt, a.bsd)?;
    Ok(())
}

/// `-o pid,user=OWNER,comm` (procps `format_parse`).
fn format_list(v: &str, fmt: &mut Fmt) -> Result<(), String> {
    let items: Vec<&str> = v.split([',', ' ']).filter(|s| !s.is_empty()).collect();
    if items.is_empty() {
        return err("format specification must follow -o");
    }
    for it in items {
        let (key, header) = match it.split_once('=') {
            Some((k, h)) => (k, Some(h.to_string())),
            None => (it, None),
        };
        let Some(c) = cols::find(key) else {
            return err(format!("unknown user-defined format specifier \"{key}\""));
        };
        fmt.list
            .push((c, header.unwrap_or_else(|| c.header.to_string())));
    }
    Ok(())
}

fn sort_list(v: &str, a: &mut PsArgs) -> Result<(), String> {
    for it in v.split(',').filter(|s| !s.is_empty()) {
        let (desc, key) = match it.as_bytes()[0] {
            b'-' => (true, &it[1..]),
            b'+' => (false, &it[1..]),
            _ => (false, it),
        };
        let Some(col) = cols::find(key) else {
            return err("unknown sort specifier");
        };
        a.sort.push(SortKey { col, desc });
    }
    if a.sort.is_empty() {
        return err("sort specification must follow --sort");
    }
    Ok(())
}

fn named(keys: &[&str]) -> Vec<(&'static Col, String)> {
    keys.iter()
        .map(|k| {
            let c = cols::find(k).unwrap_or(&cols::COLS[0]);
            (c, c.header.to_string())
        })
        .collect()
}

/// The columns (procps `sortformat.c`: `generate_sysv_list`, the `OL_u` and `DefBSD`
/// macros).
fn choose_format(fmt: Fmt, bsd: bool) -> Result<Vec<(&'static Col, String)>, String> {
    let sysv = fmt.f || fmt.l || fmt.big_f;
    if !fmt.list.is_empty() {
        if sysv || fmt.bsd_u {
            return err("conflicting format options");
        }
        return Ok(fmt.list);
    }
    if fmt.bsd_u {
        if sysv {
            return err("conflicting format options");
        }
        return Ok(named(&[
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
            "args",
        ]));
    }
    if bsd && !sysv {
        return Ok(named(&["pid", "tname", "stat", "bsdtime", "args"]));
    }
    // generate_sysv_list, in the order its PUSHes leave
    let full = fmt.f || fmt.big_f;
    let mut v: Vec<&str> = Vec::new();
    if fmt.l {
        v.extend(["f", "s"]);
    }
    if full {
        v.push("uid_hack");
    } else if fmt.l {
        v.push("uid");
    }
    v.push("pid");
    if full || fmt.l {
        v.extend(["ppid", "c"]);
    }
    // The thread columns of `-L`/`-T` (0.1.4, card §7.8): lwp/spid after ppid — or after
    // pid when the format has no ppid — and nlwp after c. `-eL`: `PID LWP TTY TIME CMD`,
    // `-eLf`: `UID PID PPID LWP C NLWP STIME TTY TIME CMD`.
    if fmt.lwp || fmt.spid {
        let at = v
            .iter()
            .position(|k| *k == "ppid")
            .or_else(|| v.iter().position(|k| *k == "pid"))
            .unwrap_or(0);
        let mut extra: Vec<&str> = Vec::new();
        if fmt.lwp {
            extra.push("lwp");
        }
        if fmt.spid {
            extra.push("spid");
        }
        for (n, k) in extra.into_iter().enumerate() {
            v.insert(at + 1 + n, k);
        }
        if let Some(i) = v.iter().position(|k| *k == "c") {
            v.insert(i + 1, "nlwp");
        }
    }
    if fmt.l {
        v.extend(["opri", "ni", "addr_1"]);
    }
    if fmt.big_f || fmt.l {
        v.push("sz");
    }
    if fmt.l {
        v.push("wchan");
    }
    if fmt.big_f {
        v.extend(["rss", "psr"]);
    }
    if full {
        v.push("stime");
    }
    v.push("tname");
    if bsd {
        if !fmt.l {
            v.push("stat");
        }
        v.extend(["bsdtime", "cmd"]);
    } else {
        v.push("time");
        v.push(if full { "cmd" } else { "ucmd" });
    }
    Ok(named(&v))
}

pub fn help_text() -> String {
    "\nUsage:\n ps [options]\n\nBasic options:\n -A, -e               all processes\n a                    all with tty, including other users\n x                    processes without controlling ttys\n\nSelection by list:\n -C <command>         command name\n -p, --pid <PID>      process id\n     --ppid <PID>     parent process id\n -u, --user <UID>     effective user id or name\n -U, --User <UID>     real user id or name\n\nOutput formats:\n -F                   extra full\n -f                   full-format, including command lines\n -l                   long format\n -o, --format <format>  user-defined format\n u                    user-oriented format\n     --no-headers     do not print header at all\n     --sort <spec>    specify sort order\n -w, w                132 columns at least; twice: no limit\n     --cols <N>       set the width (also --columns, --width)\n\nThreads:\n -L                   show threads, with the LWP column\n -T                   show threads, with the SPID column\n H                    show threads, one line per thread (BSD)\n\ngvnix: --sql, --select, --emit and routing work on the proc.process@1 fields.\n\nFor more details see ps(1).\n".into()
}

pub fn version_text() -> String {
    // the core's text (08 §2, api-0.137): the reference's version; ours is --gvnix-version
    gvnix_applet_api::version_text(&<crate::Ps as gvnix_applet_api::AppletImpl>::META)
}

#[cfg(test)]
pub(crate) fn parse_words(words: &[&str]) -> PsArgs {
    let c = ParseCtx {
        args: words.iter().map(OsString::from).collect(),
        ..Default::default()
    };
    let m = command().get_matches_from(std::iter::once("ps").chain(words.iter().copied()));
    parse(&m, &c).expect("parse never fails")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// procps `set_screen_size` (measured 2026-12-07 on ptys): COLUMNS, else the terminal
    /// when both columns and rows are set, else 80; not a terminal: unlimited.
    #[test]
    fn the_width_is_columns_then_the_terminal_then_80() {
        let w = |tty: bool, size: Option<(u16, u16)>, columns: Option<&str>| {
            let mut c = ParseCtx {
                stdout_tty: tty,
                term_size: size,
                ..Default::default()
            };
            if let Some(v) = columns {
                c.env.insert("COLUMNS".into(), v.into());
            }
            screen_cols(&c)
        };
        assert_eq!(w(true, Some((200, 24)), None), 200);
        assert_eq!(w(true, Some((120, 24)), Some("70")), 70);
        assert_eq!(w(true, Some((120, 0)), None), 80);
        assert_eq!(w(true, None, None), 80);
        assert_eq!(w(false, Some((200, 24)), None), crate::text::OUTBUF_SIZE);
    }

    /// Measured 2026-12-28 on ptys and pipes against procps 4.0.4.
    #[test]
    fn w_widens_and_cols_sets_the_width() {
        let w = |words: &[&str]| parse_words(words).columns;
        let all = crate::text::OUTBUF_SIZE;
        for (words, want) in [
            (&["--cols", "60"][..], 60),
            (&["--width=60"], 60),
            (&["--columns", "60", "-w"], 132),
            (&["-w", "--cols", "200"], 200),
            (&["-fww", "--cols", "60"], all),
            (&["-w", "w", "--cols", "60"], all),
            (&["auxww"], all),
        ] {
            assert_eq!(w(words), want, "{words:?}");
        }
        for bad in ["0", "x", "-5", "60x"] {
            let e = parse_words(&["--cols", bad]).error.unwrap();
            assert_eq!(
                e,
                "number of columns must follow --cols, --width, or --columns"
            );
        }
    }

    fn keys(a: &PsArgs) -> Vec<&'static str> {
        a.cols.iter().map(|(c, _)| c.key).collect()
    }

    #[test]
    fn the_formats_are_procps_columns() {
        assert_eq!(keys(&parse_words(&[])), ["pid", "tname", "time", "ucmd"]);
        assert_eq!(
            keys(&parse_words(&["-ef"])),
            [
                "uid_hack", "pid", "ppid", "c", "stime", "tname", "time", "cmd"
            ]
        );
        assert_eq!(
            keys(&parse_words(&["-eF"])),
            [
                "uid_hack", "pid", "ppid", "c", "sz", "rss", "psr", "stime", "tname", "time", "cmd"
            ]
        );
        assert_eq!(
            keys(&parse_words(&["-el"])),
            [
                "f", "s", "uid", "pid", "ppid", "c", "opri", "ni", "addr_1", "sz", "wchan",
                "tname", "time", "ucmd"
            ]
        );
        assert_eq!(
            keys(&parse_words(&["aux"])),
            [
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
            ]
        );
        assert_eq!(
            keys(&parse_words(&["ax"])),
            ["pid", "tname", "stat", "bsdtime", "args"]
        );
        assert_eq!(keys(&parse_words(&["-o", "pid,comm"])), ["pid", "comm"]);
    }

    #[test]
    fn the_thread_formats_are_procps_columns() {
        // `-L`/`-T`: the default list with the thread id column after ppid (or pid)
        assert_eq!(
            keys(&parse_words(&["-L"])),
            ["pid", "lwp", "tname", "time", "ucmd"]
        );
        assert_eq!(
            keys(&parse_words(&["-T"])),
            ["pid", "spid", "tname", "time", "ucmd"]
        );
        // card §7.8: `-eLf` is `UID PID PPID LWP C NLWP STIME TTY TIME CMD`
        assert_eq!(
            keys(&parse_words(&["-eLf"])),
            [
                "uid_hack", "pid", "ppid", "lwp", "c", "nlwp", "stime", "tname", "time", "cmd"
            ]
        );
        // BSD `H` shows threads as rows; the BSD format keeps its own columns
        let a = parse_words(&["axH"]);
        assert!(a.threads && a.bsd);
        assert_eq!(keys(&a), ["pid", "tname", "stat", "bsdtime", "args"]);
        // `-o` lists are verbatim and do not expand rows; `nlwp` needs no `-L`
        let a = parse_words(&["-eo", "pid,lwp,nlwp,comm"]);
        assert!(!a.threads);
        assert_eq!(keys(&a), ["pid", "lwp", "nlwp", "comm"]);
    }

    #[test]
    fn selection_words() {
        let a = parse_words(&["ax"]);
        assert!(a.select.all && a.bsd);
        let a = parse_words(&["-p", "1,2", "--ppid=3", "-u", "root", "-C", "sh"]);
        assert_eq!(a.select.pids, [1, 2]);
        assert_eq!(a.select.ppids, [3]);
        assert_eq!(a.select.euids, ["root"]);
        assert_eq!(a.select.comms, ["sh"]);
        assert_eq!(parse_words(&["-p1"]).select.pids, [1]);
        assert_eq!(parse_words(&["42"]).select.pids, [42]);
        assert!(parse_words(&["42"]).bsd, "a bare number is BSD syntax");
    }

    #[test]
    fn errors_are_procps_messages() {
        for (w, e) in [
            (&["-Q"][..], "unsupported SysV option"),
            (&["--bogus"][..], "unknown gnu long option"),
            (&["-p"][..], "list of process IDs must follow -p"),
            (&["-p", "x"][..], "process ID list syntax error"),
            (&["-o"][..], "format specification must follow -o"),
            (
                &["-o", "bogus"][..],
                "unknown user-defined format specifier \"bogus\"",
            ),
            (&["--sort", "bogus"][..], "unknown sort specifier"),
        ] {
            assert_eq!(parse_words(w).error.as_deref(), Some(e), "{w:?}");
        }
    }

    #[test]
    fn a_header_can_be_renamed_and_sort_keys_have_directions() {
        let a = parse_words(&["-o", "pid=ID,comm", "--sort", "-rss,pid"]);
        assert_eq!(a.cols[0].1, "ID");
        assert_eq!(a.sort.len(), 2);
        assert!(a.sort[0].desc && !a.sort[1].desc);
    }
}
