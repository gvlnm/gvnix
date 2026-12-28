//! "Open a terminal" (owner 2026-12-28): a window of a terminal program that this computer has,
//! with `gvnix sh` or the user's own shell. The page names one of the programs below, a shell
//! and a folder, never a command. The window is the user's: it stays when the server ends.

use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Its key in the tree, among the snippets.
pub const KEY: &str = "page:terminal";
const TITLE: &str = "Open a terminal";
const HELP: &str = "A window with gvnix's commands or your usual shell, in a folder you choose.";

/// How a terminal takes its folder and what runs in it.
#[derive(Clone, Copy)]
enum Way {
    /// Arguments; `{dir}` is the folder. The command comes at the end, after those of the second
    /// list, which is left out for the user's own shell.
    Args(&'static [&'static str], &'static [&'static str]),
    /// macOS: the app runs a script, or opens a folder with the user's shell.
    #[cfg(target_os = "macos")]
    Script,
    /// A new console: Windows shows it in the terminal the user has chosen there.
    #[cfg(windows)]
    Console,
    /// The console window of older Windows, whatever the user has chosen.
    #[cfg(windows)]
    OldConsole,
}

/// Its name on the page, the program (on macOS the app), how it is started. The first one that
/// is there is offered first.
type Known = (&'static str, &'static str, Way);

#[cfg(target_os = "macos")]
const KNOWN: &[Known] = &[
    ("Terminal", "Terminal", Way::Script),
    ("iTerm", "iTerm", Way::Script),
    // of XQuartz
    ("xterm", "/opt/X11/bin/xterm", Way::Args(&[], &["-e"])),
    (
        "Ghostty",
        "Ghostty",
        Way::Args(&["--working-directory={dir}"], &["-e"]),
    ),
    ("kitty", "kitty", Way::Args(&["--directory", "{dir}"], &[])),
    (
        "Alacritty",
        "Alacritty",
        Way::Args(&["--working-directory", "{dir}"], &["-e"]),
    ),
    (
        "WezTerm",
        "WezTerm",
        Way::Args(&["start", "--cwd", "{dir}"], &["--"]),
    ),
];

#[cfg(windows)]
const KNOWN: &[Known] = &[
    ("The one chosen in Windows", "", Way::Console),
    (
        "Windows Terminal",
        "wt.exe",
        Way::Args(&["-w", "new", "new-tab", "-d", "{dir}"], &[]),
    ),
    ("Old console window", "conhost.exe", Way::OldConsole),
    (
        "Alacritty",
        "alacritty.exe",
        Way::Args(&["--working-directory", "{dir}"], &["-e"]),
    ),
    (
        "WezTerm",
        "wezterm-gui.exe",
        Way::Args(&["start", "--cwd", "{dir}"], &["--"]),
    ),
];

#[cfg(not(any(target_os = "macos", windows)))]
const KNOWN: &[Known] = &[
    (
        "The system's choice",
        "x-terminal-emulator",
        Way::Args(&[], &["-e"]),
    ),
    (
        "GNOME Terminal",
        "gnome-terminal",
        Way::Args(&["--working-directory={dir}"], &["--"]),
    ),
    (
        "Ptyxis",
        "ptyxis",
        Way::Args(&["--new-window", "-d", "{dir}"], &["--"]),
    ),
    (
        "Konsole",
        "konsole",
        Way::Args(&["--workdir", "{dir}"], &["-e"]),
    ),
    (
        "Xfce Terminal",
        "xfce4-terminal",
        Way::Args(&["--working-directory={dir}"], &["-x"]),
    ),
    (
        "MATE Terminal",
        "mate-terminal",
        Way::Args(&["--working-directory={dir}"], &["-x"]),
    ),
    ("Terminator", "terminator", Way::Args(&[], &["-x"])),
    (
        "Ghostty",
        "ghostty",
        Way::Args(&["--working-directory={dir}"], &["-e"]),
    ),
    ("kitty", "kitty", Way::Args(&["--directory", "{dir}"], &[])),
    (
        "Alacritty",
        "alacritty",
        Way::Args(&["--working-directory", "{dir}"], &["-e"]),
    ),
    (
        "WezTerm",
        "wezterm",
        Way::Args(&["start", "--cwd", "{dir}"], &["--"]),
    ),
    (
        "foot",
        "foot",
        Way::Args(&["--working-directory={dir}"], &[]),
    ),
    ("xterm", "xterm", Way::Args(&[], &["-e"])),
];

/// A shell: its id, its name, and on Windows its program.
type Shell = (&'static str, &'static str, &'static str);
const GVNIX: &str = "gvnix";

#[cfg(windows)]
const SHELLS: &[Shell] = &[
    (GVNIX, "gvnix sh", ""),
    ("powershell", "Windows PowerShell", "powershell.exe"),
    ("pwsh", "PowerShell 7", "pwsh.exe"),
    ("cmd", "Command Prompt", "cmd.exe"),
];
#[cfg(not(windows))]
const SHELLS: &[Shell] = &[(GVNIX, "gvnix sh", ""), ("own", "My usual shell", "")];

fn on_path(program: &str) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?)
        .filter(|d| d.is_absolute())
        .map(|d| d.join(program))
        // an app of the Microsoft Store is a link that only starting follows
        .find(|p| p.is_file() || cfg!(windows) && p.symlink_metadata().is_ok())
}

#[cfg(target_os = "macos")]
fn program(name: &str) -> Option<PathBuf> {
    if name.starts_with('/') {
        return Some(PathBuf::from(name)).filter(|p| p.is_file());
    }
    let own = std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Applications"));
    let system = ["/Applications", "/System/Applications/Utilities"].map(PathBuf::from);
    system
        .into_iter()
        .chain(own)
        .map(|d| d.join(format!("{name}.app")))
        .find(|p| p.is_dir())
}

#[cfg(windows)]
fn program(name: &str) -> Option<PathBuf> {
    match name {
        "" => Some(PathBuf::new()),
        n => on_path(n),
    }
}

/// Without a desktop there is no window.
#[cfg(not(any(target_os = "macos", windows)))]
fn program(name: &str) -> Option<PathBuf> {
    let set = |v| std::env::var_os(v).is_some_and(|s| !s.is_empty());
    (set("DISPLAY") || set("WAYLAND_DISPLAY")).then(|| on_path(name))?
}

/// `GET /api/terminals`: what there is to choose from, and the last choice.
pub fn listing(last: Option<&Value>) -> Value {
    let found = KNOWN.iter().filter(|k| program(k.1).is_some());
    let terminals: Vec<_> = found.map(|k| k.0).collect();
    let there = |s: &&Shell| s.2.is_empty() || on_path(s.2).is_some();
    let shells: Vec<_> = SHELLS
        .iter()
        .filter(there)
        .map(|s| json!({"id": s.0, "name": s.1}))
        .collect();
    json!({"terminals": terminals, "shells": shells, "last": last})
}

pub fn any() -> bool {
    KNOWN.iter().any(|k| program(k.1).is_some())
}

/// Puts the item into the tree of the page: under System, and first under "Frequently used"
/// unless the user finds it unimportant.
pub fn add_to(tree: &mut Value, runs: u64, priority: i64) {
    let item = json!({"key": KEY, "title": TITLE, "applet": "sh", "group": "system",
        "category": "system", "help": HELP, "own": false, "runs": runs, "priority": priority});
    let Some(groups) = tree["groups"].as_array_mut() else {
        return;
    };
    for g in groups {
        let first = g["id"] == "frequent";
        if !first && g["id"] != "system" || first && priority < 0 {
            continue;
        }
        let categories = g["categories"].as_array_mut().into_iter().flatten();
        for c in categories.filter(|c| c["id"] == "system") {
            if let Some(items) = c["items"].as_array_mut() {
                let at = items
                    .iter()
                    .position(|i| i["priority"].as_i64() <= Some(priority));
                items.insert(at.unwrap_or(items.len()), item.clone());
            }
        }
    }
}

/// Opens a window. `Err`: the status and what is wrong.
pub fn open(
    asked: &Value,
    gvnix: &Path,
    home: Option<&Path>,
    #[cfg_attr(not(target_os = "macos"), allow(unused_variables))] serve_dir: Option<&Path>,
    may_start: &dyn Fn(&Path) -> Result<(), String>,
) -> Result<(), (u16, String)> {
    let bad = |m: String| (400, m);
    let name = asked["terminal"].as_str().unwrap_or_default();
    let known = KNOWN.iter().find(|k| k.0 == name);
    let (way, prog) = known
        .and_then(|k| Some((k.2, program(k.1)?)))
        .ok_or_else(|| bad("this terminal is not on this computer".into()))?;
    let id = asked["shell"].as_str().unwrap_or_default();
    let shell = SHELLS
        .iter()
        .find(|s| s.0 == id)
        .ok_or_else(|| bad("no such shell".into()))?;
    let dir = folder(asked["dir"].as_str().unwrap_or_default(), home).map_err(bad)?;
    let command: Option<Vec<PathBuf>> = if shell.0 == GVNIX {
        Some(vec![gvnix.into(), "sh".into()])
    } else if shell.2.is_empty() {
        None
    } else {
        let p = on_path(shell.2).ok_or_else(|| bad(format!("{} is not here", shell.1)))?;
        Some(vec![p])
    };
    let first = command.as_ref().map(|c| &c[0]);
    for p in [Some(&prog), first].into_iter().flatten() {
        if !p.as_os_str().is_empty() {
            may_start(p).map_err(|e| (403, e))?;
        }
    }
    let mut c = match way {
        Way::Args(always, before) => {
            let mut c = start(&prog);
            for a in always {
                match a.strip_suffix("{dir}") {
                    Some(a) => {
                        let mut v = std::ffi::OsString::from(a);
                        v.push(for_terminal(&prog, &dir));
                        c.arg(v)
                    }
                    None => c.arg(a),
                };
            }
            if let Some(command) = &command {
                c.args(before).args(command);
            }
            c
        }
        #[cfg(target_os = "macos")]
        Way::Script => {
            let mut c = Command::new("/usr/bin/open");
            c.arg("-a").arg(&prog);
            match &command {
                Some(_) => c.arg(script(gvnix, &dir, serve_dir).map_err(|e| (500, e))?),
                None => c.arg(&dir),
            };
            c
        }
        #[cfg(windows)]
        Way::Console => console("", command.as_deref().unwrap_or_default()),
        // started directly it hands our empty input on to the shell, which then ends at once
        #[cfg(windows)]
        Way::OldConsole => console("conhost.exe ", command.as_deref().unwrap_or_default()),
    };
    // `gvnix` works in the window by its name
    let mut path: Vec<PathBuf> = gvnix.parent().map(Into::into).into_iter().collect();
    path.extend(std::env::split_paths(
        &std::env::var_os("PATH").unwrap_or_default(),
    ));
    if let Ok(p) = std::env::join_paths(path) {
        c.env("PATH", p);
    }
    c.current_dir(&dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // `open` ends at once, and says why it cannot
    #[cfg(target_os = "macos")]
    if c.get_program() == "/usr/bin/open" {
        c.stderr(Stdio::piped());
    }
    // ^C for the server is not for the window
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut c, 0);
    let failed = |m: String| (500, format!("{name} does not start: {m}"));
    let mut child = c.spawn().map_err(|e| failed(e.to_string()))?;
    // one that ends at once with an error has shown no window
    for _ in 0..20 {
        match child.try_wait() {
            Ok(Some(s)) if s.success() => return Ok(()),
            Ok(Some(s)) => {
                let mut why = String::new();
                if let Some(mut e) = child.stderr.take() {
                    let _ = std::io::Read::read_to_string(&mut e, &mut why);
                }
                let why = why.lines().next().map(|l| l.chars().take(300).collect());
                return Err(failed(why.unwrap_or_else(|| s.to_string())));
            }
            _ => std::thread::sleep(std::time::Duration::from_millis(25)),
        }
    }
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// An existing folder: a full path, or from `~`.
fn folder(typed: &str, home: Option<&Path>) -> Result<PathBuf, String> {
    let t = typed.trim();
    let rest = match t {
        "" | "~" => Some(""),
        _ => t
            .strip_prefix("~/")
            .or_else(|| t.strip_prefix("~\\").filter(|_| cfg!(windows))),
    };
    let dir = match rest {
        Some("") => home.ok_or("there is no home folder")?.to_path_buf(),
        Some(r) => home.ok_or("there is no home folder")?.join(r),
        None => PathBuf::from(t),
    };
    if !dir.is_absolute() {
        return Err(format!("{t}: a full path, or one that begins with ~/"));
    }
    match std::fs::metadata(&dir) {
        Ok(m) if m.is_dir() => Ok(dir),
        Ok(_) => Err(format!("{}: not a folder", dir.display())),
        Err(e) => Err(format!("{}: {e}", dir.display())),
    }
}

#[cfg(not(target_os = "macos"))]
fn start(program: &Path) -> Command {
    Command::new(program)
}

/// A new window also when the app runs already.
#[cfg(target_os = "macos")]
fn start(app: &Path) -> Command {
    if app.extension().is_none_or(|e| e != "app") {
        let mut c = Command::new(app);
        if std::env::var_os("DISPLAY").is_none() {
            c.env("DISPLAY", ":0");
        }
        return c;
    }
    let mut c = Command::new("/usr/bin/open");
    c.arg("-na").arg(app).arg("--args");
    c
}

/// Windows Terminal reads `;` as the end of one of its commands.
fn for_terminal(program: &Path, dir: &Path) -> std::ffi::OsString {
    match dir.to_str() {
        Some(d) if cfg!(windows) && program.ends_with("wt.exe") => d.replace(';', "\\;").into(),
        _ => dir.into(),
    }
}

/// `start` gives the program a console of its own and nothing of ours: a child would write into
/// the pipe between this server and its icon. The program's path stays out of the command line,
/// where `&` and `%` have a meaning.
#[cfg(windows)]
fn console(within: &str, command: &[PathBuf]) -> Command {
    use std::os::windows::process::CommandExt as _;
    let mut c = Command::new("cmd.exe");
    let args = if command.len() > 1 { " sh" } else { "" };
    c.raw_arg(format!(
        "/d /v:off /s /c \"start \"\" {within}\"%GVNIX_TERMINAL_SHELL%\"{args}\""
    ))
    .env("GVNIX_TERMINAL_SHELL", &command[0])
    .creation_flags(0x0800_0000);
    c
}

/// What Terminal and iTerm run: they take files, not commands.
#[cfg(target_os = "macos")]
fn script(gvnix: &Path, dir: &Path, serve_dir: Option<&Path>) -> Result<PathBuf, String> {
    use std::io::Write as _;
    let at = serve_dir.ok_or("no folder of gvnix's own for the script")?;
    let quoted = |p: &Path| -> Result<String, String> {
        let s = p.to_str().ok_or("the path is not UTF-8")?;
        Ok(format!("'{}'", s.replace('\'', "'\\''")))
    };
    let bin = gvnix.parent().unwrap_or(Path::new("/"));
    let text = format!(
        "#!/bin/sh\n# from gvnix's page: `gvnix sh` in the chosen folder\ncd {}\nPATH={}:$PATH\n\
         export PATH\nclear\nexec {} sh\n",
        quoted(dir)?,
        quoted(bin)?,
        quoted(gvnix)?
    );
    let (new, file) = (at.join("terminal.new"), at.join("gvnix sh.command"));
    let write = || {
        let _ = std::fs::remove_file(&new);
        let mut f = crate::server::new_file(&new, 0o700)?;
        f.write_all(text.as_bytes())?;
        drop(f);
        std::fs::rename(&new, &file)
    };
    write().map_err(|e| format!("{}: {e}", file.display()))?;
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_are_full_paths_that_exist() {
        let d = tempfile::tempdir().unwrap();
        let h = Some(d.path());
        std::fs::create_dir(d.path().join("a;b")).unwrap();
        std::fs::write(d.path().join("f"), "").unwrap();
        assert_eq!(folder("", h).unwrap(), d.path());
        assert_eq!(folder(" ~ ", h).unwrap(), d.path());
        assert_eq!(folder("~/a;b", h).unwrap(), d.path().join("a;b"));
        assert!(folder("a", h).unwrap_err().contains("full path"));
        assert!(folder("~/f", h).unwrap_err().contains("not a folder"));
        assert!(folder("~/no", h).is_err());
        assert!(folder("~", None).is_err());
    }

    #[test]
    fn it_has_its_place_in_the_tree() {
        let item = |k: &str, p: i64| json!({"key": k, "priority": p});
        let tree = || {
            json!({"groups": [
                {"id": "frequent", "categories": [{"id": "system", "items": [item("a", 0)]}]},
                {"id": "system", "categories": [{"id": "disk", "items": [item("d", 0)]},
                    {"id": "system", "items": [item("h", 1), item("a", 0), item("l", -1)]}]},
                {"id": "user", "categories": [{"id": "system", "items": [item("u", 0)]}]}]})
        };
        let keys = |t: &Value| -> Vec<String> {
            let all = t["groups"].as_array().unwrap().iter();
            all.flat_map(|g| g["categories"].as_array().unwrap())
                .map(|c| {
                    let i = c["items"].as_array().unwrap().iter();
                    i.map(|i| &i["key"].as_str().unwrap()[..1]).collect()
                })
                .collect()
        };
        let mut t = tree();
        add_to(&mut t, 2, 0);
        assert_eq!(keys(&t), ["pa", "d", "hpal", "u"]);
        let mut t = tree();
        add_to(&mut t, 2, -1);
        assert_eq!(keys(&t), ["a", "d", "hapl", "u"]);
    }
}
