//! `__p__` (owner, 2026-11-23): a pipeline written as plain command-line words,
//! `gvnix cat f __p__ sort __p__ head`, so that any shell starts one gvnix process whose stages
//! are threads. Each case here is compared with the same pipeline as `gvnix run '…'`, the
//! form it must equal, and the shell cases with GNU's bytes through `sh -c`.

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const GVNIX: &str = env!("CARGO_BIN_EXE_gvnix");

/// One test's directory, removed when the test ends (pass or fail).
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl std::ops::Deref for Scratch {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}

fn scratch(name: &str) -> Scratch {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("pipe-word-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).expect("scratch");
    std::fs::write(d.join("in file"), b"b x\na y\nc z\nb x\n").expect("fixture");
    Scratch(d)
}

fn cmd(dir: &Path, prog: &str, args: &[&str], env: &[(&str, &str)]) -> Output {
    let mut c = Command::new(prog);
    c.args(args)
        .current_dir(dir)
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("LC_ALL", "C.UTF-8")
        .env("HOME", dir)
        .env("GVNIX_HOME", dir.join(".gvnix-home"))
        .env("GVNIX", GVNIX)
        .stdin(Stdio::null());
    for (k, v) in env {
        c.env(k, v);
    }
    c.output().expect("spawn")
}

fn gvnix(dir: &Path, args: &[&str]) -> Output {
    cmd(dir, GVNIX, args, &[])
}

/// stdout, stderr and the status of one run, for comparing two forms.
fn seen(o: &Output) -> (String, String, Option<i32>) {
    (
        String::from_utf8_lossy(&o.stdout).into_owned(),
        String::from_utf8_lossy(&o.stderr).into_owned(),
        o.status.code(),
    )
}

#[test]
fn words_and_run_text_are_the_same_pipeline() {
    let d = scratch("same");
    for (words, text) in [
        (
            &["cat", "in file", "__p__", "sort", "__p__", "uniq", "-c"][..],
            "cat 'in file' | sort | uniq -c",
        ),
        (
            &[
                "seq", "1", "100000", "__p__", "grep", "7", "__p__", "wc", "-l",
            ][..],
            "seq 1 100000 | grep 7 | wc -l",
        ),
        (
            &["seq", "1", "100000000", "__p__", "head", "-1"][..],
            "seq 1 100000000 | head -1",
        ),
        (&["cat", "nope", "__p__", "cat"][..], "cat nope | cat"),
        (&["false", "__p__", "true"][..], "false | true"),
    ] {
        let w = gvnix(&d, words);
        let r = gvnix(&d, &["run", text]);
        assert_eq!(seen(&w), seen(&r), "{words:?}");
        // `gvnix run` takes the words too.
        let mut rw = vec!["run"];
        rw.extend_from_slice(words);
        assert_eq!(seen(&gvnix(&d, &rw)), seen(&r), "run {words:?}");
    }
}

#[test]
fn a_word_is_never_parsed_again() {
    let d = scratch("literal");
    // `|`, `<`, quotes and `$` reach the stage as the shell left them.
    let o = gvnix(
        &d,
        &["printf", "%s|<%s>\\n", "a b", "$x'\"", "__p__", "cat"],
    );
    assert_eq!(seen(&o), ("a b|<$x'\">\n".into(), String::new(), Some(0)));
    // Only the whole word separates.
    let o = gvnix(&d, &["echo", "x__p__", "__p___", "__p__", "cat"]);
    assert_eq!(String::from_utf8_lossy(&o.stdout), "x__p__ __p___\n");
}

#[test]
fn every_native_stage_runs_in_the_one_process() {
    let d = scratch("explain");
    let o = gvnix(
        &d,
        &[
            "explain", "seq", "3", "__p__", "sort", "__p__", "head", "-1",
        ],
    );
    let plan = String::from_utf8_lossy(&o.stdout);
    assert_eq!(o.status.code(), Some(0), "{plan}");
    assert_eq!(plan.matches("runs: in process").count(), 3, "{plan}");
}

/// 02 §3.4 (owner, 2026-12-01): a `__p__` line with a command that is not a gvnix applet runs
/// every stage as its own process; `gvnix run` keeps its applets in process, and so does a
/// `__p__` line of applets only (the case above).
#[test]
fn a_line_with_another_command_runs_every_stage_as_a_process() {
    // The other command is a script of the test's own: a host command (it was `od`) becomes
    // an applet one day, and the test would stop testing a mixed line (od merged 2026-12-09).
    use std::os::unix::fs::PermissionsExt;
    let d = scratch("mixed");
    let script = d.join("upcase-not-an-applet");
    std::fs::write(&script, "#!/bin/sh\nexec tr a-z A-Z\n").unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!(
        "{}:{}",
        d.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let run = |args: &[&str]| cmd(&d, GVNIX, args, &[("PATH", &path)]);
    let o = run(&["explain", "echo", "hi", "__p__", "upcase-not-an-applet"]);
    let plan = String::from_utf8_lossy(&o.stdout);
    assert_eq!(o.status.code(), Some(0), "{plan}");
    assert_eq!(
        plan.matches("runs: legacy child process").count(),
        1,
        "{plan}"
    );
    assert_eq!(plan.matches("runs: in process").count(), 0, "{plan}");
    let o = run(&["explain", "echo hi | upcase-not-an-applet"]);
    let plan = String::from_utf8_lossy(&o.stdout);
    assert_eq!(plan.matches("runs: in process").count(), 1, "{plan}");
    // and it runs: the applet's bytes reach the other command
    let o = run(&["echo", "hi", "__p__", "upcase-not-an-applet"]);
    assert_eq!(
        (String::from_utf8_lossy(&o.stdout).as_ref(), o.status.code()),
        ("HI\n", Some(0))
    );
}

#[test]
fn pipefail_follows_the_option_and_the_environment() {
    let d = scratch("pipefail");
    assert_eq!(
        gvnix(&d, &["false", "__p__", "true"]).status.code(),
        Some(0)
    );
    let o = cmd(
        &d,
        GVNIX,
        &["false", "__p__", "true"],
        &[("GVNIX_PIPEFAIL", "1")],
    );
    assert_eq!(o.status.code(), Some(1));
    let o = gvnix(&d, &["run", "--pipefail", "false", "__p__", "true"]);
    assert_eq!(o.status.code(), Some(1));
}

#[test]
fn an_empty_stage_is_a_usage_error() {
    let d = scratch("empty");
    for (args, msg) in [
        (
            &["cat", "__p__"][..],
            "gvnix: syntax error: pipeline ends with '__p__'\n",
        ),
        (&["__p__", "cat"][..], "gvnix: syntax error near '__p__'\n"),
        (
            &["cat", "__p__", "__p__", "cat"][..],
            "gvnix: syntax error near '__p__'\n",
        ),
    ] {
        let o = gvnix(&d, args);
        assert_eq!(seen(&o), (String::new(), msg.into(), Some(2)), "{args:?}");
    }
}

#[test]
fn gvnix_pipe_changes_the_separator() {
    let d = scratch("env");
    let o = cmd(
        &d,
        GVNIX,
        &["echo", "a", "__p__", "b", "::", "cat"],
        &[("GVNIX_PIPE", "::")],
    );
    assert_eq!(seen(&o), ("a __p__ b\n".into(), String::new(), Some(0)));
    // empty is the default word
    let o = cmd(
        &d,
        GVNIX,
        &["echo", "a", "__p__", "cat"],
        &[("GVNIX_PIPE", "")],
    );
    assert_eq!(String::from_utf8_lossy(&o.stdout), "a\n");
}

#[cfg(unix)]
#[test]
fn a_link_named_after_the_applet_takes_the_words_too() {
    let d = scratch("link");
    std::os::unix::fs::symlink(GVNIX, d.join("cat")).expect("link");
    let o = cmd(
        &d,
        "./cat",
        &["in file", "__p__", "sort", "__p__", "head", "-1"],
        &[],
    );
    assert_eq!(seen(&o), ("a y\n".into(), String::new(), Some(0)));
}

/// The point of the word: every shell passes it through as it is, and applies its own
/// redirections to the one process. Each shell on this host runs the same line, and the
/// bytes must be what the shell's own pipeline of the same commands gives.
#[cfg(unix)]
#[test]
fn every_shell_on_the_host_runs_it_as_one_command() {
    let d = scratch("shells");
    let line = r#"$GVNIX sort __p__ uniq -c __p__ sort -rn < "in file" > out 2> err; echo "rc=$?""#;
    let gnu = r#"sort < "in file" | uniq -c | sort -rn > out 2> err; echo "rc=$?""#;
    let want = cmd(&d, "sh", &["-c", gnu], &[]);
    let want_out = std::fs::read(d.join("out")).expect("out");
    assert_eq!(String::from_utf8_lossy(&want.stdout), "rc=0\n");
    let mut ran = 0;
    for sh in [
        &["sh", "-c"][..],
        &["dash", "-c"][..],
        &["bash", "-c"][..],
        &["zsh", "-c"][..],
        &["busybox", "sh", "-c"][..],
    ] {
        let found = Command::new("sh")
            .args(["-c", &format!("command -v {}", sh[0])])
            .output()
            .is_ok_and(|o| o.status.success());
        if !found {
            eprintln!("skip: no {}", sh[0]);
            continue;
        }
        let _ = std::fs::remove_file(d.join("out"));
        let mut args: Vec<&str> = sh[1..].to_vec();
        args.push(line);
        let o = cmd(&d, sh[0], &args, &[]);
        assert_eq!(
            String::from_utf8_lossy(&o.stdout),
            "rc=0\n",
            "{sh:?}: {o:?}"
        );
        assert_eq!(
            std::fs::read(d.join("out")).expect("out"),
            want_out,
            "{sh:?}"
        );
        assert_eq!(std::fs::read(d.join("err")).expect("err"), b"", "{sh:?}");
        ran += 1;
    }
    assert!(ran >= 1, "no shell found");
}
