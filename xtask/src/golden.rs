//! The golden YAML runner (03 C0.4, format in 06 §4).

use crate::exec::{self, Job, Outcome, Side};
use crate::spec::Spec;
use crate::ws;
use anyhow::{Context, Result, bail};
use serde::Deserialize;
use serde_norway::{Mapping, Value};
use std::path::{Path, PathBuf};

pub const SUITES: &[&str] = &["text", "structured", "pipeline", "errors", "edge"];

#[derive(Debug, Deserialize)]
pub struct SuiteFile {
    pub applet: String,
    pub suite: String,
    #[serde(default)]
    pub cases: Vec<Case>,
}

#[derive(Debug, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Case {
    pub id: String,
    #[serde(default)]
    pub args: Option<Vec<String>>,
    #[serde(default)]
    pub pipeline: Option<String>,
    #[serde(default)]
    pub describe: Option<Vec<String>>,
    #[serde(default)]
    pub actions: Option<Vec<String>>,
    #[serde(default)]
    pub files: Option<Mapping>,
    #[serde(default)]
    pub stdin: Value,
    #[serde(default)]
    pub env: Option<Mapping>,
    #[serde(default)]
    pub expect: Value,
    #[serde(default)]
    pub skip_gnu: bool,
    /// Compared with GNU run now, beside gvnix, instead of a recording: for output that depends
    /// on the run's disk in a way a token cannot carry (a device number zero-padded to a
    /// width, docs/12 §2). Any suite; the pipeline suite's unrecorded cases are live anyway.
    #[serde(default)]
    pub live: bool,
    #[serde(default)]
    pub timeout_ms: Option<u64>,
    /// Send SIGINT to the gvnix process after `after_ms` (G7 cancellation).
    #[serde(default)]
    pub signal: Option<SignalSpec>,
    /// File changes made while the command runs (`tail -f`): each step names one of
    /// `append`/`write` (with `data`, same forms as `stdin`), `truncate`, `rename` (with
    /// `to`) or `remove`, a file in the case dir, and `after_ms` from the start.
    #[serde(default)]
    pub during: Vec<DuringSpec>,
    /// Files the command writes (`sed -i`, `w FILE`): recording from GNU puts their
    /// contents into `expect.files`, which the live run then checks.
    #[serde(default)]
    pub record_files: Vec<String>,
    /// Free-form labels (e.g. `flag:-n`) for humans and reports.
    #[serde(default)]
    #[allow(dead_code)]
    pub tags: Vec<String>,
    /// F16: store backends this case does not apply to under `golden --store` (a case
    /// that tests the memory budget means nothing with `memory`, which has none). The case
    /// says why in a comment; it is skipped, and reported so, only for those backends.
    #[serde(default)]
    pub not_for_store: Vec<String>,
    /// `tmpfs`: the gvnix side gets a fresh directory on tmpfs (`/dev/shm`) as `TMPDIR`, and
    /// the case fails if anything is left in it after the run. For a case that times a
    /// cancellation while files are written there: a process blocked on a disk stall
    /// cannot exit until the I/O completes, which is the host's latency, not the
    /// applet's (`sort-cancel-spilling`, 2026-11-22).
    #[serde(default)]
    pub tmp: Option<String>,
    /// stdin is a fresh pseudo-terminal (api-0.136, `stty`; [`exec::Job::pty`]): the
    /// runner appends `[pty] SETTINGS ROWS COLS` to stdout, what the command left. Only
    /// with `skip_gnu` (the recording container has no terminal); the GNU comparison is
    /// `tests/procdiff.yaml`'s `pty: true` cases.
    #[serde(default)]
    pub pty: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SignalSpec {
    pub after_ms: u64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DuringSpec {
    pub after_ms: u64,
    #[serde(default)]
    pub append: Option<String>,
    #[serde(default)]
    pub write: Option<String>,
    #[serde(default)]
    pub truncate: Option<String>,
    #[serde(default)]
    pub rename: Option<String>,
    #[serde(default)]
    pub to: Option<String>,
    #[serde(default)]
    pub remove: Option<String>,
    #[serde(default)]
    pub data: Value,
}

/// `during:` steps as runner steps; exactly one operation per step, times not decreasing.
pub fn during_of(c: &Case, base: &Path) -> Result<Vec<exec::During>> {
    use exec::DuringOp;
    let mut out = Vec::new();
    let mut last = 0;
    for (i, d) in c.during.iter().enumerate() {
        let data = || -> Result<Vec<u8>> { Ok(bytes_of(&d.data, base)?.unwrap_or_default()) };
        let ops = [
            d.append
                .as_ref()
                .map(|f| Ok(DuringOp::Append(f.clone(), data()?))),
            d.write
                .as_ref()
                .map(|f| Ok(DuringOp::Write(f.clone(), data()?))),
            d.truncate.clone().map(|f| Ok(DuringOp::Truncate(f))),
            d.rename.as_ref().map(|f| match &d.to {
                Some(t) => Ok(DuringOp::Rename(f.clone(), t.clone())),
                None => bail!("{}: during[{i}]: rename needs `to`", c.id),
            }),
            d.remove.clone().map(|f| Ok(DuringOp::Remove(f))),
        ];
        let mut ops: Vec<Result<DuringOp>> = ops.into_iter().flatten().collect();
        if ops.len() != 1 {
            bail!(
                "{}: during[{i}]: give exactly one of append, write, truncate, rename, remove",
                c.id
            );
        }
        if d.after_ms < last {
            bail!("{}: during[{i}]: after_ms goes back in time", c.id);
        }
        last = d.after_ms;
        out.push(exec::During {
            after_ms: d.after_ms,
            op: ops.remove(0)?,
        });
    }
    Ok(out)
}

#[derive(Debug, Clone, PartialEq)]
pub enum Verdict {
    Pass,
    Fail(Vec<String>),
    Skip(String),
}

#[derive(Debug, Clone)]
pub struct CaseResult {
    pub id: String,
    pub verdict: Verdict,
}

pub fn suite_path(name: &str, suite: &str) -> PathBuf {
    ws::applet_dir(name)
        .join("tests/golden")
        .join(format!("{suite}.yaml"))
}

pub fn load(name: &str, suite: &str) -> Result<(SuiteFile, String)> {
    let p = suite_path(name, suite);
    let text = std::fs::read_to_string(&p).with_context(|| format!("reading {}", p.display()))?;
    let f: SuiteFile =
        serde_norway::from_str(&text).with_context(|| format!("parsing {}", p.display()))?;
    if f.suite != suite || f.applet != name {
        bail!(
            "{}: header says applet `{}` suite `{}`",
            p.display(),
            f.applet,
            f.suite
        );
    }
    // A gvnix-native applet (spec card "Compatible with: n/a") has no GNU tool to record
    // from: every case of it is written by hand (skip_gnu), in any suite.
    let native = crate::spec::Spec::load(name)
        .ok()
        .is_some_and(|s| s.gnu_command().is_none());
    let mut ids = std::collections::BTreeSet::new();
    for c in &f.cases {
        if !ids.insert(c.id.clone()) {
            bail!("{}: duplicate case id `{}`", p.display(), c.id);
        }
        // 06 §4: skip_gnu only in structured/pipeline (and edge regressions), plus the
        // gvnix-only error cases (auth policy and actions) and any case of a gvnix-native
        // applet.
        let gvnix_only_error = c.actions.is_some()
            || c.env
                .as_ref()
                .is_some_and(|e| e.contains_key("GVNIX_TEST_POLICY"));
        // A process applet (M5.5) is compared with procps live, by its namespace
        // differential (`procdiff`, run by G5): its text and errors goldens over fixture
        // trees are hand-written, as procps cannot read a fixture. So for a network applet
        // (M5.6, `netdiff`): iproute2 cannot read a `GVNIX_TEST_NETLINK` recording.
        // ... and for locate/updatedb (M5.7, `locatediff`): plocate reads only its own database.
        let live_diff = crate::procdiff::has_matrix(name)
            || crate::netdiff::has_matrix(name)
            || crate::locatediff::has_matrix(name);
        if c.skip_gnu
            && !native
            && !live_diff
            && (suite == "text" || (suite == "errors" && !gvnix_only_error))
        {
            bail!(
                "{}: case `{}`: skip_gnu is not allowed in the `{suite}` suite",
                p.display(),
                c.id
            );
        }
    }
    Ok((f, text))
}

/// Core features a case needs (matched against `gvnix --gvnix-capabilities`).
pub fn required_caps(c: &Case) -> Vec<&'static str> {
    let mut v = Vec::new();
    if c.pipeline.is_some() {
        v.push("run");
    }
    if c.describe.is_some() {
        v.push("describe");
    }
    if c.actions.is_some() {
        v.push("actions");
    }
    if c.env
        .as_ref()
        .is_some_and(|e| e.contains_key("GVNIX_TEST_POLICY"))
    {
        v.push("auth");
    }
    let text = format!(
        "{} {}",
        c.args.clone().unwrap_or_default().join(" "),
        c.pipeline.clone().unwrap_or_default()
    );
    for (pat, cap) in [
        ("--sql", "sql"),
        ("--select", "select"),
        ("--emit", "emit"),
        ("--in ", "in"),
        ("--out_", "route"),
        ("--err_", "route"),
        ("--port", "route"),
        ("--routes", "route"),
        ("--explain", "explain"),
        ("--dry-run", "explain"),
    ] {
        if text.contains(pat) && !v.contains(&cap) {
            v.push(cap);
        }
    }
    if let Value::Mapping(m) = &c.expect {
        if (m.contains_key("rows") || m.contains_key("absent")) && !v.contains(&"emit") {
            v.push("emit");
        }
        if m.contains_key("present") && !v.contains(&"describe") {
            v.push("describe");
        }
    }
    v
}

fn bytes_of(v: &Value, base: &Path) -> Result<Option<Vec<u8>>> {
    Ok(match v {
        Value::Null => None,
        Value::String(s) => Some(s.as_bytes().to_vec()),
        Value::Mapping(m) => {
            if let Some(h) = m.get("hex").or(m.get("bytes_hex")).and_then(Value::as_str) {
                Some(unhex(h)?)
            } else if let Some(f) = m.get("file").and_then(Value::as_str) {
                let p = resolve_data_file(f, base);
                Some(std::fs::read(&p).with_context(|| format!("reading {}", p.display()))?)
            } else if let Some(c) = m.get("corpus").and_then(Value::as_str) {
                Some(std::fs::read(crate::corpus::path(c)?)?)
            } else {
                bail!(
                    "unsupported byte spec {v:?} (use a string, {{hex}}, {{file}}, or {{corpus}})"
                )
            }
        }
        other => Some(
            serde_norway::to_string(other)?
                .trim_end()
                .as_bytes()
                .to_vec(),
        ),
    })
}

fn resolve_data_file(f: &str, base: &Path) -> PathBuf {
    if let Some(rest) = f.strip_prefix("corpus/") {
        return ws::root().join("tests/corpus").join(rest);
    }
    base.join(f)
}

pub fn unhex(h: &str) -> Result<Vec<u8>> {
    let h: String = h.chars().filter(|c| !c.is_whitespace()).collect();
    if h.len() % 2 != 0 {
        bail!("odd-length hex");
    }
    (0..h.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&h[i..i + 2], 16).map_err(Into::into))
        .collect()
}

fn copy_tree(src: &Path, dst: &Path) -> Result<()> {
    std::fs::create_dir_all(dst)?;
    for e in std::fs::read_dir(src)? {
        let e = e?;
        let (from, to) = (e.path(), dst.join(e.file_name()));
        let t = e.file_type()?;
        if t.is_symlink() {
            let target = std::fs::read_link(&from)?;
            crate::platform::symlink(&target.to_string_lossy(), &to)?;
        } else if t.is_dir() {
            copy_tree(&from, &to)?;
        } else {
            std::fs::copy(&from, &to)?;
        }
    }
    Ok(())
}

/// Creates the case's `files:` in `dir`.
pub fn materialize(dir: &Path, files: Option<&Mapping>, base: &Path) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    let Some(files) = files else { return Ok(()) };
    // fixture contents may name the running user and the disk (`ubuntu:x:{uid}:{gid}:…` in
    // a fake user list): filled in for whoever runs (docs/12 §2 rule 1a)
    let id = crate::ident::Ident::of(dir);
    let put = |p: &Path, b: Vec<u8>| std::fs::write(p, crate::ident::subst(&b, &id));
    // `mtime: <epoch seconds>` on any entry (`"."` is the case directory): applied after
    // everything exists, deepest first, so creating a child cannot change a directory's time
    let mut times: Vec<(std::path::PathBuf, i64)> = Vec::new();
    // a directory's `mode` is set last, after its entries exist (`{dir: true, mode: "0000"}`)
    let mut dir_modes: Vec<(std::path::PathBuf, u32)> = Vec::new();
    for (k, v) in files {
        let rel = k.as_str().context("file names must be strings")?;
        let p = dir.join(rel);
        if let Value::Mapping(m) = v
            && let Some(t) = m.get("mtime")
        {
            let secs = t
                .as_i64()
                .with_context(|| format!("{rel}: mtime must be epoch seconds"))?;
            times.push((p.clone(), secs));
        }
        if rel == "." {
            continue;
        }
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d)?;
        }
        match v {
            Value::Mapping(m) if m.get("dir").and_then(Value::as_bool) == Some(true) => {
                std::fs::create_dir_all(&p)?;
                if let Some(mode) = m.get("mode") {
                    dir_modes.push((p.clone(), octal(mode)?));
                }
            }
            // `{tree: DIR}`: a copy of a fixture directory (relative to the case file's
            // directory; symbolic links copied as links), e.g. a `/proc` tree for
            // `GVNIX_TEST_PROC` (M5.5)
            Value::Mapping(m) if m.contains_key("tree") => {
                let src = m
                    .get("tree")
                    .and_then(Value::as_str)
                    .with_context(|| format!("{rel}: tree must be a path"))?;
                copy_tree(&resolve_data_file(src, base), &p)
                    .with_context(|| format!("{rel}: copying the tree {src}"))?;
            }
            Value::Mapping(m) if m.contains_key("symlink") => crate::platform::symlink(
                m.get("symlink").and_then(Value::as_str).unwrap_or(""),
                &p,
            )?,
            // `{hardlink: TARGET}`: TARGET is relative to the case directory (not to the
            // link's own directory, unlike a symlink) and must be an earlier entry
            Value::Mapping(m) if m.contains_key("hardlink") => {
                let target = m
                    .get("hardlink")
                    .and_then(Value::as_str)
                    .with_context(|| format!("{rel}: hardlink must be a path"))?;
                std::fs::hard_link(dir.join(target), &p)
                    .with_context(|| format!("{rel}: hardlink to {target} (list it first)"))?;
            }
            Value::Mapping(m) if m.contains_key("content") || m.contains_key("mode") => {
                let content =
                    bytes_of(m.get("content").unwrap_or(&Value::Null), base)?.unwrap_or_default();
                put(&p, content)?;
                if let Some(mode) = m.get("mode") {
                    crate::platform::set_mode(&p, octal(mode)?)?;
                }
            }
            Value::Mapping(m) if m.contains_key("mtime") => {
                // `{file: …, mtime: …}` (or hex/corpus): the bytes, not an empty file
                let spec = ["file", "hex", "bytes_hex", "corpus"]
                    .iter()
                    .any(|k| m.contains_key(*k));
                let content = if spec { bytes_of(v, base)? } else { None };
                put(&p, content.unwrap_or_default())?;
            }
            other => put(&p, bytes_of(other, base)?.unwrap_or_default())?,
        }
    }
    times.sort_by_key(|(p, _)| std::cmp::Reverse(p.components().count()));
    for (p, secs) in times {
        crate::platform::set_mtime(&p, secs)?;
    }
    dir_modes.sort_by_key(|(p, _)| std::cmp::Reverse(p.components().count()));
    for (p, mode) in dir_modes {
        crate::platform::set_mode(&p, mode)?;
    }
    Ok(())
}

/// A `mode:` value: an octal string (`"0755"`, `"0o755"`) or a number written in octal.
fn octal(v: &Value) -> Result<u32> {
    let s = match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => bail!("mode must be an octal string like \"0644\""),
    };
    Ok(u32::from_str_radix(s.trim_start_matches("0o"), 8)?)
}

fn env_of(c: &Case) -> Vec<(String, String)> {
    c.env
        .as_ref()
        .map(|m| {
            m.iter()
                .filter_map(|(k, v)| {
                    let v = match v {
                        Value::String(s) => s.clone(),
                        other => serde_norway::to_string(other).ok()?.trim().to_string(),
                    };
                    Some((k.as_str()?.to_string(), v))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The gvnix argv of a case.
pub fn gvnix_argv(applet: &str, c: &Case) -> Result<Vec<String>> {
    let mut v = vec!["gvnix".to_string()];
    if let Some(p) = &c.pipeline {
        // B11 (M7, ADR 0007): shell mode runs pipeline cases under `gvnix sh -c` (brush with
        // applets: a worker per applet pipeline) instead of `gvnix run`.
        if shell_mode() {
            v.extend([
                "sh".to_string(),
                "-c".to_string(),
                crate::corpus::expand(p)?,
            ]);
        } else {
            v.extend(["run".to_string(), crate::corpus::expand(p)?]);
        }
    } else if let Some(d) = &c.describe {
        v.extend(["describe".to_string(), applet.to_string()]);
        v.extend(d.iter().cloned());
    } else if let Some(a) = &c.actions {
        v.extend(["actions".to_string(), applet.to_string()]);
        v.extend(a.iter().cloned());
    } else {
        v.push(applet.to_string());
        for a in c.args.clone().unwrap_or_default() {
            v.push(crate::corpus::expand(&a)?);
        }
    }
    Ok(v)
}

/// The GNU argv of a case, or None when it has no GNU equivalent.
pub fn gnu_argv(gnu_cmd: &str, c: &Case) -> Result<Option<Vec<String>>> {
    if c.skip_gnu || c.describe.is_some() || c.actions.is_some() {
        return Ok(None);
    }
    if let Some(p) = &c.pipeline {
        return Ok(Some(vec![
            "sh".into(),
            "-c".into(),
            crate::corpus::expand(p)?,
        ]));
    }
    let mut v = vec![gnu_cmd.to_string()];
    for a in c.args.clone().unwrap_or_default() {
        v.push(crate::corpus::expand(&a)?);
    }
    Ok(Some(v))
}

pub fn job_for(dir: &Path, argv: Vec<String>, c: &Case, base: &Path) -> Result<Job> {
    // a case's arguments, stdin and environment may name the running user and the disk
    // too (`chown {uid}:{gid} f`: "to myself"; docs/12 §2 rule 1)
    let id = crate::ident::Ident::of(dir);
    let argv = argv
        .iter()
        .map(|a| crate::ident::subst_str(a, &id))
        .collect();
    let env = env_of(c)
        .into_iter()
        .map(|(k, v)| (k, crate::ident::subst_str(&v, &id)))
        .collect();
    anyhow::ensure!(
        !c.pty || c.skip_gnu,
        "{}: a `pty: true` case is `skip_gnu` (compare with GNU in tests/procdiff.yaml)",
        c.id
    );
    Ok(Job {
        dir: dir.to_path_buf(),
        argv,
        stdin: bytes_of(&c.stdin, base)?.map(|b| crate::ident::subst(&b, &id)),
        env,
        timeout_ms: c.timeout_ms.unwrap_or(30_000),
        signal_after_ms: c.signal.as_ref().map(|s| s.after_ms),
        max_stdout: None,
        during: during_of(c, base)?,
        pty: c.pty,
    })
}

/// A fresh, empty directory on tmpfs for one case's `TMPDIR` (`tmp: tmpfs`).
fn tmpfs_dir(name: &str, i: usize) -> Result<std::path::PathBuf> {
    let shm = Path::new("/dev/shm");
    anyhow::ensure!(
        cfg!(target_os = "linux") && shm.is_dir(),
        "tmp: tmpfs needs /dev/shm (Linux)"
    );
    let d = shm.join(format!("gvnix-golden-{}-{name}-c{i}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir(&d)?;
    Ok(d)
}

fn not_recorded(e: &Value) -> bool {
    match e {
        Value::Null => true,
        Value::Mapping(m) => {
            m.is_empty()
                || (m.len() == 1
                    && m.get("recorded_from_gnu").and_then(Value::as_bool) == Some(true))
        }
        _ => false,
    }
}

/// Where two outputs part: both lengths and the first differing byte, with a little of each
/// side from there. The 400-character heads of a large output are often equal (a 1.2 MB
/// stream that differs at its end), so the summary line has to say where.
fn first_diff(want: &[u8], got: &[u8]) -> String {
    let at = want
        .iter()
        .zip(got)
        .position(|(a, b)| a != b)
        .unwrap_or(want.len().min(got.len()));
    let ctx = |b: &[u8]| {
        let lo = at.saturating_sub(40);
        let hi = (at + 40).min(b.len());
        format!("{:?}", String::from_utf8_lossy(&b[lo.min(hi)..hi]))
    };
    format!(
        "{} vs {} bytes, first difference at byte {at}: {} vs {}",
        want.len(),
        got.len(),
        ctx(want),
        ctx(got)
    )
}

fn show_bytes(b: &[u8]) -> String {
    let s = String::from_utf8_lossy(b);
    let s: String = s.chars().take(400).collect();
    format!("{s:?}")
}

/// Compares an outcome with `expect`. `dir` is the work dir (for `files:` and `<tmp>`).
pub fn compare(
    applet: &str,
    c: &Case,
    out: &Outcome,
    dir: &Path,
    base: &Path,
) -> Result<Vec<String>> {
    let mut fails = Vec::new();
    let Value::Mapping(e) = &c.expect else {
        bail!("expect must be a mapping")
    };
    // A key the checks below do not read would make its case pass without checking it.
    const KEYS: &[&str] = &[
        "absent",
        "actions",
        "code",
        "files",
        "literal",
        "max_ms",
        "max_rss_growth_mib",
        "output",
        "present",
        "recorded_from_gnu",
        "rows",
        "schema",
        "stderr",
        "stderr_absent",
        "stderr_contains",
        "stdout",
        "stdout_regex",
        "stdout_unordered",
        "timed_out",
        "unordered",
    ];
    for k in e.keys() {
        let k = k.as_str().unwrap_or_default();
        if !KEYS.contains(&k) {
            bail!(
                "case `{}`: unknown expect key `{k}` (known: {})",
                c.id,
                KEYS.join(", ")
            );
        }
    }
    let stderr = exec::normalize_stderr(&out.stderr, &[applet, "gvnix"], &[dir]);
    // `{uid}` `{gid}` `{dev}` … in an expectation are this run's (docs/12 §2 rule 1);
    // `literal: true` keeps a case's numbers as they are
    let id = crate::ident::Ident::of(dir);
    let literal = e.get("literal").and_then(Value::as_bool) == Some(true);
    let sub = |b: Vec<u8>| {
        if literal {
            b
        } else {
            crate::ident::subst(&b, &id)
        }
    };
    // `stdout_unordered: true`: output in a directory's listing order, which is the file
    // system's (GNU's too), is compared as a set of lines (docs/12 §2 rule 1b)
    let unordered_out = e.get("stdout_unordered").and_then(Value::as_bool) == Some(true);
    let lines_sorted = |b: &[u8]| {
        let mut v: Vec<&[u8]> = b.split_inclusive(|&c| c == b'\n').collect();
        v.sort();
        v.concat()
    };
    // `timed_out: true`: the command is meant to run until `timeout_ms` kills it (`tail -f`);
    // what it wrote by then is compared, and its code is the timeout's 124.
    let want_timeout = e.get("timed_out").and_then(Value::as_bool) == Some(true);
    if want_timeout && !out.timed_out {
        fails.push(format!(
            "ended before the timeout ({} ms) it was expected to run into",
            c.timeout_ms.unwrap_or(30_000)
        ));
    }
    if out.outlived {
        fails.push(format!(
            "the command exited, but its output stayed open until the timeout ({} ms): a \
             process it started outlived it (killed with the case's process group)",
            c.timeout_ms.unwrap_or(30_000)
        ));
    }
    if out.timed_out && !want_timeout {
        fails.push(format!(
            "timed out after {} ms",
            c.timeout_ms.unwrap_or(30_000)
        ));
    }
    if let Some(v) = e.get("stdout") {
        let want = sub(bytes_of(v, base)?.unwrap_or_default());
        let differs = if unordered_out {
            lines_sorted(&want) != lines_sorted(&out.stdout)
        } else {
            want != out.stdout
        };
        if differs {
            fails.push(format!(
                "stdout differs: {}\n    want {}\n    got  {}",
                first_diff(&want, &out.stdout),
                show_bytes(&want),
                show_bytes(&out.stdout)
            ));
        }
    }
    // output that is random in part (`mktemp`): the whole of stdout must match the regex
    if let Some(re) = e.get("stdout_regex").and_then(Value::as_str) {
        let re = if literal {
            re.to_string()
        } else {
            crate::ident::subst_str(re, &id)
        };
        let r = regex::bytes::Regex::new(&format!("^(?:{re})$"))
            .with_context(|| format!("case `{}`: bad stdout_regex", c.id))?;
        if !r.is_match(&out.stdout) {
            fails.push(format!(
                "stdout does not match /{re}/: got {}",
                show_bytes(&out.stdout)
            ));
        }
    }
    // a part of the (normalised) stderr, where the rest varies (`after 0 ms`)
    if let Some(want) = e.get("stderr_contains").and_then(Value::as_str) {
        let w = want.as_bytes();
        if !stderr.windows(w.len().max(1)).any(|x| x == w) {
            fails.push(format!(
                "stderr does not contain {}: got {}",
                show_bytes(w),
                show_bytes(&stderr)
            ));
        }
    }
    // a value that must appear in neither output, raw (a secret: the canary of
    // docs/13-curl.md §5)
    if let Some(bad) = e.get("stderr_absent").and_then(Value::as_str) {
        let b = bad.as_bytes();
        for (what, got) in [("stderr", &out.stderr), ("stdout", &out.stdout)] {
            if !b.is_empty() && got.windows(b.len()).any(|x| x == b) {
                fails.push(format!(
                    "{what} contains {}, which must not appear",
                    show_bytes(b)
                ));
            }
        }
    }
    if let Some(v) = e.get("stderr") {
        let want = sub(bytes_of(v, base)?.unwrap_or_default());
        if want != stderr {
            fails.push(format!(
                "stderr differs:\n    want {}\n    got  {}",
                show_bytes(&want),
                show_bytes(&stderr)
            ));
        }
    }
    if let Some(v) = e.get("code") {
        let want = v.as_i64().context("code must be an integer")?;
        if want != i64::from(out.code) {
            fails.push(format!(
                "exit code: want {want}, got {} (stderr {})",
                out.code,
                show_bytes(&stderr)
            ));
        }
    }
    if let Some(Value::Mapping(files)) = e.get("files") {
        for (k, v) in files {
            let rel = k.as_str().unwrap_or("");
            let want = sub(bytes_of(v, base)?.unwrap_or_default());
            match std::fs::read(dir.join(rel)) {
                Ok(got) if got == want => {}
                Ok(got) => fails.push(format!(
                    "file {rel}: want {}, got {}",
                    show_bytes(&want),
                    show_bytes(&got)
                )),
                Err(_) => fails.push(format!("file {rel} was not created")),
            }
        }
    }
    if let Some(limit) = e.get("max_rss_growth_mib").and_then(Value::as_u64) {
        let base = release_bin().ok().and_then(|b| rss_baseline_of(&b, true));
        match (out.max_rss_kib, base) {
            (Some(peak), Some(base)) => {
                let growth = peak.saturating_sub(base);
                if growth > limit * 1024 {
                    fails.push(format!(
                        "peak RSS grew by {} MiB (peak {peak} KiB, baseline {base} KiB), limit {limit} MiB",
                        growth / 1024
                    ));
                }
            }
            _ => fails.push("peak RSS could not be measured on this host".into()),
        }
    }
    if let Some(v) = e.get("max_ms").and_then(Value::as_u64)
        && out.ms > u128::from(v)
    {
        fails.push(format!("took {} ms, limit {v} ms", out.ms));
    }
    if let Some(Value::Sequence(rows)) = e.get("rows") {
        let got: Vec<serde_json::Value> = String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(serde_json::from_str)
            .collect::<std::result::Result<_, _>>()
            .context("stdout is not JSONL")?;
        let unordered = e.get("unordered").and_then(Value::as_bool).unwrap_or(false);
        let want: Vec<serde_json::Value> = rows
            .iter()
            .map(serde_json::to_value)
            .collect::<std::result::Result<Vec<_>, _>>()?
            .into_iter()
            .map(|r| if literal { r } else { subst_json(r, &id) })
            .collect();
        if !rows_match(&want, &got, unordered) {
            fails.push(format!("rows differ:\n    want {want:?}\n    got  {got:?}"));
        }
        if let Some(Value::Sequence(absent)) = e.get("absent") {
            for a in absent.iter().filter_map(Value::as_str) {
                if got.iter().any(|r| r.get(a).is_some()) {
                    fails.push(format!("field `{a}` must be absent"));
                }
            }
        }
    }
    // a describe case's fields (`gvnix explain --describe` JSON); `schema` and `output` were
    // accepted and not checked before 2026-12-07
    for key in ["present", "actions", "schema", "output"] {
        if let Some(v) = e.get(key) {
            let want = serde_json::to_value(v)?;
            let got: serde_json::Value =
                serde_json::from_slice(&out.stdout).unwrap_or(serde_json::Value::Null);
            let mut got = got.get(key).cloned().unwrap_or(got);
            // `schema: {id, fields: [name, …]}` names the fields; compare the names, in order
            if key == "schema"
                && want["fields"]
                    .as_array()
                    .is_some_and(|f| f.iter().all(serde_json::Value::is_string))
                && let Some(fields) = got.get_mut("fields").and_then(|f| f.as_array_mut())
            {
                for f in fields.iter_mut() {
                    *f = f.get("name").cloned().unwrap_or(serde_json::Value::Null);
                }
            }
            if want != got {
                fails.push(format!("{key}: want {want}, got {got}"));
            }
        }
    }
    Ok(fails)
}

/// [`crate::ident::subst`] on every string of a row (`"old_owner": "{uid}"`).
fn subst_json(v: serde_json::Value, id: &crate::ident::Ident) -> serde_json::Value {
    use serde_json::Value as J;
    match v {
        J::String(s) => J::String(crate::ident::subst_str(&s, id)),
        J::Array(a) => J::Array(a.into_iter().map(|x| subst_json(x, id)).collect()),
        J::Object(o) => J::Object(o.into_iter().map(|(k, x)| (k, subst_json(x, id))).collect()),
        other => other,
    }
}

/// Fixtures are made under the reference container's umask, whatever umask xtask runs with
/// (docs/12 §2 rule 2: 0002 in a shell, 0022 under systemd gave 664 vs 644 fixtures).
pub fn fixture_umask() {
    #[cfg(unix)]
    // SAFETY: umask(2) cannot fail; xtask creates fixtures only after this.
    unsafe {
        libc::umask(exec::REF_UMASK);
    }
}

/// Whether a case bounds memory: it runs the release binary.
fn memory_case(c: &Case) -> bool {
    matches!(&c.expect, Value::Mapping(e) if e.contains_key("max_rss_growth_mib"))
}

/// The release binary, built once per run (cargo reuses it for G10 and the release smoke).
fn release_bin() -> Result<PathBuf> {
    static R: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    if let Some(r) = R.get() {
        return Ok(r.clone());
    }
    let r = ws::gvnix_bin_release()?;
    let _ = R.set(r.clone());
    Ok(r)
}

/// Peak RSS of the debug `gvnix --version` (the edge suite's huge-argument bound).
pub(crate) fn rss_baseline_kib() -> Option<u64> {
    rss_baseline_of(&ws::gvnix_bin().ok()?, false)
}

/// Peak RSS of `bin --version`: what "growth" is measured from, for that binary.
fn rss_baseline_of(bin: &Path, release: bool) -> Option<u64> {
    static B: [std::sync::OnceLock<Option<u64>>; 2] =
        [std::sync::OnceLock::new(), std::sync::OnceLock::new()];
    *B[usize::from(release)].get_or_init(|| {
        let dir = tempfile::tempdir().ok()?;
        let job = Job {
            dir: dir.path().to_path_buf(),
            argv: vec!["gvnix".into(), "--version".into()],
            stdin: None,
            env: Vec::new(),
            timeout_ms: 30_000,
            signal_after_ms: None,
            max_stdout: None,
            during: Vec::new(),
            pty: false,
        };
        exec::run_host(&job, bin).ok()?.max_rss_kib
    })
}

fn rows_match(want: &[serde_json::Value], got: &[serde_json::Value], unordered: bool) -> bool {
    if want.len() != got.len() {
        return false;
    }
    let sub = |w: &serde_json::Value, g: &serde_json::Value| match (w.as_object(), g.as_object()) {
        (Some(w), Some(g)) => w.iter().all(|(k, v)| g.get(k) == Some(v)),
        _ => w == g,
    };
    if unordered {
        let mut used = vec![false; got.len()];
        want.iter().all(|w| {
            got.iter().enumerate().any(|(i, g)| {
                if !used[i] && sub(w, g) {
                    used[i] = true;
                    true
                } else {
                    false
                }
            })
        })
    } else {
        want.iter().zip(got).all(|(w, g)| sub(w, g))
    }
}

#[derive(Default)]
pub struct RunOpts {
    pub only: Vec<String>,
    /// Extra environment for every gvnix run (not for GNU), e.g. `GVNIX_TEST_FORCE_ROWS=1`.
    pub env: Vec<(String, String)>,
}

/// B11 (M7, ADR 0007): pipeline cases under `gvnix sh` instead of `gvnix run`; set by CI's
/// shell step, or `GVNIX_GOLDEN_SHELL=1` on the command line.
static SHELL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn set_shell(on: bool) {
    SHELL.store(on, std::sync::atomic::Ordering::Relaxed);
}

fn shell_mode() -> bool {
    SHELL.load(std::sync::atomic::Ordering::Relaxed)
        || std::env::var_os("GVNIX_GOLDEN_SHELL").is_some_and(|v| v == "1")
}

/// Applets named like a brush builtin (`brush-builtins` `factory.rs`, BashMode): in a shell
/// the builtin runs, as in bash (owner, 2026-12-02: brush's behaviour stands).
const SHELL_BUILTINS: &[&str] = &["echo", "false", "kill", "printf", "pwd", "test", "true"];

/// Why a case does not apply under `gvnix sh`, if it does not.
fn shell_skip(applet: &str, c: &Case) -> Option<String> {
    if SHELL_BUILTINS.contains(&applet) {
        return Some(format!(
            "under gvnix sh, `{applet}` is the shell's builtin (as in bash)"
        ));
    }
    if c.id.ends_with("-panic-isolation") {
        return Some(
            "under gvnix sh, $? is the last stage's status (the panic's 70 is in PIPESTATUS)"
                .to_string(),
        );
    }
    None
}

/// Runs one suite; returns per-case results.
pub fn run_suite(name: &str, suite: &str, opts: &RunOpts) -> Result<Vec<CaseResult>> {
    if suite == "edge" {
        let mut r = run_suite_file(name, suite, opts)?;
        r.extend(crate::edge::run_generated(name)?);
        return Ok(r);
    }
    run_suite_file(name, suite, opts)
}

fn run_suite_file(name: &str, suite: &str, opts: &RunOpts) -> Result<Vec<CaseResult>> {
    fixture_umask();
    let (file, _) = load(name, suite)?;
    let base = suite_path(name, suite)
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_default();
    let caps = ws::capabilities()?;
    let bin = ws::gvnix_bin()?;
    // A case that bounds memory (`max_rss_growth_mib`) pushes a large corpus through gvnix:
    // it runs the release binary, the one that ships, as G10 does (10-40x faster than the
    // debug build, docs/06 §4.2); its growth is measured from the release `--version`.
    let release = file
        .cases
        .iter()
        .any(memory_case)
        .then(release_bin)
        .transpose()?;
    let gnu_cmd = Spec::load(name).ok().and_then(|s| s.gnu_command());
    let mut results = Vec::new();
    let scratch = exec::scratch(&format!("golden-{name}-"))?;
    let mut live_gnu: Vec<(usize, Job, PathBuf)> = Vec::new();
    for (i, c) in file.cases.iter().enumerate() {
        if !opts.only.is_empty() && !opts.only.contains(&c.id) {
            continue;
        }
        if let Some(bad) = c
            .not_for_store
            .iter()
            .find(|b| !["memory", "spill", "sqlite", "auto"].contains(&b.as_str()))
        {
            results.push(CaseResult {
                id: c.id.clone(),
                verdict: Verdict::Fail(vec![format!("not_for_store: unknown backend '{bad}'")]),
            });
            continue;
        }
        if shell_mode()
            && c.pipeline.is_some()
            && let Some(why) = shell_skip(name, c)
        {
            results.push(CaseResult {
                id: c.id.clone(),
                verdict: Verdict::Skip(why),
            });
            continue;
        }
        if let Some(st) = exec::STORE.get()
            && c.not_for_store.iter().any(|b| b == st)
        {
            results.push(CaseResult {
                id: c.id.clone(),
                verdict: Verdict::Skip(format!("does not apply to --store {st}")),
            });
            continue;
        }
        let missing: Vec<&str> = required_caps(c)
            .into_iter()
            .filter(|k| !caps.iter().any(|x| x == k))
            .collect();
        if !missing.is_empty() {
            results.push(CaseResult {
                id: c.id.clone(),
                verdict: Verdict::Skip(format!("core not ready: needs {}", missing.join(", "))),
            });
            continue;
        }
        let live = (c.live || (suite == "pipeline" && not_recorded(&c.expect))) && !c.skip_gnu;
        if not_recorded(&c.expect) && !live {
            let how = if c.skip_gnu {
                "write the expectation (skip_gnu case; reviewed by Claude)"
            } else {
                "run --record-from-gnu"
            };
            results.push(CaseResult {
                id: c.id.clone(),
                verdict: Verdict::Fail(vec![format!("expect not recorded yet: {how}")]),
            });
            continue;
        }
        let dir = scratch.path().join(format!("c{i}"));
        materialize(&dir, c.files.as_ref(), &base)?;
        let mut job = job_for(&dir, gvnix_argv(name, c)?, c, &base)?;
        job.env.extend(opts.env.iter().cloned());
        let tmpfs = match c.tmp.as_deref() {
            None => None,
            Some("tmpfs") => {
                let d = tmpfs_dir(name, i)?;
                job.env.push(("TMPDIR".into(), d.display().to_string()));
                Some(d)
            }
            Some(other) => bail!("{}: case `{}`: tmp: `{other}` (only `tmpfs`)", name, c.id),
        };
        let t0 = std::time::Instant::now();
        let case_bin = match &release {
            Some(r) if memory_case(c) => r,
            _ => &bin,
        };
        let out = exec::run_host(&job, case_bin);
        let took = t0.elapsed().as_secs_f64();
        if took >= 2.0 {
            // a slow case is a fixed wait or a timeout to look at (docs/10, CI time)
            println!("   slow: {name} {suite} {}: {took:.1} s", c.id);
        }
        // what is left in the case's TMPDIR fails it, whatever else it did
        let left = match &tmpfs {
            Some(d) => {
                let names: Vec<String> = std::fs::read_dir(d)
                    .map(|it| {
                        it.filter_map(|e| e.ok())
                            .map(|e| e.file_name().to_string_lossy().into_owned())
                            .collect()
                    })
                    .unwrap_or_default();
                let _ = std::fs::remove_dir_all(d);
                names
            }
            None => Vec::new(),
        };
        let out = out?;
        if !left.is_empty() {
            results.push(CaseResult {
                id: c.id.clone(),
                verdict: Verdict::Fail(vec![format!(
                    "temporary files left in TMPDIR: {}",
                    left.join(", ")
                )]),
            });
            continue;
        }
        if live {
            // Compare with the bash + GNU pipeline instead of a recorded expectation.
            let gdir = scratch.path().join(format!("g{i}"));
            materialize(&gdir, c.files.as_ref(), &base)?;
            if let Some(argv) = gnu_argv(gnu_cmd.as_deref().unwrap_or(name), c)? {
                live_gnu.push((results.len(), job_for(&gdir, argv, c, &base)?, dir.clone()));
            }
            results.push(CaseResult {
                id: c.id.clone(),
                verdict: Verdict::Pass,
            });
            // Stash the gvnix outcome in the job dir for the comparison below.
            std::fs::write(dir.join(".gvnix-out"), &out.stdout)?;
            std::fs::write(
                dir.join(".gvnix-err"),
                exec::normalize_stderr(&out.stderr, &[name, "gvnix"], &[&dir]),
            )?;
            std::fs::write(dir.join(".gvnix-code"), out.code.to_string())?;
            continue;
        }
        let fails = compare(name, c, &out, &dir, &base)?;
        let verdict = if fails.is_empty() {
            Verdict::Pass
        } else {
            Verdict::Fail(fails)
        };
        results.push(CaseResult {
            id: c.id.clone(),
            verdict,
        });
    }
    if !live_gnu.is_empty() {
        let jobs: Vec<Job> = live_gnu.iter().map(|(_, j, _)| j.clone()).collect();
        let outs = exec::run_container(scratch.path(), &jobs, Side::Gnu, None)?;
        for ((idx, job, udir), g) in live_gnu.iter().zip(outs) {
            let gerr = exec::normalize_stderr(
                &g.stderr,
                &["sh", gnu_cmd.as_deref().unwrap_or(name)],
                &[Path::new(&format!(
                    "/work/{}",
                    job.dir
                        .file_name()
                        .map(|f| f.to_string_lossy().into_owned())
                        .unwrap_or_default()
                ))],
            );
            let uout = std::fs::read(udir.join(".gvnix-out"))?;
            let uerr = std::fs::read(udir.join(".gvnix-err"))?;
            let ucode: i32 = std::fs::read_to_string(udir.join(".gvnix-code"))?
                .trim()
                .parse()?;
            let mut f = Vec::new();
            if uout != g.stdout {
                f.push(format!(
                    "stdout differs from bash+GNU: {}\n    gnu  {}\n    gvnix {}",
                    first_diff(&g.stdout, &uout),
                    show_bytes(&g.stdout),
                    show_bytes(&uout)
                ));
            }
            if uerr != gerr {
                f.push(format!(
                    "stderr differs from bash+GNU:\n    gnu  {}\n    gvnix {}",
                    show_bytes(&gerr),
                    show_bytes(&uerr)
                ));
            }
            if ucode != g.code {
                f.push(format!(
                    "exit code differs from bash+GNU: gnu {}, gvnix {ucode}",
                    g.code
                ));
            }
            if !f.is_empty() {
                results[*idx].verdict = Verdict::Fail(f);
            }
        }
    }
    Ok(results)
}

/// Ids the spec card requires for `suite` that the YAML lacks.
pub fn missing_required(name: &str, suite: &str) -> Result<Vec<String>> {
    let Ok(spec) = Spec::load(name) else {
        return Ok(Vec::new());
    };
    let (file, _) = load(name, suite)?;
    Ok(spec
        .required_cases()
        .into_iter()
        .filter(|c| c.suite == suite)
        .filter(|c| !file.cases.iter().any(|x| x.id == c.id))
        .map(|c| c.id)
        .collect())
}

pub fn print_results(name: &str, suite: &str, results: &[CaseResult], missing: &[String]) -> bool {
    let (mut p, mut f, mut s) = (0, 0, 0);
    for r in results {
        match &r.verdict {
            Verdict::Pass => {
                p += 1;
                println!("  PASS {}", r.id);
            }
            Verdict::Skip(why) => {
                s += 1;
                println!("  SKIP {} ({why})", r.id);
            }
            Verdict::Fail(why) => {
                f += 1;
                println!("  FAIL {}", r.id);
                for w in why {
                    println!("       {w}");
                }
            }
        }
    }
    for m in missing {
        f += 1;
        println!("  FAIL {m} (required by the spec card, missing from {suite}.yaml)");
    }
    println!("golden {name} --suite {suite}: {p} passed, {f} failed, {s} skipped");
    f == 0
}

// ---------------------------------------------------------------------------------------
// Re-baselining and recording
// ---------------------------------------------------------------------------------------

fn bytes_value(b: &[u8]) -> Value {
    match std::str::from_utf8(b) {
        Ok(s) => Value::String(s.to_string()),
        Err(_) => {
            let mut m = Mapping::new();
            m.insert("hex".into(), Value::String(exec::hex(b)));
            Value::Mapping(m)
        }
    }
}

fn expect_from(out: &Outcome, stderr: Vec<u8>, keep: &Value) -> Value {
    let mut m = Mapping::new();
    // a case that checks its random stdout by pattern keeps the pattern only
    let by_regex = matches!(keep, Value::Mapping(k) if k.contains_key("stdout_regex"));
    if !by_regex {
        m.insert("stdout".into(), bytes_value(&out.stdout));
    }
    m.insert("stderr".into(), bytes_value(&stderr));
    m.insert("code".into(), Value::Number(out.code.into()));
    // the reference container's `timeout` exits 124 for a command it had to stop
    if out.timed_out || out.code == 124 {
        m.insert("timed_out".into(), Value::Bool(true));
    }
    if let Value::Mapping(old) = keep {
        for (k, v) in old {
            let k_s = k.as_str().unwrap_or("");
            if !["stdout", "stderr", "code", "recorded_from_gnu", "timed_out"].contains(&k_s) {
                m.insert(k.clone(), v.clone());
            }
        }
    }
    Value::Mapping(m)
}

/// `--update`: re-baseline cases from gvnix's own output. Claude only.
pub fn update(name: &str, suite: &str, only: &[String]) -> Result<()> {
    ws::refuse_for_qwen("golden --update")?;
    fixture_umask();
    let (file, mut text) = load(name, suite)?;
    let base = suite_path(name, suite)
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_default();
    let bin = ws::gvnix_bin()?;
    let scratch = exec::scratch("golden-update-")?;
    for (i, c) in file.cases.iter().enumerate() {
        if (!only.is_empty() && !only.contains(&c.id))
            || c.describe.is_some()
            || c.actions.is_some()
        {
            continue;
        }
        let dir = scratch.path().join(format!("c{i}"));
        materialize(&dir, c.files.as_ref(), &base)?;
        let mut out = exec::run_host(&job_for(&dir, gvnix_argv(name, c)?, c, &base)?, &bin)?;
        let mut err = exec::normalize_stderr(&out.stderr, &[name, "gvnix"], &[&dir]);
        // the running user's ids and disk, as tokens, as at recording (docs/12 §2 rule 1)
        let literal = matches!(&c.expect, Value::Mapping(m)
            if m.get("literal").and_then(Value::as_bool) == Some(true));
        if !literal {
            let id = crate::ident::Ident::of(&dir);
            out.stdout = crate::ident::tokenize(&out.stdout, &id);
            err = crate::ident::tokenize(&err, &id);
        }
        text = set_expect(&text, &c.id, &expect_from(&out, err, &c.expect))?;
        println!("updated {}", c.id);
    }
    std::fs::write(suite_path(name, suite), text)?;
    Ok(())
}

/// `--record-from-gnu <id>…`: record expectations by running the pinned GNU tool.
pub fn record_from_gnu(name: &str, suite: &str, ids: &[String]) -> Result<()> {
    fixture_umask();
    let (file, mut text) = load(name, suite)?;
    let base = suite_path(name, suite)
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_default();
    let spec = Spec::load(name)?;
    let gnu = spec
        .gnu_command()
        .context("gvnix-native applet: no GNU tool to record from (write a skip_gnu case)")?;
    let scratch = exec::scratch("golden-record-")?;
    let mut jobs = Vec::new();
    let mut cases = Vec::new();
    for (i, c) in file.cases.iter().enumerate() {
        if !ids.is_empty() && !ids.contains(&c.id) && !ids.iter().any(|x| x == "all") {
            continue;
        }
        let Some(argv) = gnu_argv(&gnu, c)? else {
            if !ids.is_empty() && ids.contains(&c.id) {
                bail!(
                    "case `{}` has no GNU equivalent (skip_gnu/describe/actions)",
                    c.id
                );
            }
            continue;
        };
        let dir = scratch.path().join(format!("c{i}"));
        materialize(&dir, c.files.as_ref(), &base)?;
        jobs.push(job_for(&dir, argv, c, &base)?);
        cases.push(c.clone());
    }
    for id in ids {
        if id != "all" && !file.cases.iter().any(|c| &c.id == id) {
            bail!("no case `{id}` in {suite}.yaml");
        }
    }
    let outs = exec::run_container(scratch.path(), &jobs, Side::Gnu, None)?;
    for ((c, job), mut out) in cases.iter().zip(&jobs).zip(outs) {
        // the recorder's ids and disk, as tokens (docs/12 §2 rule 1); not for `literal: true`
        let literal = matches!(&c.expect, Value::Mapping(m)
            if m.get("literal").and_then(Value::as_bool) == Some(true));
        let id = crate::ident::Ident::of(&job.dir);
        let tok = |b: &[u8]| {
            if literal {
                b.to_vec()
            } else {
                crate::ident::tokenize(b, &id)
            }
        };
        let raw_stdout = std::mem::take(&mut out.stdout);
        out.stdout = tok(&raw_stdout);
        // A number that only looks like an id (seq's 1000, a count equal to the device) is
        // turned into a token too, and then fails for every other user or disk (unexpand,
        // 2026-12-05: CI runs as uid 995 on another device): say so where it is recorded.
        if !literal && out.stdout != raw_stdout {
            let n = [
                "{uid}", "{gid}", "{dev}", "{devhex}", "{devmaj}", "{devmin}",
            ]
            .iter()
            .map(|t| {
                out.stdout
                    .windows(t.len())
                    .filter(|w| w == &t.as_bytes())
                    .count()
            })
            .sum::<usize>();
            println!(
                "note: {}: {n} number(s) in stdout recorded as id/device tokens ({{uid}}, {{dev}}, …); \
                 if they are not this user's ids or this disk's device, mark the case \
                 `literal: true` (docs/12 §2)",
                c.id
            );
        }
        let wd = format!(
            "/work/{}",
            job.dir
                .file_name()
                .map(|f| f.to_string_lossy().into_owned())
                .unwrap_or_default()
        );
        let err = tok(&exec::normalize_stderr(
            &out.stderr,
            &[gnu.as_str(), "sh"],
            &[Path::new(&wd)],
        ));
        let mut e = expect_from(&out, err, &c.expect);
        if !c.record_files.is_empty()
            && let Value::Mapping(m) = &mut e
        {
            let mut fm = Mapping::new();
            for f in &c.record_files {
                let b = std::fs::read(job.dir.join(f))
                    .with_context(|| format!("case `{}`: GNU did not write {f}", c.id))?;
                fm.insert(Value::String(f.clone()), bytes_value(&tok(&b)));
            }
            m.insert("files".into(), Value::Mapping(fm));
        }
        text = set_expect(&text, &c.id, &e)?;
        println!("recorded {} from GNU {gnu} (exit {})", c.id, out.code);
    }
    std::fs::write(suite_path(name, suite), text)?;
    Ok(())
}

/// Replaces (or adds) the `expect:` block of case `id`, keeping the rest of the file,
/// comments included, untouched.
pub fn set_expect(text: &str, id: &str, expect: &Value) -> Result<String> {
    let lines: Vec<&str> = text.lines().collect();
    let id_re = regex::Regex::new(&format!(r"^(\s*)- id:\s*{}\s*(#.*)?$", regex::escape(id)))?;
    let start = lines
        .iter()
        .position(|l| id_re.is_match(l))
        .with_context(|| format!("case `{id}` not found"))?;
    let indent = lines[start].len() - lines[start].trim_start().len();
    let field = indent + 2;
    let ind = |l: &str| l.len() - l.trim_start().len();
    let mut end = start + 1;
    while end < lines.len() {
        let l = lines[end];
        if !l.trim().is_empty() && ind(l) <= indent {
            break;
        }
        end += 1;
    }
    while end > start + 1 && lines[end - 1].trim().is_empty() {
        end -= 1;
    }
    let mut body = String::new();
    for l in serde_norway::to_string(expect)?.lines() {
        body.push_str(&" ".repeat(field + 2));
        body.push_str(l);
        body.push('\n');
    }
    let new_block = format!("{}expect:\n{body}", " ".repeat(field));
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    let mut replaced = false;
    while i < lines.len() {
        if i > start
            && i < end
            && !replaced
            && ind(lines[i]) == field
            && lines[i].trim_start().starts_with("expect:")
        {
            out.push(new_block.trim_end_matches('\n').to_string());
            i += 1;
            while i < end && (lines[i].trim().is_empty() || ind(lines[i]) > field) {
                i += 1;
            }
            replaced = true;
            continue;
        }
        if i == end && !replaced {
            out.push(new_block.trim_end_matches('\n').to_string());
            replaced = true;
        }
        out.push(lines[i].to_string());
        i += 1;
    }
    if !replaced {
        out.push(new_block.trim_end_matches('\n').to_string());
    }
    let mut s = out.join("\n");
    s.push('\n');
    serde_norway::from_str::<SuiteFile>(&s).context("set_expect produced invalid YAML")?;
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    const Y: &str = "# header comment\napplet: x\nsuite: text\ncases:\n  - id: a  # first\n    args: [\"-n\"]\n    expect: null\n  - id: b\n    args: []\n    expect:\n      stdout: \"old\\n\"\n      code: 1\n    tags: [t]\n  - id: c\n    args: []\n";

    #[test]
    fn set_expect_replaces_and_inserts_keeping_comments() {
        let mut m = Mapping::new();
        m.insert("stdout".into(), "x\ny\n".into());
        m.insert("code".into(), 0.into());
        let e = Value::Mapping(m);
        let s = set_expect(Y, "a", &e).unwrap();
        let s = set_expect(&s, "b", &e).unwrap();
        let s = set_expect(&s, "c", &e).unwrap();
        assert!(s.starts_with("# header comment\n"));
        assert!(s.contains("- id: a  # first"));
        let f: SuiteFile = serde_norway::from_str(&s).unwrap();
        for c in &f.cases {
            assert_eq!(c.expect, e, "{}\n{s}", c.id);
        }
        assert_eq!(f.cases[1].tags, vec!["t"]);
    }

    #[test]
    fn a_byte_spec_with_an_mtime_keeps_its_bytes() {
        let t = tempfile::tempdir().unwrap();
        std::fs::write(t.path().join("src"), b"abc").unwrap();
        let files: Mapping = serde_norway::from_str(
            "f: { file: src, mtime: 1766658600 }\nh: { hex: \"6869\", mtime: 1766658600 }\ne: { mtime: 1766658600 }",
        )
        .unwrap();
        let d = t.path().join("case");
        materialize(&d, Some(&files), t.path()).unwrap();
        assert_eq!(std::fs::read(d.join("f")).unwrap(), b"abc");
        assert_eq!(std::fs::read(d.join("h")).unwrap(), b"hi");
        assert_eq!(std::fs::read(d.join("e")).unwrap(), b"");
        let m = std::fs::metadata(d.join("f")).unwrap().modified().unwrap();
        assert_eq!(
            m.duration_since(std::time::UNIX_EPOCH).unwrap().as_secs(),
            1766658600
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_hardlink_entry_shares_the_inode_of_its_target() {
        use std::os::unix::fs::MetadataExt;
        let t = tempfile::tempdir().unwrap();
        let files: Mapping = serde_norway::from_str(
            "d/a: hello\nd/b: { hardlink: d/a }\ne/c: { hardlink: d/a, mtime: 1766658600 }",
        )
        .unwrap();
        let d = t.path().join("case");
        materialize(&d, Some(&files), t.path()).unwrap();
        let a = std::fs::metadata(d.join("d/a")).unwrap();
        for l in ["d/b", "e/c"] {
            let m = std::fs::metadata(d.join(l)).unwrap();
            assert_eq!((m.dev(), m.ino()), (a.dev(), a.ino()), "{l}");
        }
        assert_eq!(a.nlink(), 3);
        // a target that is not (yet) there is an error, not an empty file
        let bad: Mapping = serde_norway::from_str("x: { hardlink: nope }").unwrap();
        assert!(materialize(&t.path().join("bad"), Some(&bad), t.path()).is_err());
    }

    #[test]
    fn caps_for_cases() {
        let c: Case =
            serde_norway::from_str("id: x\nargs: [\"--sql\", \"WHERE a\"]\nexpect: {rows: []}")
                .unwrap();
        assert_eq!(required_caps(&c), vec!["sql", "emit"]);
        let c: Case = serde_norway::from_str("id: y\npipeline: \"cat a | cat\"").unwrap();
        assert_eq!(required_caps(&c), vec!["run"]);
    }

    #[test]
    fn hex_roundtrip() {
        assert_eq!(unhex("ff00 41").unwrap(), vec![0xff, 0, 0x41]);
        assert!(matches!(bytes_value(&[0xff]), Value::Mapping(_)));
    }

    #[test]
    fn rows_subset_match() {
        let w = vec![serde_json::json!({"name": "a"})];
        let g = vec![serde_json::json!({"name": "a", "size": 1})];
        assert!(rows_match(&w, &g, false));
        assert!(!rows_match(&w, &[], false));
    }

    /// `during:` changes the case dir while the command runs (`tail -f` goldens).
    #[cfg(unix)]
    #[test]
    fn during_steps_run_while_the_command_runs() {
        let c: Case = serde_norway::from_str(
            "id: d\nargs: []\nduring:\n  - {after_ms: 50, append: f, data: \"b\\n\"}\n  - {after_ms: 80, rename: f, to: g}\n  - {after_ms: 90, write: f, data: \"new\\n\"}\n",
        )
        .unwrap();
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("f"), b"a\n").unwrap();
        let mut job = job_for(d.path(), vec![], &c, d.path()).unwrap();
        assert_eq!(job.during.len(), 3);
        job.argv = vec!["sh".into(), "-c".into(), "sleep 0.4; cat g f".into()];
        // spawned directly, not through `xtask __rss` (absent from the test binary): a
        // signal time does that, and this one never comes
        job.signal_after_ms = Some(60_000);
        let out = exec::run_host(&job, Path::new("/bin/false")).unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout), "a\nb\nnew\n");
        let bad: Case =
            serde_norway::from_str("id: e\nduring:\n  - {after_ms: 5, truncate: f, remove: f}\n")
                .unwrap();
        assert!(during_of(&bad, d.path()).is_err());
    }

    /// The host side runs with the reference container's umask (chmod's
    /// CONTRACT_REQUEST §2), whatever the umask of the process running xtask.
    #[cfg(unix)]
    #[test]
    fn host_cases_run_with_the_reference_umask() {
        let c: Case = serde_norway::from_str("id: u\nargs: []\n").unwrap();
        let d = tempfile::tempdir().unwrap();
        let mut job = job_for(d.path(), vec![], &c, d.path()).unwrap();
        job.argv = vec![
            "sh".into(),
            "-c".into(),
            "umask; : > f; stat -c %a f".into(),
        ];
        job.signal_after_ms = Some(60_000); // spawned directly (see above)
        let out = exec::run_host(&job, Path::new("/bin/false")).unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout), "0022\n644\n");
    }
}
