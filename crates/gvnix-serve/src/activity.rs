//! What was done on the page (owner 2026-12-28): everything deleted, and which questions were
//! asked (without the values typed into them), newest first, with the category of each.

use crate::catalog::Catalog;
use crate::db::{Db, MOST};
use serde_json::Value;

/// `GET /api/activity`.
pub fn listing(db: &Db, c: &Catalog) -> Value {
    let named = |mut v: Value| {
        let key = v["key"].as_str().unwrap_or_default().to_string();
        let (title, category) = match (c.get(&key), key.as_str()) {
            (Some(e), _) => (e.snippet.title.clone(), e.snippet.category.clone()),
            (None, crate::terminals::KEY) => ("Open a terminal".into(), "system".into()),
            (None, "free" | "edited") => ("A typed command".into(), "command".into()),
            (None, "snapshots") => ("Snapshots".into(), "snapshots".into()),
            (None, "indexes") => ("File indexes".into(), "locate".into()),
            // since removed or renamed
            (None, _) => match v["what"].as_str() {
                Some("index") => (String::new(), "locate".into()),
                Some("snapshot") => (String::new(), "snapshots".into()),
                Some("snippet" | "unfinished") => (String::new(), "other".into()),
                _ => (key.clone(), "other".into()),
            },
        };
        v["title"] = title.into();
        v["category"] = category.into();
        v
    };
    let (runs, deleted) = db.logs();
    let all = |v: Vec<Value>| v.into_iter().map(named).collect::<Vec<_>>();
    serde_json::json!({"deleted": all(deleted), "runs": all(runs), "most": MOST,
        "trash": gvnix_sys::TRASH_NAME})
}
