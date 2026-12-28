//! File indexes on the page (owner 2026-12-28): `locate` needs one, and people who have only the
//! page could not make one. A person gives a folder, a name and a few words about it; the command
//! is built here, writes that one file of the user's own place (never the system's), and runs
//! under [`crate::run::INDEX_POLICY`].

use gvnix_runner::snapshot::{self as snap, Place};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

fn env(k: &str) -> Option<std::ffi::OsString> {
    std::env::var_os(k)
}

fn dir() -> Result<PathBuf, String> {
    snap::locate_dir(Place::User, &env)
        .ok_or_else(|| "no home directory to keep indexes in (set GVNIX_HOME or HOME)".into())
}

/// What the page knows of an index besides the file: `<place>/locate/indexes.json`.
#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct About {
    pub folder: String,
    pub description: String,
}

fn abouts(dir: &Path) -> BTreeMap<String, About> {
    std::fs::read(dir.join("indexes.json"))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// Changes `indexes.json`, whole or not at all.
fn change(f: impl FnOnce(&mut BTreeMap<String, About>)) -> Result<(), String> {
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = ONE.lock();
    let dir = dir()?;
    let mut all = abouts(&dir);
    f(&mut all);
    let to = dir.join("indexes.json");
    let tmp = dir.join(".indexes.json.tmp");
    let text = serde_json::to_vec_pretty(&all).map_err(|e| e.to_string())?;
    std::fs::write(&tmp, text)
        .and_then(|()| std::fs::rename(&tmp, &to))
        .map_err(|e| format!("{}: {e}", to.display()))
}

/// The user's indexes, newest first.
pub fn listing() -> Vec<serde_json::Value> {
    let Ok(dir) = dir() else { return Vec::new() };
    let about = abouts(&dir);
    let mut v: Vec<(i64, serde_json::Value)> = snap::indexes(&dir)
        .into_iter()
        .filter_map(|(name, path)| {
            let m = snap::read_meta_only(&path).ok()?;
            let a = about.get(&name).cloned().unwrap_or_default();
            let folder = if a.folder.is_empty() {
                root_of(&m.command)
            } else {
                a.folder
            };
            let own = !snap::is_week(&name);
            Some((
                m.created,
                serde_json::json!({"name": name, "folder": folder, "description": a.description,
                    "created": m.created, "rows": m.rows, "own": own,
                    "bytes": std::fs::metadata(&path).map_or(0, |m| m.len())}),
            ))
        })
        .collect();
    v.sort_by_key(|(t, _)| std::cmp::Reverse(*t));
    v.into_iter().map(|(_, j)| j).collect()
}

/// The folder of an index made in a terminal, from its command.
fn root_of(command: &str) -> String {
    let words = crate::snippets::split_command(command).unwrap_or_default();
    let at = words.iter().position(|w| w == "-U");
    at.and_then(|i| words.get(i + 1).cloned())
        .unwrap_or_else(|| {
            if at.is_none() {
                "/".into()
            } else {
                String::new()
            }
        })
}

/// The index `name`, or with none the newest one, as `locate -d` takes it.
pub fn argument(name: Option<&str>) -> Result<String, String> {
    let all = snap::indexes(&dir()?);
    let path = match name {
        Some(n) => all.into_iter().find(|(x, _)| x == n).map(|(_, p)| p),
        None => all
            .into_iter()
            .filter_map(|(_, p)| Some((snap::read_meta_only(&p).ok()?.created, p)))
            .max()
            .map(|(_, p)| p),
    };
    match (path, name) {
        (Some(p), _) => Ok(quoted(&p.to_string_lossy())),
        (None, Some(n)) => Err(format!("there is no file index named {n}")),
        (None, None) => Err("there is no file index yet: make one with File indexes".into()),
    }
}

/// `locate -d` takes a list with `:` between the files and `\` before a character meant as it
/// is: `C:\x` is `C\:\\x`.
fn quoted(p: &str) -> String {
    p.replace('\\', "\\\\").replace(':', "\\:")
}

/// An index to make, checked.
pub struct Make {
    pub name: String,
    pub about: About,
    pub argv: Vec<String>,
}

impl Make {
    pub fn of(v: &serde_json::Value, home: Option<&str>) -> Result<Make, (u16, String)> {
        let bad = |m: String| (400, m);
        let text = |k: &str| v[k].as_str().unwrap_or_default().trim();
        let name = crate::snaps::clean_name(text("name")).map_err(|_| {
            bad(format!(
                "{:?} cannot be an index's name: use letters, digits, '.', '-' and '_'",
                text("name")
            ))
        })?;
        if snap::is_week(&name) {
            return Err(bad(format!(
                "{name}: names like that are for the weekly indexes of updatedb"
            )));
        }
        let description = text("description");
        if description.chars().count() > 300 || description.contains(char::is_control) {
            return Err(bad(
                "the description is too long, or more than a line".into()
            ));
        }
        if text("folder").is_empty() {
            return Err(bad("which folder?".into()));
        }
        let typed = crate::snippets::path_value(text("folder"), home).map_err(bad)?;
        let folder = Path::new(home.unwrap_or("/"))
            .join(typed.strip_prefix("./").unwrap_or(&typed))
            .to_string_lossy()
            .into_owned();
        if !Path::new(&folder).is_dir() {
            return Err(bad(format!("{folder}: there is no such folder")));
        }
        let place = dir().map_err(bad)?;
        gvnix_sys::create_private_dirs(&place)
            .map_err(|e| (500, format!("{}: {e}", place.display())))?;
        let file = place.join(format!("{name}.sqlite"));
        if file.exists() && !v["replace"].as_bool().unwrap_or(false) {
            return Err((409, format!("an index named {name} exists")));
        }
        let mut argv = vec!["updatedb".to_string(), "-U".into(), folder.clone()];
        if folder == "/" {
            // the whole computer: not what only looks like files, nor other computers' disks
            argv.extend(whole().iter().map(|s| s.to_string()));
        }
        argv.extend([
            "-o".into(),
            file.to_string_lossy().into_owned(),
            "--sql".into(),
            "SELECT kind, count(*) AS files, sum(size) AS size GROUP BY kind ORDER BY files DESC"
                .into(),
        ]);
        let description = description.to_string();
        Ok(Make {
            name,
            about: About {
                folder,
                description,
            },
            argv,
        })
    }

    /// After the run: remembers what the index is of, or takes away what a stopped run left.
    pub fn ended(self, made: bool) {
        let done = if made {
            change(|all| {
                all.insert(self.name, self.about);
            })
        } else {
            dir().map(|d| crate::snaps::sweep_in(&d, &self.name))
        };
        if let Err(e) = done {
            crate::log!(Warn, "indexes: {e}");
        }
    }
}

fn whole() -> &'static [&'static str] {
    if cfg!(target_os = "linux") {
        &[
            "-f",
            "proc sysfs devtmpfs devpts tmpfs cgroup cgroup2 debugfs tracefs securityfs pstore bpf \
             configfs fusectl mqueue hugetlbfs autofs overlay squashfs nfs nfs4 cifs smb3 9p \
             fuse.sshfs fuse.rclone fuse.portal",
        ]
    } else if cfg!(target_os = "macos") {
        // the same files again, and other disks
        &["-e", "/System/Volumes /Volumes /dev"]
    } else {
        &[]
    }
}

/// Deletes one of the user's named indexes.
pub fn delete(name: &str) -> Result<(), (u16, String)> {
    let e = |m: String| (500, m);
    let found = snap::indexes(&dir().map_err(e)?)
        .into_iter()
        .find(|(n, _)| n == name);
    match found {
        Some(_) if snap::is_week(name) => Err((
            403,
            "updatedb keeps the weekly ones, and deletes the oldest itself".into(),
        )),
        Some((_, p)) => {
            std::fs::remove_file(&p).map_err(|x| e(format!("{}: {x}", p.display())))?;
            change(|all| {
                all.remove(name);
            })
            .map_err(e)
        }
        None => Err((404, "no such index".into())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_for_locate_is_quoted() {
        assert_eq!(quoted("/h/a.sqlite"), "/h/a.sqlite");
        assert_eq!(quoted(r"C:\u\a.sqlite"), r"C\:\\u\\a.sqlite");
    }

    #[test]
    fn the_folder_of_an_index_made_in_a_terminal() {
        assert_eq!(root_of("updatedb -U '/a b' -v"), "/a b");
        assert_eq!(root_of("updatedb"), "/");
    }

    #[test]
    fn what_cannot_be_an_index() {
        let bad = |j: serde_json::Value| Make::of(&j, Some("/")).err().map(|e| e.0);
        let name = |n: &str| bad(serde_json::json!({"folder": "/", "name": n}));
        for n in ["", "../x", "a/b", "s:x", "2026-W52"] {
            assert_eq!(name(n), Some(400), "{n}");
        }
        let folder = |f: &str| bad(serde_json::json!({"folder": f, "name": "x"}));
        assert_eq!((folder(""), folder("/no/such")), (Some(400), Some(400)));
    }
}
