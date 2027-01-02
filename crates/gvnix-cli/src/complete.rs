//! Completion (02 §3.5.3): the answers for bash, zsh, fish and `gvnix sh` come from the
//! registry, so no command is forgotten and a new option completes at once. A command is
//! never run for it: `describe()` says which fields its rows would have.

mod line;
mod values;

use gvnix_applet_api::{DynApplet, PlanCtx, Requirements, find, registered};
use gvnix_core::Schema;
use gvnix_runner::{applet_word, split};
use line::Line;
use std::ffi::OsString;
use std::io::Write as _;

/// What may stand at the cursor.
#[derive(Debug, Default, PartialEq)]
pub struct Answer {
    /// Whole words (without quotes) and what they are.
    pub items: Vec<(String, String)>,
    /// What else fits: names of files, which the shell knows best.
    pub paths: Paths,
    /// The word goes on after what was chosen: no space behind it.
    pub open: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Paths {
    #[default]
    None,
    Files,
    Dirs,
}

impl Answer {
    fn files() -> Self {
        Self {
            paths: Paths::Files,
            ..Self::default()
        }
    }
    /// Those of `words` that begin with `typed`, each after `before`.
    fn of<S: AsRef<str>>(before: &str, typed: &str, words: impl IntoIterator<Item = S>) -> Self {
        let items = words
            .into_iter()
            .filter(|w| w.as_ref().starts_with(typed))
            .map(|w| (format!("{before}{}", w.as_ref()), String::new()))
            .collect();
        Self {
            items,
            ..Self::default()
        }
    }
    fn open(mut self) -> Self {
        self.open = true;
        self
    }
}

/// `gvnix WORD` that are no applets, with what follows.
const COMMANDS: &[(&str, &str, &[&str])] = &[
    ("run", "run a pipeline of applets", &[]),
    ("explain", "show how a command would run", &[]),
    (
        "ports",
        "stored output and input ports",
        &["list", "show", "check", "test", "chats", "new"],
    ),
    (
        "snapshot",
        "stored results and their differences",
        &["list", "show", "rm", "rows", "diff"],
    ),
    (
        "secret",
        "stored credentials",
        &["list", "check", "init", "set"],
    ),
    (
        "pkg",
        "more commands and data, in signed packages",
        &["list", "install", "update", "remove", "verify"],
    ),
    (
        "install-links",
        "links with the applets' names",
        &[
            "--prefixed",
            "--plain",
            "--with-sh",
            "--remove",
            "--dry-run",
        ],
    ),
    (
        "serve",
        "the page in the browser",
        &["--open", "--address", "--https", "--set-password"],
    ),
    ("sh", "a shell with the applets built in", &[]),
    ("actions", "what a command may do, for policies", &[]),
    (
        "describe",
        "the fields of a command's rows",
        &["--unavailable"],
    ),
    (
        "help",
        "help on SQL, functions or an applet",
        &["sql", "functions"],
    ),
    (
        "completion",
        "a script for your shell's completion",
        &["bash", "zsh", "fish"],
    ),
];

/// The options that every applet has, with their help.
const COMMON: &[(&str, &str)] = &[
    ("sql", "filter, sort or compute with SQL"),
    ("select", "only these fields"),
    ("emit", "output format"),
    ("in", "input format"),
    (
        "port",
        "send rows or text to a file, S3, MQTT, NATS or Telegram",
    ),
    ("profile", "profile of ports and secrets"),
    ("routes", "file with rules for output ports"),
    ("crlf", "line ends of the input"),
    ("seed", "seed for random functions"),
    ("schema", "declared fields of the input"),
    ("schema-required", "refuse an input without a schema"),
    ("store", "where large sorts keep their rows"),
    ("snapshot", "store the rows under a name"),
    ("snapshot-force", "the same, replacing an older one"),
    ("diff", "what changed since a snapshot"),
    ("diff-ignore", "fields that --diff leaves out"),
    ("dry-run", "show what would be done"),
    ("stats", "counts with --dry-run"),
    ("explain", "show how the command would run"),
    ("allow-inline-secrets", "accept a password in an address"),
    ("fail-on-change", "exit 1 when --diff finds a change"),
    ("examples", "examples of this command"),
];

fn is_flag(name: &str) -> bool {
    matches!(
        name,
        "dry-run"
            | "stats"
            | "explain"
            | "allow-inline-secrets"
            | "fail-on-change"
            | "schema-required"
            | "examples"
    )
}

/// The answer for `words`, the last of which the cursor is in.
fn answer(words: &[String]) -> Answer {
    let Some((cur, before)) = words.split_last() else {
        return Answer::default();
    };
    // the last stage of `gvnix A … __p__ B …`
    let sep = gvnix_runner::pipe_word(&crate::session().env);
    let gvnix = before.first().is_some_and(|w| is_gvnix(w));
    let (stage, first) = match before.iter().rposition(|w| OsString::from(w) == sep) {
        Some(i) if gvnix => (&before[i + 1..], false),
        _ if gvnix => (&before[1..], true),
        _ => (before, false),
    };
    let Some(name) = stage.first() else {
        let mut a = applets(cur);
        if first {
            let more = COMMANDS.iter().filter(|c| c.0.starts_with(cur.as_str()));
            a.items.extend(more.map(|c| (c.0.into(), c.1.into())));
            if cur.starts_with('-') {
                a = Answer::of("", cur, ["--list", "--version", "--help", "--batch"]);
            }
        }
        return a;
    };
    if let Some(a) = find(applet_word(name)) {
        return match stage.get(1..).unwrap_or_default() {
            [] if name == "pkg" && !cur.starts_with('-') => command(name, &[], cur),
            [what, ..] if name == "pkg" && what != "install" && !cur.starts_with('-') => {
                command(name, std::slice::from_ref(what), cur)
            }
            rest => applet(a, rest, cur),
        };
    }
    if !first {
        return Answer::files();
    }
    command(name, &stage[1..], cur)
}

fn is_gvnix(w: &str) -> bool {
    let n = w.rsplit(['/', '\\']).next().unwrap_or(w);
    n == "gvnix" || n == "gvnix.exe"
}

fn applets(typed: &str) -> Answer {
    let items = registered()
        .into_iter()
        .map(|a| a.meta())
        .filter(|m| m.name.starts_with(typed))
        .map(|m| m.name.to_string())
        .chain(
            packages()
                .into_iter()
                .filter(|n| n.starts_with(typed) && find(n).is_some()),
        )
        .map(|n| (about(&n), n))
        .map(|(about, n)| (n, about))
        .collect();
    Answer {
        items,
        ..Answer::default()
    }
}

fn about(name: &str) -> String {
    let text = find(name).and_then(|a| a.command().get_about().map(|t| t.to_string()));
    short(&text.unwrap_or_default())
}

/// The first line of a help text, not too long for a list.
fn short(t: &str) -> String {
    let l = t.trim().lines().next().unwrap_or("").replace('\t', " ");
    match l.char_indices().nth(70) {
        Some((i, _)) => format!("{}…", l[..i].trim_end()),
        None => l,
    }
}

/// After `gvnix NAME`, a word of [`COMMANDS`].
fn command(name: &str, args: &[String], cur: &str) -> Answer {
    let Some(c) = COMMANDS.iter().find(|c| c.0 == name) else {
        return Answer::files();
    };
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    match (name, words.as_slice()) {
        ("run" | "explain" | "actions" | "help", []) => {
            let mut a = applets(cur);
            a.items.extend(Answer::of("", cur, c.2).items);
            a
        }
        ("describe", [] | ["--unavailable"]) => {
            let mut a = applets(cur);
            if words.is_empty() {
                a.items.extend(Answer::of("", cur, c.2).items);
            }
            a
        }
        ("run" | "explain" | "actions" | "describe" | "help", _) => {
            let rest = args.iter().position(|w| !w.starts_with('-'));
            match rest.and_then(|i| Some((find(applet_word(&args[i]))?, i))) {
                Some((a, i)) => applet(a, &args[i + 1..], cur),
                None => Answer::files(),
            }
        }
        ("pkg", [_, ..]) => Answer::of("", cur, packages()),
        ("ports" | "snapshot" | "secret" | "completion" | "pkg", []) => Answer::of("", cur, c.2),
        ("ports", ["show" | "test", ..]) => Answer::of("", cur, ports()),
        ("ports", ["new"]) => {
            let v = gvnix_runner::profile::schemes();
            Answer::of("", cur, v.iter().map(|s| format!("{s}/"))).open()
        }
        ("snapshot", ["show" | "rm" | "rows" | "diff", ..]) => Answer::of("", cur, snapshots(None)),
        ("secret", ["check"] | ["set"]) => Answer::of("", cur, secrets()),
        ("secret", ["init", ..]) => Answer::of("", cur, ["--pin", "--force"]),
        ("secret", _) => Answer::of("", cur, ["--profile"]),
        ("completion", _) => Answer::of("", cur, ["--plain"]),
        ("install-links", _) if !cur.starts_with('-') => Answer {
            paths: Paths::Dirs,
            ..Answer::default()
        },
        ("install-links" | "serve", _) => Answer::of("", cur, c.2),
        _ => Answer::files(),
    }
}

/// The installed packages.
fn packages() -> Vec<String> {
    gvnix_pkg::cmd::installed(&|k| std::env::var_os(k))
}

/// `@SCHEME/NAME` of the stored ports.
fn ports() -> Vec<String> {
    let l = gvnix_runner::profile::list(&crate::ports::dirs(&crate::session()));
    l.into_iter()
        .filter(|p| !p.shadowed)
        .map(|p| p.name)
        .collect()
}

fn snapshots(applet: Option<&str>) -> Vec<String> {
    let l = gvnix_runner::snapshot::list(&|k: &str| std::env::var_os(k), applet);
    l.into_iter()
        .map(|s| {
            let n = s.label();
            match applet {
                // `u:ls/monday` is `monday` after `ls --diff`
                Some(_) => n.rsplit('/').next().unwrap_or(&n).to_string(),
                None => n,
            }
        })
        .collect()
}

fn secrets() -> Vec<String> {
    use gvnix_secrets::SecretProvider as _;
    let Some(h) = gvnix_sys::gvnix_home(&|k| std::env::var_os(k)) else {
        return Vec::new();
    };
    let l = gvnix_secrets::FileProvider::new(h.join("creds")).list();
    let mut v: Vec<String> = l.unwrap_or_default().into_iter().map(|r| r.name).collect();
    if let Ok(Some(c)) = crate::secret::vault(&h) {
        v.extend(c.names().map(str::to_string));
    }
    v.sort();
    v.dedup();
    v
}

/// The option that a word before the cursor leaves waiting for its value.
enum Waiting {
    Nothing,
    Common(String),
    Own(String),
    /// After `--`: only operands.
    Operands,
}

/// After an applet's name: `args` before the cursor's word `cur`.
fn applet(a: &'static dyn DynApplet, args: &[String], cur: &str) -> Answer {
    let table = a.options();
    let claimed = a.claimed_options();
    let common = |n: &str| COMMON.iter().any(|c| c.0 == n) && !claimed.contains(&n);
    let mut verbatim = a.verbatim_args();
    let mut waits = Waiting::Nothing;
    for w in args {
        waits = match waits {
            Waiting::Operands => Waiting::Operands,
            Waiting::Common(_) | Waiting::Own(_) => Waiting::Nothing,
            Waiting::Nothing if w == split::MARKER => {
                verbatim = false;
                Waiting::Nothing
            }
            Waiting::Nothing if verbatim => Waiting::Nothing,
            Waiting::Nothing if w == "--" => Waiting::Operands,
            Waiting::Nothing => match w.strip_prefix("--") {
                Some(n)
                    if (common(n) && !is_flag(n))
                        || n.starts_with("out_")
                        || n.starts_with("err_") =>
                {
                    if n.contains('=') {
                        Waiting::Nothing
                    } else {
                        Waiting::Common(n.to_string())
                    }
                }
                _ if table.takes_next(w) => Waiting::Own(w.clone()),
                _ => Waiting::Nothing,
            },
        };
    }
    match &waits {
        Waiting::Operands => return operand(a),
        Waiting::Common(n) => return common_value(a, args, n, "", cur),
        Waiting::Own(o) => return own_value(a, o, "", cur),
        Waiting::Nothing => {}
    }
    if verbatim {
        return if cur.starts_with("--g") {
            Answer::of("", cur, [split::MARKER])
        } else {
            operand(a)
        };
    }
    if let Some((n, v)) = cur.strip_prefix("--").and_then(|c| c.split_once('=')) {
        let before = format!("--{n}=");
        return if common(n) || n.starts_with("out_") || n.starts_with("err_") {
            common_value(a, args, n, &before, v)
        } else {
            own_value(a, &format!("--{n}"), &before, v)
        };
    }
    if cur.starts_with('-') {
        return options(a, cur, &common);
    }
    operand(a)
}

fn operand(a: &'static dyn DynApplet) -> Answer {
    Answer {
        paths: match a.meta().name {
            "rmdir" | "mkdir" => Paths::Dirs,
            "sleep" | "seq" | "yes" | "true" | "false" | "pgrep" | "pkill" | "pidof" | "kill"
            | "factor" | "expr" | "nproc" | "arch" | "whoami" | "logname" | "uname" | "ping" => {
                Paths::None
            }
            _ => Paths::Files,
        },
        ..Answer::default()
    }
}

/// The options that begin with `cur`.
fn options(a: &'static dyn DynApplet, cur: &str, common: &dyn Fn(&str) -> bool) -> Answer {
    let cmd = a.command();
    let mut items = Vec::new();
    let mut open = Vec::new();
    for arg in cmd.get_arguments() {
        if arg.is_positional() || arg.is_hide_set() {
            continue;
        }
        let help = short(&arg.get_help().map(|h| h.to_string()).unwrap_or_default());
        let longs = arg.get_long().into_iter();
        let mut any = false;
        for l in longs.chain(arg.get_visible_aliases().unwrap_or_default()) {
            any = true;
            let l = format!("--{l}");
            // a value that only `--opt=VALUE` can give, or that has a list, goes on with `=`
            let takes = arg.get_num_args().is_some_and(|n| n.takes_values())
                || arg.get_action().takes_values();
            let optional = arg.get_num_args().is_some_and(|n| n.min_values() == 0);
            if !l.starts_with(cur) {
                continue;
            }
            let list = values::of(a.meta().name, &l);
            let some = |v: &&str| !refused(a, &format!("{l}={v}"));
            if takes && list.is_some_and(|v| v.iter().any(some)) {
                open.push((format!("{l}="), help.clone()));
            } else if !takes || optional {
                // tar's `--totals` is there, its `--totals=SIGNAL` is not
                if !refused(a, &l) {
                    items.push((l, help.clone()));
                }
            } else if !refused(a, &format!("{l}=1")) {
                items.push((l, help.clone()));
            }
        }
        if let Some(c) = arg.get_short()
            && (cur == format!("-{c}") || (cur == "-" && !any))
            && !refused(a, &format!("-{c}"))
        {
            items.push((format!("-{c}"), help));
        }
    }
    for (n, h) in COMMON.iter().filter(|c| common(c.0)) {
        let l = format!("--{n}");
        if l.starts_with(cur) {
            items.push((l, (*h).to_string()));
        }
    }
    for l in ["--help", "--version", "--gvnix-version"] {
        if l.starts_with(cur) && !items.iter().any(|i| i.0 == l) {
            items.push((l.into(), String::new()));
        }
    }
    // Several: the shell shows them and adds nothing. A single `--sort=`: no space after it.
    let one = items.is_empty() && open.len() == 1;
    items.append(&mut open);
    items.sort();
    items.dedup_by(|a, b| a.0 == b.0);
    // `-la` and other clusters: complete as they are
    if items.is_empty() && cur.len() > 1 && !cur.starts_with("--") {
        items.push((cur.to_string(), String::new()));
    }
    Answer {
        items,
        paths: Paths::None,
        open: one,
    }
}

/// Whether the applet knows `word` only to say that gvnix does not have it yet. Its parser
/// knows; nothing runs.
fn refused(a: &'static dyn DynApplet, word: &str) -> bool {
    let argv = [a.meta().name, word, "1", "2"].map(OsString::from);
    crate::query::parse(a, &argv).is_err_and(|(m, _)| m.contains("not supported by gvnix yet"))
}

/// The value of one of the applet's own options.
fn own_value(a: &'static dyn DynApplet, option: &str, before: &str, typed: &str) -> Answer {
    // `-t` and `--time` are one option; an abbreviation is the option it begins
    let cmd = a.command();
    let cluster = option.strip_prefix('-').filter(|o| !o.starts_with('-'));
    let arg = cmd.get_arguments().find(|x| match cluster {
        Some(c) => x.get_short().is_some() && x.get_short() == c.chars().last(),
        None => {
            let o = option.trim_start_matches('-');
            x.get_long() == Some(o) || x.get_all_aliases().unwrap_or_default().contains(&o)
        }
    });
    let long = arg.and_then(|x| x.get_long()).map(|l| format!("--{l}"));
    let long = long.unwrap_or_else(|| option.to_string());
    if let Some(v) = values::of(a.meta().name, &long) {
        let v = v.iter().filter(|v| !refused(a, &format!("{long}={v}")));
        return Answer::of(before, typed, v);
    }
    let given: Vec<String> = arg
        .map(|x| {
            let v = x.get_possible_values();
            v.iter().map(|v| v.get_name().to_string()).collect()
        })
        .unwrap_or_default();
    if !given.is_empty() {
        return Answer::of(before, typed, given);
    }
    if long.contains("dir") && !long.contains("no-") {
        return Answer {
            paths: Paths::Dirs,
            ..Answer::default()
        };
    }
    Answer::files()
}

/// The value of an option that every applet has.
fn common_value(
    a: &'static dyn DynApplet,
    args: &[String],
    name: &str,
    before: &str,
    typed: &str,
) -> Answer {
    match name {
        "sql" => sql(&fields(a, args), before, typed),
        _ if name.starts_with("out_") || name.starts_with("err_") => {
            sql(&fields(a, args), before, typed)
        }
        "select" | "diff-ignore" => {
            let (done, last) = match typed.rfind(',') {
                Some(i) => typed.split_at(i + 1),
                None => ("", typed),
            };
            let have: Vec<&str> = done.split(',').collect();
            let f = fields(a, args);
            let left = f.iter().filter(|f| !have.contains(&f.as_str()));
            Answer::of(&format!("{before}{done}"), last, left).open()
        }
        "emit" => {
            let mut all = Answer::of(before, typed, gvnix_formats::ENCODERS);
            if "fmt:".starts_with(typed) {
                all.items
                    .push((format!("{before}fmt:"), "a template".into()));
            }
            all
        }
        "in" => Answer::of(before, typed, gvnix_formats::DECODERS),
        "store" => Answer::of(before, typed, ["memory", "spill", "sqlite", "auto"]),
        "diff" => Answer::of(before, typed, snapshots(Some(a.meta().name))),
        "port" => {
            let Some((port, uri)) = typed.split_once('=') else {
                let names = a.meta().outputs.iter().map(|o| format!("{}=", o.name));
                return Answer::of(before, typed, names).open();
            };
            let before = format!("{before}{port}=");
            let mut all = Answer::of(&before, uri, ports().iter().map(|p| format!("@{p}")));
            // one that goes on (`s3://`) keeps the space away from all of them
            let schemes = gvnix_runner::profile::schemes();
            // web addresses are inputs
            let schemes = schemes.iter().filter(|s| port == "in" || **s != "http");
            let s = schemes.map(|s| match *s {
                "http" => "https://".to_string(),
                s => format!("{s}://"),
            });
            let s = Answer::of(&before, uri, s);
            all.open = all.items.is_empty();
            all.items.extend(s.items);
            if all.items.is_empty() {
                return Answer::files();
            }
            all
        }
        "routes" | "schema" => Answer::files(),
        _ => Answer::default(),
    }
}

/// The fields of the rows that `args` would give; without them when they cannot be read yet.
fn fields(a: &'static dyn DynApplet, args: &[String]) -> Vec<String> {
    let name = a.meta().name;
    let plan = PlanCtx {
        prog: name.into(),
        ..Default::default()
    };
    // the last word is the option that waits for the value
    let whole = args.split_last().map_or(args, |(l, r)| {
        if l.starts_with("--") && !l.contains('=') {
            r
        } else {
            args
        }
    });
    for args in [whole, &[]] {
        let mut argv = vec![OsString::from(name)];
        argv.extend(args.iter().map(OsString::from));
        let d = crate::query::parse(a, &argv).ok().and_then(|p| {
            let need = Requirements::default();
            a.describe(&p, &[Schema::text()], &need, &plan).ok()
        });
        if let Some(d) = d {
            return d.schema.fields.iter().map(|f| f.path.to_string()).collect();
        }
    }
    Vec::new()
}

const KEYWORDS: &[&str] = &[
    "SELECT", "WHERE", "ORDER BY", "GROUP BY", "HAVING", "LIMIT", "AND", "OR", "NOT", "LIKE",
    "ILIKE", "REGEXP", "IN", "IS", "NULL", "BETWEEN", "AS", "ASC", "DESC", "DISTINCT",
];

/// Inside a `--sql` fragment: a field, a function or a keyword.
fn sql(fields: &[String], before: &str, typed: &str) -> Answer {
    // in a text of its own there is nothing to say
    if typed.matches('\'').count() % 2 == 1 {
        return Answer::default();
    }
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '.';
    let at = typed.trim_end_matches(word).len();
    let (done, last) = typed.split_at(at);
    let before = format!("{before}{done}");
    if last.is_empty() && done.trim().is_empty() {
        return Answer::of(
            &before,
            "",
            ["SELECT", "WHERE", "GROUP BY", "ORDER BY", "LIMIT"],
        )
        .open();
    }
    let mut a = Answer::of(&before, last, fields).open();
    if last.is_empty() {
        return a;
    }
    let upper = last.to_ascii_uppercase();
    a.items.extend(Answer::of(&before, &upper, KEYWORDS).items);
    let lower = last.to_ascii_lowercase();
    let functions = gvnix_sql::FunctionRegistry::builtin().list();
    let names = functions.iter().map(|f| format!("{}(", f.name));
    a.items.extend(Answer::of(&before, &lower, names).items);
    a.items.sort();
    a.items.dedup_by(|a, b| a.0 == b.0);
    a
}

/// `gvnix __complete SHELL LINE [WORDBREAKS]`: LINE is the command line up to the cursor. The
/// first line of the answer is `:files`, `:dirs` or `:none`, with ` open` when no space follows;
/// then the words, with a tab and what they are for the shells that show it.
pub fn callback(args: &[OsString]) -> u8 {
    let text = |i: usize| args.get(i).and_then(|a| a.to_str());
    let (Some(shell), Some(l)) = (text(0), text(1)) else {
        return 2;
    };
    let line = line::read(l);
    let a = match line.redirect {
        true => Answer::files(),
        false => answer(&line.words),
    };
    let paths = match a.paths {
        Paths::Files => ":files",
        Paths::Dirs => ":dirs",
        Paths::None => ":none",
    };
    let mut out = format!("{paths}{}\n", if a.open { " open" } else { "" });
    // bash replaces only what follows the last of its break characters
    let cut = if shell == "bash" {
        line.typed_before_break(text(2).unwrap_or(" \t\n\"'><=;|&(:"))
    } else {
        0
    };
    for (w, about) in &a.items {
        out.push_str(w.get(cut..).unwrap_or(w));
        if shell != "bash" {
            out.push('\t');
            out.push_str(about);
        }
        out.push('\n');
    }
    let _ = std::io::stdout().lock().write_all(out.as_bytes());
    0
}

/// For `gvnix sh`: where the word at the end of `text` begins, and what may replace it, as it
/// is written on the line. `None`: not our command, or a file name.
pub fn in_shell(text: &str) -> Option<gvnix_shell::Completed> {
    let line = line::read(text);
    let first = line.words.first()?;
    let ours = is_gvnix(first) || find(applet_word(first)).is_some();
    if line.words.len() < 2 || !ours || line.redirect {
        return None;
    }
    let a = answer(&line.words);
    if a.items.is_empty() && a.paths != Paths::None {
        return None;
    }
    let words = a.items.into_iter().map(|(w, _)| line.written(&w)).collect();
    Some(gvnix_shell::Completed {
        start: line.start,
        words,
        open: a.open,
    })
}

/// `gvnix completion SHELL [--plain]`: the script.
pub fn script(args: &[OsString]) -> u8 {
    let words: Vec<&str> = args.iter().filter_map(|a| a.to_str()).collect();
    let plain = words.contains(&"--plain");
    let shell = words.iter().find(|w| **w != "--plain");
    let bad = words.len() != args.len() || words.len() > 1 + usize::from(plain);
    let text = match shell.copied() {
        Some("bash") if !bad => include_str!("complete/bash.sh"),
        Some("zsh") if !bad => include_str!("complete/zsh.zsh"),
        Some("fish") if !bad => include_str!("complete/fish.fish"),
        _ => {
            eprintln!(
                "usage: gvnix completion bash|zsh|fish [--plain]\n\
                 prints a script; --plain: also for ls, cp and the other names themselves"
            );
            return 2;
        }
    };
    let mut names = vec!["gvnix".to_string()];
    for a in registered() {
        let n = a.meta().name;
        if n != "[" {
            names.push(format!("{}{n}", gvnix_runner::LINK_PREFIX));
            if plain {
                names.push(n.to_string());
            }
        }
    }
    let exe = std::env::current_exe().unwrap_or_default();
    let exe = exe.to_str().unwrap_or("gvnix").replace('\'', r"'\''");
    let text = text
        .replace("@NAMES@", &names.join(" "))
        .replace("@GVNIX@", &exe);
    let _ = std::io::stdout().lock().write_all(text.as_bytes());
    0
}

impl Line {
    /// `word` as it goes on the line in place of what was typed: in the quote that was opened.
    fn written(&self, word: &str) -> String {
        match self.quote {
            Some((q, at)) => {
                let (plain, rest) = word.split_at_checked(at).unwrap_or(("", word));
                format!("{plain}{q}{rest}")
            }
            None => word.to_string(),
        }
    }
}

#[cfg(test)]
mod tests;
