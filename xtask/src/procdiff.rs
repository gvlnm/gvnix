//! `cargo xtask procdiff <applet> [--self-check]` (docs/03 C55.5): procps and gvnix on the
//! same processes. One container of the pinned image (its own pid namespace) starts a fixed
//! set of processes, then runs each case of `applets/<applet>/tests/procdiff.yaml` (or the
//! core's draft `tests/procdiff/<applet>.yaml`) with
//! procps and with gvnix, both under the applet's name (`exec -a`). The lister's own line is
//! dropped from each side (its pid differs), and the volatile columns are compared by
//! shape: digits become `9`, so a width that changes with a value still shows.
//!
//! `--self-check` runs procps on both sides: the harness itself must find no difference.

use anyhow::{Context, Result, bail};
use std::process::Command;

/// The processes every case sees (started once, before the first case): a plain sleeper,
/// one renamed by `exec -a`, a niced one, a stopped one, one in its own session, a zombie
/// (a parent that never reaps), a deep parent chain, and a long command line.
const SETUP: &str = r#"
sleep 10000 &
(exec -a worker-one sleep 10001) &
nice -n 7 sleep 10002 &
sleep 10003 & s=$!; sleep 0.1; kill -STOP $s
setsid sleep 10004 &
sh -c 'sleep 0 & exec sleep 10005' &
sh -c 'sh -c "sleep 10006"' &
(exec -a "a-very-long-program-name-that-goes-past-the-comm-limit --with --many --arguments --to-cut --at-the-terminal-width" sleep 10007) &
# a process with threads (ps -L/-T, api-0.114): a gvnix pipeline, its stages threads named
# `u sleep` and `u cat` (only when the gvnix binary is mounted, as for every gvnix case)
[ -x /gvnix ] && { /gvnix sleep 10008 __p__ cat > /dev/null & }
# the cases' shells get PIDs above 120: `normalize` drops the line that starts with the
# lister's PID, and a small one is also a signal number (`kill -L`'s `29 POLL 30 PWR …` row
# went missing on one side when that side's shell was PID 29)
for i in $(seq 120); do /bin/true; done
sleep 0.3
"#;

/// Columns whose values change from one moment to the next.
const VOLATILE: &[&str] = &[
    "%CPU", "%MEM", "C", "TIME", "STIME", "START", "VSZ", "RSS", "SZ", "PSR", "WCHAN", "ELAPSED",
];

#[derive(serde::Deserialize)]
struct Cases {
    cases: Vec<Case>,
}

#[derive(serde::Deserialize)]
struct Case {
    id: String,
    args: Vec<String>,
    /// api-0.136 (`stty`): each side runs on a fresh pseudo-terminal of its own (`script`),
    /// set to 24 rows by 80 columns first, its stdin that terminal and its output files;
    /// then GNU's `stty -g` and `stty size` there show what the command left, as a last
    /// line `[pty] SETTINGS ROWS COLS`.
    #[serde(default)]
    pty: bool,
    /// api-0.137 (owner 2026-12-08, 08 §2): the case prints a version, whose text is the
    /// core's on our side and the reference's on theirs. Its exit status and stderr still
    /// compare; stdout only as "a text was printed" ([`version_only`]). G11 checks the text.
    #[serde(default)]
    version: bool,
}

/// The shell code that runs `cmd` with its stdout replaced by one line saying whether it
/// printed anything (a `version: true` case); stderr and the exit status pass through.
pub(crate) fn version_only(cmd: &str) -> String {
    format!(
        "e=$(mktemp); o=$({cmd} 2>\"$e\"); rc=$?; cat \"$e\"; rm -f \"$e\"; \
         [ -n \"$o\" ] && echo '[a version text on stdout]'; exit $rc"
    )
}

/// The shell code that runs `cmd` on a fresh pseudo-terminal (a [`Case::pty`] case): the
/// command's stdout, then its stderr, then the `[pty]` line; the command's exit status.
fn on_pty(cmd: &str) -> String {
    // inside `script`'s `sh -c`: the case's command in a subshell (it `exec`s), its
    // output into files, then the reference's own stty reads the terminal it left
    let inner = format!(
        "/usr/bin/stty rows 24 cols 80; ({cmd}) >\"$T/o\" 2>\"$T/e\"; echo $? >\"$T/rc\"; \
         /usr/bin/stty -g >\"$T/g\"; /usr/bin/stty size >>\"$T/g\""
    );
    format!(
        "T=$(mktemp -d); export T; SHELL=/bin/bash script -qec '{}' /dev/null >/dev/null </dev/null; \
         cat \"$T/o\"; cat \"$T/e\" >&2; echo \"[pty] $(tr '\\n' ' ' <\"$T/g\")\"; \
         rc=$(cat \"$T/rc\"); rm -rf \"$T\"; exit \"$rc\"",
        inner.replace('\'', "'\\''")
    )
}

fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// Drops the lister's own line (its pid is printed first, `@PID n`) and masks the volatile
/// columns of a header-led table. Output without a header (pgrep) keeps its lines.
fn normalize(out: &str) -> Vec<String> {
    let mut lines = out.lines();
    let me = lines
        .next()
        .and_then(|l| l.strip_prefix("@PID "))
        .unwrap_or("")
        .trim()
        .to_string();
    let rest: Vec<&str> = lines.collect();
    let header: Vec<&str> = rest
        .first()
        .map(|h| h.split_whitespace().collect())
        .unwrap_or_default();
    let is_table = header.contains(&"PID");
    let pid_col = header.iter().position(|h| *h == "PID");
    let mut res = Vec::new();
    for (i, l) in rest.iter().enumerate() {
        let toks: Vec<&str> = l.split_whitespace().collect();
        if !is_table {
            if toks.first() != Some(&me.as_str()) {
                res.push(l.to_string());
            }
            continue;
        }
        if i > 0 && pid_col.is_some_and(|c| toks.get(c) == Some(&me.as_str())) {
            continue;
        }
        let masked: Vec<String> = toks
            .iter()
            .enumerate()
            .map(|(k, t)| {
                if i > 0 && header.get(k).is_some_and(|h| VOLATILE.contains(h)) {
                    t.chars()
                        .map(|c| if c.is_ascii_digit() { '9' } else { c })
                        .collect()
                } else {
                    t.to_string()
                }
            })
            .collect();
        res.push(masked.join(" "));
    }
    res
}

/// Whether `applet` has its own namespace differential (`tests/procdiff.yaml`): its GNU
/// comparison is that, and its text goldens over fixture trees are written by hand
/// (`skip_gnu`), since procps cannot read a fixture (06 §4, M5.5).
pub fn has_matrix(applet: &str) -> bool {
    crate::ws::root()
        .join(format!("applets/{applet}/tests/procdiff.yaml"))
        .exists()
}

pub fn run(applet: &str, self_check: bool) -> Result<bool> {
    // the applet's matrix, or the core's draft before the applet exists
    let mut file = crate::ws::root().join(format!("applets/{applet}/tests/procdiff.yaml"));
    if !file.exists() {
        file = crate::ws::root().join(format!("tests/procdiff/{applet}.yaml"));
    }
    let text =
        std::fs::read_to_string(&file).with_context(|| format!("reading {}", file.display()))?;
    let cases: Cases = serde_norway::from_str(&text)?;
    let tag = crate::exec::ensure_image()?;
    let gvnix = if self_check {
        None
    } else {
        Some(crate::ws::gvnix_bin()?)
    };
    // One shell runs the setup, then every case on both sides, each output framed.
    let mut script = String::from(SETUP);
    for c in &cases.cases {
        let args: Vec<String> = c.args.iter().map(|a| quote(a)).collect();
        let args = args.join(" ");
        // the reference wherever the image has it (`sysctl` is in /usr/sbin)
        let theirs = format!("exec -a {applet} \"$(command -v {applet})\" {args}");
        let ours = match gvnix {
            Some(_) => format!("exec -a {applet} /gvnix {args}"),
            None => theirs.clone(),
        };
        let (theirs, ours) = if c.pty {
            (on_pty(&theirs), on_pty(&ours))
        } else if c.version {
            (version_only(&theirs), version_only(&ours))
        } else {
            (theirs, ours)
        };
        for (side, cmd) in [("gnu", &theirs), ("gvnix", &ours)] {
            script.push_str(&format!(
                "echo '<<<{side} {id}'; bash -c 'echo \"@PID $$\"; {cmd}' 2>&1; echo \"rc=$?\"; echo '>>>'\n",
                id = c.id,
                cmd = cmd.replace('\'', "'\\''"),
            ));
        }
    }
    let mut d = Command::new("docker");
    d.args(["run", "--rm", "--network", "none", "-e", "COLUMNS=200"]);
    d.args(["--user", &crate::platform::uid_gid()]);
    // The pinned zone files, so a case with `TZ=Asia/Kolkata` means the same on both sides.
    d.args([
        "-v",
        &format!(
            "{}:/usr/share/zoneinfo:ro",
            crate::exec::tzdata_dir().display()
        ),
    ]);
    if let Some(b) = &gvnix {
        d.args(["-v", &format!("{}:/gvnix:ro", b.display())]);
    }
    let out = d
        .args([&tag, "bash", "-c", &script])
        .output()
        .context("running docker")?;
    if !out.status.success() {
        bail!(
            "procdiff container failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut blocks = std::collections::HashMap::new();
    let mut cur: Option<String> = None;
    let mut buf = String::new();
    for l in text.lines() {
        if let Some(h) = l.strip_prefix("<<<") {
            cur = Some(h.to_string());
            buf.clear();
        } else if l == ">>>" {
            if let Some(k) = cur.take() {
                blocks.insert(k, std::mem::take(&mut buf));
            }
        } else if cur.is_some() {
            buf.push_str(l);
            buf.push('\n');
        }
    }
    if std::env::var_os("PROCDIFF_SHOW").is_some() {
        println!("{text}");
    }
    let mut differ = 0;
    for c in &cases.cases {
        let raw = blocks.get(&format!("gnu {}", c.id)).map_or("", |s| s);
        // procps itself must have run: a harness mistake must not pass as "same"
        if raw.contains("rc=126") || raw.contains("rc=127") || !raw.starts_with("@PID ") {
            bail!(
                "procdiff {applet}: case {} did not run procps:\n{raw}",
                c.id
            );
        }
        let g = normalize(raw);
        let u = normalize(blocks.get(&format!("gvnix {}", c.id)).map_or("", |s| s));
        if g != u {
            differ += 1;
            println!("  DIFF {} ({})", c.id, c.args.join(" "));
            for d in diff_lines(&g, &u).iter().take(12) {
                println!("    {d}");
            }
        } else {
            println!("  same {}", c.id);
        }
    }
    println!(
        "procdiff {applet}{}: {} cases, {differ} different",
        if self_check { " (self-check)" } else { "" },
        cases.cases.len()
    );
    Ok(differ == 0)
}

fn diff_lines(a: &[String], b: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for i in 0..a.len().max(b.len()) {
        match (a.get(i), b.get(i)) {
            (Some(x), Some(y)) if x == y => {}
            (x, y) => {
                if let Some(x) = x {
                    out.push(format!("- {x}"));
                }
                if let Some(y) = y {
                    out.push(format!("+ {y}"));
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lister_is_dropped_and_volatile_columns_compare_by_shape() {
        let a = "@PID 19\n    PID TTY          TIME CMD\n      1 ?        00:00:01 bash\n     19 ?        00:00:00 ps\n";
        let b = "@PID 23\n    PID TTY          TIME CMD\n      1 ?        00:00:02 bash\n     23 ?        00:00:00 ps\n";
        assert_eq!(normalize(a), normalize(b));
        assert_eq!(
            normalize(a).len(),
            2,
            "header and pid 1; the lister is gone"
        );
        // a different stable column, or a wider volatile value, still differs
        let c = "@PID 23\n    PID TTY          TIME CMD\n      1 pts/0    00:00:02 bash\n";
        assert_ne!(normalize(a), normalize(c));
        let d = "@PID 23\n    PID TTY          TIME CMD\n      1 ?      1-00:00:02 bash\n";
        assert_ne!(normalize(a), normalize(d));
    }

    #[test]
    fn a_version_case_keeps_stderr_and_status_but_not_the_text() {
        let run = |cmd: &str| {
            let o = std::process::Command::new("bash")
                .args(["-c", &version_only(cmd)])
                .output()
                .unwrap();
            (
                String::from_utf8_lossy(&o.stdout).into_owned(),
                String::from_utf8_lossy(&o.stderr).into_owned(),
                o.status.code(),
            )
        };
        let a = run("echo 'x from procps-ng 4.0.4'");
        assert_eq!(a, run("echo 'x from gvnix (procps-ng compatible) 4.0.4'"));
        assert_eq!(a.0, "[a version text on stdout]\n");
        // a refusal is still a refusal, with its message and status
        let b = run("echo 'x: invalid option' >&2; exit 2");
        assert_eq!(b, (String::new(), "x: invalid option\n".into(), Some(2)));
        assert_ne!(a, b);
    }

    #[test]
    fn a_pid_list_drops_only_the_lister() {
        assert_eq!(normalize("@PID 9\n7\n9\n8\nrc=0\n"), ["7", "8", "rc=0"]);
    }
}
