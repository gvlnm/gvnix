//! `ci-full` (C0.15), `vendor-check` (C0.10), `selftest`, `schema-dump`.

use crate::ws;
use anyhow::{Context, Result, bail};
use sha2::Digest;
use std::collections::BTreeMap;

const VENDOR_META: &[&str] = &["UPSTREAM.md", "CHECKSUMS.sha256"];

fn vendor_hashes() -> Result<BTreeMap<String, String>> {
    let v = ws::root().join("vendor");
    let mut m = BTreeMap::new();
    for e in walkdir::WalkDir::new(&v).into_iter().filter_map(Result::ok) {
        if !e.file_type().is_file() {
            continue;
        }
        let rel = e.path().strip_prefix(&v)?.to_string_lossy().into_owned();
        if VENDOR_META.contains(&rel.as_str()) {
            continue;
        }
        let h = sha2::Sha256::digest(std::fs::read(e.path())?);
        m.insert(rel, crate::exec::hex(&h));
    }
    Ok(m)
}

/// Runs the binary as shipped (release profile: fat LTO, and on Linux x86_64 static,
/// non-PIE) on a few commands. Debug builds and tests cannot see link-time faults: in
/// api-0.49 a weak `getrandom` reference resolved to address 0 only in this link, and
/// every `sed -i` segfaulted while `cargo test` and the goldens passed.
fn release_smoke() -> Result<bool> {
    let bin = ws::gvnix_bin_release()?;
    let dir = ws::target_dir().join("release-smoke");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join("f"), "a\n")?;
    let linked = ws::linked_applets()?;
    let cases: &[(&str, &[&str])] = &[
        ("sed", &["sed", "-i", "s/a/b/", "f"]),
        ("mkdir", &["mkdir", "-p", "-m", "g-s", "d/e"]),
        ("realpath", &["realpath", "d/e"]),
        ("ls", &["ls", "-l", "."]),
        ("sort", &["sort", "f"]),
        ("echo", &["echo", "ok"]),
    ];
    let mut ok = true;
    for (applet, args) in cases {
        if !linked.iter().any(|a| a == applet) {
            continue;
        }
        let out = std::process::Command::new(&bin)
            .args(*args)
            .current_dir(&dir)
            .env("TMPDIR", &dir)
            .output()
            .with_context(|| format!("running {}", bin.display()))?;
        if !out.status.success() {
            println!(
                "   gvnix {}: {} {}",
                args.join(" "),
                out.status,
                String::from_utf8_lossy(&out.stderr).trim_end()
            );
            ok = false;
        }
    }
    // The static build points libgcc's `.eh_frame` registration at no-ops (ws.rs
    // `static_linux`): panics must still unwind, through `.eh_frame_hdr`.
    let out = std::process::Command::new(&bin)
        .arg("--gvnix-selftest-unwind")
        .output()
        .with_context(|| format!("running {}", bin.display()))?;
    if !out.status.success() {
        println!(
            "   gvnix --gvnix-selftest-unwind: {} {}{}",
            out.status,
            String::from_utf8_lossy(&out.stdout).trim_end(),
            String::from_utf8_lossy(&out.stderr).trim_end()
        );
        ok = false;
    }
    if ok && linked.iter().any(|a| a == "sed") && std::fs::read(dir.join("f"))? != b"b\n" {
        println!("   gvnix sed -i: file not rewritten");
        ok = false;
    }
    std::fs::remove_dir_all(&dir)?;
    Ok(ok)
}

/// Fails if any vendored file differs from `vendor/CHECKSUMS.sha256`.
pub fn vendor_check(update: bool) -> Result<bool> {
    let sums = ws::root().join("vendor/CHECKSUMS.sha256");
    let now = vendor_hashes()?;
    if update {
        ws::refuse_for_qwen("vendor-check --update")?;
        let text: String = now.iter().map(|(p, h)| format!("{h}  {p}\n")).collect();
        std::fs::write(&sums, text)?;
        println!("vendor-check: wrote {} checksums", now.len());
        return Ok(true);
    }
    let text = std::fs::read_to_string(&sums).context("vendor/CHECKSUMS.sha256 missing")?;
    let want: BTreeMap<String, String> = text
        .lines()
        .filter_map(|l| l.split_once("  "))
        .map(|(h, p)| (p.to_string(), h.to_string()))
        .collect();
    let mut bad = Vec::new();
    for (p, h) in &want {
        match now.get(p) {
            None => bad.push(format!("removed: vendor/{p}")),
            Some(x) if x != h => bad.push(format!("MODIFIED: vendor/{p}")),
            _ => {}
        }
    }
    for p in now.keys().filter(|p| !want.contains_key(*p)) {
        bad.push(format!("added: vendor/{p}"));
    }
    for b in bad.iter().take(30) {
        println!("  {b}");
    }
    println!(
        "vendor-check: {} files, {} problems (vendor/ is read-only; see vendor/UPSTREAM.md)",
        want.len(),
        bad.len()
    );
    Ok(bad.is_empty())
}

/// The committed `demo` scaffold sources still equal `new-applet demo` output.
pub fn selftest() -> Result<bool> {
    let diffs = crate::scaffold::check_generated("demo")?;
    for d in &diffs {
        println!("  applets/demo/{d} differs from `cargo xtask new-applet demo` output");
    }
    println!(
        "selftest: demo scaffold {}",
        if diffs.is_empty() {
            "matches the generator"
        } else {
            "DRIFTED"
        }
    );
    Ok(diffs.is_empty())
}

/// M0: applet metadata, options, and manifests as JSON. Field schemas join in M1 (C1.1);
/// the SQLite cache with `arg_effects` is C7.3.
pub fn schema_dump(out: Option<&str>) -> Result<()> {
    let j = ws::introspect(&[])?;
    let p = out
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| ws::target_dir().join("gvnix-schema/schemas.json"));
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d)?;
    }
    std::fs::write(&p, serde_json::to_string_pretty(&j)?)?;
    println!(
        "schema-dump: {} applets → {}",
        j.as_array().map(Vec::len).unwrap_or(0),
        p.display()
    );
    Ok(())
}

/// `cargo test --workspace`, with the test binaries run several at a time. cargo runs them
/// one after another (177 of them, 71 s of tests behind a 56 s build on a 6-CPU slot);
/// each binary already runs its own tests in parallel, and the longest takes ~11 s. Built
/// with `cargo test --no-run`, each binary then runs as cargo would run it: in its
/// package's directory, with `CARGO_MANIFEST_DIR` set, and the same harness and arguments
/// (none). The doc-tests follow with `cargo test --doc`. Output: one line per binary, and a
/// failed binary's whole output.
/// A test binary's command: on Linux through `tools/ci/test-runner`, the runner
/// `.cargo/config.toml` gives cargo, so a test xtask starts itself has the same memory cap
/// (`UBOX_TEST_MAX_DATA_MB`, 2 GB) as one `cargo test` starts.
fn test_command(exe: &std::path::Path) -> std::process::Command {
    let runner = ws::root().join("tools/ci/test-runner");
    if cfg!(target_os = "linux") && runner.is_file() {
        let mut c = std::process::Command::new(runner);
        c.arg(exe);
        c
    } else {
        std::process::Command::new(exe)
    }
}

pub fn test_workspace(env: &[(&str, &std::ffi::OsStr)]) -> Result<bool> {
    use std::io::BufRead;
    let mut build = ws::cargo();
    build.args([
        "test",
        "--workspace",
        "--no-run",
        "--message-format=json-render-diagnostics",
    ]);
    for (k, v) in env {
        build.env(k, v);
    }
    build.stdout(std::process::Stdio::piped());
    eprintln!("$ {}", ws::show(&build));
    let mut child = build.spawn()?;
    let mut bins: Vec<(std::path::PathBuf, std::path::PathBuf, String)> = Vec::new();
    for line in std::io::BufReader::new(child.stdout.take().context("stdout")?).lines() {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&line?) else {
            continue;
        };
        if v["reason"] == "compiler-artifact"
            && v["profile"]["test"] == true
            && let (Some(exe), Some(manifest)) =
                (v["executable"].as_str(), v["manifest_path"].as_str())
        {
            let dir = std::path::Path::new(manifest)
                .parent()
                .context("manifest dir")?
                .to_path_buf();
            let what = format!(
                "{} {}",
                v["target"]["kind"][0].as_str().unwrap_or("?"),
                v["target"]["name"].as_str().unwrap_or("?")
            );
            bins.push((exe.into(), dir, what));
        }
    }
    if !child.wait()?.success() {
        return Ok(false);
    }
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    let at_once = std::env::var("GVNIX_TEST_JOBS")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(cores)
        .clamp(1, 16);
    println!("test binaries: {} ({} at a time)", bins.len(), at_once);
    let queue = std::sync::Mutex::new(bins.into_iter());
    let failed = std::sync::atomic::AtomicBool::new(false);
    let print = std::sync::Mutex::new(());
    std::thread::scope(|sc| {
        for _ in 0..at_once {
            sc.spawn(|| {
                loop {
                    let Some((exe, dir, what)) =
                        queue.lock().unwrap_or_else(|p| p.into_inner()).next()
                    else {
                        break;
                    };
                    let t0 = std::time::Instant::now();
                    // through the same runner cargo uses (.cargo/config.toml): one test
                    // process gets at most 2 GB of data (tools/ci/test-runner)
                    let mut c = test_command(&exe);
                    c.current_dir(&dir).env("CARGO_MANIFEST_DIR", &dir);
                    for (k, v) in env {
                        c.env(k, v);
                    }
                    let out = c.output();
                    let _one = print.lock().unwrap_or_else(|p| p.into_inner());
                    match out {
                        Ok(o) => {
                            let text = String::from_utf8_lossy(&o.stdout);
                            let result = text
                                .lines()
                                .rfind(|l| l.starts_with("test result:"))
                                .unwrap_or("(no test result line)");
                            println!("   {what} ({:.1} s): {result}", t0.elapsed().as_secs_f64());
                            if !o.status.success() {
                                failed.store(true, std::sync::atomic::Ordering::SeqCst);
                                println!("---- {} FAILED ({})", exe.display(), o.status);
                                print!("{text}");
                                print!("{}", String::from_utf8_lossy(&o.stderr));
                                println!("---- end of {}", exe.display());
                            }
                        }
                        Err(e) => {
                            failed.store(true, std::sync::atomic::Ordering::SeqCst);
                            println!("---- {}: cannot run: {e}", exe.display());
                        }
                    }
                }
            });
        }
    });
    // `--doc` runs a library's doc-tests even where its manifest says `doctest = false`
    // (gvnix-test: the vendored uutils examples name `uutests`); plain `cargo test` skips
    // those packages, so they are excluded here too.
    let meta = ws::cargo()
        .args(["metadata", "--no-deps", "--format-version=1"])
        .output()?;
    let meta: serde_json::Value = serde_json::from_slice(&meta.stdout)?;
    let mut doc = ws::cargo();
    doc.args(["test", "--workspace", "--doc"]);
    for pkg in meta["packages"].as_array().into_iter().flatten() {
        let no_doc = pkg["targets"].as_array().into_iter().flatten().any(|t| {
            t["kind"]
                .as_array()
                .is_some_and(|k| k.iter().any(|k| k == "lib"))
                && t["doctest"] == false
        });
        if no_doc && let Some(n) = pkg["name"].as_str() {
            doc.args(["--exclude", n]);
        }
    }
    for (k, v) in env {
        doc.env(k, v);
    }
    eprintln!("$ {}", ws::show(&doc));
    let doc_ok = doc.status()?.success();
    Ok(!failed.load(std::sync::atomic::Ordering::SeqCst) && doc_ok)
}

/// `README.md` is what `tools/release/readme.py` writes from the tree.
fn readme_current() -> Result<bool> {
    let st = std::process::Command::new("python3")
        .current_dir(ws::root())
        .args(["tools/release/readme.py", "--check", "."])
        .status()
        .context("python3 tools/release/readme.py")?;
    Ok(st.success())
}

/// Everything `main` must pass (06 §10 "full"). Runs every step, then fails if any failed.
pub fn ci_full() -> Result<()> {
    let mut failed: Vec<String> = Vec::new();
    // Steps run one after another and report when done: the time since the last report is
    // the step's (where ci-full's time goes, docs/10).
    let mut last = std::time::Instant::now();
    let mut step = |name: &str, r: Result<bool>| {
        let ok = match r {
            Ok(ok) => ok,
            Err(e) => {
                println!("   error: {e:#}");
                false
            }
        };
        let took = last.elapsed().as_secs_f64();
        last = std::time::Instant::now();
        println!(
            "== {name}: {} ({took:.1} s)",
            if ok { "ok" } else { "FAILED" }
        );
        if !ok {
            failed.push(name.to_string());
        }
    };
    let cargo_ok = |args: &[&str]| -> Result<bool> {
        eprintln!("$ cargo {}", args.join(" "));
        Ok(ws::cargo().args(args).status()?.success())
    };
    step("rustfmt", cargo_ok(&["fmt", "--all", "--", "--check"]));
    step(
        "clippy -D warnings",
        cargo_ok(&[
            "clippy",
            "--workspace",
            "--all-targets",
            "--",
            "-D",
            "warnings",
        ]),
    );
    step("vendor-check", vendor_check(false));
    step(
        "sync-applets --check",
        crate::scaffold::sync_applets(true).map(|_| true),
    );
    step("selftest (demo scaffold)", selftest());
    // README.md's command table is generated (versions, summaries); a tree without a README
    // (the maintainers' own) has nothing to check
    if ws::root().join("README.md").exists() {
        step("README.md current", readme_current());
    }
    let applets = ws::applet_names()?;
    for a in &applets {
        let f = crate::lint::lint_applet(a);
        step(
            &format!("lint-applet {a}"),
            f.map(|f| {
                for x in &f {
                    println!("   {x}");
                }
                f.is_empty()
            }),
        );
    }
    step("catalog-check", crate::catalog::catalog_check());
    // gvnix with no distribution under it: the gvnix-distro image and a root with only /gvnix
    // (owner 2026-12-05; rootless podman, as netdiff)
    step("scratch-check", crate::scratch::scratch_check());
    step("cargo deny", cargo_ok(&["deny", "--all-features", "check"]));
    let bin = ws::gvnix_bin();
    step(
        "cargo test --workspace",
        bin.and_then(|b| test_workspace(&[("GVNIX_TEST_BIN", b.as_os_str())])),
    );
    for a in &applets {
        for suite in crate::golden::SUITES {
            let r = crate::golden::run_suite(a, suite, &crate::golden::RunOpts::default())
                .and_then(|res| {
                    let missing = crate::golden::missing_required(a, suite)?;
                    Ok(crate::golden::print_results(a, suite, &res, &missing))
                });
            step(&format!("golden {a} --suite {suite}"), r);
        }
        step(&format!("gnu-diff {a}"), crate::diff::report(a));
        step(
            &format!("uutils-tests {a}"),
            crate::upstream::uutils_tests(a),
        );
    }
    // B11 (M7, ADR 0007): every pipeline suite again under `gvnix sh` (brush, a worker per
    // applet pipeline); applets named like a shell builtin and panic-isolation cases are
    // skipped with the reason (golden.rs `shell_skip`).
    crate::golden::set_shell(true);
    for a in &applets {
        let r = crate::golden::run_suite(a, "pipeline", &crate::golden::RunOpts::default())
            .map(|res| crate::golden::print_results(a, "pipeline", &res, &[]));
        step(&format!("golden {a} --suite pipeline (gvnix sh)"), r);
    }
    crate::golden::set_shell(false);
    step("release smoke (static)", release_smoke());
    // M5.5: a freed pid handed to a process that does not match is never signalled
    // (docs/03 C55.6); needs docker, as the GNU runs do.
    step("proc-race (10000 tries)", crate::procrace::run(10_000));
    // The harness must still catch planted bugs before its word on the applets counts.
    step("security --self-check", crate::security::self_check(false));
    for a in applets.iter().filter(|a| crate::security::has_cases(a)) {
        step(
            &format!("security {a}"),
            crate::security::run(a, None, false, false),
        );
    }
    if failed.is_empty() {
        println!("ci-full: all steps passed");
        Ok(())
    } else {
        bail!(
            "ci-full: {} step(s) failed: {}",
            failed.len(),
            failed.join(", ")
        )
    }
}
