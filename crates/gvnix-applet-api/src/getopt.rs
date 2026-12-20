//! A glibc `getopt_long` model of an applet's clap `Command`: GNU usage-error messages
//! (exact glibc 2.39 wording) and the "does this option consume the next argument" question
//! the dispatcher's argument splitter needs (04 §8).
//!
//! Long options may be abbreviated to any unambiguous prefix (GNU behaviour, clap
//! `infer_long_args(true)`); prefixes that match several *different* options are ambiguous,
//! listed in the order the applet defines them (as glibc lists its `longopts` table).

use clap::{ArgAction, Command};
use std::ffi::OsString;

/// Whether an option takes a value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValueKind {
    None,
    /// `--opt VALUE`, `--opt=VALUE`, `-oVALUE`, `-o VALUE`.
    Required,
    /// Only inline: `--opt=VALUE`, `-oVALUE`.
    Optional,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Opt {
    id: usize,
    kind: ValueKind,
    /// `--help`/`--version`: glibc's caller prints and exits as soon as it sees one, so
    /// nothing after it is looked at (`cat --help --bogus` prints the help).
    ends: bool,
}

/// The options of one applet.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OptTable {
    longs: Vec<(String, Opt)>,
    shorts: Vec<(char, Opt)>,
    /// The command accepts hyphen-leading values/operands (`seq -1`, `echo -n`): the
    /// getopt model doesn't apply, so validation is left to clap.
    lenient: bool,
    /// GNU's `+` optstring (`basename`, `dirname`, …), modelled by a `trailing_var_arg`
    /// command whose operands do not take hyphen values: options are validated up to the
    /// first operand, and everything after it is an operand.
    require_order: bool,
}

/// What [`OptTable::check_all`] found (api-0.81).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Checked {
    /// The getopt errors, in the order glibc reports them.
    pub faults: Vec<Fault>,
    /// The arguments without what glibc skipped: what its loop went on to read.
    pub clean: Vec<OsString>,
    /// `clean` ends with a `--help`/`--version` (glibc's caller exits there).
    pub ends: bool,
}

/// One getopt error and what the loop had read before it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fault {
    /// The GNU message, without the `<prog>: ` prefix.
    pub message: String,
    /// The arguments read before it (without the skipped ones), for `options_cut`: the
    /// characters of its cluster before it too (`-pQ` → `-p`).
    pub before: Vec<OsString>,
}

/// Result of looking up a long option name (without `--`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LongMatch {
    Found(String, ValueKind),
    Ambiguous(Vec<String>),
    None,
}

fn kind_of(a: &clap::Arg) -> ValueKind {
    match a.get_action() {
        ArgAction::Set | ArgAction::Append => {
            let optional = a.get_num_args().is_some_and(|r| r.min_values() == 0);
            if optional {
                ValueKind::Optional
            } else {
                ValueKind::Required
            }
        }
        _ => ValueKind::None,
    }
}

/// An [`OptTable`] as data (api-0.106): `gvnix --gvnix-opt-tables` writes one per applet
/// into `crates/gvnix-cli/src/applet_tables.rs` (`cargo xtask sync-applets`), so a run
/// splits and checks its options without building the applet's clap command. Each option
/// is `(name, id, kind, ends)`.
#[derive(Debug)]
pub struct StaticOpts {
    pub longs: &'static [(&'static str, usize, ValueKind, bool)],
    pub shorts: &'static [(char, usize, ValueKind, bool)],
    pub lenient: bool,
    pub require_order: bool,
}

impl OptTable {
    /// The table a [`StaticOpts`] was written from.
    pub fn from_static(s: &StaticOpts) -> OptTable {
        let opt = |id, kind, ends| Opt { id, kind, ends };
        OptTable {
            longs: s
                .longs
                .iter()
                .map(|&(n, id, k, e)| (n.to_string(), opt(id, k, e)))
                .collect(),
            shorts: s
                .shorts
                .iter()
                .map(|&(c, id, k, e)| (c, opt(id, k, e)))
                .collect(),
            lenient: s.lenient,
            require_order: s.require_order,
        }
    }

    /// This table as the Rust expression of a [`StaticOpts`] (one line).
    pub fn to_rust(&self) -> String {
        let kind = |k: ValueKind| match k {
            ValueKind::None => "N",
            ValueKind::Required => "R",
            ValueKind::Optional => "O",
        };
        let longs: Vec<String> = self
            .longs
            .iter()
            .map(|(n, o)| format!("({n:?}, {}, {}, {})", o.id, kind(o.kind), o.ends))
            .collect();
        let shorts: Vec<String> = self
            .shorts
            .iter()
            .map(|(c, o)| format!("({c:?}, {}, {}, {})", o.id, kind(o.kind), o.ends))
            .collect();
        format!(
            "StaticOpts {{ longs: &[{}], shorts: &[{}], lenient: {}, require_order: {} }}",
            longs.join(", "),
            shorts.join(", "),
            self.lenient,
            self.require_order
        )
    }

    pub fn new(cmd: &Command) -> OptTable {
        let mut cmd = cmd.clone();
        Self::of_built(&mut cmd)
    }

    /// The table of `cmd`, built in place (api-0.106): the registry builds an applet's
    /// command once, takes its table here, and hands the same command to `parse`, where
    /// [`OptTable::new`] cloned it first and `parse` built another.
    pub fn of_built(cmd: &mut Command) -> OptTable {
        cmd.build();
        let cmd = &*cmd;
        let mut t = OptTable::default();
        for (id, a) in cmd.get_arguments().enumerate() {
            if a.is_positional() {
                if a.is_allow_hyphen_values_set() || a.is_allow_negative_numbers_set() {
                    t.lenient = true;
                }
                if a.is_trailing_var_arg_set() {
                    t.require_order = true;
                }
                continue;
            }
            if a.is_allow_hyphen_values_set() && a.is_last_set() {
                t.lenient = true;
            }
            let ends = matches!(
                a.get_action(),
                ArgAction::Help | ArgAction::HelpShort | ArgAction::HelpLong | ArgAction::Version
            ) || (matches!(a.get_action(), ArgAction::SetTrue)
                && matches!(a.get_id().as_str(), "help" | "version"));
            let o = Opt {
                id,
                kind: kind_of(a),
                ends,
            };
            for l in a.get_long_and_visible_aliases().into_iter().flatten() {
                t.longs.push((l.to_string(), o.clone()));
            }
            for l in a.get_aliases().into_iter().flatten() {
                if !t.longs.iter().any(|(n, _)| n == l) {
                    t.longs.push((l.to_string(), o.clone()));
                }
            }
            for s in a.get_short_and_visible_aliases().into_iter().flatten() {
                t.shorts.push((s, o.clone()));
            }
            // hidden short aliases too (`short_alias`), as hidden long ones above: grep's
            // `-y`, the obsolete synonym of `-i` (grep review, 2026-11-28; api-0.94)
            for s in a.get_all_short_aliases().into_iter().flatten() {
                if !t.shorts.iter().any(|(c, _)| *c == s) {
                    t.shorts.push((s, o.clone()));
                }
            }
        }
        t.require_order |= cmd.is_trailing_var_arg_set();
        t.lenient |= cmd.is_allow_external_subcommands_set();
        if t.lenient {
            t.require_order = false;
        }
        t
    }

    /// Whether GNU-style validation applies (see `lenient`).
    pub fn is_lenient(&self) -> bool {
        self.lenient
    }

    pub fn lookup_long(&self, name: &str) -> LongMatch {
        if let Some((n, o)) = self.longs.iter().find(|(n, _)| n == name) {
            return LongMatch::Found(n.clone(), o.kind);
        }
        let cands: Vec<&(String, Opt)> = self
            .longs
            .iter()
            .filter(|(n, _)| n.starts_with(name))
            .collect();
        match cands.as_slice() {
            [] => LongMatch::None,
            [(n, o)] => LongMatch::Found(n.clone(), o.kind),
            many => {
                let first = many[0].1.id;
                if many.iter().all(|(_, o)| o.id == first) {
                    LongMatch::Found(many[0].0.clone(), many[0].1.kind)
                } else {
                    // glibc compares each candidate with the *first* one only and marks
                    // the ones that differ, plus the first (`process_long_option`'s
                    // `ambig_set`): an alias of the first is not listed (`date --rfc` lists
                    // `--rfc-email '--rfc-3339'`, not `--rfc-822`/`--rfc-2822`), while an
                    // alias of a later candidate is.
                    LongMatch::Ambiguous(
                        many.iter()
                            .enumerate()
                            .filter(|(i, (_, o))| *i == 0 || o.id != first)
                            .map(|(_, (n, _))| n.clone())
                            .collect(),
                    )
                }
            }
        }
    }

    pub fn short(&self, c: char) -> Option<ValueKind> {
        self.shorts
            .iter()
            .find(|(s, _)| *s == c)
            .map(|(_, o)| o.kind)
    }

    /// Whether `arg` (an option) takes the *next* argument as its value.
    pub fn takes_next(&self, arg: &str) -> bool {
        if let Some(long) = arg.strip_prefix("--") {
            if long.is_empty() || long.contains('=') {
                return false;
            }
            return matches!(
                self.lookup_long(long),
                LongMatch::Found(_, ValueKind::Required)
            );
        }
        let Some(cluster) = arg.strip_prefix('-') else {
            return false;
        };
        let chars: Vec<char> = cluster.chars().collect();
        for (i, c) in chars.iter().enumerate() {
            match self.short(*c) {
                Some(ValueKind::Required) => return i + 1 == chars.len(),
                Some(ValueKind::Optional) => return false,
                Some(ValueKind::None) => {}
                None => return false,
            }
        }
        false
    }

    /// glibc's optional argument of a short option is the rest of its cluster (`sed
    /// -i.bak`, `date -Iseconds`), never the next argument; clap only takes it written as
    /// `-i=.bak`. Rewrites such clusters for clap (options only, up to `--`); a cluster
    /// already written `-i=x` keeps glibc's meaning (the value `=x`).
    pub fn inline_optional_shorts(&self, args: &[OsString], only: &[char]) -> Vec<OsString> {
        if self.lenient || only.is_empty() {
            return args.to_vec();
        }
        let mut out = Vec::with_capacity(args.len());
        let mut i = 0;
        while i < args.len() {
            let a = &args[i];
            i += 1;
            let Some(s) = a.to_str() else {
                out.push(a.clone());
                continue;
            };
            if s == "--" {
                out.extend(args[i - 1..].iter().cloned());
                break;
            }
            if let Some(long) = s.strip_prefix("--") {
                out.push(a.clone());
                if !long.contains('=')
                    && matches!(
                        self.lookup_long(long),
                        LongMatch::Found(_, ValueKind::Required)
                    )
                    && i < args.len()
                {
                    out.push(args[i].clone());
                    i += 1;
                }
                continue;
            }
            let Some(cluster) = s.strip_prefix('-').filter(|c| !c.is_empty()) else {
                out.push(a.clone());
                continue;
            };
            let mut rewritten = None;
            let mut value_next = false;
            for (pos, c) in cluster.char_indices() {
                match self.short(c) {
                    Some(ValueKind::None) => continue,
                    Some(ValueKind::Required) => {
                        value_next = pos + c.len_utf8() == cluster.len();
                        break;
                    }
                    Some(ValueKind::Optional) if !only.contains(&c) => continue,
                    Some(ValueKind::Optional) => {
                        let at = 1 + pos + c.len_utf8();
                        if at < s.len() {
                            rewritten = Some(OsString::from(format!("{}={}", &s[..at], &s[at..])));
                        }
                        break;
                    }
                    None => break,
                }
            }
            out.push(rewritten.unwrap_or_else(|| a.clone()));
            if value_next && i < args.len() {
                out.push(args[i].clone());
                i += 1;
            }
        }
        out
    }

    /// Checks `args` (without argv[0]) the way glibc `getopt_long` would, with argument
    /// permutation. `Err` is the GNU message without the `<prog>: ` prefix.
    pub fn validate(&self, args: &[OsString]) -> Result<(), String> {
        self.check(args).map(|_| ())
    }

    /// Whether option processing stops at the first operand (GNU's `+`; see the field).
    pub fn is_require_order(&self) -> bool {
        self.require_order
    }

    /// Like [`validate`](Self::validate), and returns how many of `args` matter: all of
    /// them, or up to and including a `--help`/`--version` option (glibc's caller exits
    /// there, so what follows is never parsed).
    pub fn check(&self, args: &[OsString]) -> Result<usize, String> {
        self.check_at(args).map_err(|(_, m)| m)
    }

    /// Like [`check`](Self::check); an error also says where glibc found it: the index in
    /// `args` of the option it was reading (api-0.80). Everything before that index was
    /// read without a getopt error, so GNU's own checks of those options ran first.
    pub fn check_at(&self, args: &[OsString]) -> Result<usize, (usize, String)> {
        self.walk(args).map(|(keep, _)| keep)
    }

    /// Like [`check_at`](Self::check_at), and whether glibc's loop stopped at a
    /// `--help`/`--version` option (then it is the last of the `keep` arguments). An
    /// argument that only looks like one is not: after `--`, or the value of an option.
    pub fn check_end(&self, args: &[OsString]) -> Result<(usize, bool), (usize, String)> {
        self.walk(args)
    }

    fn walk(&self, args: &[OsString]) -> Result<(usize, bool), (usize, String)> {
        if self.lenient {
            return Ok((args.len(), false));
        }
        let mut i = 0;
        while i < args.len() {
            let a = args[i].to_string_lossy(); // lint: allow(lossy) option names are ASCII
            let at = i;
            i += 1;
            if a == "--" {
                break;
            }
            if let Some(long) = a.strip_prefix("--") {
                let (name, inline) = match long.split_once('=') {
                    Some((n, v)) => (n, Some(v)),
                    None => (long, None),
                };
                match self.lookup_long(name) {
                    LongMatch::None => return Err((at, format!("unrecognized option '{a}'"))),
                    LongMatch::Ambiguous(c) => {
                        let list: Vec<String> = c.iter().map(|n| format!("'--{n}'")).collect();
                        return Err((
                            at,
                            format!(
                                "option '{a}' is ambiguous; possibilities: {}",
                                list.join(" ")
                            ),
                        ));
                    }
                    LongMatch::Found(full, _) if self.ends_long(&full) && inline.is_none() => {
                        return Ok((i, true));
                    }
                    LongMatch::Found(full, kind) => match (kind, inline) {
                        (ValueKind::None, Some(_)) => {
                            return Err((
                                at,
                                format!("option '--{full}' doesn't allow an argument"),
                            ));
                        }
                        (ValueKind::Required, None) => {
                            if i >= args.len() {
                                return Err((
                                    at,
                                    format!("option '--{full}' requires an argument"),
                                ));
                            }
                            i += 1;
                        }
                        _ => {}
                    },
                }
                continue;
            }
            let Some(cluster) = a.strip_prefix('-').filter(|c| !c.is_empty()) else {
                if self.require_order {
                    break; // `+`: the first operand (`-` included) ends the options
                }
                continue; // an operand (permutation: options may follow)
            };
            let chars: Vec<char> = cluster.chars().collect();
            for (k, c) in chars.iter().enumerate() {
                if self.shorts.iter().any(|(s, o)| s == c && o.ends) {
                    return Ok((i, true));
                }
                match self.short(*c) {
                    None => return Err((at, format!("invalid option -- '{c}'"))),
                    Some(ValueKind::None) => {}
                    Some(ValueKind::Optional) => break,
                    Some(ValueKind::Required) => {
                        if k + 1 == chars.len() {
                            if i >= args.len() {
                                return Err((at, format!("option requires an argument -- '{c}'")));
                            }
                            i += 1;
                        }
                        break;
                    }
                }
            }
        }
        Ok((args.len(), false))
    }

    /// Every getopt error of `args`, for an option loop that goes on after each one
    /// (`AppletImpl::GETOPT_CONTINUES`, api-0.81), the way glibc goes on: a bad long
    /// option is skipped whole, a bad character is skipped within its cluster, and a
    /// missing value is at the end of the arguments. Lenient tables report none.
    pub fn check_all(&self, args: &[OsString]) -> Checked {
        let mut c = Checked::default();
        if self.lenient {
            c.clean = args.to_vec();
            return c;
        }
        let fault = |c: &mut Checked, message: String, extra: Option<OsString>| {
            let mut before = c.clean.clone();
            before.extend(extra);
            c.faults.push(Fault { message, before });
        };
        let mut i = 0;
        while i < args.len() {
            let a = args[i].to_string_lossy(); // lint: allow(lossy) option names are ASCII
            i += 1;
            if a == "--" {
                c.clean.extend(args[i - 1..].iter().cloned());
                return c;
            }
            if let Some(long) = a.strip_prefix("--") {
                let (name, inline) = match long.split_once('=') {
                    Some((n, v)) => (n, Some(v)),
                    None => (long, None),
                };
                match self.lookup_long(name) {
                    LongMatch::None => fault(&mut c, format!("unrecognized option '{a}'"), None),
                    LongMatch::Ambiguous(m) => {
                        let list: Vec<String> = m.iter().map(|n| format!("'--{n}'")).collect();
                        let msg = format!(
                            "option '{a}' is ambiguous; possibilities: {}",
                            list.join(" ")
                        );
                        fault(&mut c, msg, None);
                    }
                    LongMatch::Found(full, _) if self.ends_long(&full) && inline.is_none() => {
                        c.clean.push(args[i - 1].clone());
                        c.ends = true;
                        return c;
                    }
                    LongMatch::Found(full, kind) => match (kind, inline) {
                        (ValueKind::None, Some(_)) => fault(
                            &mut c,
                            format!("option '--{full}' doesn't allow an argument"),
                            None,
                        ),
                        (ValueKind::Required, None) if i >= args.len() => {
                            fault(
                                &mut c,
                                format!("option '--{full}' requires an argument"),
                                None,
                            );
                            return c;
                        }
                        (ValueKind::Required, None) => {
                            c.clean.extend(args[i - 1..=i].iter().cloned());
                            i += 1;
                        }
                        _ => c.clean.push(args[i - 1].clone()),
                    },
                }
                continue;
            }
            let Some(cluster) = a.strip_prefix('-').filter(|c| !c.is_empty()) else {
                c.clean.push(args[i - 1].clone());
                if self.require_order {
                    c.clean.extend(args[i..].iter().cloned());
                    return c;
                }
                continue;
            };
            // The cluster as glibc reads it: the good characters are kept (`kept`), each
            // bad one is reported with what was read of the cluster before it.
            let chars: Vec<char> = cluster.chars().collect();
            let mut kept = String::from("-");
            let mut value_next = false;
            for (k, ch) in chars.iter().enumerate() {
                if self.shorts.iter().any(|(s, o)| s == ch && o.ends) {
                    kept.push(*ch);
                    c.clean.push(OsString::from(kept));
                    c.ends = true;
                    return c;
                }
                let partial = (kept.len() > 1).then(|| OsString::from(kept.clone()));
                match self.short(*ch) {
                    None => fault(&mut c, format!("invalid option -- '{ch}'"), partial),
                    Some(ValueKind::None) => kept.push(*ch),
                    Some(ValueKind::Optional) => {
                        kept.extend(&chars[k..]);
                        break;
                    }
                    Some(ValueKind::Required) => {
                        if k + 1 == chars.len() {
                            if i >= args.len() {
                                fault(
                                    &mut c,
                                    format!("option requires an argument -- '{ch}'"),
                                    partial,
                                );
                                return c;
                            }
                            value_next = true;
                        }
                        kept.extend(&chars[k..]);
                        break;
                    }
                }
            }
            if kept.len() > 1 {
                c.clean.push(OsString::from(kept));
            }
            if value_next {
                c.clean.push(args[i].clone());
                i += 1;
            }
        }
        c
    }

    /// Whether `arg` is a `--help`/`--version` (or a cluster ending in one): glibc's caller
    /// prints and exits when its loop reaches it (api-0.81).
    pub fn is_end(&self, arg: &std::ffi::OsStr) -> bool {
        let a = arg.to_string_lossy(); // lint: allow(lossy) option names are ASCII
        if let Some(long) = a.strip_prefix("--") {
            return !long.contains('=')
                && matches!(self.lookup_long(long), LongMatch::Found(full, _) if self.ends_long(&full));
        }
        a.strip_prefix('-').is_some_and(|c| {
            c.chars()
                .any(|ch| self.shorts.iter().any(|(s, o)| *s == ch && o.ends))
        })
    }

    fn ends_long(&self, full: &str) -> bool {
        self.longs.iter().any(|(n, o)| n == full && o.ends)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Arg;

    /// GNU cat's option table, in `cat.c` `long_options` order.
    fn cat() -> Command {
        let flag = |id: &'static str, s: char, l: Option<&'static str>| {
            let a = Arg::new(id).short(s).action(ArgAction::SetTrue);
            match l {
                Some(l) => a.long(l),
                None => a,
            }
        };
        Command::new("cat")
            .infer_long_args(true)
            .arg(flag("b", 'b', Some("number-nonblank")))
            .arg(flag("n", 'n', Some("number")))
            .arg(flag("s", 's', Some("squeeze-blank")))
            .arg(flag("v", 'v', Some("show-nonprinting")))
            .arg(flag("E", 'E', Some("show-ends")))
            .arg(flag("T", 'T', Some("show-tabs")))
            .arg(flag("A", 'A', Some("show-all")))
            .arg(flag("e", 'e', None))
            .arg(
                Arg::new("lines")
                    .long("lines")
                    .short('L')
                    .action(ArgAction::Set),
            )
            .arg(Arg::new("files").num_args(0..))
    }

    fn v(args: &[&str]) -> Result<(), String> {
        let a: Vec<OsString> = args.iter().map(OsString::from).collect();
        OptTable::new(&cat()).validate(&a)
    }

    /// glibc lists the first candidate and those that differ from it, so an alias of the
    /// first is left out and an alias of a later one is not (measured with GNU date 9.4:
    /// `--rfc` lists `'--rfc-email' '--rfc-3339'`).
    #[test]
    fn an_alias_of_the_first_candidate_is_not_listed() {
        let date = Command::new("date")
            .infer_long_args(true)
            .arg(
                Arg::new("R")
                    .short('R')
                    .long("rfc-email")
                    .visible_aliases(["rfc-822", "rfc-2822"])
                    .action(ArgAction::SetTrue),
            )
            .arg(Arg::new("rfc3339").long("rfc-3339").action(ArgAction::Set))
            .arg(
                Arg::new("x")
                    .long("rfc-x")
                    .visible_alias("rfc-y")
                    .action(ArgAction::SetTrue),
            );
        let t = OptTable::new(&date);
        assert_eq!(
            t.validate(&[OsString::from("--rfc")]).unwrap_err(),
            "option '--rfc' is ambiguous; possibilities: '--rfc-email' '--rfc-3339' '--rfc-x' '--rfc-y'"
        );
        assert!(t.validate(&[OsString::from("--rfc-2")]).is_ok());
    }

    /// A hidden short alias (`short_alias`) is an option like any other: grep's `-y` is `-i`
    /// (grep review 2026-11-28: it was refused as `invalid option -- 'y'`).
    #[test]
    fn a_hidden_short_alias_is_an_option() {
        let grep = Command::new("grep").arg(
            Arg::new("i")
                .short('i')
                .short_alias('y')
                .action(ArgAction::SetTrue),
        );
        let t = OptTable::new(&grep);
        assert!(t.validate(&[OsString::from("-y")]).is_ok());
        assert!(t.validate(&[OsString::from("-iy")]).is_ok());
        assert_eq!(
            t.validate(&[OsString::from("-z")]).unwrap_err(),
            "invalid option -- 'z'"
        );
    }

    #[test]
    fn glibc_messages() {
        assert_eq!(v(&["-x"]).unwrap_err(), "invalid option -- 'x'");
        assert_eq!(v(&["-nx"]).unwrap_err(), "invalid option -- 'x'");
        assert_eq!(
            v(&["--foo=1"]).unwrap_err(),
            "unrecognized option '--foo=1'"
        );
        assert_eq!(
            v(&["--s"]).unwrap_err(),
            "option '--s' is ambiguous; possibilities: '--squeeze-blank' '--show-nonprinting' '--show-ends' '--show-tabs' '--show-all'"
        );
        assert_eq!(
            v(&["--numb=3"]).unwrap_err(),
            "option '--numb=3' is ambiguous; possibilities: '--number-nonblank' '--number'"
        );
        assert_eq!(
            v(&["--squ=3"]).unwrap_err(),
            "option '--squeeze-blank' doesn't allow an argument"
        );
        assert_eq!(
            v(&["--lines"]).unwrap_err(),
            "option '--lines' requires an argument"
        );
        assert_eq!(
            v(&["-L"]).unwrap_err(),
            "option requires an argument -- 'L'"
        );
    }

    #[test]
    fn valid_command_lines() {
        assert!(v(&["-bn", "f", "--show-a", "-", "--", "-x"]).is_ok());
        assert!(v(&["--lines", "-x", "-L5", "-nL", "7", "--lines=3"]).is_ok());
        assert!(v(&["--help"]).is_ok());
        assert!(v(&["--he"]).is_ok(), "help is abbreviable too");
    }

    #[test]
    fn takes_next() {
        let t = OptTable::new(&cat());
        assert!(t.takes_next("--lines"));
        assert!(t.takes_next("--li"));
        assert!(!t.takes_next("--lines=3"));
        assert!(t.takes_next("-nL"));
        assert!(!t.takes_next("-L5"));
        assert!(!t.takes_next("-n"));
        assert!(!t.takes_next("file"));
        assert!(!t.takes_next("--"));
    }

    #[test]
    fn help_and_version_end_option_processing() {
        let a = |v: &[&str]| v.iter().map(OsString::from).collect::<Vec<_>>();
        let t = OptTable::new(&cat());
        assert_eq!(t.check(&a(&["--help", "--bogus"])), Ok(1));
        assert_eq!(t.check(&a(&["-n", "f", "--he", "-x"])), Ok(3));
        assert_eq!(t.check(&a(&["-h", "-x"])), Ok(1), "clap's auto -h");
        assert!(
            t.check(&a(&["--bogus", "--help"])).is_err(),
            "in order, like glibc"
        );
        assert_eq!(
            t.check(&a(&["--", "--help"])),
            Ok(2),
            "after -- it is an operand"
        );
    }

    /// GNU `basename`'s `+a s: z`: options up to the first operand, then operands only.
    fn basename() -> Command {
        Command::new("basename")
            .infer_long_args(true)
            .disable_help_flag(true)
            .arg(
                Arg::new("a")
                    .short('a')
                    .long("multiple")
                    .action(ArgAction::SetTrue),
            )
            .arg(
                Arg::new("s")
                    .short('s')
                    .long("suffix")
                    .action(ArgAction::Set),
            )
            .arg(Arg::new("help").long("help").action(ArgAction::SetTrue))
            .arg(
                Arg::new("name")
                    .action(ArgAction::Append)
                    .trailing_var_arg(true),
            )
    }

    #[test]
    fn require_order_commands_stop_at_the_first_operand() {
        let a = |v: &[&str]| v.iter().map(OsString::from).collect::<Vec<_>>();
        let t = OptTable::new(&basename());
        assert!(t.is_require_order() && !t.is_lenient());
        assert_eq!(t.check(&a(&["x", "-q", "--bogus", "--help"])), Ok(4));
        assert_eq!(t.check(&a(&["-", "-q"])), Ok(2), "`-` is the first operand");
        assert_eq!(
            t.check(&a(&["-q", "x"])).unwrap_err(),
            "invalid option -- 'q'"
        );
        assert_eq!(
            t.check(&a(&["-s"])).unwrap_err(),
            "option requires an argument -- 's'"
        );
        assert_eq!(
            t.check(&a(&["-a", "--suf"])).unwrap_err(),
            "option '--suffix' requires an argument"
        );
        assert_eq!(t.check(&a(&["-s", "-a", "x"])), Ok(3), "-a is -s's value");
        assert_eq!(t.check(&a(&["--help", "--bogus"])), Ok(1));
        assert_eq!(t.check(&a(&["x", "--help"])), Ok(2), "an operand, not help");
    }

    #[test]
    fn lenient_commands_skip_validation() {
        let c = Command::new("seq").arg(Arg::new("n").num_args(1..).allow_hyphen_values(true));
        let t = OptTable::new(&c);
        assert!(t.is_lenient());
        assert!(t.validate(&[OsString::from("-1")]).is_ok());
    }

    #[test]
    fn optional_short_values_go_inline_for_clap() {
        let cmd = Command::new("x")
            .arg(
                clap::Arg::new("i")
                    .short('i')
                    .num_args(0..=1)
                    .require_equals(true),
            )
            .arg(clap::Arg::new("n").short('n').action(ArgAction::SetTrue))
            .arg(clap::Arg::new("e").short('e').action(ArgAction::Append))
            .arg(clap::Arg::new("ops").num_args(0..));
        let t = OptTable::new(&cmd);
        let v = |a: &[&str]| -> Vec<String> {
            let args: Vec<OsString> = a.iter().map(OsString::from).collect();
            t.inline_optional_shorts(&args, &['i'])
                .into_iter()
                .map(|s| s.into_string().unwrap())
                .collect()
        };
        assert_eq!(v(&["-i.bak", "s/a/b/"]), ["-i=.bak", "s/a/b/"]);
        assert_eq!(v(&["-ni.bak"]), ["-ni=.bak"]);
        assert_eq!(v(&["-i", "f"]), ["-i", "f"]);
        assert_eq!(v(&["-i=x"]), ["-i==x"]);
        assert_eq!(
            v(&["-e", "-i.x", "-i.y"]),
            ["-e", "-i.x", "-i=.y"],
            "a value is not an option"
        );
        assert_eq!(v(&["--", "-i.x"]), ["--", "-i.x"]);
        let args = vec![OsString::from("-in")];
        assert_eq!(
            t.inline_optional_shorts(&args, &[]),
            args,
            "not opted in: unchanged"
        );
    }
}
