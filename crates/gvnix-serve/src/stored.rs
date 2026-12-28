//! How much room gvnix's own snapshots, file indexes and logs take (owner 2026-12-28), and what
//! is left of indexes and snapshots whose making was cut off.

use std::path::{Path, PathBuf};
use std::time::Duration;

/// SQLite writes to a file all the time while it is made; one that nobody touched for a day is
/// not being made.
const LEFT: Duration = Duration::from_secs(24 * 3600);

#[derive(Default, Clone, Copy, serde::Serialize)]
pub struct Sum {
    files: u64,
    bytes: u64,
}

impl Sum {
    fn add(&mut self, bytes: u64) {
        self.files += 1;
        self.bytes += bytes;
    }
}

/// `.NAME.sqlite.tmp-PID`, as the snapshot writer calls an unfinished file.
fn unfinished(name: &str) -> bool {
    name.starts_with('.')
        && name
            .rsplit_once(".sqlite.tmp-")
            .is_some_and(|(_, pid)| !pid.is_empty() && pid.bytes().all(|b| b.is_ascii_digit()))
}

/// Every file of `dir`, with its size; `left`: whether it is an old unfinished one.
fn files(dir: &Path, each: &mut dyn FnMut(PathBuf, u64, bool)) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        // of the entry itself: a link is not followed
        let Ok(m) = e.metadata() else { continue };
        if !m.is_file() {
            continue;
        }
        let old = m
            .modified()
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|a| a > LEFT);
        let left = old && e.file_name().to_str().is_some_and(unfinished);
        each(e.path(), m.len(), left);
    }
}

/// The folders with snapshots, one for each command, and the one with the indexes.
fn places(home: &Path) -> (Vec<PathBuf>, PathBuf) {
    let snapshots = std::fs::read_dir(home.join("snapshots"))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.path())
        .collect();
    (snapshots, home.join("locate"))
}

pub fn listing(home: Option<&Path>) -> serde_json::Value {
    let (mut snapshots, mut indexes, mut left) = (Sum::default(), Sum::default(), Sum::default());
    let mut page = 0;
    if let Some(home) = home {
        let (dirs, locate) = places(home);
        let mut into = |dir: &Path, sum: &mut Sum| {
            files(dir, &mut |_, n, l| if l { left.add(n) } else { sum.add(n) });
        };
        for d in dirs {
            into(&d, &mut snapshots);
        }
        // (not the list of folders and descriptions beside them)
        files(&locate, &mut |p, n, l| {
            if l {
                left.add(n);
            } else if p.extension().is_none_or(|x| x != "json") {
                indexes.add(n);
            }
        });
        page = std::fs::metadata(crate::db::file(home)).map_or(0, |m| m.len());
    }
    serde_json::json!({"snapshots": snapshots, "indexes": indexes, "unfinished": left,
        "page": page, "folder": home})
}

/// Deletes the unfinished ones: how many, and their bytes.
pub fn delete_unfinished(home: &Path) -> Result<serde_json::Value, String> {
    let (mut dirs, locate) = places(home);
    dirs.push(locate);
    let mut gone = Sum::default();
    let mut wrong = None;
    for d in dirs {
        files(&d, &mut |p, n, l| {
            if l {
                match std::fs::remove_file(&p) {
                    Ok(()) => gone.add(n),
                    Err(e) => wrong = Some(format!("{}: {e}", p.display())),
                }
            }
        });
    }
    wrong.map_or(Ok(serde_json::json!(gone)), Err)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unfinished_files_are_told_from_the_others_and_deleted() {
        let d = tempfile::tempdir().unwrap();
        let h = d.path();
        for s in ["snapshots/du", "locate"] {
            std::fs::create_dir_all(h.join(s)).unwrap();
        }
        let old = std::time::SystemTime::now() - 2 * LEFT;
        let put = |f: &str, n: usize, aged: bool| {
            std::fs::write(h.join(f), vec![b'x'; n]).unwrap();
            if aged {
                let f = std::fs::OpenOptions::new().write(true).open(h.join(f));
                f.unwrap().set_modified(old).unwrap();
            }
        };
        put("snapshots/du/a.sqlite", 10, true);
        put("snapshots/du/.b.sqlite.tmp-77", 20, true);
        put("locate/2026-W50.sqlite", 30, true);
        put("locate/.2026-W51.sqlite.tmp-88", 40, true);
        put("locate/.new.sqlite.tmp-99", 50, false); // being made now
        put("locate/.mine.sqlite.tmp-x", 60, true); // not one of ours
        put("locate/indexes.json", 5, true);
        let l = listing(Some(h));
        assert_eq!(l["snapshots"], serde_json::json!({"files": 1, "bytes": 10}));
        assert_eq!(l["indexes"], serde_json::json!({"files": 3, "bytes": 140}));
        assert_eq!(
            l["unfinished"],
            serde_json::json!({"files": 2, "bytes": 60})
        );
        let gone = delete_unfinished(h).unwrap();
        assert_eq!(gone, serde_json::json!({"files": 2, "bytes": 60}));
        for stays in [
            "snapshots/du/a.sqlite",
            "locate/2026-W50.sqlite",
            "locate/.new.sqlite.tmp-99",
            "locate/.mine.sqlite.tmp-x",
        ] {
            assert!(h.join(stays).exists(), "{stays}");
        }
        assert_eq!(delete_unfinished(h).unwrap()["files"], 0);
    }
}
