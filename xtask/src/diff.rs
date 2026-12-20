//! `gnu-diff <name>` (G5, 03 C0.3): the same args and inputs to GNU and gvnix, both inside the
//! GNU reference container; stdout, normalized stderr, and exit code must be identical.

use crate::exec::{self, Job, Side};
use crate::spec::Spec;
use crate::ws;
use anyhow::{Context, Result};
use serde::Deserialize;
use std::path::Path;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Matrix {
    pub applet: String,
    #[serde(default)]
    pub operand: bool,
    #[serde(default)]
    pub inputs: Vec<String>,
    /// How long one row may run on each side before `timeout(1)` stops it (124), in ms
    /// (default 30 000). A matrix whose rows are all quick but a few are endless by design
    /// (`sleep inf`) sets it low, so those rows do not cost two 30 s waits each. Then every
    /// row that runs into it must be listed in `endless`: any other one fails, since both
    /// sides stopped by the timeout would look identical without having been compared.
    #[serde(default)]
    pub timeout_ms: Option<u64>,
    /// The rows meant to run until the timeout stops them (with `timeout_ms`).
    #[serde(default)]
    pub endless: Vec<Vec<String>>,
    /// The operand goes before the matrix arguments (`find PATH EXPR`), not after them.
    #[serde(default)]
    pub operand_first: bool,
    /// Also run every entry with the input on stdin (default). `false` for applets that
    /// read no input (`find`); then `operand` must be true.
    #[serde(default = "yes")]
    pub stdin: bool,
    /// Environments to run the whole matrix under, each one on both sides on top of the base
    /// environment (`envs: [{TZ: America/New_York}, {TZ: Asia/Kolkata}]`): every row runs once
    /// per entry. Default: one run with nothing added (du's CONTRACT_REQUEST §5).
    #[serde(default)]
    pub envs: Vec<std::collections::BTreeMap<String, String>>,
    /// Fixture files written into every case directory on both sides, with the goldens'
    /// `files:` syntax and rules (`golden::materialize`: `{file: PATH}` relative to this
    /// file's directory, `tests/`; `{dir: true}`, `mode`, `mtime`, tokens, the reference
    /// umask), so a row can name a fixture of its own (`--random-source=rs.bin`; shuf's
    /// CONTRACT_REQUEST §1). `input` is the corpus item's name and cannot be one of them.
    #[serde(default)]
    pub files: Option<serde_norway::Mapping>,
    pub matrix: Vec<Vec<String>>,
}

fn row_timeout() -> u64 {
    30_000
}

fn yes() -> bool {
    true
}

pub fn load(name: &str) -> Result<Matrix> {
    let p = ws::applet_dir(name).join("tests/gnu-diff.yaml");
    let m: Matrix = serde_norway::from_str(
        &std::fs::read_to_string(&p).with_context(|| format!("reading {}", p.display()))?,
    )?;
    anyhow::ensure!(
        m.applet == name,
        "{}: applet is `{}`",
        p.display(),
        m.applet
    );
    if let Some(f) = &m.files {
        anyhow::ensure!(
            !f.keys().any(|k| k
                .as_str()
                .is_some_and(|k| k == "input" || k.starts_with("input/"))),
            "{}: `files:` may not name `input` (the corpus item's name in every case)",
            p.display()
        );
    }
    Ok(m)
}

/// Returns (cases run, mismatches as text).
pub fn gnu_diff(name: &str) -> Result<(usize, Vec<String>)> {
    let spec = Spec::load(name)?;
    let Some(gnu) = spec.gnu_command() else {
        println!("gnu-diff {name}: n/a (gvnix-native applet)");
        return Ok((0, Vec::new()));
    };
    let m = load(name)?;
    let bin = ws::gvnix_bin()?;
    let inputs = if m.inputs.is_empty() {
        vec!["empty".to_string()]
    } else {
        m.inputs.clone()
    };
    let base = ws::applet_dir(name).join("tests");
    crate::golden::fixture_umask();
    let gdir = exec::scratch(&format!("gnudiff-gnu-{name}-"))?;
    let udir = exec::scratch(&format!("gnudiff-gvnix-{name}-"))?;
    let mut labels = Vec::new();
    let mut rows: Vec<&Vec<String>> = Vec::new();
    let (mut gjobs, mut ujobs) = (Vec::new(), Vec::new());
    let mut n = 0;
    let envs = if m.envs.is_empty() {
        vec![std::collections::BTreeMap::new()]
    } else {
        m.envs.clone()
    };
    for env in &envs {
        let env_list: Vec<(String, String)> =
            env.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        let env_label = if env.is_empty() {
            String::new()
        } else {
            format!(" env {env_list:?}")
        };
        for args in &m.matrix {
            for input in &inputs {
                let src = crate::corpus::path(input)?;
                // a directory item (`tree`) is copied into each case as the operand, times kept
                // (directories get their time when their entries are in: copy_tree sets it last)
                let is_dir = src.is_dir();
                let data = if is_dir {
                    Vec::new()
                } else {
                    std::fs::read(&src)?
                };
                // both sides' `input` get the item's own mtime: written fresh, the two copies
                // differed by the time between the writes (`find -printf %T@` once by 1 ms)
                let mtime = std::fs::metadata(&src)?.modified()?;
                for as_operand in [false, true] {
                    if (as_operand && !m.operand) || (!as_operand && (!m.stdin || is_dir)) {
                        continue;
                    }
                    n += 1;
                    let mk = |root: &Path, prog: &str, pre: &[&str]| -> Result<Job> {
                        let dir = root.join(format!("c{n}"));
                        crate::golden::materialize(&dir, m.files.as_ref(), &base)?;
                        let mut argv: Vec<String> = std::iter::once(prog)
                            .chain(pre.iter().copied())
                            .map(str::to_string)
                            .collect();
                        if as_operand && m.operand_first {
                            argv.push("input".into());
                        }
                        argv.extend(args.iter().cloned());
                        let stdin = if as_operand {
                            if is_dir {
                                crate::platform::copy_tree(&src, &dir.join("input"))?;
                            } else {
                                std::fs::write(dir.join("input"), &data)?;
                                std::fs::File::options()
                                    .write(true)
                                    .open(dir.join("input"))?
                                    .set_modified(mtime)?;
                            }
                            if !m.operand_first {
                                argv.push("input".into());
                            }
                            None
                        } else {
                            Some(data.clone())
                        };
                        Ok(Job {
                            dir,
                            argv,
                            stdin,
                            env: env_list.clone(),
                            timeout_ms: m.timeout_ms.unwrap_or_else(row_timeout),
                            signal_after_ms: None,
                            max_stdout: None,
                            during: Vec::new(),
                            pty: false,
                        })
                    };
                    gjobs.push(mk(gdir.path(), &gnu, &[])?);
                    ujobs.push(mk(udir.path(), "gvnix", &[name])?);
                    rows.push(args);
                    labels.push(format!(
                        "args {args:?} input {input}{}{env_label}",
                        if as_operand { " (operand)" } else { " (stdin)" }
                    ));
                }
            }
        }
    }
    let gout = exec::run_container(gdir.path(), &gjobs, Side::Gnu, None)?;
    let uout = exec::run_container(udir.path(), &ujobs, Side::Gvnix, Some(&bin))?;
    let mut diffs = Vec::new();
    for (i, (g, u)) in gout.iter().zip(&uout).enumerate() {
        let wd = format!("/work/c{}", i + 1);
        let ge = exec::normalize_stderr(&g.stderr, &gnu_names(&gnu), &[Path::new(&wd)]);
        let ue = exec::normalize_stderr(&u.stderr, &[name, "gvnix"], &[Path::new(&wd)]);
        let mut d = Vec::new();
        if g.stdout != u.stdout {
            // the first line that differs, to see what to fix
            let first = g
                .stdout
                .split(|&b| b == b'\n')
                .zip(u.stdout.split(|&b| b == b'\n'))
                .find(|(a, b)| a != b)
                .map(|(a, b)| {
                    format!(
                        " (first diff: gnu {:?} / gvnix {:?})",
                        String::from_utf8_lossy(a),
                        String::from_utf8_lossy(b)
                    )
                })
                .unwrap_or_default();
            d.push(format!(
                "stdout: gnu {} bytes, gvnix {} bytes{first}",
                g.stdout.len(),
                u.stdout.len()
            ));
        }
        if ge != ue {
            d.push(format!(
                "stderr: gnu {:?} / gvnix {:?}",
                String::from_utf8_lossy(&ge),
                String::from_utf8_lossy(&ue)
            ));
        }
        if g.code != u.code {
            d.push(format!("exit: gnu {} / gvnix {}", g.code, u.code));
        }
        if let Some(to) = m.timeout_ms {
            let endless = m.endless.contains(rows[i]);
            if (g.code == 124 || u.code == 124) && !endless {
                d.push(format!(
                    "ran into the row timeout ({to} ms; gnu exit {}, gvnix exit {}): not \
                     compared; list the row under `endless` if that is its point, else raise \
                     `timeout_ms`",
                    g.code, u.code
                ));
            }
            if endless && g.code != 124 {
                d.push(format!(
                    "listed under `endless` but GNU ended by itself (exit {})",
                    g.code
                ));
            }
        }
        if !d.is_empty() {
            diffs.push(format!("{}: {}", labels[i], d.join("; ")));
        }
    }
    Ok((labels.len(), diffs))
}

pub fn report(name: &str) -> Result<bool> {
    let (n, diffs) = gnu_diff(name)?;
    for d in diffs.iter().take(50) {
        println!("  DIFF {d}");
    }
    if diffs.len() > 50 {
        println!("  … {} more", diffs.len() - 50);
    }
    println!(
        "gnu-diff {name}: {n} cases, {} identical, {} different",
        n - diffs.len(),
        diffs.len()
    );
    Ok(diffs.is_empty())
}

/// `gnu-run`/`gvnix-run`: one command in the reference container, cwd mounted at /work.
pub fn run_one(name: &str, side: Side, args: &[String]) -> Result<i32> {
    let spec = Spec::load(name)?;
    let cwd = std::env::current_dir()?;
    let mut mounts = Vec::new();
    let mut argv: Vec<String> = match side {
        Side::Gnu => {
            let gnu = spec
                .gnu_command()
                .context("gvnix-native applet: no GNU tool")?;
            // a relative offset to the pinned instant (exec::FAKETIME_SH says why)
            let pre = format!(
                "{}LD_PRELOAD=$(ls /usr/lib/*/faketime/libfaketime.so.1) FAKETIME=\"$(ft {})\" exec \"$@\"",
                crate::exec::FAKETIME_SH,
                crate::exec::test_now_epoch(crate::exec::TEST_NOW)?
            );
            [
                "sh".to_string(),
                "-c".into(),
                pre,
                "sh".into(),
                "env".into(),
            ]
            .into_iter()
            .chain(["FAKETIME_DONT_FAKE_MONOTONIC=1".to_string()])
            .chain([gnu])
            .collect()
        }
        Side::Gvnix => {
            mounts.push((ws::gvnix_bin()?, "/usr/local/bin/gvnix"));
            let mut v = vec!["env".into(), format!("GVNIX_TEST_NOW={}", exec::TEST_NOW)];
            // `gnu-diff --store BACKEND` (F16)
            if let Some(store) = exec::STORE.get() {
                v.push(format!("GVNIX_STORE={store}"));
                if store == "spill" || store == "auto" {
                    v.push("GVNIX_STORE_MEMORY=64K".into());
                }
            }
            v.push("gvnix".into());
            v.push(name.to_string());
            v
        }
    };
    argv.extend(args.iter().cloned());
    // A command that never ends (`sleep infinity`, `tail -f`, `cat` with no input…) must
    // not hang the caller: run it under GNU `timeout` inside the container
    // (`GVNIX_RUN_TIMEOUT` seconds, default 10). Exit 124 means it was stopped.
    let secs = std::env::var("GVNIX_RUN_TIMEOUT")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(10);
    let mut timed: Vec<String> = ["timeout", "-k", "2", &secs.to_string()]
        .into_iter()
        .map(str::to_string)
        .collect();
    timed.append(&mut argv);
    let argv = timed;
    let tag = exec::ensure_image()?;
    let mut cmd = crate::slots::docker_run();
    cmd.args([
        "--rm",
        "-i",
        "--network",
        "none",
        "--hostname",
        crate::exec::REF_HOSTNAME,
        "--user",
        &crate::platform::uid_gid(),
        "-e",
        "HOME=/tmp",
    ])
    .arg("-v")
    .arg(format!("{}:/work", cwd.display()));
    for (h, c) in &mounts {
        cmd.arg("-v").arg(format!("{}:{c}:ro", h.display()));
    }
    cmd.arg(&tag).args(&argv);
    let st = cmd.status()?;
    let code = st.code().unwrap_or(1);
    if code == 124 {
        eprintln!(
            "xtask: stopped after {secs} s (timeout; set GVNIX_RUN_TIMEOUT=<secs> to change)"
        );
    }
    Ok(code)
}

/// The names a reference program prints before its messages: the name it was run as, and,
/// where the reference image's command is another program under a link, that program's own
/// name (Ubuntu's `locate` is plocate and says `plocate:`).
fn gnu_names(gnu: &str) -> Vec<&str> {
    match gnu {
        "locate" => vec![gnu, "plocate"],
        _ => vec![gnu],
    }
}

#[cfg(test)]
mod gnu_names_tests {
    use super::*;

    #[test]
    fn plocate_speaks_for_locate() {
        let e = exec::normalize_stderr(
            b"plocate: no pattern to search for specified\n",
            &gnu_names("locate"),
            &[],
        );
        assert_eq!(e, b"<prog>: no pattern to search for specified\n");
        assert_eq!(gnu_names("cat"), vec!["cat"]);
    }
}
