//! What was done on the page (owner 2026-12-28): everything deleted (`serve/deleted.jsonl`) and
//! which questions were asked (`serve/history.jsonl`, without the values typed into them), newest
//! first, with the category of each.

use crate::catalog::Catalog;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;

/// The lines shown, and how much of a long log is read for them.
const MOST: usize = 1000;
const TAIL: u64 = 1 << 20;

/// The log of deletions, open for more.
pub struct Deletions(Option<std::fs::File>);

impl Deletions {
    pub fn open(gvnix_home: Option<&Path>) -> Deletions {
        Deletions(gvnix_home.and_then(|h| {
            let dir = h.join("serve");
            let _ = gvnix_sys::create_private_dirs(&dir);
            let p = dir.join("deleted.jsonl");
            let _ = crate::server::new_file(&p, 0o600);
            let f = std::fs::OpenOptions::new().append(true).open(&p);
            f.map_err(|e| crate::log!(Warn, "{}: {e}", p.display()))
                .ok()
        }))
    }

    pub fn add(&mut self, mut line: serde_json::Value) {
        line["time"] = crate::crypto::now().into();
        if let Some(Err(e)) = self
            .0
            .as_mut()
            .map(|l| l.write_all(format!("{line}\n").as_bytes()))
        {
            crate::log!(Warn, "deleted.jsonl: {e}");
        }
    }
}

/// The last lines of a log, newest first; a line cut in two or damaged is left out.
fn last(p: &Path) -> Vec<serde_json::Value> {
    let read = || {
        let mut f = std::fs::File::open(p)?;
        let from = f.metadata()?.len().saturating_sub(TAIL);
        f.seek(SeekFrom::Start(from))?;
        let mut b = Vec::new();
        f.take(TAIL).read_to_end(&mut b)?;
        std::io::Result::Ok(b)
    };
    let b = read().unwrap_or_default();
    b.rsplit(|c| *c == b'\n')
        .filter_map(|l| serde_json::from_slice::<serde_json::Value>(l).ok())
        .filter(|v| v.is_object())
        .take(MOST)
        .collect()
}

/// `GET /api/activity`.
pub fn listing(gvnix_home: Option<&Path>, c: &Catalog) -> serde_json::Value {
    let named = |mut v: serde_json::Value| {
        let key = v["key"].as_str().unwrap_or_default().to_string();
        let (title, category) = match (c.get(&key), key.as_str()) {
            (Some(e), _) => (e.snippet.title.clone(), e.snippet.category.clone()),
            (None, "free" | "edited") => ("A typed command".into(), "command".into()),
            (None, "snapshots") => ("Snapshots".into(), "snapshots".into()),
            (None, "indexes") => ("File indexes".into(), "locate".into()),
            // since removed or renamed
            (None, _) => match v["what"].as_str() {
                Some("index") => (String::new(), "locate".into()),
                Some("snapshot") => (String::new(), "snapshots".into()),
                _ => (key.clone(), "other".into()),
            },
        };
        v["title"] = title.into();
        v["category"] = category.into();
        v
    };
    let log = |f: &str| -> Vec<serde_json::Value> {
        gvnix_home.map_or(Vec::new(), |h| {
            last(&h.join("serve").join(f))
                .into_iter()
                .map(named)
                .collect()
        })
    };
    serde_json::json!({"deleted": log("deleted.jsonl"), "runs": log("history.jsonl"), "most": MOST,
        "trash": gvnix_sys::TRASH_NAME})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_lines_newest_first() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("x.jsonl");
        assert!(last(&p).is_empty());
        std::fs::write(&p, "{\"n\":1}\nnot json\n{\"n\":2}\n{\"n\":").unwrap();
        let v = last(&p);
        assert_eq!((v.len(), &v[0]["n"], &v[1]["n"]), (2, &2.into(), &1.into()));
        let mut long = String::new();
        for n in 0..200_000 {
            long += &format!("{{\"n\":{n}}}\n");
        }
        std::fs::write(&p, long).unwrap();
        let v = last(&p);
        assert_eq!((v.len(), &v[0]["n"]), (MOST, &199_999.into()));
    }
}
