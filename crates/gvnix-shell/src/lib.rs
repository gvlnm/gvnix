//! `gvnix sh` (M7, ADR 0007 revision 2): the brush shell, forked at a fixed SHA in
//! `third_party/brush`, built into the gvnix binary so that one binary carries the shell, the
//! applets and the policy that governs both.
//!
//! This first step (B3) is the shell itself: `gvnix sh -c CMD [NAME [ARG…]]`, `gvnix sh
//! SCRIPT [ARG…]`, `gvnix sh` reading commands (interactively on a terminal), with bash's
//! common options. The pipeline hook (worker processes) and the launch policy follow.

use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::Arc;

use brush_builtins::ShellBuilderExt as _;

type Ext = brush_core::extensions::ShellExtensionsImpl<
    brush_core::extensions::DefaultErrorFormatter,
    Launcher,
>;

/// The host's check before an external program starts: `(program as written, the files it
/// starts, command line)`, an error text to refuse (ADR 0007 rev 2: one policy for the shell
/// and the applets). The files (api-0.133) are the program brush found, made absolute, and
/// the same with its symbolic links resolved (`gvnix_sys::found_program_paths`).
pub type ExecCheck =
    Box<dyn Fn(&str, &[std::path::PathBuf], &str) -> Result<(), String> + Send + Sync>;

/// The host's check before the shell opens or lists a path itself (brush patch 5).
pub use brush_core::native::{PathCheck, PathUse};

static EXEC_CHECK: std::sync::OnceLock<ExecCheck> = std::sync::OnceLock::new();
/// Commands are typed at a prompt.
#[cfg(windows)]
static AT_PROMPT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static SELF_EXE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// brush's process launcher with the policy check in front. The gvnix binary itself (an
/// applet, brush patch 3) is not checked here: the child authorizes its own actions.
#[derive(Clone, Default)]
pub struct Launcher;

impl Launcher {
    fn check(req: &brush_core::processes::LaunchRequest) -> Result<(), std::io::Error> {
        if SELF_EXE.get().is_some_and(|e| *e == req.program) {
            return Ok(());
        }
        let Some(check) = EXEC_CHECK.get() else {
            return Ok(());
        };
        let mut command = req.argv0.clone();
        for a in &req.args {
            command.push(' ');
            command.push_str(a);
        }
        let files = gvnix_sys::found_program_paths(&req.program, &req.working_dir);
        check(&req.argv0, &files, &command)
            .map_err(|m| std::io::Error::new(std::io::ErrorKind::PermissionDenied, m))
    }
}

/// A program with windows of its own does not hear Ctrl-C. At the prompt it gets on without the
/// shell, as in cmd. A script waits for it, and Ctrl-C ends the script.
#[cfg(windows)]
fn without_console(
    mut child: brush_core::processes::ChildProcess,
) -> brush_core::processes::ChildProcess {
    use brush_core::processes::{ChildProcess, ProcessWaitResult};
    if !child
        .pid()
        .is_some_and(|p| gvnix_sys::has_no_console(p as u32))
    {
        return child;
    }
    if AT_PROMPT.load(std::sync::atomic::Ordering::Relaxed) {
        return ChildProcess::from_future(async { Ok(brush_core::ExecutionResult::success()) });
    }
    ChildProcess::from_future(async move {
        tokio::select! {
            r = child.wait() => match r {
                Ok(ProcessWaitResult::Completed(r)) => Ok(r),
                Ok(ProcessWaitResult::Stopped) => Ok(brush_core::ExecutionResult::success()),
                Err(e) => Err(std::io::Error::other(e.to_string())),
            },
            _ = tokio::signal::ctrl_c() => std::process::exit(130),
        }
    })
}

impl brush_core::extensions::ProcessLauncher for Launcher {
    fn spawn(
        &self,
        request: brush_core::processes::LaunchRequest,
    ) -> Result<brush_core::processes::ChildProcess, std::io::Error> {
        Self::check(&request)?;
        // B8: a TERM/HUP that ends the shell waits for this launch and then signals its child
        let _launching = gvnix_sys::launch_guard();
        let child = brush_core::extensions::DefaultProcessLauncher.spawn(request)?;
        #[cfg(windows)]
        let child = without_console(child);
        Ok(child)
    }

    fn exec(&self, request: brush_core::processes::LaunchRequest) -> std::io::Error {
        if let Err(e) = Self::check(&request) {
            return e;
        }
        brush_core::extensions::DefaultProcessLauncher.exec(request)
    }
}
type Shell = brush_core::Shell<Ext>;

pub use brush_core::native::Completed;

/// What `gvnix sh` was asked to run.
#[derive(Debug, Default, PartialEq)]
pub struct Args {
    /// `-c CMD`.
    pub command: Option<String>,
    /// A script and its arguments, or (`-c`) `$0` and the positional parameters.
    pub operands: Vec<String>,
    /// `-s`: read commands from standard input even with operands.
    pub stdin: bool,
    /// `-i`.
    pub interactive: bool,
    /// `-l`, `--login`.
    pub login: bool,
    /// `--norc`, `--noprofile`: nothing to skip yet (no rc files are read), accepted.
    pub posix: bool,
    /// `-e`, `-u`, `-x`, `-f`, `-n`, `-v`.
    pub errexit: bool,
    pub nounset: bool,
    pub xtrace: bool,
    pub noglob: bool,
    pub noexec: bool,
    pub verbose: bool,
    /// `-o NAME` / `+o NAME`.
    pub set_o: Vec<String>,
    pub unset_o: Vec<String>,
}

/// Parses bash's command line, as far as `gvnix sh` takes it: options until the first
/// operand or `--`; single-letter options may be grouped (`-ec`).
pub fn parse(argv: &[String]) -> Result<Args, String> {
    let mut a = Args::default();
    let mut i = 0;
    let mut want_command = false;
    while i < argv.len() {
        let w = &argv[i];
        match w.as_str() {
            "--" => {
                i += 1;
                break;
            }
            "--login" => a.login = true,
            "--norc" | "--noprofile" => {}
            "--posix" => a.posix = true,
            "-o" | "+o" => {
                let name = argv
                    .get(i + 1)
                    .ok_or(format!("{w}: option requires an argument"))?;
                if w == "-o" {
                    a.set_o.push(name.clone());
                } else {
                    a.unset_o.push(name.clone());
                }
                i += 1;
            }
            s if s.starts_with("--") => return Err(format!("{s}: invalid option")),
            s if (s.starts_with('-') || s.starts_with('+')) && s.len() > 1 => {
                let on = s.starts_with('-');
                for ch in s[1..].chars() {
                    match ch {
                        'c' if on => want_command = true,
                        's' if on => a.stdin = true,
                        'i' if on => a.interactive = true,
                        'l' if on => a.login = true,
                        'e' => a.errexit = on,
                        'u' => a.nounset = on,
                        'x' => a.xtrace = on,
                        'f' => a.noglob = on,
                        'n' => a.noexec = on,
                        'v' => a.verbose = on,
                        _ => return Err(format!("-{ch}: invalid option")),
                    }
                }
            }
            _ => break,
        }
        i += 1;
    }
    let mut rest: Vec<String> = argv[i..].to_vec();
    if want_command {
        if rest.is_empty() {
            return Err("-c: option requires an argument".into());
        }
        a.command = Some(rest.remove(0));
    }
    a.operands = rest;
    Ok(a)
}

/// `gvnix sh ARG…`: runs the shell and returns its exit status. `is_applet` says which
/// command names this binary implements: in the shell they run this binary as a child
/// process (`argv[0]` the applet's name; crash isolation, a real PID, one policy), after
/// functions and builtins and before `PATH` (brush patch 3).
/// `pipefail`: gvnix's default (`GVNIX_PIPEFAIL=1` or the config's `pipefail`), the shell's
/// `set -o pipefail` at start, as `gvnix run` and `__p__` lines have it.
pub fn main(
    argv: &[OsString],
    is_applet: fn(&str) -> bool,
    check: ExecCheck,
    path_check: PathCheck,
    pipefail: bool,
    complete: brush_core::native::Completer,
) -> u8 {
    let _ = EXEC_CHECK.set(check);
    brush_core::native::set_completer(complete);
    brush_core::native::set_path_check(path_check);
    if let Ok(exe) = std::env::current_exe() {
        let _ = SELF_EXE.set(exe.clone());
        brush_core::native::set_host(exe, is_applet);
    }
    let argv: Vec<String> = argv
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let args = match parse(&argv) {
        Ok(mut a) => {
            if pipefail && !a.unset_o.iter().any(|o| o == "pipefail") {
                a.set_o.push("pipefail".to_string());
            }
            a
        }
        Err(e) => {
            eprintln!("gvnix sh: {e}");
            eprintln!(
                "Usage: gvnix sh [-eiluvx] [-o OPT] [-c CMD [NAME [ARG…]] | SCRIPT [ARG…] | -s [ARG…]]"
            );
            return 2;
        }
    };
    // Two worker threads (the brush audit, 2026-12-06): the shell waits on children and
    // pipes, it computes nothing, and one thread per core (34 on the build host) made ~2.3 GB of
    // address space (a stack and a malloc arena each), so `ulimit -v` below that killed the
    // shell itself. Blocking work still gets tokio's on-demand threads.
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
    {
        Ok(r) => r,
        Err(e) => {
            eprintln!("gvnix sh: cannot start the shell's runtime: {e}");
            return 1;
        }
    };
    runtime.block_on(run(args))
}

/// The line editor's terminal: brush has one for Unix; the Windows console is ours.
#[cfg(not(windows))]
use brush_interactive::vt::StdTerminal as Terminal;

#[cfg(windows)]
#[derive(Default)]
struct Terminal(gvnix_sys::RawConsole);

#[cfg(windows)]
impl brush_interactive::vt::Terminal for Terminal {
    fn enable_raw_mode(&mut self) -> std::io::Result<()> {
        self.0.start()
    }

    fn disable_raw_mode(&mut self) -> std::io::Result<()> {
        self.0.stop()
    }

    fn columns(&self) -> Option<usize> {
        self.0.columns()
    }

    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.0.read(buf)
    }

    fn wait_for_input(&mut self, timeout: std::time::Duration) -> std::io::Result<bool> {
        self.0.wait(timeout)
    }
}

fn stdin_is_terminal() -> bool {
    use std::io::IsTerminal;
    std::io::stdin().is_terminal()
}

async fn build(a: &Args) -> Result<Shell, brush_core::Error> {
    let read_stdin = a.command.is_none() && (a.stdin || a.operands.is_empty());
    let interactive = a.interactive || (read_stdin && a.command.is_none() && stdin_is_terminal());
    let shell_name = match (&a.command, a.operands.first()) {
        (Some(_), Some(n)) => Some(n.clone()),
        (None, Some(s)) if !read_stdin => Some(s.clone()),
        _ => Some("gvnix sh".to_string()),
    };
    let shell_args: Option<Vec<String>> = if a.command.is_some() {
        Some(a.operands.iter().skip(1).cloned().collect())
    } else if read_stdin {
        Some(a.operands.clone())
    } else {
        None
    };
    let mut enabled = a.set_o.clone();
    for (on, name) in [
        (a.errexit, "errexit"),
        (a.nounset, "nounset"),
        (a.xtrace, "xtrace"),
        (a.noglob, "noglob"),
        (a.noexec, "noexec"),
        (a.verbose, "verbose"),
    ] {
        if on {
            enabled.push(name.to_string());
        }
    }
    let builder = brush_core::Shell::builder_with_extensions::<Ext>()
        .enable_options(enabled)
        .disable_options(a.unset_o.clone())
        .login(a.login)
        .interactive(interactive)
        .command_string_mode(a.command.is_some())
        .profile(brush_core::ProfileLoadBehavior::Skip)
        .rc(brush_core::RcLoadBehavior::Skip)
        .maybe_shell_args(shell_args)
        .posix(a.posix)
        .read_commands_from_stdin(read_stdin)
        .maybe_shell_name(shell_name)
        .shell_product_display_str(format!("gvnix sh {}", env!("CARGO_PKG_VERSION")))
        .shell_version(env!("CARGO_PKG_VERSION").to_string());
    builder
        .default_builtins(brush_builtins::BuiltinSet::BashMode)
        .build()
        .await
}

async fn run(a: Args) -> u8 {
    // B8: not at a terminal, a signal sent to the shell also reaches what it started
    // (a pipeline's worker, external commands), then ends the shell as it ends bash.
    let at_terminal =
        a.interactive || (a.command.is_none() && a.operands.is_empty() && stdin_is_terminal());
    if !at_terminal {
        let _ = gvnix_sys::forward_signals_to_children();
    }
    let shell = match build(&a).await {
        Ok(s) => s,
        Err(e) => {
            eprintln!("gvnix sh: {e}");
            return 1;
        }
    };
    let shell = Arc::new(tokio::sync::Mutex::new(shell));
    let result: Result<(), String> = async {
        if let Some(cmd) = &a.command {
            let mut s = shell.lock().await;
            // the status is the shell's last exit status, read below for every mode
            let _ = s
                .run_dash_c_command(cmd.clone())
                .await
                .map_err(|e| e.to_string())?;
        } else if a.stdin || a.operands.is_empty() {
            let opts = brush_interactive::InteractiveOptions::from(
                &brush_interactive::UIOptions::default(),
            );
            if stdin_is_terminal() {
                #[cfg(windows)]
                {
                    gvnix_sys::survive_ctrl_c().map_err(|e| e.to_string())?;
                    AT_PROMPT.store(true, std::sync::atomic::Ordering::Relaxed);
                }
                let mut backend =
                    brush_interactive::VtInputBackend::new(Terminal::default()).with_basic_style();
                {
                    let mut s = shell.lock().await;
                    backend.install_key_bindings(&mut s);
                }
                brush_interactive::InteractiveShell::new(&shell, &mut backend, &opts)
                    .map_err(|e| e.to_string())?
                    .run_interactively()
                    .await
                    .map_err(|e| e.to_string())?;
            } else {
                let mut backend = brush_interactive::MinimalInputBackend;
                brush_interactive::InteractiveShell::new(&shell, &mut backend, &opts)
                    .map_err(|e| e.to_string())?
                    .run_interactively()
                    .await
                    .map_err(|e| e.to_string())?;
            }
        } else {
            let script = PathBuf::from(&a.operands[0]);
            let mut s = shell.lock().await;
            let _ = s
                .run_script(&script, a.operands.iter().skip(1))
                .await
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }
    .await;
    if let Err(e) = result {
        eprintln!("gvnix sh: {e}");
        return 1;
    }
    shell.lock().await.last_exit_status()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(v: &[&str]) -> Args {
        parse(&v.iter().map(|s| s.to_string()).collect::<Vec<_>>()).unwrap()
    }

    #[test]
    fn options_then_operands() {
        let a = p(&["-ec", "echo $0 $1", "me", "x"]);
        assert!(a.errexit);
        assert_eq!(a.command.as_deref(), Some("echo $0 $1"));
        assert_eq!(a.operands, ["me", "x"]);
        let a = p(&["-x", "script.sh", "-e"]);
        assert!(a.xtrace && !a.errexit, "options end at the first operand");
        assert_eq!(a.operands, ["script.sh", "-e"]);
        let a = p(&["-o", "pipefail", "+o", "noglob"]);
        assert_eq!(
            (a.set_o, a.unset_o),
            (vec!["pipefail".to_string()], vec!["noglob".to_string()])
        );
    }

    #[test]
    fn bad_options() {
        let e =
            |v: &[&str]| parse(&v.iter().map(|s| s.to_string()).collect::<Vec<_>>()).unwrap_err();
        assert_eq!(e(&["-c"]), "-c: option requires an argument");
        assert_eq!(e(&["-Q"]), "-Q: invalid option");
        assert_eq!(e(&["--bogus"]), "--bogus: invalid option");
    }
}
