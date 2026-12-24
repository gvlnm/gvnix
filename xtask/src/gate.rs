//! `gate <name>` (C0.7): runs G0–G12 in order and writes `target/gates/<name>.md`.

use crate::golden::{self, Verdict};
use crate::spec::Spec;
use crate::ws;
use anyhow::Result;
use std::fmt::Write as _;
use std::process::Command;

pub const CROSS_TARGETS: &[&str] = &[
    "x86_64-pc-windows-msvc",
    "x86_64-pc-windows-gnu",
    "aarch64-apple-darwin",
];

#[derive(Debug, Clone, PartialEq)]
pub enum Status {
    Pass,
    Fail,
    Skip,
    Pending,
    NotRun,
    /// Left to the deep stage (`--stage fast`): runs once per job (05 §CI stages).
    Deferred,
}

#[derive(Debug, Clone)]
pub struct GateResult {
    pub id: &'static str,
    pub name: &'static str,
    pub status: Status,
    pub detail: String,
}

pub const GATES: &[(&str, &str)] = &[
    ("G0", "Spec ready"),
    ("G1", "Build (Linux + Windows/macOS check)"),
    ("G2", "Lint & conventions"),
    ("G3", "Unit tests + coverage"),
    ("G4", "Golden (text)"),
    ("G5", "GNU & uutils compatibility"),
    ("G6", "Structured, SQL, routing"),
    ("G7", "Pipeline & threading"),
    ("G8", "Errors, exit codes, actions, auth"),
    ("G9", "Robustness & fuzz"),
    ("G10", "Performance & memory"),
    ("G11", "Docs"),
    ("G12", "Review (Claude)"),
];

type Outcome = (Status, String);

fn pass(d: impl Into<String>) -> Outcome {
    (Status::Pass, d.into())
}
fn fail(d: impl Into<String>) -> Outcome {
    (Status::Fail, d.into())
}

pub struct Opts {
    pub fuzz_secs: u64,
    pub sanitizer: String,
}

pub fn run_gate(name: &str, id: &str, o: &Opts) -> Result<Outcome> {
    Ok(match id {
        "G0" => g0(name)?,
        "G1" => g1(name)?,
        "G2" => g2(name)?,
        "G3" => g3(name)?,
        "G4" => suite_gate(name, "text", &[])?,
        "G5" => g5(name)?,
        "G6" => suite_gate(name, "structured", &["sql", "route"])?,
        "G7" => g7(name)?,
        "G8" => g8(name)?,
        "G9" => g9(name, o)?,
        "G10" => {
            let (ok, lines) = crate::tools::bench_summary(name)?;
            (
                if ok { Status::Pass } else { Status::Fail },
                lines.join("; "),
            )
        }
        "G11" => g11(name)?,
        "G12" => g12(name)?,
        _ => fail(format!("unknown gate {id}")),
    })
}

fn g0(name: &str) -> Result<Outcome> {
    let Ok(spec) = Spec::load(name) else {
        return Ok(fail(format!("no spec card docs/applets/{name}.md")));
    };
    let mut problems: Vec<String> = spec
        .missing_sections()
        .iter()
        .map(|s| format!("spec section `{s}` missing/empty"))
        .collect();
    for f in crate::lint::LAYOUT {
        if !ws::applet_dir(name).join(f).exists() {
            problems.push(format!("scaffold file {f} missing"));
        }
    }
    let intro = ws::introspect(&[name]);
    match intro {
        Ok(j) => {
            let m = &j[0];
            let want_kind = spec
                .get("Kind")
                .unwrap_or("")
                .split(['/', ' '])
                .next()
                .unwrap_or("")
                .to_string();
            let checks = [
                (
                    "gnu_ref",
                    spec.get("Compatible with").unwrap_or("").to_string(),
                ),
                ("kind", want_kind),
                ("bounded_memory", spec.bounded_memory().to_string()),
            ];
            for (k, want) in checks {
                let got = match &m[k] {
                    serde_json::Value::String(s) => s.clone(),
                    v => v.to_string(),
                };
                if got != want {
                    problems.push(format!("AppletMeta.{k} = `{got}`, spec card says `{want}`"));
                }
            }
            let up = m["upstream"].as_str().unwrap_or("");
            if spec.is_fresh() != (up == "fresh") {
                problems.push(format!(
                    "AppletMeta.upstream = `{up}` disagrees with the spec card"
                ));
            }
        }
        Err(e) => problems.push(format!("applet not registered in the gvnix binary: {e}")),
    }
    Ok(if problems.is_empty() {
        pass("spec card complete; scaffold present; AppletMeta matches")
    } else {
        fail(problems.join("; "))
    })
}

fn warnings_for(name: &str, args: &[&str]) -> Result<(bool, usize, String)> {
    let pkg = format!("applet-{name}");
    let out = ws::cargo()
        .args(args)
        .args(["-p", &pkg, "--message-format", "json-diagnostic-short"])
        .output()?;
    let mut warnings = 0;
    let mut first = String::new();
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        let Ok(j) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        if j["reason"] != "compiler-message" {
            continue;
        }
        let id = j["package_id"].as_str().unwrap_or("");
        if !id.contains(&format!("/applets/{name}#"))
            && !id.contains(&format!("{pkg}@"))
            && !id.contains(&format!("{pkg} "))
        {
            continue;
        }
        if j["message"]["level"] == "warning" {
            warnings += 1;
            if first.is_empty() {
                first = j["message"]["rendered"]
                    .as_str()
                    .unwrap_or("")
                    .trim()
                    .to_string();
            }
        }
    }
    let err = String::from_utf8_lossy(&out.stderr)
        .lines()
        .filter(|l| l.contains("error"))
        .take(3)
        .collect::<Vec<_>>()
        .join(" | ");
    Ok((
        out.status.success(),
        warnings,
        if first.is_empty() { err } else { first },
    ))
}

fn g1(name: &str) -> Result<Outcome> {
    let mut detail = Vec::new();
    let (ok, w, msg) = warnings_for(name, &["build"])?;
    if !ok || w > 0 {
        return Ok(fail(format!(
            "linux build: {} ({w} warnings) {msg}",
            if ok { "ok" } else { "FAILED" }
        )));
    }
    detail.push("linux build ok".to_string());
    for t in CROSS_TARGETS {
        let (ok, w, msg) = warnings_for(name, &["check", "--target", t])?;
        if !ok || w > 0 {
            return Ok(fail(format!(
                "check --target {t}: {} ({w} warnings) {msg}",
                if ok { "ok" } else { "FAILED" }
            )));
        }
        detail.push(format!("{t} ok"));
    }
    Ok(pass(format!("{}; 0 warnings", detail.join(", "))))
}

fn g2(name: &str) -> Result<Outcome> {
    let findings = crate::lint::lint_applet(name)?;
    if !findings.is_empty() {
        let s: Vec<String> = findings.iter().take(5).map(ToString::to_string).collect();
        return Ok(fail(format!(
            "lint-applet: {} findings: {}",
            findings.len(),
            s.join("; ")
        )));
    }
    // The source lint sees `.long("…")` literals only; the built option table shows every
    // name (G0 reports an applet that cannot be introspected).
    if let Ok(j) = ws::introspect(&[name]) {
        let clash = crate::catalog::reserved_collisions(&j[0]);
        if !clash.is_empty() {
            return Ok(fail(clash.join("; ")));
        }
    }
    let pkg = format!("applet-{name}");
    let (ok, out) = ws::run_capture(ws::cargo().args([
        "clippy",
        "-p",
        &pkg,
        "--all-targets",
        "--",
        "-D",
        "warnings",
    ]))?;
    if !ok {
        let first: Vec<&str> = out
            .lines()
            .filter(|l| l.starts_with("error") || l.contains("-->"))
            .take(4)
            .collect();
        return Ok(fail(format!("clippy: {}", first.join(" | "))));
    }
    let (ok, _) = ws::run_capture(ws::cargo().args(["fmt", "-p", &pkg, "--", "--check"]))?;
    if !ok {
        return Ok(fail("cargo fmt --check: run `cargo fmt -p applet-<name>`"));
    }
    Ok(pass(
        "lint-applet clean; clippy -D warnings clean; rustfmt clean",
    ))
}

fn g3(name: &str) -> Result<Outcome> {
    let bin = ws::gvnix_bin()?;
    let (ok, out) = ws::run_capture(
        ws::cargo()
            .args(["test", "-p", &format!("applet-{name}")])
            .env("GVNIX_TEST_BIN", &bin),
    )?;
    if !ok {
        let f: Vec<&str> = out
            .lines()
            .filter(|l| l.contains("FAILED") || l.contains("panicked") || l.starts_with("error"))
            .take(4)
            .collect();
        return Ok(fail(format!("cargo test: {}", f.join(" | "))));
    }
    let pct = crate::tools::coverage(name)?;
    if pct < crate::tools::COVERAGE_MIN {
        return Ok(fail(format!(
            "tests pass; line coverage {pct:.1}% < {}%",
            crate::tools::COVERAGE_MIN
        )));
    }
    Ok(pass(format!("tests pass; line coverage {pct:.1}%")))
}

/// A gate that is one golden suite. `needs`: core capabilities without which the gate is
/// `SKIP (core not ready)`.
fn suite_gate(name: &str, suite: &str, needs: &[&str]) -> Result<Outcome> {
    let missing_ids = golden::missing_required(name, suite)?;
    let caps = ws::capabilities()?;
    if !needs.is_empty() && !needs.iter().any(|n| caps.iter().any(|c| c == n)) {
        if !missing_ids.is_empty() {
            return Ok(fail(format!(
                "required cases missing from {suite}.yaml: {}",
                missing_ids.join(", ")
            )));
        }
        return Ok((
            Status::Skip,
            format!("core not ready (needs {})", needs.join("/")),
        ));
    }
    let mut results = golden::run_suite(name, suite, &golden::RunOpts::default())?;
    if matches!(suite, "text" | "pipeline") {
        // The same cases through the row path (04 §9.1): an applet's text fast path must
        // print exactly what its TextFormatter prints.
        let forced = golden::run_suite(
            name,
            suite,
            &golden::RunOpts {
                env: vec![("GVNIX_TEST_FORCE_ROWS".into(), "1".into())],
                ..Default::default()
            },
        )?;
        results.extend(forced.into_iter().map(|mut r| {
            r.id = format!("{} [rows path]", r.id);
            r
        }));
    }
    summarize(suite, &results, &missing_ids)
}

/// G7: the pipeline suite, and (02 §2.4 rule 3, C4.8) a diamond test for a multi-input
/// applet: two or more input ports, or a variadic one, need a test that calls
/// `gvnix_applet_api::testing::run_diamond`.
fn g7(name: &str) -> Result<Outcome> {
    let j = ws::introspect(&[name])?;
    let ins = j[0]["inputs"].as_array().cloned().unwrap_or_default();
    let multi = ins.len() >= 2 || ins.iter().any(|p| p["variadic"].as_bool() == Some(true));
    if multi && !calls_run_diamond(&ws::applet_dir(name)) {
        return Ok(fail(
            "multi-input applet without a diamond test (testing::run_diamond, 02 §2.4)",
        ));
    }
    suite_gate(name, "pipeline", &["run"])
}

fn calls_run_diamond(dir: &std::path::Path) -> bool {
    ["src", "tests"].iter().any(|d| {
        walkdir::WalkDir::new(dir.join(d))
            .into_iter()
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "rs"))
            .any(|e| std::fs::read_to_string(e.path()).is_ok_and(|t| t.contains("run_diamond")))
    })
}

fn summarize(
    suite: &str,
    results: &[golden::CaseResult],
    missing_ids: &[String],
) -> Result<Outcome> {
    let failed: Vec<String> = results
        .iter()
        .filter_map(|r| match &r.verdict {
            Verdict::Fail(w) => Some(format!(
                "{} ({})",
                r.id,
                w.first()
                    .map(|s| s.lines().next().unwrap_or(""))
                    .unwrap_or("")
            )),
            _ => None,
        })
        .collect();
    let passed = results
        .iter()
        .filter(|r| r.verdict == Verdict::Pass)
        .count();
    let skipped = results.len() - passed - failed.len();
    if !failed.is_empty() || !missing_ids.is_empty() {
        let mut d = Vec::new();
        if !missing_ids.is_empty() {
            d.push(format!(
                "required cases missing: {}",
                missing_ids.join(", ")
            ));
        }
        if !failed.is_empty() {
            d.push(format!(
                "{} failed: {}",
                failed.len(),
                failed
                    .iter()
                    .take(4)
                    .cloned()
                    .collect::<Vec<_>>()
                    .join("; ")
            ));
        }
        return Ok(fail(d.join("; ")));
    }
    if passed == 0 && skipped > 0 {
        return Ok((
            Status::Skip,
            format!("core not ready: all {skipped} {suite} cases need later core features"),
        ));
    }
    let note = if skipped > 0 {
        format!(", {skipped} skipped (core not ready)")
    } else {
        String::new()
    };
    Ok(pass(format!("{passed} {suite} cases pass{note}")))
}

fn g5(name: &str) -> Result<Outcome> {
    // M5.5: a process applet's GNU comparison is its namespace differential
    let live = if crate::procdiff::has_matrix(name) {
        if !crate::procdiff::run(name, false)? {
            return Ok(fail(
                "procdiff: gvnix and procps differ on the same processes (`cargo xtask procdiff`)",
            ));
        }
        "procdiff: 0 different; "
    } else if crate::netdiff::has_matrix(name) {
        // M5.6: a network applet's is its network-namespace differential
        if !crate::netdiff::run(name, false)? {
            return Ok(fail(
                "netdiff: gvnix and iproute2 differ on the same network (`cargo xtask netdiff`)",
            ));
        }
        "netdiff: 0 different; "
    } else if crate::locatediff::has_matrix(name) {
        // M5.7: locate/updatedb against plocate, each side on its own database of one tree
        if !crate::locatediff::run(name, false)? {
            return Ok(fail(
                "locatediff: gvnix and plocate differ on the same files (`cargo xtask locatediff`)",
            ));
        }
        "locatediff: 0 different; "
    } else {
        ""
    };
    let (n, diffs) = crate::diff::gnu_diff(name)?;
    if !diffs.is_empty() {
        return Ok(fail(format!(
            "gnu-diff: {}/{n} cases differ; first: {}",
            diffs.len(),
            diffs[0]
        )));
    }
    if !crate::upstream::uutils_tests(name)? {
        return Ok(fail(
            "uutils-tests: unaccounted upstream tests or failing ported tests (`cargo xtask uutils-tests`)",
        ));
    }
    let up = if crate::upstream::locate(name)?.is_some() {
        "ported uutils tests pass, none unaccounted"
    } else {
        "no upstream tests (fresh)"
    };
    Ok(pass(format!("{live}gnu-diff: {n} cases identical; {up}")))
}

fn g8(name: &str) -> Result<Outcome> {
    let j = ws::introspect(&[name])?;
    for d in j[0]["manifest"].as_array().into_iter().flatten() {
        let n = d["name"].as_str().unwrap_or("");
        if !n.starts_with(&format!("{name}.")) || d["doc"].as_str().unwrap_or("").is_empty() {
            return Ok(fail(format!(
                "manifest entry `{n}` must be `{name}.<verb>` with a doc string"
            )));
        }
    }
    let missing_ids = golden::missing_required(name, "errors")?;
    let results = golden::run_suite(name, "errors", &golden::RunOpts::default())?;
    let (st, d) = summarize("errors", &results, &missing_ids)?;
    let mut hostile = "";
    if crate::security::has_cases(name) {
        if !crate::security::run(name, None, false, false)? {
            return Ok(fail(format!(
                "a race, another user or another file system does harm (`cargo xtask security {name}`)"
            )));
        }
        hostile = "; security cases ok";
    }
    Ok((st, format!("manifest ok; {d}{hostile}")))
}

fn g9(name: &str, o: &Opts) -> Result<Outcome> {
    let results = golden::run_suite(name, "edge", &golden::RunOpts::default())?;
    let (st, d) = summarize("edge", &results, &[])?;
    if st == Status::Fail {
        return Ok((st, d));
    }
    if o.fuzz_secs == 0 {
        return Ok(fail(format!("{d}; fuzzing not run (--fuzz-secs 0)")));
    }
    let run = crate::tools::fuzz_run(name, o.fuzz_secs, &o.sanitizer)?;
    if !run.ok {
        return Ok(fail(format!(
            "{d}; fuzz found a crash/hang (applets/{name}/fuzz/artifacts/)"
        )));
    }
    let reused = run
        .reused
        .map(|r| format!(" (code unchanged since the pass at {r})"))
        .unwrap_or_default();
    Ok(pass(format!(
        "{d}; fuzz {} s ({} sanitizer): no findings{reused}",
        o.fuzz_secs, o.sanitizer
    )))
}

/// Fewer than this many examples in a USAGE.md fail G11: `--examples` prints them.
const MIN_EXAMPLES: usize = 3;

/// What `NAME --examples` would lack: commands that run gvnix, in ```sh blocks under `##`
/// headings, each with a `# comment` (usage_examples.rs).
fn examples_problem(usage: &str) -> Option<String> {
    let n: usize = crate::usage_examples::parse(usage)
        .iter()
        .map(|(_, e)| e.len())
        .sum();
    (n < MIN_EXAMPLES).then(|| {
        format!(
            "USAGE.md has {n} examples for `--examples` (at least {MIN_EXAMPLES}: commands \
             running gvnix in ```sh blocks under `##` headings, `# what it does` after each; \
             docs/05 §USAGE.md)"
        )
    })
}

fn g11(name: &str) -> Result<Outcome> {
    let spec = Spec::load(name)?;
    let mut problems = Vec::new();
    let out = std::process::Command::new(ws::gvnix_bin()?)
        .args([name, "--help"])
        .output()?;
    let help = String::from_utf8_lossy(&out.stdout);
    let waived = spec.help_listing_waived();
    if !waived {
        for o in spec.in_scope_options() {
            if !help.contains(&o) {
                problems.push(format!("--help does not list {o}"));
            }
        }
    }
    let j = ws::introspect(&[name])?;
    if j[0]["manifest"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|d| d["doc"].as_str().unwrap_or("").is_empty())
    {
        problems.push("an action has no doc string".into());
    }
    problems.extend(version_text_problem(name, &j[0])?);
    let version = j[0]["version"].as_str().unwrap_or("");
    let dir = ws::applet_dir(name);
    let changelog = std::fs::read_to_string(dir.join("CHANGELOG.md")).unwrap_or_default();
    let cargo = std::fs::read_to_string(dir.join("Cargo.toml"))?;
    let cargo_version = cargo
        .parse::<toml::Table>()
        .ok()
        .and_then(|t| {
            t.get("package")?
                .get("version")?
                .as_str()
                .map(str::to_owned)
        })
        .unwrap_or_default();
    problems.extend(version_problems(version, &cargo_version, &changelog));
    let notes = std::fs::read_to_string(dir.join("NOTES.md")).unwrap_or_default();
    if !notes.contains("## Known differences from GNU") {
        problems.push("NOTES.md lacks the `## Known differences from GNU` section".into());
    }
    // the user's page (owner, 2026-11-14): every option with an example, the fields, the
    // gvnix features on them, and what is planned, linking the shared applets/USAGE.md
    let usage = std::fs::read_to_string(dir.join("USAGE.md")).unwrap_or_default();
    if ws::FIXTURE_APPLETS.contains(&name) {
        // a tooling fixture is no command for users
    } else if usage.is_empty() {
        problems.push("USAGE.md is missing (model: applets/ls/USAGE.md)".into());
    } else if !usage.contains("../USAGE.md") {
        problems.push("USAGE.md does not link the shared ../USAGE.md".into());
    } else {
        // `NAME --examples` prints them (api-0.140, owner 2026-12-09)
        problems.extend(examples_problem(&usage));
    }
    let caps = ws::capabilities()?;
    let help_cmd = if caps.iter().any(|c| c == "help") {
        ""
    } else {
        "; `gvnix help --schema/--actions`: core not ready (M1)"
    };
    let listing = if waived {
        "--help listing waived by card §2 (`--help` is an operand)"
    } else {
        "--help lists every in-scope option"
    };
    Ok(if problems.is_empty() {
        pass(format!(
            "{listing}; CHANGELOG {version}; NOTES, USAGE ok{help_cmd}"
        ))
    } else {
        fail(problems.join("; "))
    })
}

/// G11 (api-0.137, owner 2026-12-08; 08 §2): whatever `NAME --version` prints is the core's
/// text, `gvnix_applet_api::version_text` (lines of the reference's own may follow the first
/// two, as curl's `Protocols:`), never one of its own. Nothing printed passes: the reference
/// has no `--version` (sysvinit `pidof`), or parses it its own way (`ip`). Asked of every
/// applet, since one that parses its arguments itself (`echo`, `ps`) has no option table entry.
fn version_text_problem(name: &str, intro: &serde_json::Value) -> Result<Option<String>> {
    let core = intro["version_text"].as_str().unwrap_or("");
    if core.is_empty() {
        return Ok(None);
    }
    let out = std::process::Command::new(ws::gvnix_bin()?)
        .args([name, "--version"])
        .stdin(std::process::Stdio::null())
        .output()?;
    let printed = String::from_utf8_lossy(&out.stdout);
    Ok(
        (!printed.is_empty() && version_text_differs(&printed, core)).then(|| {
            format!(
                "`{name} --version` is not the core's text (gvnix_applet_api::version_text, 08 §2)"
            )
        }),
    )
}

fn version_text_differs(actual: &str, core: &str) -> bool {
    let (head, tail) = core.split_at(core.find("Copyright").unwrap_or(core.len()));
    !(actual.starts_with(head) && actual.ends_with(tail) && actual.len() >= core.len())
}

/// G11's version rule: `AppletMeta.version` (what `--gvnix-introspect` reports), the package
/// version in the applet's `Cargo.toml`, and the version of the *top* `## ` entry of its
/// CHANGELOG are one number. (Before this rule G11 only asked for *some* `## ` line containing
/// the version, which a stale `0.1.0` passed against a newer `0.1.1` entry.)
fn version_problems(meta: &str, cargo: &str, changelog: &str) -> Vec<String> {
    let mut problems = Vec::new();
    let top = changelog
        .lines()
        .find_map(|l| l.strip_prefix("## "))
        .and_then(|h| h.trim_start_matches('[').split([' ', ']']).next())
        .unwrap_or("");
    if top.is_empty() {
        problems.push("CHANGELOG.md has no `## <version>` entry".to_string());
    } else if top != meta {
        problems.push(format!(
            "AppletMeta.version {meta} is not the top CHANGELOG entry {top}"
        ));
    }
    if cargo != meta {
        problems.push(format!(
            "AppletMeta.version {meta} is not Cargo.toml's {cargo} (use env!(\"CARGO_PKG_VERSION\"))"
        ));
    }
    problems
}

/// G12: Claude approved **this** round (owner, 2026-11-23). The last `Status:` line of
/// REVIEW.md must start with `approved`, and the reviewed agent (the author identity in
/// tools/agents/qwen.env) may not have committed to the applet after the commit that last
/// touched REVIEW.md; when the agent runs the gate, its uncommitted changes count too. An
/// approval of an earlier round followed by the agent's new work is PENDING again. Commits
/// by Claude or the owner after a review (core sweeps, merges, GATES.md) do not reopen it.
///
/// With `GVNIX_DEV_DIR` set (docs/14) the review is `records/<name>/REVIEW.md` there, and
/// names what it approved by content ([`review_verdict`]).
fn g12(name: &str) -> Result<Outcome> {
    if ws::FIXTURE_APPLETS.contains(&name) {
        return Ok((Status::Pending, "n/a: tooling fixture".into()));
    }
    if let Some(dev) = ws::dev_dir() {
        let p = dev.join("records").join(name).join("REVIEW.md");
        let text = match std::fs::read_to_string(&p) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(anyhow::Error::new(e).context(p.display().to_string())),
        };
        let (ok, tree) = ws::run_capture(
            Command::new("git")
                .current_dir(ws::root())
                .args(["rev-parse", &format!("HEAD:applets/{name}")]),
        )?;
        if !ok {
            return Ok((Status::Pending, "applet not committed yet".into()));
        }
        let (ok, dirty) = ws::run_capture(Command::new("git").current_dir(ws::root()).args([
            "status",
            "--porcelain",
            "--",
            &format!("applets/{name}"),
        ]))?;
        if !ok || !dirty.trim().is_empty() {
            return Ok((
                Status::Pending,
                format!("uncommitted changes in applets/{name}"),
            ));
        }
        return Ok(review_verdict(&text, tree.trim()));
    }
    if !ws::applet_dir(name).join("REVIEW.md").exists() {
        return Ok((
            Status::Pending,
            "not run here: the maintainers review every change".into(),
        ));
    }
    let pending = |d: String| Ok((Status::Pending, d));
    let dir = format!("applets/{name}");
    let review =
        std::fs::read_to_string(ws::applet_dir(name).join("REVIEW.md")).unwrap_or_default();
    let last = review.lines().rev().find_map(|l| {
        l.trim()
            .strip_prefix("Status:")
            .map(|v| v.trim().to_ascii_lowercase())
    });
    match last.as_deref() {
        Some(v) if v.starts_with("approved") => {}
        Some(other) => return pending(format!("REVIEW.md: last status is `{other}`")),
        None => return pending("awaiting Claude's review (REVIEW.md)".into()),
    }
    let git = |args: &[&str]| -> Option<String> {
        let o = Command::new("git")
            .current_dir(ws::root())
            .args(args)
            .output()
            .ok()?;
        o.status
            .success()
            .then(|| String::from_utf8_lossy(&o.stdout).trim().to_string())
    };
    let review_path = format!("{dir}/REVIEW.md");
    let Some(reviewed) =
        git(&["log", "-1", "--format=%H", "--", &review_path]).filter(|h| !h.is_empty())
    else {
        return pending("REVIEW.md is not committed".into());
    };
    let except = [format!(":!{dir}/REVIEW.md"), format!(":!{dir}/GATES.md")];
    let range = format!("{reviewed}..HEAD");
    let Some(authors) = git(&[
        "log",
        "--no-merges",
        "--format=%ae",
        &range,
        "--",
        &dir,
        &except[0],
        &except[1],
    ]) else {
        return pending("cannot read git history to check the review".into());
    };
    let agent = reviewed_agent_email();
    let later = authors
        .lines()
        .filter(|a| agent.as_deref() == Some(*a))
        .count();
    if later > 0 {
        return pending(format!(
            "REVIEW.md approves an earlier round: {later} commit(s) by the agent changed {dir} after it"
        ));
    }
    if ws::is_qwen() {
        let dirty = git(&[
            "status",
            "--porcelain",
            "--untracked-files=no",
            "--",
            &dir,
            &except[0],
            &except[1],
        ])
        .unwrap_or_default();
        if !dirty.is_empty() {
            return pending(format!("uncommitted changes in {dir} after the review"));
        }
    }
    Ok(pass(format!(
        "approved in REVIEW.md at {}",
        &reviewed[..12]
    )))
}

/// A review from the records: its last `Status:` line must start with `approved`, and its
/// last `Reviewed-tree:` line must be `tree`, git's id of `applets/<name>` at HEAD. The
/// content is named, not a commit: a branch lands squashed, as a new commit with the same
/// tree. Any later change to the applet is a new tree, so it needs a new review entry.
fn review_verdict(text: &str, tree: &str) -> Outcome {
    let last = |key: &str| {
        text.lines()
            .rev()
            .find_map(|l| l.trim().strip_prefix(key).map(str::trim))
    };
    match last("Status:") {
        Some(v) if v.to_ascii_lowercase().starts_with("approved") => {}
        Some(v) => return (Status::Pending, format!("REVIEW.md: last status is `{v}`")),
        None => return (Status::Pending, "awaiting review (REVIEW.md)".into()),
    }
    match last("Reviewed-tree:") {
        Some(t) if !tree.is_empty() && t == tree => {
            pass(format!("approved for tree {}", &tree[..tree.len().min(12)]))
        }
        Some(_) => (
            Status::Pending,
            "REVIEW.md approves an earlier state of the applet".into(),
        ),
        None => (Status::Pending, "REVIEW.md names no Reviewed-tree".into()),
    }
}

/// The author e-mail of the agent whose work Claude reviews (GIT_AUTHOR_EMAIL in
/// tools/agents/qwen.env).
fn reviewed_agent_email() -> Option<String> {
    let env = std::fs::read_to_string(ws::root().join("tools/agents/qwen.env")).ok()?;
    let i = env.find("GIT_AUTHOR_EMAIL=")? + "GIT_AUTHOR_EMAIL=".len();
    let v = env[i..]
        .split_whitespace()
        .next()?
        .trim_matches('"')
        .to_string();
    (!v.is_empty()).then_some(v)
}

/// The gates a `--quick` run does: what an agent checks before it pushes. The full run
/// (fuzzing, the GNU differential, benchmarks) is CI's, and CI's table is the record.
pub const QUICK: &[&str] = &["G0", "G1", "G2", "G3", "G4"];

/// The deep stage's gates (05 §CI stages, owner 2026-11-28): fuzzing and benchmarks, once
/// per finished job. The fast stage (every push) is every other gate.
pub const DEEP: &[&str] = &["G9", "G10"];

/// Which gates a run does: all of them, or one CI stage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    All,
    Fast,
    Deep,
}

impl Stage {
    pub fn parse(s: &str) -> Result<Stage> {
        match s {
            "all" => Ok(Stage::All),
            "fast" => Ok(Stage::Fast),
            "deep" => Ok(Stage::Deep),
            _ => anyhow::bail!("--stage takes fast, deep or all, not {s:?}"),
        }
    }
}

pub fn gate(name: &str, only: Option<&str>, quick: bool, stage: Stage, o: &Opts) -> Result<bool> {
    let mut results: Vec<GateResult> = Vec::new();
    let mut stopped = false;
    for (id, gname) in GATES {
        if only.is_some_and(|x| !x.eq_ignore_ascii_case(id)) {
            continue;
        }
        if quick && !QUICK.contains(id) {
            continue;
        }
        let deep = DEEP.contains(id);
        if stage == Stage::Deep && !deep {
            continue;
        }
        if stage == Stage::Fast && deep {
            results.push(GateResult {
                id,
                name: gname,
                status: Status::Deferred,
                detail: "deep stage: runs once the job is done (05 §CI stages)".into(),
            });
            continue;
        }
        if stopped {
            results.push(GateResult {
                id,
                name: gname,
                status: Status::NotRun,
                detail: "an earlier gate failed".into(),
            });
            continue;
        }
        eprintln!("== {id} {gname}");
        let (status, detail) = match run_gate(name, id, o) {
            Ok(r) => r,
            Err(e) => fail(format!("error: {e:#}")),
        };
        eprintln!("   {:?}: {detail}", status);
        if status == Status::Fail {
            stopped = true;
        }
        results.push(GateResult {
            id,
            name: gname,
            status,
            detail,
        });
    }
    let label = if only.is_some() || quick {
        " (partial run)"
    } else {
        match stage {
            Stage::All => "",
            Stage::Fast => " --stage fast",
            Stage::Deep => " --stage deep",
        }
    };
    let report = render(name, &results, label);
    println!("{report}");
    // A stage run writes it too: CI's summary of each stage is taken from it.
    if only.is_none() && !quick {
        let p = ws::gate_report(name);
        std::fs::create_dir_all(p.parent().unwrap_or(&p))?;
        std::fs::write(&p, &report)?; // always: CI tells this run's report by its time
    }
    Ok(!results.iter().any(|r| r.status == Status::Fail))
}

fn render(name: &str, results: &[GateResult], label: &str) -> String {
    let mut s = format!("# `{name}` gates\n\n");
    let _ = writeln!(
        s,
        "Commit `{}` · core milestone M{} · generated by `cargo xtask gate {name}`{label} — never edit by hand.\n",
        ws::git_head(),
        ws::milestone().unwrap_or(0),
    );
    s.push_str("| Gate | Name | Status | Detail |\n|---|---|---|---|\n");
    for r in results {
        let st = match r.status {
            Status::Pass => "PASS",
            Status::Fail => "**FAIL**",
            Status::Skip => "SKIP (core not ready)",
            Status::Pending => "PENDING",
            Status::NotRun => "NOT RUN",
            Status::Deferred => "DEFERRED (deep)",
        };
        let _ = writeln!(
            s,
            "| {} | {} | {st} | {} |",
            r.id,
            r.name,
            r.detail.replace('|', "\\|").replace('\n', " ")
        );
    }
    let verdict = if results.iter().any(|r| r.status == Status::Fail) {
        "FAIL"
    } else {
        "PASS (no failures)"
    };
    let _ = writeln!(s, "\nResult: **{verdict}**");
    s
}

#[cfg(test)]
mod tests {
    use super::{examples_problem, version_problems, version_text_differs};

    #[test]
    fn a_review_approves_one_tree_only() {
        use super::{Status, review_verdict};
        let v = |t: &str| review_verdict(t, "abc123").0;
        assert_eq!(v("Reviewed-tree: abc123\nStatus: approved\n"), Status::Pass);
        assert_eq!(v(""), Status::Pending);
        assert_eq!(v("Status: approved\n"), Status::Pending); // names no tree
        assert_eq!(v("Reviewed-tree: abc\nStatus: approved\n"), Status::Pending); // a prefix
        // the last round counts, not an earlier one
        let two = "Reviewed-tree: abc123\nStatus: approved\n\nStatus: changes requested\n";
        assert_eq!(v(two), Status::Pending);
        let old =
            "Reviewed-tree: abc123\nStatus: approved\n\nReviewed-tree: def\nStatus: approved\n";
        assert_eq!(v(old), Status::Pending);
        assert_eq!(
            review_verdict("Reviewed-tree:\nStatus: approved\n", "").0,
            Status::Pending
        );
    }

    #[test]
    fn a_usage_page_needs_examples() {
        let ok = "## 1. As GNU\n```sh\ngvnix x a   # one\ngvnix x b   # two\n\
                  echo 1 | gvnix x   # three\n```\n";
        assert_eq!(examples_problem(ok), None);
        // prose and output lines are no examples
        let few = "## 1. As GNU\nRun gvnix x.\n```sh\ngvnix x a\n# gvnix x b\n```\n";
        let p = examples_problem(few).unwrap();
        assert!(p.starts_with("USAGE.md has 1 examples"), "{p}");
    }

    #[test]
    fn a_version_text_is_the_cores_with_room_for_reference_lines() {
        let core = "x 1.0 (gvnix, y compatible)\nTested against y 1.0\nCopyright (C) 2026 gvnix authors.\nend\n";
        assert!(!version_text_differs(core, core));
        // curl's Protocols:/Features: lines after the first two
        let curl = "x 1.0 (gvnix, y compatible)\nTested against y 1.0\nFeatures: SSL\nCopyright (C) 2026 gvnix authors.\nend\n";
        assert!(!version_text_differs(curl, core));
        // an applet's own text, or a cut one
        assert!(version_text_differs("x from procps-ng 1.0\n", core));
        assert!(version_text_differs(
            "x 1.0 (gvnix, y compatible)\nTested against y 1.0\n",
            core
        ));
        assert!(version_text_differs("", core));
    }

    const LOG: &str = "# `x` changelog\n\n## 0.1.1 — round two\n\n- a\n\n## 0.1.0 — unreleased\n";

    #[test]
    fn versions_that_agree_pass() {
        assert!(version_problems("0.1.1", "0.1.1", LOG).is_empty());
        assert!(version_problems("0.2.0", "0.2.0", "## [0.2.0] - x\n").is_empty());
    }

    #[test]
    fn an_older_entry_lower_down_does_not_pass() {
        let p = version_problems("0.1.0", "0.1.1", LOG);
        assert_eq!(p.len(), 2, "{p:?}");
        assert!(p[0].contains("top CHANGELOG entry 0.1.1"), "{p:?}");
        assert!(p[1].contains("Cargo.toml's 0.1.1"), "{p:?}");
    }

    #[test]
    fn cargo_ahead_of_meta_and_changelog_fails() {
        let p = version_problems("0.1.1", "0.1.2", LOG);
        assert_eq!(p.len(), 1, "{p:?}");
        assert!(p[0].contains("Cargo.toml's 0.1.2"), "{p:?}");
    }

    #[test]
    fn a_changelog_without_entries_fails() {
        assert_eq!(version_problems("0.1.0", "0.1.0", "# nothing\n").len(), 1);
    }
}
