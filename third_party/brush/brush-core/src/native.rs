//! gvnix patches 3 and 4 (PATCHES.md): commands the host binary implements itself.
//!
//! Patch 3: the host names its binary and its commands once, at start. A command name that
//! is not a function or a builtin, and that the host implements, runs the host's binary
//! (`argv[0]` the command's name) instead of a program found on `PATH`.
//!
//! Patch 4: a pipeline of two or more such commands, each a plain command (no assignments;
//! redirections only `<` on the first stage and `>`/`>>` on the last), runs as **one worker
//! process**: brush expands every stage as
//! usual, each stage records its launch request in a [`Batch`] instead of starting, and the
//! batch starts `HOST --gvnix-worker JSON` with the first stage's standard input and error,
//! the last stage's standard output, and a status pipe on fd 3 that the worker answers with
//! one status per stage (`PIPESTATUS`). If a stage did not get as far (it turned out not to
//! be the host's command), the recorded stages start as processes of their own.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use crate::extensions::{self, ProcessLauncher as _, TaskSpawner as _};
use crate::openfiles::OpenFile;
use crate::processes::{LaunchRequest, ProcessWaitResult};
use crate::{ExecutionExitCode, ExecutionResult, Shell};

/// How `type` and `command -V` describe a host command (`wc is a gvnix applet`).
pub const HOST_KIND: &str = "a gvnix applet";

static EXE: OnceLock<PathBuf> = OnceLock::new();
static PATH_CHECK: OnceLock<PathCheck> = OnceLock::new();

/// How the shell is about to use a path (brush patch 5): opened for reading (`<`, `.`,
/// `source`, a script), for writing (`>`, `>>`, `>|`; `<>` is both), or listed to expand a
/// glob.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PathUse {
    Read,
    Write,
    List,
}

/// The host's check before the shell opens or lists a path (absolute): an error text
/// refuses it.
pub type PathCheck = Box<dyn Fn(&Path, PathUse) -> Result<(), String> + Send + Sync>;

/// Installs the host's path check (brush patch 5). Only the first call has an effect.
pub fn set_path_check(check: PathCheck) {
    let _ = PATH_CHECK.set(check);
}

/// The host's answer for `p` (absolute) and `u`: `PermissionDenied` with its text.
pub(crate) fn check_path(p: &Path, u: PathUse) -> std::io::Result<()> {
    match PATH_CHECK.get() {
        None => Ok(()),
        Some(check) => {
            check(p, u).map_err(|m| std::io::Error::new(std::io::ErrorKind::PermissionDenied, m))
        }
    }
}
static IS_HOST_COMMAND: OnceLock<fn(&str) -> bool> = OnceLock::new();

/// The host's completion of a line (brush patch 9): what may replace the text from `start` to
/// the cursor.
#[derive(Debug, Default)]
pub struct Completed {
    /// A byte offset in the text given.
    pub start: usize,
    /// The replacements, as they are written on the line.
    pub words: Vec<String>,
    /// No space follows a word.
    pub open: bool,
}

/// The line up to the cursor; `None` leaves it to the shell.
pub type Completer = fn(&str) -> Option<Completed>;

static COMPLETER: OnceLock<Completer> = OnceLock::new();

/// Installs the host's completion. Only the first call has an effect.
pub fn set_completer(f: Completer) {
    let _ = COMPLETER.set(f);
}

pub(crate) fn completed(text: &str) -> Option<Completed> {
    COMPLETER.get().and_then(|f| f(text))
}

/// Installs the host: its binary and which command names it implements. Only the first
/// call has an effect.
pub fn set_host(exe: PathBuf, implements: fn(&str) -> bool) {
    let _ = EXE.set(exe);
    let _ = IS_HOST_COMMAND.set(implements);
}

/// `argv[0]` as the argument that names the command to the host's binary, where a process
/// cannot be given another `argv[0]` than its program's path (Windows).
pub(crate) fn name_as_argument(program: &Path, argv0: &str) -> Option<String> {
    let host = !cfg!(unix)
        && EXE.get().is_some_and(|e| e == program)
        && Path::new(argv0).file_stem() != program.file_stem();
    host.then(|| argv0.to_string())
}

/// The program implementing `name`, if the host has one.
pub fn resolve(name: &str) -> Option<PathBuf> {
    let implements = IS_HOST_COMMAND.get()?;
    if implements(name) {
        EXE.get().cloned()
    } else {
        None
    }
}

/// Whether `program` is the host's binary.
pub fn is_host_program(program: &Path) -> bool {
    EXE.get().is_some_and(|e| e == program)
}

/// Whether a pipeline stage can run in the worker: a plain command naming one of the host's
/// commands (literally), not shadowed by a function or an enabled builtin, with nothing but
/// words after it, except the redirections the worker takes over as they are: `<` (fd 0)
/// on the first stage, `>`/`>>`/`>|` (fd 1) on the last (`first`, `last`).
pub(crate) fn stage_qualifies(
    cmd: &brush_parser::ast::Command,
    shell: &Shell<impl extensions::ShellExtensions>,
    first: bool,
    last: bool,
) -> bool {
    use brush_parser::ast::{
        Command, CommandPrefixOrSuffixItem, IoFileRedirectKind, IoFileRedirectTarget, IoRedirect,
    };
    let Command::Simple(sc) = cmd else {
        return false;
    };
    let item_ok = |i: &CommandPrefixOrSuffixItem| match i {
        CommandPrefixOrSuffixItem::Word(_) => true,
        CommandPrefixOrSuffixItem::IoRedirect(IoRedirect::File(
            fd,
            kind,
            IoFileRedirectTarget::Filename(_),
        )) => match kind {
            IoFileRedirectKind::Read => first && fd.is_none_or(|f| f == 0),
            IoFileRedirectKind::Write
            | IoFileRedirectKind::Append
            | IoFileRedirectKind::Clobber => last && fd.is_none_or(|f| f == 1),
            _ => false,
        },
        _ => false,
    };
    if let Some(p) = &sc.prefix {
        if !p
            .0
            .iter()
            .all(|i| !matches!(i, CommandPrefixOrSuffixItem::Word(_)) && item_ok(i))
        {
            return false;
        }
    }
    if let Some(s) = &sc.suffix {
        if !s.0.iter().all(item_ok) {
            return false;
        }
    }
    let Some(w) = &sc.word_or_name else {
        return false;
    };
    let name = w.value.as_str();
    let literal = !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'.');
    literal
        && shell.funcs().get(name).is_none()
        && shell.builtins().get(name).is_none_or(|b| !b.is_enabled())
        && resolve(name).is_some()
}

/// One pure-native pipeline being recorded.
pub struct Batch {
    reqs: Mutex<Vec<Option<LaunchRequest>>>,
    /// The worker ended without writing its stages' statuses (a crash, or a signal).
    missing: std::sync::atomic::AtomicBool,
    /// The status pipe has been read to its end (`missing` is final).
    read: tokio::sync::watch::Sender<bool>,
    /// How many stages (`reqs` is emptied when the worker starts).
    stages: usize,
    done: tokio::sync::watch::Sender<Option<Arc<Vec<u8>>>>,
}

impl Batch {
    pub(crate) fn new(stages: usize) -> Arc<Self> {
        let (done, _) = tokio::sync::watch::channel(None);
        Arc::new(Self {
            reqs: Mutex::new((0..stages).map(|_| None).collect()),
            missing: std::sync::atomic::AtomicBool::new(false),
            read: tokio::sync::watch::channel(false).0,
            stages,
            done,
        })
    }

    /// Records stage `idx`'s launch; the returned future is that stage's status.
    pub(crate) fn put(
        &self,
        idx: usize,
        req: LaunchRequest,
    ) -> impl Future<Output = u8> + Send + 'static {
        if let Ok(mut r) = self.reqs.lock() {
            if let Some(slot) = r.get_mut(idx) {
                *slot = Some(req);
            }
        }
        let mut rx = self.done.subscribe();
        async move {
            loop {
                if let Some(st) = rx.borrow_and_update().clone() {
                    return st.get(idx).copied().unwrap_or(1);
                }
                if rx.changed().await.is_err() {
                    return 1;
                }
            }
        }
    }

    /// After every stage was set up: starts the worker and returns it (brush waits for it as
    /// the pipeline's last stage: its status is the last stage's, and `$!`, `wait`, `kill`,
    /// `^Z` act on it); the other stages' statuses arrive on the status pipe. If a stage was
    /// not recorded, each recorded stage starts on its own and `None` is returned.
    pub(crate) fn launch(
        self: Arc<Self>,
        shell: &Shell<impl extensions::ShellExtensions>,
    ) -> Option<crate::processes::ChildProcess> {
        let reqs: Vec<Option<LaunchRequest>> = match self.reqs.lock() {
            Ok(mut r) => std::mem::take(&mut *r),
            Err(_) => return None,
        };
        let n = reqs.len();
        let launcher = shell.process_launcher().clone();
        let done = self.done.clone();
        // gvnix patch 6: the worker's status pipe is fd 3, which only Unix can hand on; elsewhere
        // every stage is a process of its own.
        if cfg!(unix) && n > 1 && reqs.iter().all(Option::is_some) {
            let mut reqs: Vec<LaunchRequest> = reqs.into_iter().flatten().collect();
            let stages: Vec<Vec<String>> = reqs
                .iter()
                .map(|r| {
                    std::iter::once(r.argv0.clone())
                        .chain(r.args.iter().cloned())
                        .collect()
                })
                .collect();
            let mut last = reqs.pop()?;
            let mut worker = reqs.remove(0);
            match last.open_files.remove_fd(1) {
                Some(out) => {
                    worker.open_files.set_fd(1, out);
                }
                None => {
                    worker.open_files.remove_fd(1);
                }
            }
            drop(reqs); // the stages between: their pipe ends close here
            drop(last);
            let (reader, writer) = match std::io::pipe() {
                Ok(p) => p,
                Err(e) => {
                    eprintln!("gvnix sh: cannot make the worker's status pipe: {e}");
                    let _ = done.send(Some(Arc::new(vec![1; n])));
                    return None;
                }
            };
            worker
                .open_files
                .set_fd(3, OpenFile::PipeWriter(Arc::new(writer)));
            worker.program = EXE.get().cloned().unwrap_or_default();
            worker.argv0 = "gvnix".to_string();
            worker.args = vec!["--gvnix-worker".to_string(), to_json(&stages)];
            let child = match launcher.spawn(worker) {
                Ok(c) => c,
                Err(e) => {
                    eprintln!("gvnix sh: cannot start the pipeline's worker: {e}");
                    let _ = done.send(Some(Arc::new(vec![126; n])));
                    return None;
                }
            };
            // The write end is the worker's alone now: end of file when it ends, however.
            let me = Arc::clone(&self);
            let _ = std::thread::Builder::new()
                .name("gvnix sh status".into())
                .spawn(move || {
                    use std::io::Read as _;
                    let mut text = String::new();
                    let mut reader = reader;
                    let _ = reader.read_to_string(&mut text);
                    let got: Vec<u8> = text
                        .split_whitespace()
                        .filter_map(|w| w.parse().ok())
                        .collect();
                    if got.len() == n {
                        let _ = done.send(Some(Arc::new(got)));
                    } else {
                        // every stage ran in the worker and ended with it: their statuses
                        // are the worker's own, sent by `report_end` once the shell has it
                        me.missing.store(true, std::sync::atomic::Ordering::SeqCst);
                    }
                    me.read.send_replace(true);
                });
            return Some(child);
        }
        let mut children = Vec::new();
        for (i, r) in reqs.into_iter().enumerate() {
            if let Some(r) = r {
                match launcher.spawn(r) {
                    Ok(c) => children.push((i, c)),
                    Err(e) => eprintln!("gvnix sh: cannot start a pipeline stage: {e}"),
                }
            }
        }
        drop(shell.task_spawner().spawn(async move {
            let mut st = vec![126u8; n];
            for (i, mut c) in children {
                st[i] = loop {
                    match c.wait().await {
                        Ok(ProcessWaitResult::Completed(r)) => break u8::from(r.exit_code),
                        Ok(ProcessWaitResult::Stopped) => {}
                        Err(_) => break 1,
                    }
                };
            }
            let _ = done.send(Some(Arc::new(st)));
        }));
        None
    }
}

/// The stages as a JSON array of arrays of strings (the worker's argument).
fn to_json(stages: &[Vec<String>]) -> String {
    let mut o = String::from("[");
    for (i, s) in stages.iter().enumerate() {
        if i > 0 {
            o.push(',');
        }
        o.push('[');
        for (j, w) in s.iter().enumerate() {
            if j > 0 {
                o.push(',');
            }
            o.push('"');
            for ch in w.chars() {
                match ch {
                    '"' => o.push_str("\\\""),
                    '\\' => o.push_str("\\\\"),
                    c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
                    c => o.push(c),
                }
            }
            o.push('"');
        }
        o.push(']');
    }
    o.push(']');
    o
}

/// A placeholder stage result for brush's pipeline wait.
pub(crate) fn status_result(code: u8) -> ExecutionResult {
    ExecutionExitCode::from(code).into()
}

impl Batch {
    /// After the worker ended with `code`: if its stages' statuses are missing, it failed,
    /// and is reported, unless a signal a user sends to stop a command ended it (128 +
    /// SIGINT, SIGTERM, SIGHUP, SIGPIPE: `^C`, `kill %1`). A crash (SIGSEGV, SIGABRT, …) or
    /// SIGKILL (the out-of-memory killer) is reported.
    ///
    /// Missing statuses are the worker's own `code` for every stage (2026-12-06, the brush
    /// audit: they were 1): each stage ran in the worker and ended with it, so a crash by
    /// SIGABRT is `134 134` in `PIPESTATUS`, as bash reports a stage killed by a signal.
    pub(crate) async fn report_end(&self, code: u8) {
        let mut rx = self.read.subscribe();
        while !*rx.borrow_and_update() {
            if rx.changed().await.is_err() {
                break;
            }
        }
        if !self.missing.load(std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        let _ = self.done.send(Some(Arc::new(vec![code; self.stages])));
        let asked_to_stop = matches!(code.checked_sub(128), Some(1 | 2 | 13 | 15));
        if !asked_to_stop {
            eprintln!("gvnix sh: the pipeline's worker ended without its stages' statuses");
        }
    }
}
