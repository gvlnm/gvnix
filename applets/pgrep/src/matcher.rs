//! The matcher `pgrep` lists with and `pkill` signals (docs/applets/pgrep.md §1,
//! docs/applets/pkill.md §1): one implementation, shared by both applets.
//!
//! The per-process test is pure over `ProcInfo` values: nothing here reads `/proc`, the
//! account databases or a terminal. The caller resolves the names and `0` first ([`resolve`],
//! which needs a [`RunCtx`]) and passes them in [`Selection`] (docs/04 api-0.82). The test
//! is procps's `select_procs` body (pgrep.c:660-818) with its loop's `-o`/`-n` reduction
//! (pgrep.c:769-790).

use std::collections::{HashMap, HashSet};

use gvnix_applet_api::ProcInfo;
use gvnix_applet_api::gnu::{Dialect, PosixOptions, PosixRegex, PosixRegexError};
use gvnix_applet_api::procs::tty_name;

use crate::upstream::matcher as base;

/// A list word that names a user or a group instead of a number: procps resolves these
/// inside its option loop (`conv_uid`, pgrep.c:379-394; `conv_gid`, pgrep.c:396-411).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NameKind {
    Euid,
    Uid,
    Group,
}

/// What the command line asked for, before any account lookup: the pattern, the match flags
/// (`-f`, `-x`, `-i`, `-v`), the selection options as their raw lists, and `-n`/`-o`.
/// `pgrep`'s `parse()` builds it; `pkill` builds the same value from its own arguments
/// (docs/applets/pkill.md §1: "the matcher is pgrep's").
#[derive(Clone, Debug)]
pub struct Query {
    /// The pattern operand, `None` when none was given. An empty pattern *is* a pattern:
    /// procps tests the pointer (`opt_pattern`, pgrep.c:591, 745), so `pgrep ""` matches
    /// every process while `pgrep -x ""` matches none.
    pub pattern: Option<String>,
    pub full: bool,
    pub exact: bool,
    pub ignore_case: bool,
    pub inverse: bool,
    pub newest: bool,
    pub oldest: bool,
    /// The raw words of `-u`, `-U`, `-G`, `-g`, `-s`, `-P`, `-t` (procps splits each
    /// argument at commas in `split_list`, pgrep.c:254-286; an empty word is the number 0,
    /// because `strict_atol`, pgrep.c:297-325, accepts the empty string). A later occurrence
    /// of one option replaces the earlier list (procps assigns, pgrep.c:939-1040).
    pub euid: Vec<String>,
    pub uid: Vec<String>,
    pub group: Vec<String>,
    pub pgroup: Vec<String>,
    pub session: Vec<String>,
    pub parent: Vec<String>,
    pub terminal: Vec<String>,
    /// The words that name an account, in command-line order: [`resolve`] reports procps's
    /// message for the first one that has no entry, so the order must be kept.
    pub names: Vec<(NameKind, String)>,
}

impl Default for Query {
    fn default() -> Query {
        Query::new()
    }
}

impl Query {
    pub fn new() -> Query {
        Query {
            pattern: None,
            full: false,
            exact: false,
            ignore_case: false,
            inverse: false,
            newest: false,
            oldest: false,
            euid: Vec::new(),
            uid: Vec::new(),
            group: Vec::new(),
            pgroup: Vec::new(),
            session: Vec::new(),
            parent: Vec::new(),
            terminal: Vec::new(),
            names: Vec::new(),
        }
    }

    /// The pattern as text (`""` when there is none).
    pub fn pattern_text(&self) -> String {
        self.pattern.clone().unwrap_or_default()
    }

    /// procps's `criteria_count` (pgrep.c:937-1080, tested at 1109): the pattern or a
    /// selection option is required; `-c`, `-d`, `-f`, `-l`, `-a`, `-i`, `-x`, `-v` do not
    /// count, which is why `pgrep -c` alone says `no matching criteria specified`.
    pub fn has_criteria(&self) -> bool {
        self.pattern.is_some()
            || !(self.euid.is_empty()
                && self.uid.is_empty()
                && self.group.is_empty()
                && self.pgroup.is_empty()
                && self.session.is_empty()
                && self.parent.is_empty()
                && self.terminal.is_empty()
                && !self.newest
                && !self.oldest)
    }

    /// The pattern as procps compiles it (`do_regcomp`, pgrep.c:589-613): `^(pattern)$` for
    /// `-x`, `REG_EXTENDED | REG_ICASE` for an ERE with `-i`. Compiled at parse time, where
    /// procps compiles it — after its option loop, inside `select_procs` (pgrep.c:686):
    /// `pgrep -c [` is the regex error, `pgrep -Q [` the option error.
    pub fn compile(&self) -> Result<PosixRegex, PosixRegexError> {
        let text = self.pattern_text();
        let pat = if self.exact {
            format!("^({text})$")
        } else {
            text
        };
        PosixRegex::new(
            pat.as_bytes(),
            &PosixOptions {
                dialect: Dialect::Extended,
                icase: self.ignore_case,
                multiline: false,
                utf8: true,
                sed_escapes: false,
            },
        )
    }

    /// procps's 15-byte warning (pgrep.c:808-812): a plain pattern longer than the kernel's
    /// `comm` can never match a name; only `-f` would.
    /// procps' warning when a plain name pattern cannot match a 15-byte kernel name
    /// (pgrep.c:808-812, the `_()` text). `run` prints it with the `pgrep: ` prefix and a
    /// final newline, and only when nothing matched (the `if (!num ...)` at 808).
    pub const LONG_NAME_WARNING: &str = "pattern that searches for process name longer than 15 \
     characters will result in zero matches\nTry `pgrep -f' option to match against the \
     complete command line.";

    pub fn warns_long_pattern(&self) -> bool {
        !self.full && self.pattern.is_some() && base::is_long_match(&self.pattern_text())
    }

    /// The bytes a pattern is matched against (procps pgrep.c:755-767): with `-f`, the whole
    /// command line — its arguments joined by spaces, as procps's `CMDLINE` is, and the
    /// `[name]` a process with no command line has there (readproc.c:946-953); without it,
    /// the kernel's name (`PIDS_CMD`, at most 15 bytes).
    pub fn search_key(&self, p: &ProcInfo) -> Vec<u8> {
        if !self.full {
            return p.comm.as_bytes().to_vec();
        }
        let mut out: Vec<u8> = Vec::new();
        for a in &p.args {
            if !out.is_empty() {
                out.push(b' ');
            }
            out.extend(a.as_encoded_bytes());
        }
        if out.is_empty() {
            out.extend(format!("[{}]", p.comm).as_bytes());
        }
        out
    }
}

/// What `-g 0` and `-s 0` stand for: this process's own group and session.
#[derive(Clone, Copy, Debug)]
pub struct OwnIds {
    pub pgid: i64,
    pub sid: i64,
}

/// The selection lists with names resolved to ids, and `0` resolved to [`OwnIds`]. Ids are
/// kept as the numbers procps stores (`struct el::num` is a `long`, pgrep.c:107), so a
/// value outside the pid range never matches, exactly as it never does there. `-n`/`-o` are
/// not here: they are in the [`Query`] the matcher already holds.
#[derive(Clone, Debug, Default)]
pub struct Selection {
    pub parent: Option<HashSet<i64>>,
    pub pgroup: Option<HashSet<i64>>,
    pub session: Option<HashSet<i64>>,
    pub uid: Option<HashSet<i64>>,
    pub euid: Option<HashSet<i64>>,
    pub gid: Option<HashSet<i64>>,
    pub terminal: Option<HashSet<String>>,
}

/// procps's numeric reading of a list word (`strict_atol`, pgrep.c:297-325): an optional
/// sign, then only digits, with the same overflow refusal; the empty word is the number 0.
pub fn strict_atol(word: &str) -> Option<i64> {
    let bytes = word.as_bytes();
    let mut sign = 1i64;
    let mut at = 0usize;
    match bytes.first() {
        Some(b'+') => at = 1,
        Some(b'-') => {
            sign = -1;
            at = 1;
        }
        _ => {}
    }
    let mut res: i64 = 0;
    for b in &bytes[at..] {
        if !b.is_ascii_digit() {
            return None;
        }
        if res >= i64::MAX / 10 {
            return None;
        }
        res *= 10;
        let d = i64::from(b - b'0');
        if res >= i64::MAX - d {
            return None;
        }
        res += d;
    }
    Some(sign * res)
}

/// [`Query`]'s lists, resolved. `lookup` answers an account name with its id (`None`: no
/// such entry); `run` gives it `ctx.passwd_by_name`/`ctx.group_by_name`, a test any other.
/// A name with no entry is procps's message (`xwarnx` in `conv_uid`/`conv_gid`, pgrep.c:386,
/// 403, then `exit (EXIT_USAGE)` inside `split_list`, pgrep.c:279-281): the caller prints
/// `pgrep: <this text>` with exit 2 and stops there. Names are asked in the order the
/// command line gives them.
///
/// `own` answers `-g 0`/`-s 0` (procps's `conv_pgrp`/`conv_sid` call `getpgrp()`/`getsid(0)`,
/// pgrep.c:419, 431); with no row for the caller's own pid (`RunCtx::own_pid`, api-0.83),
/// `0` stays `0` — no
/// process has group or session 0, so nothing is listed (NOTES.md).
pub fn resolve(
    q: &Query,
    own: Option<OwnIds>,
    lookup: &mut dyn FnMut(NameKind, &str) -> Option<i64>,
) -> Result<Selection, String> {
    let mut ids: HashMap<(NameKind, String), i64> = HashMap::new();
    for (kind, word) in &q.names {
        if ids.contains_key(&(*kind, word.clone())) {
            continue;
        }
        let found = match lookup(*kind, word) {
            Some(v) => v,
            None => {
                return Err(match kind {
                    NameKind::Group => format!("invalid group name: {word}"),
                    _ => format!("invalid user name: {word}"),
                });
            }
        };
        ids.insert((*kind, word.clone()), found);
    }
    let set = |list: &[String], kind: Option<NameKind>, zero: Option<i64>| {
        if list.is_empty() {
            return None;
        }
        let mut out: HashSet<i64> = HashSet::new();
        for word in list {
            let raw: Option<i64> = match strict_atol(word) {
                Some(v) => Some(v),
                None => match kind {
                    Some(k) => ids.get(&(k, word.clone())).copied(),
                    None => None,
                },
            };
            if let Some(v) = raw {
                out.insert(match (zero, v) {
                    (Some(o), 0) => o,
                    _ => v,
                });
            }
        }
        Some(out)
    };
    Ok(Selection {
        parent: set(&q.parent, None, None),
        pgroup: set(&q.pgroup, None, own.map(|o| o.pgid)),
        session: set(&q.session, None, own.map(|o| o.sid)),
        uid: set(&q.uid, Some(NameKind::Uid), None),
        euid: set(&q.euid, Some(NameKind::Euid), None),
        gid: set(&q.group, Some(NameKind::Group), None),
        terminal: if q.terminal.is_empty() {
            None
        } else {
            Some(q.terminal.iter().cloned().collect())
        },
    })
}

/// The matcher of one invocation: what `pgrep` lists and what `pkill` signals.
#[derive(Clone, Debug)]
pub struct Matcher {
    q: Query,
    re: Option<PosixRegex>,
    sel: Selection,
}

impl Matcher {
    /// `re` is [`Query::compile`]'s answer; `None` when there is no pattern (procps leaves
    /// `preg` null, pgrep.c:590-591, and skips the match test, pgrep.c:755).
    pub fn new(q: Query, re: Option<PosixRegex>, sel: Selection) -> Matcher {
        Matcher { q, re, sel }
    }

    /// Whether `p` is a target: the selection lists, then the pattern, then `-v`
    /// (procps's `if (match ^ opt_negate)`, pgrep.c:769). `own` is never a target: `pgrep`
    /// never lists itself (spec card §7.2, pgrep.c:692-693), `pkill` never signals itself.
    pub fn passes(&self, p: &ProcInfo, own: Option<u32>) -> bool {
        if let Some(me) = own
            && p.pid == me
        {
            return false;
        }
        let s = &self.sel;
        let listed = base::any_matches(&s.parent, i64::from(p.ppid))
            && base::any_matches(&s.pgroup, i64::from(p.pgid))
            && base::any_matches(&s.session, i64::from(p.sid))
            && base::any_matches(&s.euid, i64::from(p.euid))
            && base::any_matches(&s.uid, i64::from(p.uid))
            && base::any_matches(&s.gid, i64::from(p.gid))
            && (s.terminal.is_none()
                || s.terminal.as_ref().is_some_and(|t| t.contains(&tty_of(p))));
        let matched = match &self.re {
            None => true,
            Some(re) => re.is_match(&self.q.search_key(p)),
        };
        (listed && matched) != self.q.inverse
    }

    /// The rows `pgrep` lists: the snapshot in pid order, reduced to one by `-n`/`-o`
    /// (procps' `process_flag_o_n`, select_procs' end, pgrep.c:769-790).
    pub fn rows<'p>(&self, procs: &[&'p ProcInfo], own: Option<u32>) -> Vec<&'p ProcInfo> {
        let all: Vec<&ProcInfo> = procs
            .iter()
            .copied()
            .filter(|p| self.passes(p, own))
            .collect();
        base::process_flag_o_n(self.q.newest, self.q.oldest, all)
    }
}

/// procps's `TTYNAME` for a process (`dev_to_tty`, pgrep.c:752; readproc.c's `tty_name`):
/// the terminal's name without `/dev`, `?` when it has none.
pub fn tty_of(p: &ProcInfo) -> String {
    match p.tty {
        Some((major, minor)) => tty_name(major, minor),
        None => "?".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;

    fn p(pid: u32, comm: &str, start: u64) -> ProcInfo {
        ProcInfo {
            pid,
            ppid: 1,
            pgid: pid,
            sid: pid,
            uid: 1000,
            euid: 1000,
            gid: 1000,
            egid: 1000,
            comm: comm.into(),
            args: vec![OsString::from(comm)],
            start_ticks: start,
            ..Default::default()
        }
    }

    fn matcher(q: &Query) -> Matcher {
        matcher_with(q, &mut |_, _| None)
    }

    /// A matcher over `q` with the account lookups answered by `lookup`.
    fn matcher_with(q: &Query, lookup: &mut dyn FnMut(NameKind, &str) -> Option<i64>) -> Matcher {
        let re = q.compile().ok();
        let sel = resolve(q, None, lookup).expect("names resolve in the tests that use them");
        Matcher::new(q.clone(), re, sel)
    }

    /// The rows in pid order, as `run` hands them to the matcher.
    fn table(procs: &[ProcInfo]) -> Vec<&ProcInfo> {
        procs.iter().collect()
    }

    #[test]
    fn a_name_pattern_matches_the_kernel_name() {
        let mut q = Query::new();
        q.pattern = Some("sleep".into());
        let m = matcher(&q);
        let procs = [p(10, "sleep", 5), p(11, "sleeper", 5), p(12, "bash", 5)];
        assert_eq!(
            m.rows(&table(&procs), None)
                .iter()
                .map(|x| x.pid)
                .collect::<Vec<_>>(),
            [10, 11]
        );
    }

    #[test]
    fn exact_full_and_inverse() {
        let procs = [p(10, "sleep", 5), p(11, "sleeper", 5), p(12, "bash", 5)];
        let all = table(&procs);
        let mut q = Query::new();
        q.pattern = Some("sleep".into());
        q.exact = true;
        assert_eq!(matcher(&q).rows(&all, None).len(), 1);
        let mut q = Query::new();
        q.pattern = Some("sleeper".into());
        q.full = true;
        assert_eq!(matcher(&q).rows(&all, None).len(), 1);
        let mut q = Query::new();
        q.pattern = Some("sleep".into());
        q.inverse = true;
        assert_eq!(matcher(&q).rows(&all, None).len(), 1);
    }

    #[test]
    fn a_process_with_no_command_line_is_bracketed() {
        let mut k = p(2, "kthreadd", 1);
        k.args = Vec::new();
        let mut q = Query::new();
        q.pattern = Some(r"\[kthreadd\]".into());
        q.full = true;
        assert!(matcher(&q).passes(&k, None));
    }

    #[test]
    fn pgrep_never_lists_itself() {
        let mut q = Query::new();
        q.pattern = Some("".into());
        let m = matcher(&q);
        let ps = [p(10, "a", 1), p(11, "b", 1)];
        let all = table(&ps);
        assert_eq!(m.rows(&all, Some(10)).len(), 1);
    }

    #[test]
    fn newest_and_oldest_take_one_and_the_higher_pid_wins_a_tie() {
        let ps = [p(10, "a", 5), p(11, "a", 7), p(12, "a", 7)];
        let all = table(&ps);
        let mut q = Query::new();
        q.pattern = Some("a".into());
        q.newest = true;
        assert_eq!(matcher(&q).rows(&all, None), vec![all[2]]);
        let mut q = Query::new();
        q.pattern = Some("a".into());
        q.oldest = true;
        assert_eq!(matcher(&q).rows(&all, None), vec![all[0]]);
    }

    #[test]
    fn an_empty_pattern_is_a_pattern() {
        let ps = [p(10, "a", 1)];
        let all = table(&ps);
        let mut q = Query::new();
        q.pattern = Some(String::new());
        assert_eq!(matcher(&q).rows(&all, None).len(), 1);
        q.exact = true;
        assert!(matcher(&q).rows(&all, None).is_empty());
    }

    #[test]
    fn strict_atol_is_procps() {
        assert_eq!(strict_atol(""), Some(0));
        assert_eq!(strict_atol("12"), Some(12));
        assert_eq!(strict_atol("+12"), Some(12));
        assert_eq!(strict_atol("-12"), Some(-12));
        assert_eq!(strict_atol("1x"), None);
        assert_eq!(strict_atol(&"9".repeat(19)), None);
    }

    #[test]
    fn selection_lists_narrow_the_set() {
        let mut a = p(10, "a", 1);
        a.ppid = 7;
        a.uid = 42;
        let ps = [a.clone(), p(11, "b", 1)];
        let all = table(&ps);
        let mut q = Query::new();
        q.parent = vec!["7".into()];
        q.uid = vec!["root".into()];
        q.names = vec![(NameKind::Uid, "root".into())];
        assert_eq!(
            matcher_with(&q, &mut |_, name| (name == "root").then_some(42)).rows(&all, None),
            vec![all[0]]
        );
        // a name no account database has is procps' message, not an empty set
        assert_eq!(
            resolve(&q, None, &mut |_, _| None).expect_err("no such user"),
            "invalid user name: root"
        );
        q.parent = vec!["8".into()];
        q.names.clear();
        assert!(matcher(&q).rows(&all, None).is_empty());
    }

    #[test]
    fn a_long_pattern_warns_only_without_full() {
        let mut q = Query::new();
        q.pattern = Some("averyveryveryverylongname".into());
        assert!(q.warns_long_pattern());
        q.full = true;
        assert!(!q.warns_long_pattern());
        q.pattern = Some("averyveryveryverylongna|me".into());
        q.full = false;
        assert!(!q.warns_long_pattern());
    }

    #[test]
    fn the_criteria_rule_is_procps() {
        assert!(!Query::new().has_criteria());
        let mut q = Query {
            ignore_case: true,
            inverse: true,
            ..Query::new()
        };
        assert!(!q.has_criteria());
        q.pattern = Some(String::new());
        assert!(q.has_criteria());
    }
}
