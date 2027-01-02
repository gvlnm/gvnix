//! The snippets the page shows: System (built in), User (saved on
//! the page, and the files in `$GVNIX_HOME/snippets`), Public (a
//! signed bundle: the one built in, and newer ones saved in `$GVNIX_HOME/snippets/public`),
//! and Frequently used (from the run counts). User snippets saved on the page are in its
//! database; the files are a team's, or written by hand, and the page does not change them.

use crate::snippets::{Applets, CATEGORIES, Group, Snippet};
use gvnix_sign::{PublicKey, Purpose};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

include!(concat!(env!("OUT_DIR"), "/builtin.rs"));

/// The trusted keys: the ones compiled in (`keys/*.pub` of this crate) and the user's own
/// (`$GVNIX_HOME/keys/*.pub`).
pub fn trusted_keys(home: Option<&Path>, problems: &mut Vec<String>) -> Vec<PublicKey> {
    let mut keys = Vec::new();
    for (name, text) in BUILTIN_KEYS {
        match PublicKey::parse(Purpose::SNIPPETS, text) {
            Ok(k) => keys.push(k),
            Err(e) => problems.push(format!("built-in key {name}: {e}")),
        }
    }
    if let Some(h) = home {
        for (p, text) in read_dir_files(&h.join("keys"), ".pub", problems) {
            if Purpose::SNIPPETS.is_other_key(&text) {
                continue;
            }
            match PublicKey::parse(Purpose::SNIPPETS, &text) {
                Ok(k) => keys.push(k),
                Err(e) => problems.push(format!("{}: {e}", p.display())),
            }
        }
    }
    keys
}

fn read_dir_files(dir: &Path, suffix: &str, problems: &mut Vec<String>) -> Vec<(PathBuf, String)> {
    let mut out = Vec::new();
    let rd = match std::fs::read_dir(dir) {
        Ok(r) => r,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return out,
        Err(e) => {
            problems.push(format!("{}: {e}", dir.display()));
            return out;
        }
    };
    let mut paths: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.to_str().is_some_and(|s| s.ends_with(suffix)))
        .collect();
    paths.sort();
    for p in paths {
        match std::fs::read_to_string(&p) {
            Ok(t) if t.len() <= 4 << 20 => out.push((p, t)),
            Ok(_) => problems.push(format!("{}: larger than 4 MiB", p.display())),
            Err(e) => problems.push(format!("{}: {e}", p.display())),
        }
    }
    out
}

/// One snippet in the catalog, with its group.
#[derive(Clone, Debug)]
pub struct Entry {
    pub group: Group,
    pub snippet: Snippet,
    /// The file of a User snippet; `None` there: it was saved on the page, which can change it.
    pub file: Option<PathBuf>,
}

impl Entry {
    /// Saved on the page.
    pub fn own(&self) -> bool {
        self.group == Group::User && self.file.is_none()
    }

    /// The page's key: `group:id`.
    pub fn key(&self) -> String {
        format!(
            "{}:{}",
            serde_json::to_value(self.group)
                .ok()
                .and_then(|v| v.as_str().map(str::to_string))
                .unwrap_or_default(),
            self.snippet.id
        )
    }
}

#[derive(Default)]
pub struct Catalog {
    pub entries: Vec<Entry>,
    /// What could not be loaded, and why (shown in the page).
    pub problems: Vec<String>,
    /// Whether a Public bundle verified.
    pub public_verified: Option<String>,
    /// Snippets left out because their `platforms` do not name this system.
    pub other_platform: usize,
}

impl Catalog {
    /// `own`: the snippets saved on the page, each with its id.
    pub fn load(home: Option<&Path>, own: &[(String, String)], applets: &dyn Applets) -> Self {
        let mut c = Catalog::default();
        // System
        for (name, text) in BUILTIN_SYSTEM {
            c.add_text(Group::System, name, text, None, applets);
        }
        // Public: the built-in bundle, then newer bundles saved by the user; each verified
        let keys = trusted_keys(home, &mut c.problems);
        let mut bundles: Vec<(String, String, Option<String>)> = BUILTIN_PUBLIC
            .iter()
            .map(|(n, t, s)| (n.to_string(), t.to_string(), s.map(str::to_string)))
            .collect();
        if let Some(h) = home {
            let dir = h.join("snippets").join("public");
            for (p, text) in read_dir_files(&dir, ".snippets.yml", &mut c.problems) {
                let sig = std::fs::read_to_string(format!("{}.sig", p.display())).ok();
                bundles.push((p.display().to_string(), text, sig));
            }
        }
        for (name, text, sig) in bundles {
            let Some(sig) = sig else {
                c.problems
                    .push(format!("{name}: no signature file: not shown"));
                continue;
            };
            match gvnix_sign::verify(Purpose::SNIPPETS, text.as_bytes(), &sig, &keys) {
                Ok(id) => {
                    c.public_verified = Some(id);
                    match Snippet::parse_bundle(&text) {
                        Ok(v) => {
                            for s in v {
                                c.add(Group::Public, &name, s, None, applets);
                            }
                        }
                        Err(e) => c.problems.push(format!("{name}: {e}")),
                    }
                }
                Err(e) => c.problems.push(format!("{name}: {e}: not shown")),
            }
        }
        // User
        for (id, text) in own {
            c.add_text(Group::User, id, text, None, applets);
        }
        if let Some(h) = home {
            for (p, text) in read_dir_files(&h.join("snippets"), ".snippet.yml", &mut c.problems) {
                let name = p.display().to_string();
                c.add_text(Group::User, &name, &text, Some(p), applets);
            }
        }
        c
    }

    fn add_text(
        &mut self,
        group: Group,
        name: &str,
        text: &str,
        file: Option<PathBuf>,
        applets: &dyn Applets,
    ) {
        match Snippet::parse(text) {
            Ok(s) => self.add(group, name, s, file, applets),
            Err(e) => self.problems.push(format!("{name}: {e}")),
        }
    }

    fn add(
        &mut self,
        group: Group,
        name: &str,
        s: Snippet,
        file: Option<PathBuf>,
        applets: &dyn Applets,
    ) {
        if let Err(e) = s.check(applets) {
            self.problems.push(format!("{name}: {}: {e}", s.id));
            return;
        }
        if !s.runs_here() {
            self.other_platform += 1;
            return;
        }
        if self
            .entries
            .iter()
            .any(|e| e.group == group && e.snippet.id == s.id)
        {
            self.problems
                .push(format!("{name}: {}: the id is used twice", s.id));
            return;
        }
        self.entries.push(Entry {
            group,
            snippet: s,
            file,
        });
    }

    pub fn get(&self, key: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.key() == key)
    }

    /// The page's tree: Frequently used, then the three snippet groups, each by category.
    /// The priorities (1 high, -1 low) go before everything else.
    pub fn tree(
        &self,
        counts: &BTreeMap<String, u64>,
        priorities: &BTreeMap<String, i64>,
    ) -> serde_json::Value {
        let prio = |e: &Entry| priorities.get(&e.key()).copied().unwrap_or(0);
        let item = |e: &Entry| {
            serde_json::json!({"key": e.key(), "title": e.snippet.title,
                "applet": e.snippet.argv.first(), "group": e.group,
                "category": e.snippet.category, "help": e.snippet.help, "own": e.own(),
                "runs": counts.get(&e.key()).unwrap_or(&0), "priority": prio(e)})
        };
        let by_cat = |group: Group| -> Vec<serde_json::Value> {
            CATEGORIES
                .iter()
                .filter_map(|(cid, ctitle)| {
                    let mut of: Vec<&Entry> = self
                        .entries
                        .iter()
                        .filter(|e| e.group == group && e.snippet.category == *cid)
                        .collect();
                    of.sort_by_key(|e| -prio(e));
                    let items: Vec<_> = of.into_iter().map(item).collect();
                    (!items.is_empty())
                        .then(|| serde_json::json!({"id": cid, "title": ctitle, "items": items}))
                })
                .collect()
        };
        // Frequently used: the most-run items per category (at most 6), then the first System
        // items of the category up to three, so the starters stay in view after a first run
        let mut frequent = Vec::new();
        for (cid, ctitle) in CATEGORIES {
            let mut run: Vec<(&Entry, u64)> = self
                .entries
                .iter()
                .filter(|e| e.snippet.category == *cid)
                .map(|e| (e, counts.get(&e.key()).copied().unwrap_or(0)))
                .filter(|(e, n)| *n > 0 || prio(e) > 0)
                .collect();
            run.sort_by(|a, b| {
                prio(b.0)
                    .cmp(&prio(a.0))
                    .then_with(|| b.1.cmp(&a.1))
                    .then_with(|| a.0.snippet.title.cmp(&b.0.snippet.title))
            });
            let mut chosen: Vec<&Entry> = run.iter().take(6).map(|(e, _)| *e).collect();
            let mut system: Vec<&Entry> = self
                .entries
                .iter()
                .filter(|e| e.group == Group::System && e.snippet.category == *cid)
                .filter(|e| prio(e) >= 0)
                .collect();
            system.sort_by_key(|e| {
                STARTERS
                    .iter()
                    .position(|s| *s == e.snippet.id)
                    .unwrap_or(99)
            });
            for e in system {
                if chosen.len() >= 3 {
                    break;
                }
                if !chosen.iter().any(|c| c.key() == e.key()) {
                    chosen.push(e);
                }
            }
            let items: Vec<_> = chosen.into_iter().map(item).collect();
            if !items.is_empty() {
                frequent.push(serde_json::json!({"id": cid, "title": ctitle, "items": items}));
            }
        }
        serde_json::json!({
            "groups": [
                {"id": "frequent", "title": "Frequently used", "categories": frequent},
                {"id": "system", "title": "System", "categories": by_cat(Group::System)},
                {"id": "user", "title": "User", "categories": by_cat(Group::User)},
                {"id": "public", "title": "Public", "categories": by_cat(Group::Public),
                 "verified_by": self.public_verified},
            ],
            "problems": self.problems,
        })
    }
}

/// The items a new user sees first in "Frequently used", before the others of their category.
const STARTERS: &[&str] = &[
    "disk.free-space",
    "disk.biggest-folders",
    "disk.folder-by-type",
    "files.biggest",
    "files.old-downloads",
    "files.documents",
    "processes.top-memory",
    "processes.memory-by-program",
    "processes.top-cpu",
    "changes.folder-grew",
    "changes.files",
    "changes.disks",
    "network.listening",
    "network.reachable-ports",
    "network.by-program",
    "logs.biggest",
    "logs.find",
    "logs.errors-per-day",
    "code.build-folders",
    "code.python-packages",
    "code.lines",
    "security.keys-open-to-others",
    "security.passwords",
    "security.startup",
];

#[cfg(test)]
mod tests {
    use super::*;

    struct A;
    impl Applets for A {
        fn effect(&self, name: &str) -> Option<bool> {
            match name {
                "rm" | "kill" | "chmod" | "cp" | "mv" => Some(true),
                _ => Some(false),
            }
        }
    }

    #[test]
    fn builtin_system_snippets_are_valid() {
        let c = Catalog::load(None, &[], &A);
        let bad: Vec<_> = c
            .problems
            .iter()
            .filter(|p| !p.contains("no signature file"))
            .collect();
        assert!(bad.is_empty(), "{bad:#?}");
        assert!(c.entries.iter().any(|e| e.group == Group::System));
        for s in STARTERS {
            assert!(c.get(&format!("system:{s}")).is_some(), "{s}");
        }
    }

    #[test]
    fn user_and_public_snippets() {
        let d = tempfile::tempdir().unwrap();
        let h = d.path();
        std::fs::create_dir_all(h.join("snippets/public")).unwrap();
        std::fs::create_dir_all(h.join("keys")).unwrap();
        std::fs::write(
            h.join("snippets/mine.snippet.yml"),
            r#"{"version":1,"id":"mine","title":"Mine","category":"disk","command":"df"}"#,
        )
        .unwrap();
        std::fs::write(
            h.join("snippets/bad.snippet.yml"),
            r#"{"version":1,"id":"bad","title":"Bad","category":"disk","command":"rm -rf x"}"#,
        )
        .unwrap();
        let bundle =
            r#"[{"version":1,"id":"pub.df","title":"Disks","category":"disk","command":"df -h"}]"#;
        let (sk, pk) = gvnix_sign::keygen(Purpose::SNIPPETS, "test-key").unwrap();
        std::fs::write(h.join("keys/test.pub"), pk.line()).unwrap();
        std::fs::write(h.join("snippets/public/a.snippets.yml"), bundle).unwrap();
        std::fs::write(
            h.join("snippets/public/a.snippets.yml.sig"),
            gvnix_sign::sign(Purpose::SNIPPETS, &sk, "test-key", bundle.as_bytes()).unwrap(),
        )
        .unwrap();
        // a tampered bundle with the same signature is not shown
        std::fs::write(
            h.join("snippets/public/b.snippets.yml"),
            bundle.replace("df -h", "du -s"),
        )
        .unwrap();
        std::fs::copy(
            h.join("snippets/public/a.snippets.yml.sig"),
            h.join("snippets/public/b.snippets.yml.sig"),
        )
        .unwrap();
        let own = r#"{"version":1,"id":"my.df","title":"Df","category":"disk","command":"df"}"#;
        let c = Catalog::load(Some(h), &[("my.df".into(), own.into())], &A);
        assert!(c.get("user:my.df").unwrap().own());
        assert!(!c.get("user:mine").unwrap().own());
        assert!(c.get("user:bad").is_none());
        assert!(c.problems.iter().any(|p| p.contains("changes things")));
        assert!(c.get("public:pub.df").is_some());
        assert!(
            c.problems
                .iter()
                .any(|p| p.contains("b.snippets.yml") && p.contains("does not match"))
        );
        assert_eq!(c.public_verified.as_deref(), Some("test-key"));
        let runs = BTreeMap::from([("user:mine".to_string(), 3)]);
        let first = |t: &serde_json::Value| t["groups"][0]["categories"][0]["items"][0].clone();
        let t = c.tree(&runs, &BTreeMap::new());
        assert_eq!(first(&t)["key"], "user:mine");
        assert_eq!(
            (&first(&t)["runs"], &first(&t)["priority"]),
            (&3.into(), &0.into())
        );
        // what the user finds important comes first, asked or not
        let t = c.tree(&runs, &BTreeMap::from([("user:my.df".to_string(), 1)]));
        assert_eq!(first(&t)["key"], "user:my.df");
    }
}
