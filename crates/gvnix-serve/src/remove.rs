//! Deleting files that a result lists (owner 2026-12-28): the page changes nothing unless the
//! person selects files and confirms.
//!
//! 1. A run's rows go past [`Seen`], which keeps the files among them.
//! 2. `check`: the page names files of a run; each is looked at, and the answer has its real path,
//!    its size, what speaks against it, and a ticket for one use.
//! 3. `delete`: takes a ticket, and removes what is still the same file: to the Trash, or for good
//!    when the person chose that.

use gvnix_sys::{FileKind, FileMeta, TRASH_NAME};
use std::collections::{HashMap, VecDeque};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};

/// Runs whose files are kept: more than the page has tabs.
const RUNS: usize = 24;
/// Files in one go.
pub const MOST: usize = 1000;
const TICKETS: usize = 8;
const TICKET_LIFE: Duration = Duration::from_secs(15 * 60);

/// What the list said about a file; the command may not have asked for either.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Told {
    size: Option<u64>,
    mtime: Option<i64>,
}

/// The files that the last runs listed.
#[derive(Default)]
pub struct Seen(VecDeque<(String, HashMap<String, Told>)>);

/// How a command's rows name files (the page has the same rule in `deleting.ts`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lists {
    /// Every row is a file, or the row's `kind` says it.
    all_files: bool,
    /// `size` is the file's length and `mtime` its time now (`du` counts blocks, `locate` has
    /// what its index knew).
    exact: bool,
}

impl Lists {
    pub fn of(argv: &[String]) -> Option<Lists> {
        match argv.first()?.as_str() {
            "find" => Some(Lists {
                all_files: argv.windows(2).any(|w| w == ["-type", "f"]),
                exact: true,
            }),
            "locate" => Some(Lists {
                all_files: true,
                exact: false,
            }),
            "du" => Some(Lists {
                all_files: false,
                exact: false,
            }),
            _ => None,
        }
    }

    fn file(self, row: &serde_json::Value) -> Option<(&str, Told)> {
        let path = row["path"].as_str()?;
        let file = row
            .get("kind")
            .map_or(self.all_files, |k| k.as_str() == Some("file"));
        let there = row.get("change").and_then(|c| c.as_str()) != Some("removed");
        let told = if self.exact {
            Told {
                size: row["size"].as_u64(),
                mtime: row["mtime"].as_i64(),
            }
        } else {
            Told::default()
        };
        (file && there).then_some((path, told))
    }
}

impl Seen {
    /// Notes the files of an event of run `id` (`{"type":"rows",…}`; others have none).
    pub fn event(&mut self, id: &str, lists: Lists, line: &str) {
        if !line.starts_with(r#"{"type":"rows""#) {
            return;
        }
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else {
            return;
        };
        let files = v["rows"].as_array().into_iter().flatten();
        let files = files
            .filter_map(|r| lists.file(r))
            .map(|(p, t)| (p.to_string(), t));
        if self.0.back().is_none_or(|(i, _)| i != id) {
            match self.0.iter().position(|(i, _)| i == id) {
                Some(n) => {
                    let e = self.0.remove(n).expect("there");
                    self.0.push_back(e);
                }
                None => self.0.push_back((id.to_string(), HashMap::new())),
            }
            while self.0.len() > RUNS {
                self.0.pop_front();
            }
        }
        self.0.back_mut().expect("just added").1.extend(files);
    }

    fn told(&self, id: &str, path: &str) -> Option<Told> {
        let (_, m) = self.0.iter().find(|(i, _)| i == id)?;
        m.get(path).copied()
    }

    pub fn knows(&self, id: &str) -> bool {
        self.0.iter().any(|(i, _)| i == id)
    }
}

/// Folders in which nothing is deleted.
#[derive(Debug, Default)]
pub struct Protected {
    /// As compared ([`key`]), and why.
    roots: Vec<(PathBuf, String)>,
    /// As given, to ask which folders they are ([`Places`]).
    places: Vec<(PathBuf, String)>,
}

/// The protected folders themselves, however a path gets there: by a second mount, or with
/// other letters on a disk that does not tell them apart. Asked anew each time, as a folder may
/// have come since.
struct Places {
    ids: HashMap<(u64, u64), String>,
    /// Folders looked at already.
    known: HashMap<PathBuf, Option<String>>,
}

impl Places {
    fn of(p: &Protected) -> Places {
        let id = |p: &Path| gvnix_sys::sys().metadata(p, true).ok()?.identity();
        let ids = p.places.iter();
        Places {
            ids: ids
                .filter_map(|(d, why)| Some((id(d)?, why.clone())))
                .collect(),
            known: HashMap::new(),
        }
    }

    fn refuses(&mut self, dir: &Path) -> Option<String> {
        if let Some(r) = self.known.get(dir) {
            return r.clone();
        }
        let here = gvnix_sys::sys().metadata(dir, false).ok();
        let here = here.and_then(|m| self.ids.get(&m.identity()?).cloned());
        let r = here
            .map(|why| format!("protected: {why}"))
            .or_else(|| self.refuses(dir.parent()?));
        self.known.insert(dir.to_path_buf(), r.clone());
        r
    }
}

/// Names compare without case on Windows and macOS.
fn key(p: &Path) -> PathBuf {
    if cfg!(any(windows, target_os = "macos")) {
        PathBuf::from(p.to_string_lossy().to_lowercase()) // lint: allow(lossy) only compared
    } else {
        p.to_path_buf()
    }
}

#[cfg(target_os = "macos")]
const SYSTEM: &[&str] = &[
    "/bin",
    "/sbin",
    "/usr",
    "/etc",
    "/dev",
    "/cores",
    "/System",
    "/Library",
    "/Applications",
    "/var/db",
    "/var/root",
    "/var/vm",
    "/var/protected",
    "/opt/homebrew",
];
#[cfg(not(any(windows, target_os = "macos")))]
const SYSTEM: &[&str] = &[
    "/bin",
    "/sbin",
    "/usr",
    "/lib",
    "/lib32",
    "/lib64",
    "/libx32",
    "/etc",
    "/boot",
    "/dev",
    "/proc",
    "/sys",
    "/var/lib",
    "/var/db",
    "/snap",
    "/nix/store",
];
#[cfg(windows)]
const SYSTEM: &[&str] = &[
    r"C:\Windows",
    r"C:\Program Files",
    r"C:\Program Files (x86)",
    r"C:\ProgramData",
    r"C:\Recovery",
    r"C:\Boot",
    r"C:\EFI",
];

/// The same folders, where Windows says they are.
#[cfg(windows)]
const FROM_ENV: &[&str] = &[
    "SystemRoot",
    "ProgramFiles",
    "ProgramFiles(x86)",
    "ProgramW6432",
    "ProgramData",
];
#[cfg(not(windows))]
const FROM_ENV: &[&str] = &[];

/// In the home folder.
const HOME: &[&str] = &[
    ".ssh",
    ".gnupg",
    #[cfg(target_os = "macos")]
    "Library/Keychains",
    #[cfg(target_os = "macos")]
    "Library/Preferences",
    #[cfg(target_os = "macos")]
    "Library/Accounts",
    #[cfg(target_os = "macos")]
    "Library/Mail",
    #[cfg(target_os = "macos")]
    "Library/Messages",
    #[cfg(target_os = "macos")]
    "Library/Calendars",
    #[cfg(windows)]
    r"AppData\Local\Microsoft\Windows",
    #[cfg(windows)]
    r"AppData\Local\Microsoft\Credentials",
    #[cfg(windows)]
    r"AppData\Local\Microsoft\Vault",
    #[cfg(windows)]
    r"AppData\Roaming\Microsoft\Vault",
    #[cfg(windows)]
    r"AppData\Roaming\Microsoft\Credentials",
    #[cfg(windows)]
    r"AppData\Roaming\Microsoft\Protect",
    #[cfg(windows)]
    r"AppData\Roaming\Microsoft\Crypto",
];

impl Protected {
    /// The default folders, those of `serve.protected` in config.yml (`more`), and those in the
    /// page's settings (`mine`). Both only add.
    pub fn new(
        home: Option<&Path>,
        gvnix_home: Option<&Path>,
        more: &[String],
        mine: &[String],
    ) -> Result<Self, String> {
        let mut p = Protected::default();
        let system = "it belongs to the system or to installed programs";
        for s in SYSTEM {
            p.add(Path::new(s), system);
        }
        for v in FROM_ENV {
            if let Some(d) = std::env::var_os(v).map(PathBuf::from)
                && d.is_absolute()
                && d.parent().is_some()
            {
                p.add(&d, system);
            }
        }
        for h in HOME.iter().filter_map(|h| Some(home?.join(h))) {
            p.add(&h, "keys, passwords and settings are kept there");
        }
        if let Some(t) = gvnix_sys::trash_folder() {
            p.add(&t, "it is in the Trash already: empty that instead");
        }
        if let Some(g) = gvnix_home {
            p.add(g, "it is gvnix's own");
        }
        let config = more.iter().map(|m| (m, "config.yml protects this folder"));
        let own = mine
            .iter()
            .map(|m| (m, "your settings protect this folder"));
        for (m, why) in config.chain(own) {
            let d = match m.strip_prefix("~/").zip(home) {
                Some((rest, h)) => h.join(rest),
                None => PathBuf::from(m),
            };
            if !d.is_absolute() {
                return Err(format!(
                    "protected folders: {m:?} is not a full path (nor one from ~/)"
                ));
            }
            p.add(&d, why);
        }
        Ok(p)
    }

    /// The folder, and where it really is when a link leads there (`/bin`, `/etc` on a Mac).
    fn add(&mut self, p: &Path, why: &str) {
        self.roots.push((key(p), why.to_string()));
        self.places.push((p.to_path_buf(), why.to_string()));
        if let Ok(real) = real(p)
            && real != p
        {
            self.roots.push((key(&real), why.to_string()));
        }
    }

    /// For the page, which shows a lock on their files: in small letters where case does not count.
    pub fn folders(&self) -> serde_json::Value {
        let list: Vec<&str> = self.roots.iter().filter_map(|(r, _)| r.to_str()).collect();
        serde_json::json!({"anyCase": cfg!(any(windows, target_os = "macos")), "list": list})
    }

    /// Each folder and why it is protected, for the settings.
    pub fn reasons(&self) -> serde_json::Value {
        let list = self
            .places
            .iter()
            .map(|(p, why)| (p.display().to_string(), why));
        serde_json::json!(list.collect::<Vec<_>>())
    }

    /// Why nothing is deleted at `p` (a real path).
    fn refuses(&self, p: &Path) -> Option<String> {
        let k = key(p);
        if let Some((_, why)) = self.roots.iter().find(|(r, _)| k.starts_with(r)) {
            return Some(format!("protected: {why}"));
        }
        let names: Vec<String> = k.components().filter_map(name).collect();
        let (file, dirs) = names.split_last()?;
        if dirs.iter().any(|d| {
            d == ".trash" || d == ".trashes" || d == "$recycle.bin" || d.starts_with(".trash-")
        }) || names.windows(3).any(|w| w == [".local", "share", "trash"])
        {
            return Some(format!(
                "it is in the {TRASH_NAME} already: empty that instead"
            ));
        }
        if dirs
            .iter()
            .any(|d| d.ends_with(".app") || d.ends_with(".photoslibrary"))
        {
            return Some("protected: it is a part of a program or of a photo library".into());
        }
        let windows_own = dirs.is_empty()
            && ["pagefile.sys", "hiberfil.sys", "swapfile.sys", "bootmgr"].contains(&file.as_str())
            || dirs
                .first()
                .is_some_and(|d| d == "system volume information")
            || file.starts_with("ntuser.dat");
        (cfg!(windows) && windows_own).then(|| "protected: Windows needs it".into())
    }
}

/// A part of a path, in small letters.
fn name(c: Component) -> Option<String> {
    match c {
        Component::Normal(n) => Some(n.to_string_lossy().to_lowercase()), // lint: allow(lossy) only compared
        _ => None,
    }
}

/// What to say before the file goes. None of it stops the person.
fn warnings(p: &Path, m: &FileMeta) -> Vec<String> {
    let mut v = Vec::new();
    let parts: Vec<String> = p.components().filter_map(name).collect();
    let dirs = parts.split_last().map_or(&[][..], |(_, d)| d);
    let has = |n: &[&str]| dirs.iter().any(|d| n.contains(&d.as_str()));
    if has(&[".git", ".hg", ".svn"]) {
        v.push("a part of a repository: it can break without this file".into());
    } else if has(&[".venv", "venv", "site-packages", "node_modules"]) {
        v.push("a part of an installed package: programs that use it can stop working".into());
    }
    if dirs.iter().any(|d| {
        d.starts_with("onedrive") || d == "dropbox" || d == "google drive" || d == "icloud drive"
    }) || dirs
        .windows(2)
        .any(|w| w[0] == "library" && ["mobile documents", "cloudstorage"].contains(&w[1].as_str()))
    {
        v.push(
            "in a folder shared with a cloud: it goes there and on your other devices too".into(),
        );
    }
    if has(&["appdata"])
        || dirs.windows(2).any(|w| {
            w[0] == "library"
                && ["application support", "containers", "group containers"]
                    .contains(&w[1].as_str())
        })
        || has(&[".config", ".mozilla", ".thunderbird"])
    {
        v.push("a program's own data".into());
    }
    if m.nlink.is_some_and(|n| n > 1) {
        v.push("the same file has another name too: no space is freed".into());
    }
    v
}

/// The real path of what is there, without `\\?\` on Windows.
fn real(p: &Path) -> std::io::Result<PathBuf> {
    let r = p.canonicalize()?;
    #[cfg(windows)]
    if let Some(rest) = r.to_str().and_then(|s| s.strip_prefix(r"\\?\"))
        && rest.as_bytes().get(1) == Some(&b':')
    {
        return Ok(PathBuf::from(rest));
    }
    Ok(r)
}

/// One file to delete.
#[derive(Clone, Debug)]
struct Item {
    /// As the row has it.
    path: String,
    real: PathBuf,
    meta: FileMeta,
    /// Why it cannot go to the Trash.
    no_trash: Option<String>,
}

/// A name in the path ends with a dot or a space, which Windows leaves out: another file.
fn unclear(path: &str) -> bool {
    path.split(['/', '\\'])
        .any(|n| n != "." && n != ".." && n.ends_with(['.', ' ']))
}

/// What was shown to the person, by ticket.
#[derive(Default)]
pub struct Tickets(VecDeque<(String, Instant, Vec<Item>)>);

/// Looks at one file. A path in a row starts from the home folder, where commands run.
fn look(
    path: &str,
    told: Told,
    cwd: &Path,
    protected: &Protected,
    places: &mut Places,
) -> Result<Item, String> {
    let gone = |e: std::io::Error| match e.kind() {
        std::io::ErrorKind::NotFound => "it is not there any more".to_string(),
        _ => gvnix_sys::error_text(&e),
    };
    if cfg!(windows) && unclear(path) {
        return Err("Windows reads a name with a dot or a space at its end as another one".into());
    }
    let full = cwd.join(path);
    let (Some(parent), Some(file)) = (full.parent(), full.file_name()) else {
        return Err("not a file".into());
    };
    let parent = real(parent).map_err(gone)?;
    if cfg!(windows) && parent.to_string_lossy().starts_with(r"\\") {
        // lint: allow(lossy) only the start
        return Err("in a network folder: files there are not deleted from this page".into());
    }
    let real = parent.join(file);
    let meta = gvnix_sys::sys().metadata(&real, false).map_err(gone)?;
    match meta.kind {
        FileKind::File => {}
        FileKind::Dir => return Err("a folder: only files are deleted here".into()),
        _ => return Err("not an ordinary file".into()),
    }
    if let Some(why) = protected.refuses(&real).or_else(|| places.refuses(&parent)) {
        return Err(why);
    }
    if told.size.is_some_and(|s| s != meta.size)
        || told.mtime.is_some_and(|t| Some(t) != meta.mtime)
    {
        return Err("it has changed since it was listed: run the command again".into());
    }
    Ok(Item {
        path: path.to_string(),
        real,
        meta,
        no_trash: None,
    })
}

/// What the list said about each of the files that the page names, or why there is no answer.
pub fn asked(seen: &Seen, run: &str, paths: Vec<String>) -> Result<Vec<(String, Told)>, String> {
    if paths.is_empty() || paths.len() > MOST {
        return Err(format!("select 1 to {MOST} files"));
    }
    if !seen.knows(run) {
        return Err("this result is too old: run the command again".into());
    }
    let mut v = Vec::new();
    for p in paths {
        match seen.told(run, &p) {
            Some(t) => v.push((p, t)),
            None => return Err(format!("{p}: not a file of this result")),
        }
    }
    Ok(v)
}

/// The answer for the confirmation window. Looks at the files, which can take long on a network:
/// no lock is held meanwhile.
pub fn check(
    asked: Vec<(String, Told)>,
    cwd: &Path,
    protected: &Protected,
    tickets: &std::sync::Mutex<Tickets>,
) -> serde_json::Value {
    let mut places = Places::of(protected);
    let mut items: Vec<Item> = Vec::new();
    let mut rows = Vec::new();
    let mut used: HashMap<String, u64> = HashMap::new();
    for (p, told) in &asked {
        let mut item = match look(p, *told, cwd, protected, &mut places) {
            Ok(i) => i,
            Err(why) => {
                rows.push(serde_json::json!({"path": p, "refused": why}));
                continue;
            }
        };
        if items.iter().any(|i| i.real == item.real) {
            continue;
        }
        item.no_trash = match gvnix_sys::trash_room(&item.real) {
            Err(why) => Some(why),
            Ok(None) => None,
            Ok(Some(room)) => {
                // together they must fit: the bin destroys its oldest files for new ones
                let sum = used.entry(room.disk.clone()).or_default();
                if *sum + item.meta.size > room.bytes {
                    Some(format!(
                        "no room for it in the {TRASH_NAME} of {}",
                        room.disk.trim_end_matches('\\')
                    ))
                } else {
                    *sum += item.meta.size;
                    None
                }
            }
        };
        rows.push(serde_json::json!({
            "path": p,
            "real": item.real.to_string_lossy(), // lint: allow(lossy) only shown
            "size": item.meta.size,
            "warnings": warnings(&item.real, &item.meta),
            "no_trash": item.no_trash,
        }));
        items.push(item);
    }
    let ticket = crate::crypto::token();
    let mut tickets = tickets.lock().unwrap();
    tickets.0.retain(|(_, at, _)| at.elapsed() < TICKET_LIFE);
    tickets.0.push_back((ticket.clone(), Instant::now(), items));
    while tickets.0.len() > TICKETS {
        tickets.0.pop_front();
    }
    serde_json::json!({"ticket": ticket, "trash": TRASH_NAME, "files": rows})
}

/// One file's end, for the page and the log.
pub struct Done {
    pub path: String,
    pub real: PathBuf,
    pub size: u64,
    pub error: Option<String>,
}

/// The files of a ticket. It is used up, whatever happens next.
pub fn redeem(tickets: &mut Tickets, ticket: &str) -> Option<Vec<ToDelete>> {
    let i = tickets.0.iter().position(|(t, at, _)| {
        at.elapsed() < TICKET_LIFE && crate::crypto::same(t.as_bytes(), ticket.as_bytes())
    })?;
    let (_, _, items) = tickets.0.remove(i)?;
    Some(items.into_iter().map(ToDelete).collect())
}

pub struct ToDelete(Item);

impl ToDelete {
    /// Removes the file, when `allow` (the policies) has nothing against it.
    pub fn delete(self, for_good: bool, allow: &dyn Fn(&Path) -> Result<(), String>) -> Done {
        let i = self.0;
        let r = match (&i.no_trash, for_good) {
            (Some(why), false) => Err(why.clone()),
            _ => allow(&i.real).and_then(|()| {
                if for_good {
                    gvnix_sys::delete_file(&i.real, &i.meta)
                } else {
                    gvnix_sys::trash(&i.real, &i.meta)
                }
                .map_err(|e| said(&e))
            }),
        };
        Done {
            path: i.path,
            real: i.real,
            size: i.meta.size,
            error: r.err(),
        }
    }
}

fn said(e: &std::io::Error) -> String {
    // ERROR_SHARING_VIOLATION, ERROR_LOCK_VIOLATION
    if cfg!(windows) && matches!(e.raw_os_error(), Some(32 | 33)) {
        return "a program is using it: close that first".into();
    }
    gvnix_sys::error_text(e)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(s: &str) -> Vec<String> {
        s.split(' ').map(String::from).collect()
    }

    #[test]
    fn only_rows_that_are_files_count() {
        let l = |c: &str| Lists::of(&words(c));
        let f = |c: &str, row: serde_json::Value| l(c).unwrap().file(&row).map(|(_, t)| t);
        let j = |s: &str| serde_json::from_str::<serde_json::Value>(s).unwrap();
        let all = "find . -type f";
        let told = Told {
            size: Some(3),
            mtime: Some(-5),
        };
        assert_eq!(f(all, j(r#"{"path":"a","size":3,"mtime":-5}"#)), Some(told));
        assert_eq!(f(all, j(r#"{"path":"a","change":"removed"}"#)), None);
        assert_eq!(f(all, j(r#"{"name":"a"}"#)), None);
        assert_eq!(f("find .", j(r#"{"path":"a"}"#)), None);
        assert_eq!(f("find .", j(r#"{"path":"a","kind":"dir"}"#)), None);
        assert_eq!(
            f("find .", j(r#"{"path":"a","kind":"file"}"#)),
            Some(Told::default())
        );
        // blocks, not the length
        assert_eq!(
            f("du -a", j(r#"{"path":"a","kind":"file","size":4096}"#)),
            Some(Told::default())
        );
        assert_eq!(f("du -a", j(r#"{"path":"a","size":4096}"#)), None);
        assert!(l("locate x").is_some() && l("ps -e").is_none() && l("snapshot rows x").is_none());
    }

    #[test]
    fn the_last_runs_are_kept() {
        let mut s = Seen::default();
        let l = Lists::of(&words("find . -type f")).unwrap();
        for i in 0..RUNS + 3 {
            for p in ["a", "b"] {
                s.event(
                    &format!("r{i}"),
                    l,
                    &format!(r#"{{"type":"rows","rows":[{{"path":"{p}"}}]}}"#),
                );
            }
        }
        assert!(!s.knows("r2") && s.knows("r3"));
        assert!(
            s.told("r5", "a").is_some()
                && s.told("r5", "b").is_some()
                && s.told("r5", "c").is_none()
        );
        s.event("r5", l, r#"{"type":"end"}"#);
        assert_eq!(s.0.len(), RUNS);
    }

    #[test]
    fn protected_folders() {
        let d = tempfile::tempdir().unwrap();
        let home = d.path().canonicalize().unwrap();
        #[cfg(windows)]
        let home = real(&home).unwrap();
        let p = Protected::new(
            Some(&home),
            Some(&home.join(".gvnix")),
            &["~/Taxes".into()],
            &[],
        )
        .unwrap();
        let no = |f: &Path| p.refuses(f);
        assert!(
            no(&home.join("Taxes/2026/a.pdf"))
                .unwrap()
                .contains("config.yml")
        );
        assert_eq!(no(&home.join("Taxes2/a.pdf")), None);
        for f in [
            ".ssh/id",
            ".gvnix/config.yml",
            "x/.Trash-1000/files/a",
            "p/Photos.photoslibrary/db",
        ] {
            assert!(no(&home.join(f)).is_some(), "{f}");
        }
        assert_eq!(no(&home.join("Downloads/a.iso")), None);
        #[cfg(windows)]
        let system = [
            r"C:\Windows\System32\a.dll",
            r"c:\WINDOWS\x",
            r"C:\Program Files\x\a.exe",
            r"C:\pagefile.sys",
            r"D:\$RECYCLE.BIN\S-1\a",
        ];
        #[cfg(not(windows))]
        let system = [
            "/bin/ls",
            "/sbin/x",
            "/usr/bin/x",
            "/usr/sbin/x",
            "/usr/local/bin/x",
            "/etc/hosts",
        ];
        #[cfg(target_os = "macos")]
        for f in [
            "/System/x",
            "/library/x",
            "/Applications/A.app/x",
            "/private/etc/hosts",
            "/private/var/db/x",
        ] {
            assert!(no(Path::new(f)).is_some(), "{f}");
        }
        for f in system {
            assert!(no(Path::new(f)).is_some(), "{f}");
        }
        assert!(
            Protected::new(None, None, &["Taxes".into()], &[])
                .unwrap_err()
                .contains("full path")
        );
    }

    /// The folder itself counts, not only its name.
    #[cfg(unix)]
    #[test]
    fn a_protected_folder_is_known_by_any_path() {
        let d = tempfile::tempdir().unwrap();
        let home = d.path().canonicalize().unwrap();
        let p = Protected::new(Some(&home), None, &["~/later".into()], &[]).unwrap();
        // it comes after the start, and by a name that the list does not have
        std::fs::create_dir_all(home.join("later/sub")).unwrap();
        let mut pl = Places::of(&p);
        assert!(
            pl.refuses(&home.join("later/sub"))
                .unwrap()
                .contains("config.yml")
        );
        assert_eq!(pl.refuses(&home), None);
        let moved = home.join("other");
        std::fs::rename(home.join("later"), &moved).unwrap();
        assert_eq!(
            p.refuses(&moved.join("sub/a")),
            None,
            "the name alone does not say it"
        );
        assert!(pl.ids.len() > 3);
        pl.known.clear();
        assert!(pl.refuses(&moved.join("sub")).is_some());
    }

    #[test]
    fn names_that_windows_reads_as_others() {
        for bad in ["C:\\x\\a.", "C:\\x\\a ", "C:\\x.\\a", "C:/x /a"] {
            assert!(unclear(bad), "{bad}");
        }
        for ok in ["C:\\x\\a.txt", ".\\x\\.y", "..\\a b"] {
            assert!(!unclear(ok), "{ok}");
        }
    }

    #[test]
    fn what_is_said_before() {
        let m = FileMeta {
            nlink: Some(2),
            ..Default::default()
        };
        let one = FileMeta {
            nlink: Some(1),
            ..Default::default()
        };
        let w = |p: &str, m| warnings(Path::new(p), m).join("; ");
        assert!(w("/h/p/.git/objects/x.pack", &one).contains("repository"));
        assert!(w("/h/p/.venv/lib/x.so", &one).contains("installed package"));
        assert!(w("/h/OneDrive - Me/a", &one).contains("cloud"));
        assert!(w("/h/a", &m).contains("another name"));
        assert_eq!(w("/h/node_modules.zip", &one), "");
    }
}
