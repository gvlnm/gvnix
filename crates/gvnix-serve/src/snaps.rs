//! Snapshots on the page (owner 2026-12-28): save a command's rows under a name, pick one from
//! the list, compare a run or another snapshot with it. The page still never writes anything
//! else: a run that saves is built here, with one `--snapshot` of a checked name, under
//! [`crate::run::SNAPSHOT_POLICY`], which refuses every write but that one.

use gvnix_runner::snapshot::{self as snap, Place};
use std::path::PathBuf;

/// gvnix options that shape or compare the result: not part of what a command looks at.
const SHAPE: &[&str] = &[
    "--emit",
    "--sql",
    "--select",
    "--snapshot",
    "--snapshot-force",
    "--diff",
    "--diff-ignore",
];

/// Where gvnix options may still stand: before the first `--`.
fn end_of_options(argv: &[String]) -> usize {
    argv.iter().position(|a| a == "--").unwrap_or(argv.len())
}

/// The command without its query and snapshot options: two commands with the same base look
/// at the same things, so their rows can be compared.
pub fn base(argv: &[String]) -> Vec<String> {
    let end = end_of_options(argv);
    let mut out = Vec::new();
    let mut i = 0;
    while i < end {
        let a = argv[i].as_str();
        if SHAPE.contains(&a) {
            i += 2;
            continue;
        }
        let shaped = a.split_once('=').is_some_and(|(o, _)| SHAPE.contains(&o));
        if !shaped && a != "--fail-on-change" {
            out.push(argv[i].clone());
        }
        i += 1;
    }
    // (an option at the very end without its value: nothing left to skip)
    out.extend(argv[end..].iter().cloned());
    out
}

/// `argv` with gvnix options put where they are still options.
fn with(mut argv: Vec<String>, options: &[&str]) -> Vec<String> {
    let at = end_of_options(&argv);
    argv.splice(at..at, options.iter().map(|s| s.to_string()));
    argv
}

/// What `gvnix describe` says of a command, as far as snapshots care.
pub struct Shape {
    /// The rows' kind, `coreutils.du`.
    pub schema: String,
    /// The fields the command computes for its own output.
    pub present: Vec<String>,
}

impl Shape {
    /// `None`: no rows with a key, so nothing to compare.
    pub fn of(describe: &serde_json::Value) -> Option<Shape> {
        let id = describe.pointer("/schema/id")?.as_str()?;
        let schema = id.split('@').next()?.to_string();
        snap::key_for(&schema)?;
        let present = describe["present"]
            .as_array()?
            .iter()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect();
        Some(Shape { schema, present })
    }

    /// The names of `wanted` that a snapshot of this command has: what it computes, and
    /// `cheap`, which every snapshot stores.
    fn select(&self, wanted: &[&str], cheap: &[&str]) -> String {
        wanted
            .iter()
            .filter(|w| cheap.contains(w) || self.present.iter().any(|p| p == *w))
            .map(|w| format!(", {w}"))
            .collect()
    }
}

/// The command that saves a snapshot: every row is stored, a few come back to look at.
pub fn save_command(argv: &[String], shape: &Shape, name: &str, replace: bool) -> Vec<String> {
    // naming a field also stores it (a process's user is looked up only when asked for)
    let query = match shape.schema.as_str() {
        "proc.process" => "SELECT pid, ppid, user, comm, args, start, cputime, rss LIMIT 1000",
        "gvnix.find" => "SELECT path, kind, size, mtime LIMIT 1000",
        _ => "LIMIT 1000",
    };
    let opt = if replace {
        "--snapshot-force"
    } else {
        "--snapshot"
    };
    with(base(argv), &["--sql", query, opt, name])
}

/// The question a comparison asks, by the kind of rows: what is worth knowing first.
fn compare_query(shape: &Shape) -> String {
    let grew = |field: &str, of: &str| {
        format!(
            "CASE change WHEN 'added' THEN {of} WHEN 'removed' THEN -{of} ELSE delta END AS grew{field}"
        )
    };
    match shape.schema.as_str() {
        "coreutils.du" => format!(
            "SELECT path, change, {} WHERE change <> 'changed' OR field = 'size' ORDER BY grew DESC",
            grew(", size", "size")
        ),
        "coreutils.df" => format!(
            "SELECT target, change, {}{} WHERE change <> 'changed' OR field = 'used' ORDER BY grew DESC",
            grew("", "used"),
            shape.select(&["used", "avail", "use_pct"], &[])
        ),
        "gvnix.find" | "gvnix.locate" | "coreutils.ls" => format!(
            "SELECT change, path, field, old, new{} WHERE change <> 'changed' OR field NOT IN \
             ('atime', 'ctime', 'btime', 'inode', 'nlink') ORDER BY path",
            shape.select(&["size", "mtime"], &["size", "mtime"])
        ),
        "proc.process" => "SELECT change, pid, comm, args, start, rss WHERE change <> 'changed' \
                           ORDER BY change, start DESC"
            .to_string(),
        "net.socket" => format!(
            "SELECT change, netid, state, local_addr, local_port, remote_addr, remote_port{} \
             WHERE change <> 'changed' ORDER BY change, local_port",
            shape.select(&["program", "pid"], &[])
        ),
        _ => "SELECT change, key, field, old, new, delta".to_string(),
    }
}

/// The command run again and compared with the snapshot `name`.
pub fn compare_command(argv: &[String], shape: &Shape, name: &str) -> Vec<String> {
    with(
        base(argv),
        &[&format!("--diff={name}"), "--sql", &compare_query(shape)],
    )
}

/// `gvnix snapshot diff OLD NEW` with the same question.
pub fn compare_stored(applet: &str, schema: &str, old: &str, new: &str) -> Vec<String> {
    // stored rows have what their command computed: only the fields every snapshot stores
    let shape = Shape {
        schema: schema.to_string(),
        present: match applet {
            "df" => ["used", "avail", "use_pct"].map(String::from).to_vec(),
            _ => Vec::new(),
        },
    };
    [
        "snapshot",
        "diff",
        "--sql",
        &compare_query(&shape),
        "--",
        old,
        new,
    ]
    .map(String::from)
    .to_vec()
}

/// A snapshot in the list.
pub struct Item {
    /// `u:du/before-update`; a file index: `u:locate/2026-W52`.
    pub id: String,
    pub applet: String,
    pub path: PathBuf,
    /// The page may rename and delete it here: the user's own, and not a file index.
    pub own: bool,
}

fn env(k: &str) -> Option<std::ffi::OsString> {
    std::env::var_os(k)
}

/// Every snapshot of one applet, or of all.
pub fn items(applet: Option<&str>) -> Vec<Item> {
    let mut v: Vec<Item> = snap::list(&env, applet)
        .into_iter()
        .map(|l| Item {
            id: format!("{}{}/{}", prefix(l.place), l.applet, l.name),
            own: l.place == Place::User,
            applet: l.applet,
            path: l.path,
        })
        .collect();
    if applet.is_none_or(|a| a == "locate") {
        for place in [Place::System, Place::User] {
            let Some(d) = snap::locate_dir(place, &env) else {
                continue;
            };
            v.extend(snap::indexes(&d).into_iter().map(|(w, path)| Item {
                id: format!("{}locate/{w}", prefix(place)),
                applet: "locate".into(),
                path,
                own: false,
            }));
        }
    }
    v
}

fn prefix(p: Place) -> &'static str {
    match p {
        Place::System => "s:",
        Place::User => "u:",
    }
}

pub fn find(id: &str) -> Option<Item> {
    items(None).into_iter().find(|i| i.id == id)
}

/// The list as the page shows it, newest first; `like`: the command to compare with, whose
/// own snapshots are marked.
pub fn listing(applet: Option<&str>, like: Option<&[String]>) -> Vec<serde_json::Value> {
    let like = like.map(base);
    let mut v: Vec<(i64, serde_json::Value)> = items(applet)
        .into_iter()
        .filter_map(|i| {
            let m = snap::read_meta_only(&i.path).ok()?;
            let words = crate::snippets::split_command(&m.command).unwrap_or_default();
            let words = base(&words);
            let same = like.as_ref().is_some_and(|l| *l == words);
            let (id, name) = (i.id.clone(), i.id.split_once('/')?.1.to_string());
            Some((
                m.created,
                serde_json::json!({
                    "id": id,
                    // what `--diff` takes
                    "name": format!("{}{name}", &i.id[..2]),
                    "label": name,
                    "applet": i.applet,
                    "created": m.created,
                    "rows": m.rows,
                    "command": crate::snippets::join_command(&words),
                    "same": same,
                    "own": i.own,
                    "bytes": std::fs::metadata(&i.path).map_or(0, |m| m.len()),
                }),
            ))
        })
        .collect();
    v.sort_by_key(|(t, _)| std::cmp::Reverse(*t));
    v.into_iter().map(|(_, j)| j).collect()
}

/// A name as typed, made one that a file can have: spaces become `-`.
pub fn clean_name(s: &str) -> Result<String, String> {
    let n = s.split_whitespace().collect::<Vec<_>>().join("-");
    match snap::parse_ref(&n) {
        Ok(r) if r.place.is_none() => Ok(n),
        _ => Err(format!(
            "{s:?} cannot be a snapshot's name: use letters, digits, '.', '-' and '_'"
        )),
    }
}

/// Where the user's snapshot of that name is (it need not exist).
pub fn user_file(applet: &str, name: &str) -> Option<PathBuf> {
    snap::file(Place::User, applet, name, &env)
}

/// Removes what an interrupted save left behind (its command was stopped with SIGKILL).
pub fn sweep(applet: &str, name: &str) {
    if let Some(d) = user_file(applet, name).as_deref().and_then(|f| f.parent()) {
        sweep_in(d, name);
    }
}

pub fn sweep_in(dir: &std::path::Path, name: &str) {
    let start = format!(".{name}.sqlite.tmp-");
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if e.file_name().to_string_lossy().starts_with(&start) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// `describe`'s fields for a comparison: the change's own, then the command's.
pub fn with_diff_fields(mut d: serde_json::Value) -> serde_json::Value {
    let mut own: Vec<serde_json::Value> = snap::diff_schema()
        .fields
        .iter()
        .map(|f| serde_json::json!({"name": f.path, "type": format!("{:?}", f.ty), "doc": f.doc}))
        .collect();
    own.push(serde_json::json!({"name": "grew", "type": "I64",
        "doc": "bytes more than in the snapshot (less: negative)"}));
    if let Some(f) = d
        .pointer_mut("/schema/fields")
        .and_then(serde_json::Value::as_array_mut)
    {
        own.append(f);
        *f = own;
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &str) -> Vec<String> {
        s.split(' ').map(String::from).collect()
    }

    #[test]
    fn a_base_is_what_the_command_looks_at() {
        assert_eq!(
            base(&v(
                "du --emit jsonl /x --sql LIMIT --select path --diff=a --time"
            )),
            v("du /x --time")
        );
        assert_eq!(base(&v("ls -- --sql")), v("ls -- --sql"));
        assert_eq!(base(&v("ls /x --sql")), v("ls /x"));
    }

    #[test]
    fn a_save_has_one_snapshot_option_of_ours() {
        let s = Shape {
            schema: "coreutils.ls".into(),
            present: vec![],
        };
        // whatever the typed command asked for, and before `--`
        assert_eq!(
            save_command(
                &v("ls --snapshot-force=old --snapshot s:x -- /x"),
                &s,
                "u:n",
                false
            ),
            ["ls", "--sql", "LIMIT 1000", "--snapshot", "u:n", "--", "/x"]
        );
    }

    #[test]
    fn names() {
        assert_eq!(
            clean_name(" before the update ").unwrap(),
            "before-the-update"
        );
        for bad in ["", "s:x", "../x", ".x", "a/b", "ü"] {
            assert!(clean_name(bad).is_err(), "{bad}");
        }
    }
}
