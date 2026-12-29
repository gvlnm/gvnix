//! The settings of the page (owner 2026-12-28): each has a place in a tree, a name, a
//! description and other words to find it by. Those are here, not in the database, which holds
//! only the values that differ from the defaults.

use serde_json::{Value, json};
use std::collections::BTreeMap;

pub enum Kind {
    /// A whole number, and what it counts.
    Int {
        min: i64,
        max: i64,
        unit: &'static str,
    },
    /// The value, and how the page calls it.
    Choice(&'static [(&'static str, &'static str)]),
    Bool,
    /// Full paths, or from `~/`.
    Folders,
}

pub struct Setting {
    pub key: &'static str,
    branch: &'static str,
    title: &'static str,
    doc: &'static str,
    /// More words to find it by.
    words: &'static str,
    kind: Kind,
    default: fn() -> Value,
}

pub const TERMINAL: &str = "terminal.allow";
pub const PORT: &str = "server.port";
pub const HTTPS: &str = "server.https";
pub const THEME: &str = "page.theme";
pub const DELETE: &str = "delete.allow";
pub const PROTECTED: &str = "delete.protected";
pub const MINUTES: &str = "limits.minutes";
pub const ROWS: &str = "limits.rows";
pub const RUNS: &str = "limits.runs";
pub const WAITING: &str = "limits.waiting";
pub const CPU: &str = "limits.cpu";

const BRANCHES: &[(&str, &str)] = &[
    ("page", "Page"),
    ("server", "Server"),
    ("terminal", "Terminal"),
    ("delete", "Deleting files"),
    ("limits", "Limits"),
];

pub const ALL: &[Setting] = &[
    Setting {
        key: THEME,
        branch: "page",
        title: "Colours",
        doc: "Light, dark, or whichever your system uses.",
        words: "theme dark mode light night colors appearance",
        kind: Kind::Choice(&[
            ("auto", "As the system"),
            ("light", "Light"),
            ("dark", "Dark"),
        ]),
        default: || json!("auto"),
    },
    Setting {
        key: PORT,
        branch: "server",
        title: "Port",
        doc: "The number in the page's address on this computer. Change it when another program \
              has taken it.",
        words: "address in use taken conflict localhost 127.0.0.1 8090 url",
        kind: Kind::Int {
            min: 1024,
            max: 65535,
            unit: "",
        },
        default: || json!(crate::DEFAULT_PORT),
    },
    Setting {
        key: HTTPS,
        branch: "server",
        title: "Use HTTPS on this computer",
        doc: "Encrypts what goes between your browser and gvnix, which stays on this computer \
              either way. Your browser will warn, because nobody has signed gvnix's certificate.",
        words: "http not secure lock tls ssl certificate encrypted self-signed fingerprint key token",
        kind: Kind::Bool,
        default: || json!(false),
    },
    Setting {
        key: TERMINAL,
        branch: "terminal",
        title: "The page can open a terminal",
        doc: "A window on this computer, under System, \u{201c}Open a terminal\u{201d}. Off: the page starts \
              no program but gvnix's own commands that only read.",
        words: "console shell window iterm xterm powershell cmd prompt safe",
        kind: Kind::Bool,
        default: || json!(true),
    },
    Setting {
        key: DELETE,
        branch: "delete",
        title: "Files can be deleted from results",
        doc: "Off: no question offers to delete the files that it lists.",
        words: "remove trash recycle bin read-only safe",
        kind: Kind::Bool,
        default: || json!(true),
    },
    Setting {
        key: PROTECTED,
        branch: "delete",
        title: "Protected folders",
        doc: "Nothing in these folders, or in folders inside them, is deleted from the page. One \
              on each line: a full path, or one that begins with ~/ for your home folder.",
        words: "restricted locked lock keep never delete safe",
        kind: Kind::Folders,
        default: || json!([]),
    },
    Setting {
        key: RUNS,
        branch: "limits",
        title: "Questions at the same time",
        doc: "More than these wait for their turn, for all windows of the page together.",
        words: "tasks concurrent parallel running jobs background slow busy",
        kind: Kind::Int {
            min: 1,
            // a browser has six connections to a server: the rest is for the page itself
            max: 4,
            unit: "",
        },
        default: || json!(3),
    },
    Setting {
        key: WAITING,
        branch: "limits",
        title: "Questions that wait",
        doc: "When so many wait already, another one is refused. 0: none waits.",
        words: "tasks queue queued pending jobs background",
        kind: Kind::Int {
            min: 0,
            max: 50,
            unit: "",
        },
        default: || json!(10),
    },
    Setting {
        key: CPU,
        branch: "limits",
        title: "Most processor use",
        doc: "What all running questions together may take of the computer's processors. Other \
              programs come first in any case. 100: no limit.",
        words: "cpu load slow burden fan hot busy percent cores throttle",
        kind: Kind::Int {
            min: 10,
            max: 100,
            unit: "%",
        },
        default: || json!(50),
    },
    Setting {
        key: MINUTES,
        branch: "limits",
        title: "Longest time for a question",
        doc: "A question that takes longer is stopped. Making a file index has its own limit of 3 \
              hours.",
        words: "timeout slow stopped timed out seconds wait",
        kind: Kind::Int {
            min: 1,
            max: 60,
            unit: "minutes",
        },
        default: || json!(5),
    },
    Setting {
        key: ROWS,
        branch: "limits",
        title: "Most rows in a result",
        doc: "A longer result is cut there. Many rows make the browser slow.",
        words: "lines truncated cut maximum limit table",
        kind: Kind::Int {
            min: 100,
            max: 100_000,
            unit: "rows",
        },
        default: || json!(10_000),
    },
];

pub fn get(key: &str) -> Option<&'static Setting> {
    ALL.iter().find(|s| s.key == key)
}

impl Setting {
    /// The value as it is kept, or what is wrong with it.
    pub fn check(&self, v: &Value) -> Result<Value, String> {
        match &self.kind {
            Kind::Int { min, max, .. } => match v.as_i64() {
                Some(n) if (*min..=*max).contains(&n) => Ok(json!(n)),
                _ => Err(format!("a whole number from {min} to {max}")),
            },
            Kind::Choice(c) => match v.as_str() {
                Some(s) if c.iter().any(|(id, _)| *id == s) => Ok(json!(s)),
                _ => Err("not one of the choices".into()),
            },
            Kind::Bool => v.as_bool().map(|b| json!(b)).ok_or("yes or no".into()),
            Kind::Folders => {
                let list: Vec<String> =
                    serde_json::from_value(v.clone()).map_err(|_| "a list of folders")?;
                let mut out: Vec<&str> = Vec::new();
                for f in list.iter().map(|f| f.trim()).filter(|f| !f.is_empty()) {
                    if !out.contains(&f) {
                        out.push(f);
                    }
                }
                Ok(json!(out))
            }
        }
    }

    pub fn is_default(&self, v: &Value) -> bool {
        *v == (self.default)()
    }
}

/// The values: the changed ones, else the defaults.
#[derive(Clone)]
pub struct Values(BTreeMap<String, Value>);

impl Values {
    /// A value that this gvnix does not accept (from another version) counts as not changed.
    pub fn new(changed: BTreeMap<String, Value>) -> Values {
        let ok = |(k, v): &(String, Value)| get(k).is_some_and(|s| s.check(v).is_ok());
        Values(changed.into_iter().filter(ok).collect())
    }

    pub fn get(&self, key: &str) -> Value {
        let default = || get(key).map_or(Value::Null, |s| (s.default)());
        self.0.get(key).cloned().unwrap_or_else(default)
    }

    pub fn int(&self, key: &str) -> u64 {
        self.get(key).as_u64().unwrap_or_default()
    }

    pub fn is_changed(&self, key: &str) -> bool {
        self.0.contains_key(key)
    }

    pub fn folders(&self) -> Vec<String> {
        serde_json::from_value(self.get(PROTECTED)).unwrap_or_default()
    }

    /// The tree for the page.
    pub fn tree(&self) -> Value {
        let list: Vec<Value> = ALL
            .iter()
            .map(|s| {
                let kind = match &s.kind {
                    Kind::Int { min, max, unit } => {
                        json!({"type": "int", "min": min, "max": max, "unit": unit})
                    }
                    Kind::Choice(c) => json!({"type": "choice", "choices": c}),
                    Kind::Bool => json!({"type": "bool"}),
                    Kind::Folders => json!({"type": "folders"}),
                };
                json!({"key": s.key, "branch": s.branch, "title": s.title, "doc": s.doc,
                    "words": s.words, "kind": kind, "default": (s.default)(),
                    "value": self.get(s.key), "changed": self.is_changed(s.key)})
            })
            .collect();
        let branches: Vec<Value> = BRANCHES
            .iter()
            .map(|(id, title)| json!({"id": id, "title": title}))
            .collect();
        json!({"branches": branches, "settings": list})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_setting_has_its_branch_and_a_valid_default() {
        for s in ALL {
            assert!(BRANCHES.iter().any(|(b, _)| *b == s.branch), "{}", s.key);
            let d = (s.default)();
            assert_eq!(s.check(&d).as_ref(), Ok(&d), "{}", s.key);
            assert!(s.is_default(&d));
            assert_eq!(ALL.iter().filter(|x| x.key == s.key).count(), 1);
        }
    }

    #[test]
    fn values() {
        let p = get(PORT).unwrap();
        for bad in [
            json!(80),
            json!(70000),
            json!("8090"),
            json!(8090.5),
            Value::Null,
        ] {
            assert!(p.check(&bad).is_err(), "{bad}");
        }
        assert!(get(THEME).unwrap().check(&json!("pink")).is_err());
        assert!(get(DELETE).unwrap().check(&json!("no")).is_err());
        assert_eq!(
            get(PROTECTED)
                .unwrap()
                .check(&json!([" ~/a ", "", "~/a", "/b"])),
            Ok(json!(["~/a", "/b"]))
        );
        let v = Values::new(BTreeMap::from([
            (PORT.to_string(), json!(9000)),
            (ROWS.to_string(), json!("many")),
            ("from.the.future".to_string(), json!(1)),
        ]));
        assert_eq!((v.int(PORT), v.int(ROWS)), (9000, 10_000));
        assert!(v.is_changed(PORT) && !v.is_changed(ROWS));
    }
}
