//! What the page keeps, in one file that only the running server opens (owner 2026-12-28):
//! `$GVNIX_HOME/serve/gvnix-serve.sqlite` has the settings that were changed, the user's own
//! snippets with their earlier versions, the open tabs, and the two logs of Activity.
//!
//! Without a usable file the page still works; what it keeps is then gone at its end, and
//! [`Db::problem`] says why.

use rusqlite::{Connection, OpenFlags, OptionalExtension as _, params};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

/// `user_version` of a file in the form below. A new form gets the next number, and [`Db::open`]
/// a step from this one to it.
const FORM: i64 = 2;

/// From form 1: how much the user cares for a snippet, 1 (high) or -1 (low).
const PRIORITIES: &str =
    "CREATE TABLE priorities(key TEXT PRIMARY KEY, priority INTEGER NOT NULL);";

/// Form 1.
const TABLES: &str = "
    CREATE TABLE settings(key TEXT PRIMARY KEY, value TEXT NOT NULL, changed INTEGER NOT NULL);
    -- every version is kept; the newest counts, and `gone` in it is a deleted snippet
    CREATE TABLE snippets(id TEXT NOT NULL, version INTEGER NOT NULL, yaml TEXT NOT NULL,
        saved INTEGER NOT NULL, gone INTEGER NOT NULL DEFAULT 0, PRIMARY KEY(id, version));
    CREATE TABLE tabs(one INTEGER PRIMARY KEY CHECK(one = 1), value TEXT NOT NULL);
    CREATE TABLE runs(time INTEGER NOT NULL, key TEXT NOT NULL, applet TEXT NOT NULL,
        rows INTEGER, code INTEGER);
    CREATE TABLE deleted(time INTEGER NOT NULL, how TEXT NOT NULL, what TEXT NOT NULL,
        path TEXT NOT NULL, size INTEGER, error TEXT, key TEXT);
";

/// The lines of a log that the page shows.
pub const MOST: usize = 1000;

type Sql<T> = rusqlite::Result<T>;

pub struct Db {
    conn: Mutex<Connection>,
    /// Why nothing of this session is kept, or what became of the old file.
    pub problem: Option<String>,
}

fn now() -> i64 {
    crate::crypto::now() as i64
}

pub fn file(gvnix_home: &Path) -> PathBuf {
    gvnix_home.join("serve").join("gvnix-serve.sqlite")
}

enum Bad {
    /// Made by a gvnix that is newer than this one.
    Newer,
    Damaged(String),
    /// It cannot be opened or written.
    Closed(String),
}

impl Db {
    pub fn open(gvnix_home: Option<&Path>) -> Db {
        let Some(home) = gvnix_home else {
            return Db::in_memory("there is no home folder to keep them in".into());
        };
        let p = file(home);
        match Db::connect(&p, home) {
            Ok(conn) => Db {
                conn: Mutex::new(conn),
                problem: None,
            },
            Err(Bad::Newer) => Db::in_memory(format!(
                "{} was made by a newer gvnix. Start that one to use it",
                p.display()
            )),
            Err(Bad::Closed(e)) => Db::in_memory(format!("{}: {e}", p.display())),
            Err(Bad::Damaged(e)) => {
                // aside, never deleted: someone may still get something out of it
                let aside = p.with_extension(format!("damaged-{}.sqlite", now()));
                if let Err(e) = std::fs::rename(&p, &aside) {
                    return Db::in_memory(format!("{} is damaged: {e}", p.display()));
                }
                match Db::connect(&p, home) {
                    Ok(conn) => Db {
                        conn: Mutex::new(conn),
                        problem: Some(format!(
                            "The file with your settings and snippets was damaged ({e}), so the \
                             page began a new one. The old one is {}",
                            aside.display()
                        )),
                    },
                    Err(_) => Db::in_memory(format!("{} was damaged: {e}", p.display())),
                }
            }
        }
    }

    fn in_memory(why: String) -> Db {
        let conn = Connection::open_in_memory().expect("SQLite in memory");
        conn.execute_batch(TABLES)
            .and_then(|()| conn.execute_batch(PRIORITIES))
            .expect("the tables are valid");
        Db {
            conn: Mutex::new(conn),
            problem: Some(format!(
                "Settings, snippets and tabs are lost when gvnix ends: {why}."
            )),
        }
    }

    fn connect(p: &Path, home: &Path) -> Result<Connection, Bad> {
        let bad = |e: rusqlite::Error| match e.sqlite_error_code() {
            Some(rusqlite::ErrorCode::DatabaseCorrupt | rusqlite::ErrorCode::NotADatabase) => {
                Bad::Damaged(e.to_string())
            }
            _ => Bad::Closed(e.to_string()),
        };
        let io = |e: std::io::Error| Bad::Closed(e.to_string());
        gvnix_sys::create_private_dirs(&home.join("serve")).map_err(io)?;
        match crate::server::new_file(p, 0o600) {
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(io(e)),
        }
        let mut conn = Connection::open_with_flags(
            p,
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(bad)?;
        let _ = conn.busy_timeout(std::time::Duration::from_secs(2));
        let form: i64 = conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .map_err(bad)?;
        match form {
            1..=FORM => {
                let ok: String = conn
                    .query_row("PRAGMA quick_check(1)", [], |r| r.get(0))
                    .map_err(bad)?;
                if ok != "ok" {
                    return Err(Bad::Damaged(ok));
                }
                // or the first thing that is kept would tell
                conn.execute_batch("BEGIN IMMEDIATE; ROLLBACK")
                    .map_err(bad)?;
                if form == 1 {
                    let t = conn.transaction().map_err(bad)?;
                    t.execute_batch(PRIORITIES).map_err(bad)?;
                    t.pragma_update(None, "user_version", FORM).map_err(bad)?;
                    t.commit().map_err(bad)?;
                }
            }
            0 => {
                let old = Old::read(home);
                let t = conn.transaction().map_err(bad)?;
                t.execute_batch(TABLES).map_err(bad)?;
                t.execute_batch(PRIORITIES).map_err(bad)?;
                old.add(&t).map_err(bad)?;
                t.pragma_update(None, "user_version", FORM).map_err(bad)?;
                t.commit().map_err(bad)?;
                old.put_away(home);
            }
            _ => return Err(Bad::Newer),
        }
        Ok(conn)
    }

    /// The user's own snippets of a server that may be running, for `--check`.
    pub fn snippets_in(gvnix_home: &Path) -> Vec<(String, String)> {
        Connection::open_with_flags(file(gvnix_home), OpenFlags::SQLITE_OPEN_READ_ONLY)
            .and_then(|c| snippets(&c))
            .unwrap_or_default()
    }

    fn db(&self) -> MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn settings(&self) -> BTreeMap<String, Value> {
        let read = || -> Sql<Vec<(String, String)>> {
            let c = self.db();
            let mut st = c.prepare("SELECT key, value FROM settings")?;
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect()
        };
        let v = logged(read()).unwrap_or_default();
        v.into_iter()
            .filter_map(|(k, v)| Some((k, serde_json::from_str(&v).ok()?)))
            .collect()
    }

    /// `None`: the default again.
    pub fn set(&self, key: &str, value: Option<&Value>) -> Result<(), String> {
        let c = self.db();
        match value {
            Some(v) => c.execute(
                "INSERT OR REPLACE INTO settings VALUES (?1, ?2, ?3)",
                params![key, v.to_string(), now()],
            ),
            None => c.execute("DELETE FROM settings WHERE key = ?1", [key]),
        }
        .map(drop)
        .map_err(|e| e.to_string())
    }

    /// Each own snippet's id and text.
    pub fn snippets(&self) -> Vec<(String, String)> {
        logged(snippets(&self.db())).unwrap_or_default()
    }

    /// Keeps a snippet, as the newest version of its id.
    pub fn save_snippet(&self, id: &str, yaml: &str) -> Result<(), String> {
        self.add_version(id, yaml, false)
    }

    pub fn delete_snippet(&self, id: &str) -> Result<(), String> {
        let text = self.versions(id).into_iter().next().map(|v| v.yaml);
        self.add_version(id, &text.ok_or("no such snippet")?, true)
    }

    fn add_version(&self, id: &str, yaml: &str, gone: bool) -> Result<(), String> {
        self.db()
            .execute(
                "INSERT INTO snippets(id, version, yaml, saved, gone) VALUES (?1,
                 (SELECT 1 + ifnull(max(version), 0) FROM snippets WHERE id = ?1), ?2, ?3, ?4)",
                params![id, yaml, now(), gone],
            )
            .map(drop)
            .map_err(|e| e.to_string())
    }

    /// Newest first.
    pub fn versions(&self, id: &str) -> Vec<Version> {
        let read = || -> Sql<Vec<Version>> {
            let c = self.db();
            let mut st = c.prepare(
                "SELECT version, yaml, saved, gone FROM snippets WHERE id = ?1 ORDER BY version DESC",
            )?;
            st.query_map([id], |r| {
                Ok(Version {
                    version: r.get(0)?,
                    yaml: r.get(1)?,
                    saved: r.get(2)?,
                    gone: r.get(3)?,
                })
            })?
            .collect()
        };
        logged(read()).unwrap_or_default()
    }

    pub fn tabs(&self) -> Value {
        let r = self
            .db()
            .query_row("SELECT value FROM tabs", [], |r| r.get::<_, String>(0))
            .optional();
        let text = logged(r).flatten();
        text.and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or(Value::Null)
    }

    pub fn set_tabs(&self, v: &Value) -> Result<(), String> {
        self.db()
            .execute(
                "INSERT OR REPLACE INTO tabs VALUES (1, ?1)",
                [v.to_string()],
            )
            .map(drop)
            .map_err(|e| e.to_string())
    }

    pub fn add_run(&self, key: &str, applet: &str, rows: usize, code: Option<i32>) {
        logged(add_run(
            &self.db(),
            now(),
            key,
            applet,
            Some(rows as i64),
            code.map(i64::from),
        ));
    }

    /// `line`: how, what, path, size, error, key.
    pub fn add_deleted(&self, line: &Value) {
        logged(add_deleted(&self.db(), now(), line));
    }

    /// The last [`MOST`] of each log, newest first: `runs`, `deleted`.
    pub fn logs(&self) -> (Vec<Value>, Vec<Value>) {
        let c = self.db();
        let runs = || -> Sql<Vec<Value>> {
            let mut st = c.prepare(
                "SELECT time, key, applet, rows, code FROM runs ORDER BY rowid DESC LIMIT ?1",
            )?;
            st.query_map([MOST as i64], |r| {
                Ok(
                    json!({"time": r.get::<_, i64>(0)?, "key": r.get::<_, String>(1)?,
                    "applet": r.get::<_, String>(2)?, "rows": r.get::<_, Option<i64>>(3)?,
                    "code": r.get::<_, Option<i64>>(4)?}),
                )
            })?
            .collect()
        };
        let deleted = || -> Sql<Vec<Value>> {
            let mut st = c.prepare(
                "SELECT time, how, what, path, size, error, key FROM deleted
                 ORDER BY rowid DESC LIMIT ?1",
            )?;
            st.query_map([MOST as i64], |r| {
                Ok(
                    json!({"time": r.get::<_, i64>(0)?, "how": r.get::<_, String>(1)?,
                    "what": r.get::<_, String>(2)?, "path": r.get::<_, String>(3)?,
                    "size": r.get::<_, Option<i64>>(4)?, "error": r.get::<_, Option<String>>(5)?,
                    "key": r.get::<_, Option<String>>(6)?}),
                )
            })?
            .collect()
        };
        (
            logged(runs()).unwrap_or_default(),
            logged(deleted()).unwrap_or_default(),
        )
    }

    /// How often each question was asked.
    pub fn counts(&self) -> BTreeMap<String, u64> {
        let read = || -> Sql<BTreeMap<String, u64>> {
            let c = self.db();
            let mut st = c.prepare("SELECT key, count(*) FROM runs GROUP BY key")?;
            st.query_map([], |r| Ok((r.get(0)?, r.get::<_, i64>(1)? as u64)))?
                .collect()
        };
        logged(read()).unwrap_or_default()
    }

    /// 1 (high) or -1 (low), by the snippet's key; the others are not in it.
    pub fn priorities(&self) -> BTreeMap<String, i64> {
        let read = || -> Sql<BTreeMap<String, i64>> {
            let c = self.db();
            let mut st = c.prepare("SELECT key, priority FROM priorities")?;
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect()
        };
        logged(read()).unwrap_or_default()
    }

    pub fn set_priority(&self, key: &str, priority: i64) -> Result<(), String> {
        let c = self.db();
        match priority {
            0 => c.execute("DELETE FROM priorities WHERE key = ?1", [key]),
            p => c.execute(
                "INSERT OR REPLACE INTO priorities VALUES (?1, ?2)",
                params![key, p.signum()],
            ),
        }
        .map(drop)
        .map_err(|e| e.to_string())
    }

    pub fn forget_runs(&self) -> Result<(), String> {
        self.db()
            .execute_batch("DELETE FROM runs; VACUUM")
            .map_err(|e| e.to_string())
    }
}

pub struct Version {
    pub version: i64,
    pub yaml: String,
    pub saved: i64,
    pub gone: bool,
}

/// A log or a list that cannot be read or written stops nothing.
fn logged<T>(r: Sql<T>) -> Option<T> {
    r.map_err(|e| crate::log!(Warn, "gvnix-serve.sqlite: {e}"))
        .ok()
}

fn snippets(c: &Connection) -> Sql<Vec<(String, String)>> {
    let mut st = c.prepare(
        "SELECT id, yaml FROM snippets s WHERE NOT gone
         AND version = (SELECT max(version) FROM snippets WHERE id = s.id) ORDER BY id",
    )?;
    st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect()
}

fn add_run(
    c: &Connection,
    time: i64,
    key: &str,
    applet: &str,
    rows: Option<i64>,
    code: Option<i64>,
) -> Sql<()> {
    c.execute(
        "INSERT INTO runs VALUES (?1, ?2, ?3, ?4, ?5)",
        params![time, key, applet, rows, code],
    )
    .map(drop)
}

fn add_deleted(c: &Connection, time: i64, l: &Value) -> Sql<()> {
    c.execute(
        "INSERT INTO deleted VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            time,
            l["how"].as_str().unwrap_or_default(),
            l["what"].as_str().unwrap_or("file"),
            l["path"].as_str().unwrap_or_default(),
            l["size"].as_i64(),
            l["error"].as_str(),
            l["key"].as_str()
        ],
    )
    .map(drop)
}

/// What gvnix 0.1.2 and before kept in files: the two logs, and the snippets that the page
/// itself saved (their ids begin with `my.`). Every other snippet file is the user's, or a
/// team's, and stays where it is.
struct Old {
    runs: Vec<Value>,
    deleted: Vec<Value>,
    snippets: Vec<(PathBuf, String, String)>,
}

impl Old {
    fn read(home: &Path) -> Old {
        let log = |f: &str| {
            let t = std::fs::read_to_string(home.join("serve").join(f)).unwrap_or_default();
            t.lines()
                .filter_map(|l| serde_json::from_str::<Value>(l).ok())
                .filter(Value::is_object)
                .collect()
        };
        let mut snippets = Vec::new();
        for e in std::fs::read_dir(home.join("snippets"))
            .into_iter()
            .flatten()
            .flatten()
        {
            let p = e.path();
            let named = p.file_name().and_then(|n| n.to_str());
            if !named.is_some_and(|n| n.starts_with("my.") && n.ends_with(".snippet.yml")) {
                continue;
            }
            // one that cannot be read stays a file, and the page says what is wrong with it
            if let Ok(text) = std::fs::read_to_string(&p)
                && let Ok(s) = crate::snippets::Snippet::parse(&text)
                && s.id.starts_with("my.")
            {
                snippets.push((p, s.id, text));
            }
        }
        Old {
            runs: log("history.jsonl"),
            deleted: log("deleted.jsonl"),
            snippets,
        }
    }

    fn add(&self, c: &Connection) -> Sql<()> {
        let time = |v: &Value| v["time"].as_i64().unwrap_or(0);
        for r in &self.runs {
            let key = r["key"].as_str().unwrap_or_default();
            let applet = r["applet"].as_str().unwrap_or_default();
            add_run(
                c,
                time(r),
                key,
                applet,
                r["rows"].as_i64(),
                r["code"].as_i64(),
            )?;
        }
        for d in &self.deleted {
            add_deleted(c, time(d), d)?;
        }
        for (_, id, text) in &self.snippets {
            c.execute(
                "INSERT OR IGNORE INTO snippets VALUES (?1, 1, ?2, ?3, 0)",
                params![id, text, now()],
            )?;
        }
        Ok(())
    }

    /// The originals, out of the way.
    fn put_away(&self, home: &Path) {
        let mut moves: Vec<(PathBuf, PathBuf)> = ["history.jsonl", "deleted.jsonl"]
            .iter()
            .map(|f| {
                (
                    home.join("serve").join(f),
                    home.join("serve/imported").join(f),
                )
            })
            .filter(|(from, _)| from.exists())
            .collect();
        for (p, _, _) in &self.snippets {
            if let Some(n) = p.file_name() {
                moves.push((p.clone(), home.join("snippets/imported").join(n)));
            }
        }
        for (from, to) in moves {
            let done = gvnix_sys::create_private_dirs(to.parent().unwrap_or(home))
                .and_then(|()| std::fs::rename(&from, &to));
            if let Err(e) = done {
                crate::log!(Warn, "{}: {e}", from.display());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINE: &str =
        r#"{"version":1,"id":"my.df","title":"Mine","category":"disk","command":"df"}"#;

    #[test]
    fn what_was_in_files_is_taken_over_once() {
        let d = tempfile::tempdir().unwrap();
        let h = d.path();
        std::fs::create_dir_all(h.join("serve")).unwrap();
        std::fs::create_dir_all(h.join("snippets")).unwrap();
        std::fs::write(
            h.join("serve/history.jsonl"),
            "{\"key\":\"system:a\",\"applet\":\"df\",\"time\":5,\"rows\":2,\"code\":0}\nbroken\n\
             {\"key\":\"system:a\",\"applet\":\"df\",\"time\":6,\"rows\":2,\"code\":null}\n",
        )
        .unwrap();
        std::fs::write(
            h.join("serve/deleted.jsonl"),
            "{\"how\":\"trash\",\"path\":\"/x\",\"size\":7,\"error\":null,\"time\":9}\n",
        )
        .unwrap();
        std::fs::write(h.join("snippets/my.df.snippet.yml"), MINE).unwrap();
        std::fs::write(h.join("snippets/my.bad.snippet.yml"), "nonsense").unwrap();
        let team = MINE.replace("my.df", "team.df");
        std::fs::write(h.join("snippets/team.df.snippet.yml"), team).unwrap();

        for _ in 0..2 {
            let db = Db::open(Some(h));
            assert!(db.problem.is_none(), "{:?}", db.problem);
            assert_eq!(db.snippets(), [("my.df".to_string(), MINE.to_string())]);
            assert_eq!(db.counts()["system:a"], 2);
            let (runs, deleted) = db.logs();
            assert_eq!((runs.len(), &runs[0]["time"]), (2, &6.into()));
            assert_eq!((deleted.len(), &deleted[0]["what"]), (1, &"file".into()));
        }
        assert!(h.join("snippets/imported/my.df.snippet.yml").exists());
        assert!(h.join("serve/imported/history.jsonl").exists());
        for stays in ["team.df", "my.bad"] {
            let f = format!("snippets/{stays}.snippet.yml");
            assert!(h.join(&f).exists(), "{f}");
        }
        assert_eq!(Db::snippets_in(h).len(), 1);
    }

    #[test]
    fn versions_settings_and_tabs() {
        let d = tempfile::tempdir().unwrap();
        let db = Db::open(Some(d.path()));
        assert_eq!(db.tabs(), Value::Null);
        for t in ["one", "two"] {
            db.save_snippet("my.x", t).unwrap();
        }
        assert_eq!(db.snippets(), [("my.x".to_string(), "two".to_string())]);
        db.delete_snippet("my.x").unwrap();
        assert!(db.snippets().is_empty());
        let v = db.versions("my.x");
        let v: Vec<_> = v.iter().map(|v| (v.yaml.as_str(), v.gone)).collect();
        assert_eq!(v, [("two", true), ("two", false), ("one", false)]);
        assert!(db.delete_snippet("my.none").is_err());
        db.set("server.port", Some(&json!(8123))).unwrap();
        db.set("page.theme", Some(&json!("dark"))).unwrap();
        db.set("page.theme", None).unwrap();
        db.set_tabs(&json!({"tabs": []})).unwrap();
        drop(db);
        let db = Db::open(Some(d.path()));
        let s = db.settings();
        assert_eq!((s.len(), &s["server.port"]), (1, &json!(8123)));
        assert_eq!(db.tabs(), json!({"tabs": []}));
        db.add_run("k", "df", 1, Some(0));
        db.forget_runs().unwrap();
        assert!(db.counts().is_empty());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let m = std::fs::metadata(file(d.path())).unwrap();
            assert_eq!(m.permissions().mode() & 0o777, 0o600);
        }
    }

    #[test]
    fn a_file_of_the_first_form_gets_priorities() {
        let d = tempfile::tempdir().unwrap();
        let p = file(d.path());
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        let c = Connection::open(&p).unwrap();
        c.execute_batch(TABLES).unwrap();
        c.execute_batch("INSERT INTO settings VALUES ('limits.rows', '500', 1)")
            .unwrap();
        c.pragma_update(None, "user_version", 1).unwrap();
        drop(c);
        for _ in 0..2 {
            let db = Db::open(Some(d.path()));
            assert_eq!(db.problem, None);
            assert_eq!(db.settings()["limits.rows"], 500);
            db.set_priority("system:a", 1).unwrap();
            db.set_priority("system:b", -1).unwrap();
            db.set_priority("system:b", 0).unwrap();
            assert_eq!(db.priorities(), BTreeMap::from([("system:a".into(), 1)]));
        }
    }

    #[test]
    fn a_damaged_file_is_put_aside_and_a_newer_one_left_alone() {
        let d = tempfile::tempdir().unwrap();
        let p = file(d.path());
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(
            &p,
            "this is not a database, and long enough to be sure of it",
        )
        .unwrap();
        let db = Db::open(Some(d.path()));
        assert!(db.problem.as_ref().unwrap().contains("was damaged"));
        db.save_snippet("my.x", "text").unwrap();
        drop(db);
        let aside = std::fs::read_dir(p.parent().unwrap())
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().contains("damaged"))
            .count();
        assert_eq!(aside, 1);
        let db = Db::open(Some(d.path()));
        assert!(db.problem.is_none() && db.snippets().len() == 1);
        db.db().pragma_update(None, "user_version", 99).unwrap();
        drop(db);
        let db = Db::open(Some(d.path()));
        assert!(db.problem.as_ref().unwrap().contains("newer gvnix"));
        db.save_snippet("my.y", "text").unwrap();
        drop(db);
        assert_eq!(Db::snippets_in(d.path()).len(), 1, "nothing was written");
    }
}
