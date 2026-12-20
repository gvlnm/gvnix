//! `gvnix sh` (M7, ADR 0007): the forked brush shell inside the gvnix binary.

use std::io::Write;
use std::process::{Command, Stdio};

const GVNIX: &str = env!("CARGO_BIN_EXE_gvnix");

fn sh(args: &[&str], stdin: &str) -> (String, String, i32) {
    let mut c = Command::new(GVNIX)
        .arg("sh")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    c.stdin.take().unwrap().write_all(stdin.as_bytes()).unwrap();
    let o = c.wait_with_output().unwrap();
    (
        String::from_utf8_lossy(&o.stdout).into_owned(),
        String::from_utf8_lossy(&o.stderr).into_owned(),
        o.status.code().unwrap_or(-1),
    )
}

#[test]
fn dash_c_with_name_and_arguments() {
    let (out, err, code) = sh(&["-c", "echo $0 $1; exit 3", "me", "a1"], "");
    assert_eq!((out.as_str(), err.as_str(), code), ("me a1\n", "", 3));
}

#[test]
fn commands_from_standard_input() {
    let (out, _, code) = sh(&[], "x=2\necho $((x * 21))\nexit 5\n");
    assert_eq!((out.as_str(), code), ("42\n", 5));
}

#[test]
fn pipelines_status_and_pipefail() {
    let (out, _, code) = sh(
        &[
            "-c",
            "false | true; echo $? ${PIPESTATUS[*]}; set -o pipefail; false | true; echo $?",
        ],
        "",
    );
    assert_eq!((out.as_str(), code), ("0 1 0\n1\n", 0));
}

#[test]
fn errexit_stops_the_script() {
    let (out, _, code) = sh(&["-e", "-c", "echo a; false; echo b"], "");
    assert_eq!((out.as_str(), code), ("a\n", 1));
}

#[test]
fn a_bad_option_is_a_usage_error() {
    let (_, err, code) = sh(&["-Q"], "");
    assert_eq!(code, 2);
    assert!(err.starts_with("gvnix sh: -Q: invalid option\n"), "{err}");
}

/// brush patch 3: an applet name runs gvnix's applet (this binary, as a child process),
/// after functions and builtins and before `PATH`.
#[test]
fn applets_come_after_functions_and_builtins_and_before_path() {
    let (out, err, code) = sh(
        &[
            "-c",
            "echo abc | rev; ls --version | head -n 1 | cut -d' ' -f1; \
             rev() { echo function; }; rev; unset -f rev; echo builtin",
        ],
        "",
    );
    assert_eq!(
        (out.as_str(), err.as_str(), code),
        ("cba\nls\nfunction\nbuiltin\n", "", 0)
    );
}

/// Every external program `gvnix sh` starts is a `gvnix.exec` policy decision (ADR 0007 rev 2):
/// refused, it is status 126 with the policy's words, and the shell goes on.
#[test]
fn external_programs_are_policy_decisions() {
    let out = Command::new(GVNIX)
        .args(["sh", "-c", "/bin/echo no; echo rc=$?"])
        .env("GVNIX_TEST_POLICY", "deny")
        .output()
        .unwrap();
    let (o, e) = (
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
    assert_eq!(o, "rc=126\n");
    assert!(
        e.contains("permission denied by policy: gvnix.exec on /bin/echo"),
        "{e}"
    );
}

/// brush patch 4: a pipeline of applets runs as one worker process (`gvnix --gvnix-worker`),
/// `<` on the first stage and `>` on the last included; each stage's status reaches
/// `PIPESTATUS`; `pipefail` sees them.
#[test]
fn an_applet_pipeline_runs_in_one_worker_with_per_stage_statuses() {
    let d = tempfile::tempdir().unwrap();
    let out = Command::new(GVNIX)
        .current_dir(d.path())
        .args([
            "sh",
            "-c",
            "seq 3 | sort -r > f; sort < f | head -n 1; seq 3 | grep nomatch | cat; \
             echo PS=${PIPESTATUS[*]}; set -o pipefail; seq 3 | grep nomatch | cat; echo pf=$?",
        ])
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout), "1\nPS=0 1 0\npf=1\n");
    assert_eq!(
        std::fs::read_to_string(d.path().join("f")).unwrap(),
        "3\n2\n1\n"
    );
}

/// A stage the worker cannot take over as it is (`2>` here) makes the pipeline one process
/// per stage, the right output either way.
#[test]
fn a_pipeline_the_worker_cannot_take_runs_a_process_per_stage() {
    let d = tempfile::tempdir().unwrap();
    let out = Command::new(GVNIX)
        .current_dir(d.path())
        .args([
            "sh",
            "-c",
            "seq 5 | grep 3 2>err | cat; echo PS=${PIPESTATUS[*]}",
        ])
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout), "3\nPS=0 0 0\n");
}

/// The shell never runs applet code: a worker that dies is reported and the shell goes on.
#[cfg(target_os = "linux")]
#[test]
fn a_worker_that_dies_is_reported_and_the_shell_goes_on() {
    let mut child = Command::new(GVNIX)
        .args([
            "sh",
            "-c",
            "seq 1 1000000000 | grep 7 | cat >/dev/null; echo after=$? ${PIPESTATUS[*]}",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let shell = child.id().to_string();
    const WORKER_FLAG: &[u8] = b"--gvnix-worker";
    let mut worker = None;
    for _ in 0..200 {
        for e in std::fs::read_dir("/proc").unwrap().flatten() {
            let p = e.path();
            let stat = std::fs::read_to_string(p.join("stat")).unwrap_or_default();
            let ppid = stat
                .rsplit(')')
                .next()
                .and_then(|r| r.split_whitespace().nth(1));
            let cmd = std::fs::read(p.join("cmdline")).unwrap_or_default();
            if ppid == Some(shell.as_str())
                && cmd.windows(WORKER_FLAG.len()).any(|w| w == WORKER_FLAG)
            {
                worker = e.file_name().to_str().map(str::to_string);
            }
        }
        if worker.is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let Some(worker) = worker else {
        // no worker: stop the shell's stages (its children) and the shell, then fail
        for e in std::fs::read_dir("/proc").unwrap().flatten() {
            let stat = std::fs::read_to_string(e.path().join("stat")).unwrap_or_default();
            let ppid = stat
                .rsplit(')')
                .next()
                .and_then(|r| r.split_whitespace().nth(1));
            if ppid == Some(shell.as_str())
                && let Some(pid) = e.file_name().to_str()
            {
                let _ = Command::new("kill").arg(pid).status();
            }
        }
        let _ = child.kill();
        let _ = child.wait();
        panic!("the pipeline ran without a worker process");
    };
    // `ps -e` names it by its stages (owner, 2026-12-02)
    let comm = std::fs::read_to_string(format!("/proc/{worker}/comm")).unwrap_or_default();
    assert_eq!(comm.trim_end(), "u seq|grep|cat");
    Command::new("kill").args(["-9", &worker]).status().unwrap();
    let out = child.wait_with_output().unwrap();
    // every stage ran in the worker and ended with it: 128 + SIGKILL each, as bash reports
    // stages killed by a signal (before 2026-12-06: `1 1 137`)
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "after=137 137 137 137\n"
    );
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("worker ended without its stages' statuses"),
        "{err}"
    );
}

/// The shell fits under a modest `ulimit -v` (the brush audit, 2026-12-06): with one tokio
/// worker per core it reserved ~2.3 GB of address space on a 32-core host, and below that
/// `ulimit -v` killed the shell itself (`memory allocation … failed`, status 134).
#[test]
fn the_shell_runs_under_a_400_mb_address_space_limit() {
    use std::os::unix::process::CommandExt;
    let mut c = Command::new(GVNIX);
    c.args([
        "sh",
        "-c",
        "seq 3 | sort -r | head -1; seq 5 | /bin/cat | wc -l; echo $(seq 2 | tac)",
    ])
    .stdin(Stdio::null());
    // SAFETY: setrlimit is async-signal-safe; nothing else runs in the child before exec.
    unsafe {
        c.pre_exec(|| {
            let l = libc::rlimit {
                rlim_cur: 400 << 20,
                rlim_max: 400 << 20,
            };
            if libc::setrlimit(libc::RLIMIT_AS, &l) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    // Before the fix the shell could also hang there (a thread whose allocation failed):
    // a deadline makes that a failure, not a stuck test.
    let mut child = c
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let t = std::time::Instant::now();
    let status = loop {
        if let Some(s) = child.try_wait().unwrap() {
            break Some(s);
        }
        if t.elapsed() > std::time::Duration::from_secs(20) {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    let status = status.expect("the shell ended within 20 s");
    let o = child.wait_with_output().unwrap();
    assert_eq!(
        (String::from_utf8_lossy(&o.stdout).as_ref(), status.code()),
        ("3\n5\n2 1\n", Some(0)),
        "stderr: {}",
        String::from_utf8_lossy(&o.stderr)
    );
}

/// An applet started by its name (as `gvnix sh` starts `sleep 3 &`: the gvnix binary with
/// argv[0] `sleep`) is named after it, so `ps`, `pgrep -x sleep` and `pkill sleep` find it
/// (the brush audit, 2026-12-06: they saw `gvnix`).
#[test]
fn an_applet_run_by_its_name_is_named_after_it() {
    use std::os::unix::process::CommandExt;
    let mut child = Command::new(GVNIX)
        .arg0("sleep")
        .arg("2")
        .stdin(Stdio::null())
        .spawn()
        .unwrap();
    let pid = child.id();
    let t = std::time::Instant::now();
    let mut comm = String::new();
    while t.elapsed() < std::time::Duration::from_secs(1) {
        comm = std::fs::read_to_string(format!("/proc/{pid}/comm")).unwrap_or_default();
        if comm == "sleep\n" {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let _ = child.kill();
    let _ = child.wait();
    assert_eq!(comm, "sleep\n");
}

/// `type` and `command` report what runs (brush patch 3's lookup): an applet before `PATH`,
/// after functions and builtins; a path, or `command -p`, is the file.
#[test]
fn type_and_command_name_the_applet_that_runs() {
    let script = "type wc; type -t wc; echo \"p=[$(type -p wc)]\"; command -v wc; command -V wc
wc() { :; }; type -t wc; unset -f wc
type -t echo
PATH=/nonexistent; command -v wc && type wc";
    let (out, err, code) = sh(&["-c", script], "");
    assert_eq!(
        (out.as_str(), err.as_str(), code),
        (
            "wc is a gvnix applet\nfile\np=[]\nwc\nwc is a gvnix applet\nfunction\nbuiltin\nwc\nwc is a gvnix applet\n",
            "",
            0
        )
    );
}

/// gvnix-distro's `/bin/sh` is a link to gvnix: run by the name `sh`, gvnix is its shell
/// (`docker exec -it C sh`, `#!/bin/sh` scripts).
#[test]
fn a_link_named_sh_is_the_shell() {
    let d = tempfile::tempdir().unwrap();
    let sh = d.path().join("sh");
    std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_gvnix"), &sh).unwrap();
    let o = std::process::Command::new(&sh)
        .args(["-c", "type ls; echo x | wc -c"])
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&o.stdout),
        "ls is a gvnix applet\n2\n",
        "{}",
        String::from_utf8_lossy(&o.stderr)
    );
    let script = d.path().join("s");
    std::fs::write(&script, "#!/bin/sh\necho \"args: $#\"\n").unwrap();
    let o = std::process::Command::new(&sh)
        .args([script.as_os_str(), "a".as_ref(), "b".as_ref()])
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&o.stdout), "args: 2\n");
}

/// A text filter after a structured producer reads the producer's text, as at a terminal,
/// even when the producer's rows have a `line` field: seq's, uniq's and nl's `line` is not
/// the line they print (release sweep 8, 2026-12-11: `seq 3 | grep 3` printed `3<TAB>3`).
#[test]
fn a_line_filter_reads_the_producers_text() {
    for (script, want) in [
        ("seq 3 | grep 3", "3\n"),
        ("seq 1 20 | grep 3 | tr 3 X | head -2", "X\n1X\n"),
        ("seq 1 5 | grep 1 | grep 1", "1\n"),
        ("seq 3 | sed -n /3/p", "3\n"),
        ("seq 3 | grep -n 3", "3:3\n"),
        ("printf 'a\\na\\nb\\n' | uniq -c | grep a", "      2 a\n"),
        ("printf 'x\\n' | nl | grep x", "     1\tx\n"),
    ] {
        let (out, err, code) = sh(&["-c", script], "");
        assert_eq!((out.as_str(), code), (want, 0), "{script}: {err}");
    }
}
