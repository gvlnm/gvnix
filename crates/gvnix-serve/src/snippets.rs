//! Snippets (docs/ideas/web-local.md, "The 0.1 playground"): one command with a form of typed
//! parameters. The same format for System (built in), User (`$GVNIX_HOME/snippets`) and
//! Public (a bundle signed with the owner's key).
//!
//! A snippet is a YAML file (owner 2026-12-12): its `command:` is one line as you would type it
//! in sh, split into words by sh's quoting (`'…'`, `"…"`, `\`) when it loads. Pipes, `;`, `&`,
//! redirections, `$…` and backquotes are refused there: one command now, `script:` later
//! through brush.
//!
//! The rules that keep a filled-in snippet one read-only command:
//! - no shell: the words run as they stand, each `{name}` replaced;
//! - a `path`, `text` or `pattern` value is only ever a whole argv element (or, for `text` and
//!   `pattern`, an SQL string literal written `{name:sql}`); inside an argument only typed
//!   values go (`int`, `size`, `duration`, `choice`, `snapshot`, `index`);
//! - a value never starts an option: a path that does not start with `/`, `~` or `.` gets
//!   `./` in front; a text or pattern that starts with `-` is refused;
//! - the first word is an applet that is not an `Effect` applet (no `rm`, `kill`…); and every
//!   run carries a read-only policy besides ([`crate::READ_ONLY_POLICY`]), which covers what
//!   a reading applet could still do (`find -delete`, `-exec`).

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The groups in the page's tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum Group {
    System,
    User,
    Public,
}

/// What the result is: rows (a table with the command's fields) or text lines.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Output {
    #[default]
    Rows,
    Text,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ParamType {
    Path,
    Text,
    Pattern,
    Int,
    Size,
    Duration,
    Choice,
    /// The name of a saved snapshot of the same command (`u:before-update`).
    Snapshot,
    /// The name of a file index of the user's (`docs`); none: the newest.
    Index,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Param {
    pub name: String,
    pub label: String,
    #[serde(rename = "type")]
    pub ty: ParamType,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<serde_json::Value>,
    /// Another default on some systems (`{windows: SYSTEM}`): there it takes the place of
    /// `default` as the snippet is read, so the page only ever sees one.
    #[serde(default, skip_serializing)]
    pub default_on: std::collections::BTreeMap<String, serde_json::Value>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub required: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<i64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub help: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snippet {
    pub version: u32,
    pub id: String,
    pub title: String,
    pub category: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub help: String,
    /// One command line, sh quoting (`grep -rIn -- {pattern} {path}`); a leading `gvnix` is
    /// allowed and dropped.
    pub command: String,
    /// Another command on some systems, as [`Param::default_on`].
    #[serde(default, skip_serializing)]
    pub command_on: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    pub params: Vec<Param>,
    #[serde(default)]
    pub output: Output,
    /// The applets whose examples and fields the page offers next to this snippet (owner
    /// 2026-12-12); empty: the command's own applet.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub help_for: Vec<String>,
    /// The systems the command works on (`linux`, `macos`, `windows`); empty: every system gvnix serve
    /// runs on. The page does not show a snippet for another system (`free` on a Mac).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub platforms: Vec<String>,
    /// `command` split into words ([`Snippet::prepare`]); not in the file.
    #[serde(skip)]
    pub argv: Vec<String>,
}

/// The systems a snippet's `platforms` may name: those `gvnix serve` runs on.
pub const PLATFORMS: &[&str] = &["linux", "macos", "windows"];

impl Snippet {
    /// Whether the snippet is for the system this gvnix runs on.
    pub fn runs_here(&self) -> bool {
        self.platforms.is_empty() || self.platforms.iter().any(|p| p == std::env::consts::OS)
    }
}

/// Splits one command line into words as sh would quote them, with no expansion: `'…'` is
/// literal, `"…"` keeps `\"` and `\\` as escapes, `\` outside quotes takes the next character.
/// What would make it more than one plain command is refused.
pub fn split_command(line: &str) -> Result<Vec<String>, String> {
    let mut words = Vec::new();
    let mut cur = String::new();
    let mut has = false;
    let mut it = line.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            ' ' | '\t' => {
                if has {
                    words.push(std::mem::take(&mut cur));
                    has = false;
                }
            }
            '\'' => {
                has = true;
                loop {
                    match it.next() {
                        Some('\'') => break,
                        Some(c) => cur.push(c),
                        None => return Err("a single quote is not closed".into()),
                    }
                }
            }
            '"' => {
                has = true;
                loop {
                    match it.next() {
                        Some('"') => break,
                        Some('\\') if matches!(it.peek(), Some('"' | '\\')) => {
                            cur.push(it.next().unwrap_or_default())
                        }
                        Some(c @ ('$' | '`')) => {
                            return Err(format!(
                                "{c:?} inside double quotes: nothing is expanded here, use single quotes"
                            ));
                        }
                        Some(c) => cur.push(c),
                        None => return Err("a double quote is not closed".into()),
                    }
                }
            }
            '\\' => match it.next() {
                Some(c) => {
                    has = true;
                    cur.push(c);
                }
                None => return Err("a \\ at the end".into()),
            },
            '|' | ';' | '&' | '<' | '>' | '(' | ')' | '$' | '`' | '\n' | '\r' => {
                return Err(format!(
                    "{c:?}: one command only (no pipes, ;, &, redirections or $…); quote it if it is text"
                ));
            }
            '#' if !has => {
                return Err("'#' starts a comment in sh: quote it if it is text".into());
            }
            c => {
                has = true;
                cur.push(c);
            }
        }
    }
    if has {
        words.push(cur);
    }
    if words.first().map(String::as_str) == Some("gvnix") {
        words.remove(0);
    }
    Ok(words)
}

/// Whether a word means the same between double quotes, in sh and here (the page's `quoteWord`
/// has the same rule): sh reads `$`, `` ` ``, `"`, `!x` and some `\` there.
fn in_double(w: &str) -> bool {
    let mut next = w.chars().skip(1);
    !w.is_empty()
        && w.chars().all(|c| match (c, next.next()) {
            ('"' | '$' | '`' | '\n', _) => false,
            ('\\', n) => !matches!(n, None | Some('\\' | '"' | '$' | '`' | '\n')),
            ('!', n) => matches!(n, Some('=' | ' ' | '(')),
            _ => true,
        })
}

/// Quotes words back into one command line (the page's free box saved as a snippet).
pub fn join_command(argv: &[String]) -> String {
    argv.iter()
        .map(|w| {
            let plain = !w.is_empty()
                && w.chars()
                    .all(|c| c.is_ascii_alphanumeric() || "-_./~:=,+%@{}^*?![]".contains(c));
            if plain {
                w.clone()
            } else if in_double(w) {
                // so that a person can add an SQL text as it is: "WHERE name LIKE '%x%'"
                format!("\"{w}\"")
            } else {
                format!("'{}'", w.replace('\'', r#"'"'"'"#))
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

impl Snippet {
    /// One snippet from its YAML text, its command split.
    pub fn parse(text: &str) -> Result<Snippet, String> {
        let mut s: Snippet = serde_norway::from_str(text).map_err(|e| e.to_string())?;
        s.prepare()?;
        Ok(s)
    }

    /// A bundle (a YAML list of snippets).
    pub fn parse_bundle(text: &str) -> Result<Vec<Snippet>, String> {
        let mut v: Vec<Snippet> = serde_norway::from_str(text).map_err(|e| e.to_string())?;
        for s in &mut v {
            s.prepare().map_err(|e| format!("{}: {e}", s.id))?;
        }
        Ok(v)
    }

    /// Splits `command` into [`Snippet::argv`].
    pub fn prepare(&mut self) -> Result<(), String> {
        let mut on = std::mem::take(&mut self.command_on);
        if let Some(bad) = on.keys().find(|k| !PLATFORMS.contains(&k.as_str())) {
            return Err(format!(
                "command_on: {bad:?} (one of {})",
                PLATFORMS.join(", ")
            ));
        }
        if let Some(c) = on.remove(std::env::consts::OS) {
            self.command = c;
        }
        self.argv = split_command(&self.command).map_err(|e| format!("command: {e}"))?;
        self.set_defaults(std::env::consts::OS)
    }

    fn set_defaults(&mut self, os: &str) -> Result<(), String> {
        for p in &mut self.params {
            let mut on = std::mem::take(&mut p.default_on);
            if let Some(bad) = on.keys().find(|k| !PLATFORMS.contains(&k.as_str())) {
                return Err(format!(
                    "{}: default_on: {bad:?} (one of {})",
                    p.label,
                    PLATFORMS.join(", ")
                ));
            }
            if let Some(v) = on.remove(os) {
                p.default = Some(v);
            }
        }
        Ok(())
    }

    /// The applets the page offers examples and fields for: `help_for`, else the first word.
    pub fn help_applets(&self) -> Vec<String> {
        if self.help_for.is_empty() {
            self.argv.first().cloned().into_iter().collect()
        } else {
            self.help_for.clone()
        }
    }

    /// The file's text.
    pub fn to_yaml(&self) -> String {
        serde_norway::to_string(self).unwrap_or_default()
    }
}

/// The categories of the tree, in the page's order (owner 2026-12-12).
pub const CATEGORIES: &[(&str, &str)] = &[
    ("disk", "Disk"),
    ("files", "Files & folders"),
    ("processes", "Processes"),
    ("changes", "What changed?"),
    ("text", "Text processing"),
    ("locate", "Locate"),
    ("network", "Network"),
    ("logs", "Log files"),
    ("code", "Projects & code"),
    ("security", "Security checks"),
    ("system", "System"),
    ("other", "Other"),
];

/// What the loader needs to know about applets: whether a word names one, and whether it
/// changes things (`Effect`).
pub trait Applets {
    /// `None`: no applet of that name; `Some(true)`: an `Effect` applet.
    fn effect(&self, name: &str) -> Option<bool>;
}

/// A `{name}` or `{name:sql}` placeholder in an argv element.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Piece<'a> {
    Lit(&'a str),
    Var { name: &'a str, sql: bool },
}

/// Splits an argv element into literal text and placeholders. `{{` and `}}` are literal
/// braces (SQL and find patterns may need them).
pub(crate) fn pieces(s: &str) -> Result<Vec<Piece<'_>>, String> {
    let mut out = Vec::new();
    let b = s.as_bytes();
    let (mut i, mut lit) = (0, 0);
    while i < b.len() {
        match b[i] {
            b'{' if b.get(i + 1) == Some(&b'{') => {
                if lit < i {
                    out.push(Piece::Lit(&s[lit..i]));
                }
                out.push(Piece::Lit("{"));
                i += 2;
                lit = i;
            }
            b'}' if b.get(i + 1) == Some(&b'}') => {
                if lit < i {
                    out.push(Piece::Lit(&s[lit..i]));
                }
                out.push(Piece::Lit("}"));
                i += 2;
                lit = i;
            }
            b'{' => {
                let end = s[i..]
                    .find('}')
                    .map(|e| i + e)
                    .ok_or_else(|| format!("unclosed '{{' in {s:?}"))?;
                if lit < i {
                    out.push(Piece::Lit(&s[lit..i]));
                }
                let inner = &s[i + 1..end];
                let (name, sql) = match inner.strip_suffix(":sql") {
                    Some(n) => (n, true),
                    None => (inner, false),
                };
                if !valid_name(name) {
                    return Err(format!("bad placeholder {{{inner}}} in {s:?}"));
                }
                out.push(Piece::Var { name, sql });
                i = end + 1;
                lit = i;
            }
            b'}' => return Err(format!("a lone '}}' in {s:?} (write '}}}}')")),
            _ => i += 1,
        }
    }
    if lit < b.len() {
        out.push(Piece::Lit(&s[lit..]));
    }
    Ok(out)
}

fn valid_name(n: &str) -> bool {
    !n.is_empty()
        && n.len() <= 40
        && n.bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
}

fn valid_id(n: &str) -> bool {
    !n.is_empty()
        && n.len() <= 80
        && n.bytes().all(|c| {
            c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'.' || c == b'-' || c == b'_'
        })
        && !n.starts_with('.')
}

impl Snippet {
    /// Checks a snippet against the rules above; the message says what is wrong.
    pub fn check(&self, applets: &dyn Applets) -> Result<(), String> {
        if self.version != 1 {
            return Err(format!("version {} (this gvnix reads 1)", self.version));
        }
        if !valid_id(&self.id) {
            return Err(format!(
                "id {:?}: lowercase letters, digits, '.', '-', '_'",
                self.id
            ));
        }
        if self.title.trim().is_empty() {
            return Err("an empty title".into());
        }
        if !CATEGORIES.iter().any(|(c, _)| *c == self.category) {
            return Err(format!("unknown category {:?}", self.category));
        }
        let Some(first) = self.argv.first() else {
            return Err("an empty command".into());
        };
        if first.contains('{') {
            return Err("the first word cannot be a parameter".into());
        }
        match applets.effect(first) {
            None => return Err(format!("{first:?} is not a gvnix applet")),
            Some(true) => {
                return Err(format!(
                    "{first} changes things (an Effect applet): the playground runs read-only commands"
                ));
            }
            Some(false) => {}
        }
        if let Some(p) = self
            .platforms
            .iter()
            .find(|p| !PLATFORMS.contains(&p.as_str()))
        {
            return Err(format!(
                "platforms: {p:?} (one of {})",
                PLATFORMS.join(", ")
            ));
        }
        if self.help_for.len() > 8 {
            return Err("help_for: at most 8 applets".into());
        }
        for a in &self.help_for {
            if applets.effect(a).is_none() {
                return Err(format!("help_for: {a:?} is not a gvnix applet"));
            }
        }
        let mut seen = BTreeMap::new();
        for p in &self.params {
            if !valid_name(&p.name) {
                return Err(format!("parameter name {:?}", p.name));
            }
            if seen.insert(p.name.as_str(), p).is_some() {
                return Err(format!("parameter {} twice", p.name));
            }
            if p.ty == ParamType::Choice && p.choices.is_empty() {
                return Err(format!("parameter {}: a choice without choices", p.name));
            }
            if let Some(d) = &p.default {
                fill_value(p, d).map_err(|e| format!("parameter {}: default: {e}", p.name))?;
            }
        }
        for (k, a) in self.argv.iter().enumerate() {
            let ps = pieces(a)?;
            if k == 0 && ps.iter().any(|p| matches!(p, Piece::Var { .. })) {
                return Err("the first word cannot be a parameter".into());
            }
            let whole = ps.len() == 1;
            for p in &ps {
                let Piece::Var { name, sql } = p else {
                    continue;
                };
                let Some(param) = seen.get(name) else {
                    return Err(format!("{{{name}}} names no parameter"));
                };
                match (param.ty, sql) {
                    (ParamType::Text | ParamType::Pattern, true) => {}
                    (_, true) => {
                        return Err(format!(
                            "{{{name}:sql}}: only text and pattern values are quoted for SQL"
                        ));
                    }
                    (ParamType::Path | ParamType::Text | ParamType::Pattern, false) if !whole => {
                        return Err(format!(
                            "{{{name}}} is a {:?}: it must be a whole argument (or {{{name}:sql}} inside one)",
                            param.ty
                        ));
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    }

    /// The argv to run, from the page's values (a missing value takes the default).
    pub fn fill(
        &self,
        values: &BTreeMap<String, serde_json::Value>,
        home: Option<&str>,
    ) -> Result<Vec<String>, String> {
        for k in values.keys() {
            if !self.params.iter().any(|p| &p.name == k) {
                return Err(format!("no parameter named {k:?}"));
            }
        }
        let mut filled: BTreeMap<&str, String> = BTreeMap::new();
        for p in &self.params {
            let v = match values.get(&p.name).filter(|v| !is_blank(v)) {
                Some(v) => Some(v),
                None => p.default.as_ref().filter(|v| !is_blank(v)),
            };
            match v {
                Some(v) => {
                    let mut s = fill_value(p, v).map_err(|e| format!("{}: {e}", p.label))?;
                    if p.ty == ParamType::Path {
                        s = path_value(&s, home)?;
                    }
                    if p.ty == ParamType::Index {
                        s = crate::indexes::argument(Some(&s))?;
                    }
                    filled.insert(&p.name, s);
                }
                None if p.ty == ParamType::Index => {
                    filled.insert(&p.name, crate::indexes::argument(None)?);
                }
                None if p.required => return Err(format!("{}: a value is needed", p.label)),
                None => {}
            }
        }
        let mut argv = Vec::with_capacity(self.argv.len());
        'arg: for a in &self.argv {
            let ps = pieces(a)?;
            let mut s = String::new();
            for p in ps {
                match p {
                    Piece::Lit(l) => s.push_str(l),
                    Piece::Var { name, sql } => match filled.get(name) {
                        Some(v) if sql => s.push_str(&sql_literal(v)),
                        Some(v) => s.push_str(v),
                        // an optional value left empty drops its whole argument
                        None => continue 'arg,
                    },
                }
            }
            argv.push(s);
        }
        Ok(argv)
    }
}

fn is_blank(v: &serde_json::Value) -> bool {
    v.is_null() || v.as_str().is_some_and(|s| s.trim().is_empty())
}

/// One value, checked against its type, as the text that goes into the argument.
fn fill_value(p: &Param, v: &serde_json::Value) -> Result<String, String> {
    let s = match v {
        serde_json::Value::String(s) => s.trim().to_string(),
        serde_json::Value::Number(n) => n.to_string(),
        _ => return Err("not a text or a number".into()),
    };
    if s.contains('\0') || s.len() > 4096 {
        return Err("too long, or a NUL byte".into());
    }
    match p.ty {
        ParamType::Path => {
            if s.is_empty() {
                return Err("an empty path".into());
            }
        }
        ParamType::Text | ParamType::Pattern => {
            if s.starts_with('-') {
                return Err("may not start with '-'".into());
            }
        }
        ParamType::Int => {
            let n: i64 = s
                .parse()
                .map_err(|_| format!("{s:?} is not a whole number"))?;
            if p.min.is_some_and(|m| n < m) || p.max.is_some_and(|m| n > m) {
                return Err(format!(
                    "{n} is outside {}..{}",
                    p.min.map_or(String::new(), |m| m.to_string()),
                    p.max.map_or(String::new(), |m| m.to_string())
                ));
            }
        }
        ParamType::Size => {
            // 10, 1.5G, 100M, 4KiB, 2GB
            let digits = s
                .find(|c: char| !(c.is_ascii_digit() || c == '.'))
                .unwrap_or(s.len());
            let (num, unit) = s.split_at(digits);
            let num_ok = !num.is_empty()
                && num.matches('.').count() <= 1
                && !num.starts_with('.')
                && !num.ends_with('.');
            let unit_ok = matches!(
                unit.to_ascii_uppercase().as_str(),
                "" | "B"
                    | "K"
                    | "M"
                    | "G"
                    | "T"
                    | "P"
                    | "E"
                    | "KB"
                    | "MB"
                    | "GB"
                    | "TB"
                    | "PB"
                    | "EB"
                    | "KIB"
                    | "MIB"
                    | "GIB"
                    | "TIB"
                    | "PIB"
                    | "EIB"
            );
            if !(num_ok && unit_ok) {
                return Err(format!("{s:?} is not a size (like 500M, 1.5G)"));
            }
        }
        ParamType::Duration => {
            let digits = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
            let (num, unit) = s.split_at(digits);
            if num.is_empty() || !matches!(unit, "s" | "m" | "h" | "d" | "w") {
                return Err(format!("{s:?} is not a duration (like 30d, 12h, 2w)"));
            }
        }
        ParamType::Snapshot | ParamType::Index => {
            gvnix_runner::snapshot::parse_ref(&s)?;
        }
        ParamType::Choice => {
            if !p.choices.contains(&s) {
                return Err(format!("{s:?} is not one of {}", p.choices.join(", ")));
            }
        }
    }
    Ok(s)
}

/// A path as an argument: `~` is the home directory, and a path that could read as an
/// option or an expression (`-delete`, `(`, `!`) gets `./` in front.
pub(crate) fn path_value(s: &str, home: Option<&str>) -> Result<String, String> {
    let p = path_word(s, home)?;
    // one spelling for one folder: a snapshot of `~/docs` is compared with `C:\Users\u\docs`
    Ok(if cfg!(windows) {
        p.replace('/', "\\")
    } else {
        p
    })
}

fn path_word(s: &str, home: Option<&str>) -> Result<String, String> {
    if s == "~" || s.starts_with("~/") || (cfg!(windows) && s.starts_with("~\\")) {
        let h = home.ok_or("'~' but no home directory is known")?;
        return Ok(format!("{h}{}", &s[1..]));
    }
    if s.starts_with('/') || s.starts_with("./") || s.starts_with("../") || s == "." || s == ".." {
        return Ok(s.to_string());
    }
    // `C:`, `C:\x`, `\x`, `.\x`: none of them can read as an option
    if cfg!(windows) && (s.starts_with(['\\', '.']) || s.as_bytes().get(1) == Some(&b':')) {
        return Ok(s.to_string());
    }
    Ok(format!("./{s}"))
}

/// An SQL string literal: `'` doubled inside quotes.
fn sql_literal(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct A;
    impl Applets for A {
        fn effect(&self, name: &str) -> Option<bool> {
            match name {
                "du" | "find" | "ps" | "grep" => Some(false),
                "rm" | "kill" => Some(true),
                _ => None,
            }
        }
    }

    // JSON is YAML too (flow style)
    fn snip(text: &str) -> Snippet {
        Snippet::parse(text).unwrap()
    }

    const BIG: &str = r#"{"version":1,"id":"files.biggest","title":"Biggest files","category":"files",
      "command":"find {path} -type f --sql 'WHERE size > {min} ORDER BY size DESC LIMIT {limit}'",
      "params":[{"name":"path","label":"Folder","type":"path","default":"~"},
                {"name":"min","label":"Larger than","type":"size","default":"1M"},
                {"name":"limit","label":"How many","type":"int","default":50,"min":1,"max":10000}]}"#;

    fn vals(kv: &[(&str, serde_json::Value)]) -> BTreeMap<String, serde_json::Value> {
        kv.iter().map(|(k, v)| (k.to_string(), v.clone())).collect()
    }

    #[test]
    fn fills_defaults_and_values() {
        let s = snip(BIG);
        s.check(&A).unwrap();
        assert_eq!(
            s.fill(&BTreeMap::new(), Some("/home/u")).unwrap(),
            [
                "find",
                "/home/u",
                "-type",
                "f",
                "--sql",
                "WHERE size > 1M ORDER BY size DESC LIMIT 50"
            ]
        );
        let v = vals(&[
            ("path", "-delete".into()),
            ("min", "2G".into()),
            ("limit", 5.into()),
        ]);
        let a = s.fill(&v, Some("/h")).unwrap();
        // a path never reads as an option or an expression
        assert_eq!(a[1], "./-delete");
        assert_eq!(a[5], "WHERE size > 2G ORDER BY size DESC LIMIT 5");
        for (p, v) in [
            ("min", "1; DROP"),
            ("min", "1G OR 1=1"),
            ("limit", "5 OR 1"),
            ("limit", "0"),
        ] {
            assert!(
                s.fill(&vals(&[(p, v.into())]), None).is_err(),
                "{p}={v} accepted"
            );
        }
        assert!(s.fill(&vals(&[("nope", "1".into())]), None).is_err());
        for p in ["(", "!", "-exec"] {
            assert_eq!(
                s.fill(&vals(&[("path", p.into())]), None).unwrap()[1],
                format!("./{p}")
            );
        }
    }

    #[test]
    fn text_goes_whole_or_as_an_sql_literal() {
        let ok = snip(
            r#"{"version":1,"id":"p.by-name","title":"t","category":"processes",
              "command":"ps --sql 'WHERE comm = {name:sql}'",
              "params":[{"name":"name","label":"Name","type":"text","required":true}]}"#,
        );
        ok.check(&A).unwrap();
        assert_eq!(
            ok.fill(&vals(&[("name", "o'x".into())]), None).unwrap()[2],
            "WHERE comm = 'o''x'"
        );
        assert!(ok.fill(&BTreeMap::new(), None).is_err(), "required");
        assert!(
            ok.fill(&vals(&[("name", "-x".into())]), None).is_err(),
            "leading -"
        );
        let bad = snip(
            r#"{"version":1,"id":"p.bad","title":"t","category":"processes",
              "command":"ps --sql 'WHERE comm = {name}'",
              "params":[{"name":"name","label":"Name","type":"text"}]}"#,
        );
        assert!(bad.check(&A).unwrap_err().contains("whole argument"));
    }

    #[test]
    fn refuses_effect_applets_and_unknown_words() {
        for (argv, want) in [
            ("rm -rf /", "changes things"),
            ("sh -c x", "not a gvnix applet"),
            ("{path}", "first word"),
            ("du {nope}", "names no parameter"),
            ("du {", "unclosed"),
        ] {
            let s = snip(&format!(
                r#"{{"version":1,"id":"x","title":"t","category":"disk","command":"{argv}"}}"#
            ));
            let e = s.check(&A).unwrap_err();
            assert!(e.contains(want), "{argv}: {e}");
        }
        let s = snip(r#"{"version":1,"id":"x","title":"t","category":"nope","command":"du"}"#);
        assert!(s.check(&A).unwrap_err().contains("category"));
    }

    #[test]
    fn a_default_of_this_system_takes_the_place_of_the_general_one() {
        let text = r#"{"version":1,"id":"x","title":"t","category":"processes","command":"ps {u}",
            "params":[{"name":"u","label":"User","type":"text","default":"root",
                       "default_on":{"OS":"me"}}]}"#;
        let here = snip(&text.replace("OS", std::env::consts::OS));
        assert_eq!(here.params[0].default, Some("me".into()));
        assert!(!here.to_yaml().contains("default_on"), "saved with one");
        let two = r#"{"version":1,"id":"x","title":"t","category":"disk","command":"du",
            "command_on":{"OS":"df -h"}}"#;
        let here = snip(&two.replace("OS", std::env::consts::OS));
        assert_eq!(here.argv, ["df", "-h"]);
        assert!(Snippet::parse(&two.replace("OS", "bsd")).is_err());
        let other = PLATFORMS.iter().find(|p| **p != std::env::consts::OS);
        let there = snip(&text.replace("OS", other.unwrap()));
        assert_eq!(there.params[0].default, Some("root".into()));
        let bad = Snippet::parse(&text.replace("OS", "bsd")).unwrap_err();
        assert!(bad.contains("default_on"), "{bad}");
    }

    #[test]
    fn platforms_name_known_systems_and_choose_where_a_snippet_shows() {
        let any = snip(r#"{"version":1,"id":"x","title":"t","category":"disk","command":"du"}"#);
        assert!(any.runs_here(), "no platforms: every system");
        let linux = snip(
            r#"{"version":1,"id":"x","title":"t","category":"disk","command":"du","platforms":["linux"]}"#,
        );
        assert!(linux.check(&A).is_ok());
        assert_eq!(linux.runs_here(), cfg!(target_os = "linux"));
        let both = snip(
            r#"{"version":1,"id":"x","title":"t","category":"disk","command":"du","platforms":["linux","macos"]}"#,
        );
        assert_eq!(
            both.runs_here(),
            cfg!(any(target_os = "linux", target_os = "macos"))
        );
        let bad = snip(
            r#"{"version":1,"id":"x","title":"t","category":"disk","command":"du","platforms":["bsd"]}"#,
        );
        assert!(bad.check(&A).unwrap_err().contains("platforms"));
    }

    #[test]
    fn an_empty_optional_value_drops_its_argument() {
        let s = snip(
            r#"{"version":1,"id":"g","title":"t","category":"text",
              "command":"grep -r {pattern} {path}",
              "params":[{"name":"pattern","label":"Text","type":"pattern","required":true},
                        {"name":"path","label":"Folder","type":"path"}]}"#,
        );
        s.check(&A).unwrap();
        assert_eq!(
            s.fill(&vals(&[("pattern", "TODO".into())]), None).unwrap(),
            ["grep", "-r", "TODO"]
        );
    }

    #[test]
    fn a_yaml_file_with_one_command_line() {
        let s = snip(
            "version: 1\nid: text.search\ntitle: Search text in files\ncategory: text\n\
             command: gvnix grep -rIn -- {pattern} {path}\nparams:\n  \
             - {name: pattern, label: Text, type: pattern, required: true}\n  \
             - {name: path, label: Folder, type: path, default: \"~\"}\n",
        );
        s.check(&A).unwrap();
        assert_eq!(s.argv, ["grep", "-rIn", "--", "{pattern}", "{path}"]);
        // the file written back reads the same
        assert_eq!(Snippet::parse(&s.to_yaml()).unwrap(), s);
    }

    #[test]
    fn splits_like_sh_and_refuses_more_than_one_command() {
        assert_eq!(
            split_command(r#"ps --sql 'WHERE comm = {n:sql}' "a b" c\ d 'it''s'"#).unwrap(),
            ["ps", "--sql", "WHERE comm = {n:sql}", "a b", "c d", "its"]
        );
        assert_eq!(split_command(r#"x "q\"q" ''"#).unwrap(), ["x", "q\"q", ""]);
        for bad in [
            "ps | grep x",
            "ls; rm x",
            "ls > f",
            "ls $HOME",
            "ls `id`",
            "ls &",
            "ls \"$HOME\"",
            "ls 'x",
            "ls \"x",
            "ls # c",
            "ls\nrm",
        ] {
            assert!(split_command(bad).is_err(), "{bad:?} accepted");
        }
        assert_eq!(split_command("ls a#b").unwrap(), ["ls", "a#b"]);
        // a word with SQL literals is written in double quotes, as one would type it
        assert_eq!(
            join_command(&["du".into(), "WHERE kind = 'dir'".into()]),
            r#"du "WHERE kind = 'dir'""#
        );
        assert_eq!(
            join_command(&["du".into(), "WHERE size != 5".into(), "a $b".into()]),
            r#"du "WHERE size != 5" 'a $b'"#
        );
        for argv in [
            vec!["ls", "-la", "~/x"],
            vec!["ps", "--sql", "WHERE comm = 'o''x'"],
            vec!["grep", "a b", "it's", ""],
            vec!["du", "WHERE kind = 'dir' AND x = 'it''s'"],
            vec!["x", "a'$b", "c'\"d"],
            vec![
                "x",
                r"C:\Program Files\",
                r"C:\My Files\x",
                r"a \\b",
                "a != b",
                "hi !x",
            ],
        ] {
            let argv: Vec<String> = argv.into_iter().map(String::from).collect();
            assert_eq!(split_command(&join_command(&argv)).unwrap(), argv);
        }
    }

    #[test]
    fn braces_double_to_stay_literal() {
        assert_eq!(
            pieces("a{{b}}c").unwrap(),
            vec![
                Piece::Lit("a"),
                Piece::Lit("{"),
                Piece::Lit("b"),
                Piece::Lit("}"),
                Piece::Lit("c")
            ]
        );
        assert!(pieces("a}b").is_err());
    }
}
