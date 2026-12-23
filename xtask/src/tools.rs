//! Wrappers (03 C0.9): `coverage` (cargo-llvm-cov), `fuzz` (cargo-fuzz), `bench` (hyperfine).

use crate::spec::Spec;
use crate::ws;
use anyhow::{Context, Result, bail};
use serde::Deserialize;
use std::path::{Path, PathBuf};

pub const COVERAGE_MIN: f64 = 85.0;

/// Line coverage (%) of `applets/<name>/src/`, excluding the non-Linux platform files.
pub fn coverage(name: &str) -> Result<f64> {
    let bin = ws::gvnix_bin()?;
    let out = ws::cargo()
        .args([
            "llvm-cov",
            "--quiet",
            "-p",
            &format!("applet-{name}"),
            "--json",
            "--summary-only",
        ])
        .env("GVNIX_TEST_BIN", &bin)
        .output()
        .context("cargo llvm-cov (install: cargo install cargo-llvm-cov)")?;
    if !out.status.success() {
        bail!(
            "cargo llvm-cov failed:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    let j: serde_json::Value = serde_json::from_slice(&out.stdout)?;
    let src = ws::applet_dir(name).join("src");
    let src = src.to_string_lossy();
    let (mut covered, mut count) = (0u64, 0u64);
    for f in j["data"][0]["files"].as_array().into_iter().flatten() {
        let fname = f["filename"].as_str().unwrap_or("");
        let excluded = [
            "platform/unix.rs",
            "platform/windows.rs",
            "platform/unsupported.rs",
        ]
        .iter()
        .any(|x| fname.ends_with(x));
        if fname.starts_with(src.as_ref()) && !excluded {
            covered += f["summary"]["lines"]["covered"].as_u64().unwrap_or(0);
            count += f["summary"]["lines"]["count"].as_u64().unwrap_or(0);
            println!(
                "  {:6.2}%  {}",
                f["summary"]["lines"]["percent"].as_f64().unwrap_or(0.0),
                fname.trim_start_matches(src.as_ref())
            );
        }
    }
    let pct = if count == 0 {
        100.0
    } else {
        covered as f64 * 100.0 / count as f64
    };
    println!("coverage {name}: {covered}/{count} lines = {pct:.2}% (minimum {COVERAGE_MIN}%)");
    Ok(pct)
}

/// Runs both fuzz targets with a budget of `secs` CPU-seconds in total (half each), as
/// G9 requires. Needs nightly + cargo-fuzz.
///
/// The budget is the same as running the targets one after the other for `secs / 2`
/// seconds each, but the wall time is much shorter:
/// - both targets run at the same time;
/// - each runs `w` libFuzzer workers (`-fork=w`) for `secs / 2 / w` seconds, the same
///   CPU-seconds (w = `GVNIX_FUZZ_WORKERS`, default min(4, cores / 4), at least 1);
/// - the corpus is kept between runs (`$UBOX_FUZZ_CORPUS/<name>/<target>`, default
///   `~/.cache/ubox-fuzz`), so each run continues where the last one stopped instead of
///   rediscovering the same inputs (CI runs in a fresh worktree every time).
///
/// The libFuzzer status lines go to `fuzz/<target>.log`; the tail is printed on failure.
pub fn fuzz(name: &str, secs: u64, sanitizer: &str) -> Result<bool> {
    Ok(fuzz_run(name, secs, sanitizer)?.ok)
}

/// A fuzz run's outcome: `reused` names the earlier pass it stands on, when the fuzzed code
/// had not changed since (05 §G9).
pub struct FuzzRun {
    pub ok: bool,
    pub reused: Option<String>,
}

/// What a pass covered: every input that decides the fuzzed program or the run. The applet's
/// manifest, sources and fuzz targets; the core crates; the workspace manifest and lock; the
/// toolchain files and nightly's version (cargo fuzz builds with it); this harness; the budget
/// and sanitizer. Files are hashed by content (tracked and untracked, ignored ones aside), so
/// an uncommitted change is a different key. None when git or nightly does not answer.
fn fuzz_key(name: &str, secs: u64, sanitizer: &str) -> Option<String> {
    use sha2::Digest;
    let root = ws::root();
    let a = format!("applets/{name}");
    let paths = [
        format!("{a}/Cargo.toml"),
        format!("{a}/build.rs"),
        format!("{a}/src"),
        format!("{a}/fuzz/Cargo.toml"),
        format!("{a}/fuzz/fuzz_targets"),
        "crates".into(),
        "Cargo.toml".into(),
        "Cargo.lock".into(),
        "rust-toolchain.toml".into(),
        "xtask/src/tools.rs".into(),
    ];
    let out = std::process::Command::new("git")
        .current_dir(root)
        .args(["ls-files", "-co", "--exclude-standard", "-z", "--"])
        .args(&paths)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let mut files: Vec<&[u8]> = out
        .stdout
        .split(|b| *b == 0)
        .filter(|f| !f.is_empty())
        .collect();
    files.sort();
    files.dedup();
    let nightly = std::process::Command::new("rustc")
        .args(["+nightly", "-vV"])
        .env_remove("RUSTUP_TOOLCHAIN")
        .output()
        .ok()?;
    if !nightly.status.success() {
        return None;
    }
    let mut h = sha2::Sha256::new();
    h.update(format!(
        "gvnix fuzz key 1\nsecs {secs}\nsanitizer {sanitizer}\n"
    ));
    h.update(&nightly.stdout);
    for f in files {
        h.update(f);
        h.update([0]);
        match std::fs::read(root.join(String::from_utf8_lossy(f).as_ref())) {
            Ok(c) => {
                h.update((c.len() as u64).to_le_bytes());
                h.update(&c);
            }
            Err(_) => h.update(b"\xff(missing)"),
        }
    }
    Some(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Where passes are recorded: CI's own (`UBOX_CI=1`) apart from local runs, and CI trusts
/// only its own; a local run may stand on either.
fn pass_dirs(corpus_root: &std::path::Path) -> (std::path::PathBuf, Vec<std::path::PathBuf>) {
    let ci = corpus_root.join("passed-ci");
    if std::env::var_os("UBOX_CI").is_some() {
        (ci.clone(), vec![ci])
    } else {
        let local = corpus_root.join("passed");
        (local.clone(), vec![local, ci])
    }
}

/// A fuzz target's scratch tree: in this xtask run's private TMPDIR (removed at the end of
/// the run in any case), else the host's temporary dir; never inside the corpus.
fn scratch_tree(name: &str, target: &str) -> PathBuf {
    ws::test_tmpdir()
        .map(Path::to_path_buf)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("fuzz-{name}-{target}"))
}

/// Removes a tree, `000` dirs a fuzzed `chmod` or `mkdir -m` made included.
fn remove_tree(p: &Path) {
    crate::platform::make_removable(p);
    let _ = std::fs::remove_dir_all(p);
}

pub fn fuzz_run(name: &str, secs: u64, sanitizer: &str) -> Result<FuzzRun> {
    let dir = ws::applet_dir(name).join("fuzz");
    if !dir.join("Cargo.toml").exists() {
        bail!("{} missing (generated by new-applet)", dir.display());
    }
    let per = (secs / 2).max(1);
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get() as u64);
    let workers = std::env::var("GVNIX_FUZZ_WORKERS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        // two targets at once: half the CPUs each (a 5-CPU gate slot: 2 each, not 1)
        .unwrap_or((cores / 2).min(4))
        .clamp(1, per);
    let wall = (per / workers).max(1);
    let corpus_root = std::env::var_os("UBOX_FUZZ_CORPUS")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|h| std::path::Path::new(&h).join(".cache/ubox-fuzz"))
        })
        .context("set UBOX_FUZZ_CORPUS or HOME")?
        .join(name);
    // The same code passed the same budget before: that pass stands (GVNIX_FUZZ_FRESH=1
    // fuzzes anyway). A run that found something is never recorded.
    let key = fuzz_key(name, secs, sanitizer);
    let (record_dir, trusted) = pass_dirs(&corpus_root);
    if let Some(k) = &key
        && std::env::var_os("GVNIX_FUZZ_FRESH").is_none()
    {
        for d in &trusted {
            if let Ok(rec) = std::fs::read_to_string(d.join(k)) {
                let rec = rec.trim().to_string();
                println!(
                    "fuzz {name}: not run again: the fuzzed code is unchanged since a pass ({rec}); GVNIX_FUZZ_FRESH=1 to fuzz anyway"
                );
                return Ok(FuzzRun {
                    ok: true,
                    reused: Some(rec),
                });
            }
        }
    }
    let cargo_fuzz = |sub: &str| {
        let mut cmd = std::process::Command::new("cargo");
        if let Some(t) = ws::test_tmpdir() {
            cmd.env("TMPDIR", t);
        }
        cmd.current_dir(ws::applet_dir(name))
            .env_remove("CARGO_TARGET_DIR")
            .env_remove("RUSTUP_TOOLCHAIN")
            .args([
                "+nightly",
                "fuzz",
                sub,
                "--fuzz-dir",
                "fuzz",
                "-s",
                sanitizer,
            ]);
        cmd
    };
    // Build once up front, so the two runs below don't both compile.
    let mut build = cargo_fuzz("build");
    eprintln!("$ {}", ws::show(&build));
    let st = build.status().context(
        "cargo +nightly fuzz (install: cargo install cargo-fuzz; rustup toolchain install nightly)",
    )?;
    if !st.success() {
        bail!("cargo fuzz build failed");
    }
    let mut running = Vec::new();
    for target in ["fuzz_args", "fuzz_input"] {
        let corpus = corpus_root.join(target);
        std::fs::create_dir_all(&corpus)?;
        let log = dir.join(format!("{target}.log"));
        let mut cmd = cargo_fuzz("run");
        // A parsed interval (`sleep 1e300`, `tail -s`) must not cost libFuzzer's 5 s budget.
        // Nor may an endless or astronomical output (`seq 3e12`, `seq 1 inf`): past 1 MiB the
        // sink answers BrokenPipe, as a closed downstream does (04 §9).
        // Files a fuzzed argument names (`sort -o x`) go to a scratch dir, not the sources;
        // the scratch tree is outside the corpus and the scratch dir five throwaway levels
        // deep in it, so a relative `../x` lands in the throwaway tree too (2026-11-28: with
        // the scratch dir inside the corpus root, mkdir's fuzzing had made ~525k dirs in its
        // corpus). The whole tree is removed after the run.
        let tree = scratch_tree(name, target);
        remove_tree(&tree);
        let scratch = tree.join("1/2/3/4/5/cwd");
        std::fs::create_dir_all(&scratch)?;
        cmd.env("GVNIX_TEST_CWD", &scratch)
            .env("GVNIX_TEST_MAX_SLEEP", "10")
            .env("GVNIX_TEST_MAX_OUTPUT_BYTES", "1048576")
            // and a file it writes there (`shuf -r -n 5551555555555 -o out`: 245 MB in 5 s)
            // fails past 16 MiB with EFBIG (api-0.96), the fuzz process's own files included
            .env("GVNIX_TEST_MAX_FILE_BYTES", "16777216")
            .arg(target)
            .arg(&corpus)
            .arg("--")
            .arg(format!("-max_total_time={wall}"))
            .arg("-timeout=5")
            // Fuzz inputs are a few KiB: a GiB of RSS, or one 256 MiB allocation, is memory
            // scaling with an argument (`seq -f '%01000000000g' 1`), 05 §G9.
            .arg("-rss_limit_mb=1024")
            .arg("-malloc_limit_mb=256");
        if workers > 1 {
            // Fork mode ignores crashes, timeouts and OOMs unless told otherwise.
            cmd.arg(format!("-fork={workers}")).args([
                "-ignore_crashes=0",
                "-ignore_timeouts=0",
                "-ignore_ooms=0",
            ]);
        }
        let f = std::fs::File::create(&log)?;
        cmd.stdout(f.try_clone()?).stderr(f);
        eprintln!("$ {}   > {}", ws::show(&cmd), log.display());
        running.push((target, log, cmd.spawn()?, tree));
    }
    println!(
        "fuzz {name}: 2 targets in parallel, {workers} worker(s) each, {wall} s wall \
         ({per} CPU-s per target); corpus {}",
        corpus_root.display()
    );
    let mut ok = true;
    for (target, log, mut child, tree) in running {
        let st = child.wait()?;
        // what fuzzed arguments created (`mktemp`, `sort -o`, a `chmod 000` dir): nothing
        // outlives the run
        remove_tree(&tree);
        if st.success() {
            println!("fuzz {name} {target}: no findings ({per} CPU-s)");
        } else {
            let text = std::fs::read_to_string(&log).unwrap_or_default();
            let tail: Vec<&str> = text.lines().rev().take(40).collect();
            for l in tail.iter().rev() {
                println!("  | {l}");
            }
            println!(
                "fuzz {name} {target}: FAILED (see fuzz/artifacts/ and {})",
                log.display()
            );
        }
        ok &= st.success();
    }
    if ok && let Some(k) = &key {
        let commit = std::process::Command::new("git")
            .current_dir(ws::root())
            .args(["rev-parse", "--short=12", "HEAD"])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_else(|| "?".into());
        let when = std::process::Command::new("date")
            .args(["-u", "+%FT%TZ"])
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_default();
        std::fs::create_dir_all(&record_dir)?;
        std::fs::write(
            record_dir.join(k),
            format!("{commit}, {when}, {secs} CPU-s, {sanitizer} sanitizer\n"),
        )?;
    }
    Ok(FuzzRun { ok, reused: None })
}

#[derive(Debug, Deserialize)]
struct BenchFile {
    #[serde(default)]
    benches: Vec<Bench>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Bench {
    id: String,
    /// `gvnix APPLET ARGS` against `GNU ARGS`. Empty when the row gives stages instead.
    #[serde(default)]
    args: Vec<String>,
    /// A pipeline on each side instead of one command (api-0.72): each element is one
    /// stage, a shell fragment (`{corpus:…}` allowed); a gvnix stage is run as
    /// `gvnix STAGE`. Wall time is the whole pipeline's (hyperfine on `sh -c 'a | b'`); RSS
    /// is the *sum* of the stages' peaks, each measured on its own, because a pipeline
    /// holds all of them at once (`/usr/bin/time` on the pipeline reports only the
    /// largest). Lets `gvnix find T --sql "ORDER BY size"` be held against GNU
    /// `find T -printf … | sort -n`.
    #[serde(default)]
    gvnix_stages: Vec<String>,
    #[serde(default)]
    gnu_stages: Vec<String>,
    /// File fed to both commands' stdin (`{corpus:…}` allowed): for applets whose input is
    /// the stage's, e.g. `tee`. hyperfine's `--input`; the RSS run redirects it.
    #[serde(default)]
    stdin: Option<String>,
    /// The command changes the corpus it names (`chmod -R`, `rm -r`, `mv`): each
    /// `{corpus:…}` item becomes a writable copy under `/work`, restored before every timed
    /// run (hyperfine `--prepare`) and before each RSS run. The copy is not timed.
    #[serde(default)]
    writable: bool,
    /// The commands' stdout goes to a pipe, not /dev/null (hyperfine `--output=pipe`; the
    /// RSS run `| cat`). GNU grep sees a /dev/null stdout and stops at the first match
    /// (grep.c `dev_null_output`, also under `-c`), so without this a grep row times
    /// almost no work on GNU's side (grep-1: 0.81 ms for 1 GiB, job 65).
    #[serde(default)]
    output_pipe: bool,
    /// The exit status both commands must give (default 0). A non-zero one is timed with
    /// hyperfine `-i`, after a check that each side really exits with it, so a crash is
    /// never timed as an answer: `grep -rn TODO` over a tree without one exits 1.
    #[serde(default)]
    exit_code: i32,
    #[serde(default = "d_wall")]
    max_ratio_wall: f64,
    #[serde(default = "d_rss")]
    max_ratio_rss: f64,
    /// The wall ratio is measured and written in the gate line but does not gate: only for
    /// a benchmark whose spec card says the reference does less work and the owner agreed
    /// (05 §G10; updatedb: plocate stores names, gvnix a stat of every path, 2026-12-01).
    /// RSS still gates.
    #[serde(default)]
    wall_recorded_only: bool,
    /// An absolute wall budget in milliseconds, for a card that sets a fixed time rather
    /// than a ratio to a reference that can run the same input (locate card §10: a
    /// 200k-path database, `locate PATTERN` in ≤ 1 s; plocate cannot read gvnix's
    /// snapshot database, and the owner waived the relative check for 0.1.0, 2026-12-03).
    /// When set, no GNU baseline runs: the row gates on gvnix's wall alone, and RSS is
    /// recorded, not gated (05 §G10).
    #[serde(default)]
    max_wall_ms: Option<f64>,
}
fn d_wall() -> f64 {
    1.5
}
fn d_rss() -> f64 {
    2.0
}

fn container_corpus(a: &str) -> Result<String> {
    container_corpus_in(a, None)
}

/// `{corpus:item}` → its path in the container. With `copies`, the item is the writable
/// copy `/work/item` instead, and `(source, copy)` is recorded for the prepare script.
fn container_corpus_in(a: &str, mut copies: Option<&mut Vec<(String, String)>>) -> Result<String> {
    let re = regex::Regex::new(r"\{corpus:([a-z0-9-]+)\}")?;
    let mut out = a.to_string();
    for c in re.captures_iter(a) {
        let item = &c[1];
        crate::corpus::path(item)?; // generate it on the host before mounting
        let src = if crate::corpus::COMMITTED.contains(&item) {
            format!("/corpus/c/{item}")
        } else {
            format!("/corpus/gen/{item}")
        };
        let cont = match copies.as_deref_mut() {
            Some(v) => {
                let dst = format!("/work/{item}");
                if !v.iter().any(|(_, d)| *d == dst) {
                    v.push((src, dst.clone()));
                }
                dst
            }
            None => src,
        };
        out = out.replace(&c[0], &cont);
    }
    Ok(out)
}

/// The script that (re)creates every writable copy: widened first, so a benchmark that
/// took permissions away (`chmod -R a-w`) does not stop the next restore.
fn prepare_script(copies: &[(String, String)]) -> String {
    let mut s = String::from("set -e\n");
    for (src, dst) in copies {
        s.push_str(&format!(
            "chmod -R u+rwx {d} 2>/dev/null || true\nrm -rf {d}\ncp -a {s} {d}\n",
            d = shell_word(dst),
            s = shell_word(src)
        ));
    }
    s
}

fn sh_join(prog: &str, args: &[String]) -> String {
    let mut s = prog.to_string();
    for a in args {
        if a.chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_./=:,+@%{}".contains(c))
        {
            s.push(' ');
            s.push_str(a);
        } else {
            s.push_str(&format!(" '{}'", a.replace('\'', "'\\''")));
        }
    }
    s
}

/// G10: hyperfine (3 warm-up, 10 runs) and peak RSS, gvnix vs GNU, inside the reference container.
pub fn bench(name: &str) -> Result<bool> {
    Ok(bench_summary(name)?.0)
}

/// Like [`bench`], also returning one summary line per benchmark (for GATES.md).
pub fn bench_summary(name: &str) -> Result<(bool, Vec<String>)> {
    let p = ws::applet_dir(name).join("benches/bench.yaml");
    let f: BenchFile = serde_norway::from_str(
        &std::fs::read_to_string(&p).with_context(|| format!("reading {}", p.display()))?,
    )?;
    if f.benches.is_empty() {
        println!("bench {name}: no benchmarks defined in benches/bench.yaml");
        return Ok((false, vec!["no benchmarks in benches/bench.yaml".into()]));
    }
    let spec = Spec::load(name)?;
    let gnu = spec.gnu_command();
    let bin = ws::gvnix_bin_release()?;
    let gen_dir = ws::target_dir().join("ubox-corpus");
    std::fs::create_dir_all(&gen_dir)?;
    let mut ok = true;
    let mut lines = Vec::new();
    for b in &f.benches {
        let mut copies: Vec<(String, String)> = Vec::new();
        let args: Vec<String> = b
            .args
            .iter()
            .map(|a| container_corpus_in(a, b.writable.then_some(&mut copies)))
            .collect::<Result<_>>()?;
        if !b.gvnix_stages.is_empty() {
            anyhow::ensure!(
                !b.output_pipe && b.exit_code == 0,
                "{}: output_pipe and exit_code are for an args row, not stages",
                b.id
            );
            let (pass, line) = bench_pipeline(b, &bin, &gen_dir)?;
            ok &= pass;
            lines.push(line);
            continue;
        }
        let ucmd = sh_join("gvnix", &[vec![name.to_string()], args.clone()].concat());
        // An absolute-budget row has no GNU baseline: the reference cannot answer the same
        // command line (locate's database is gvnix's snapshot file, which plocate cannot
        // read), so the row gates on gvnix's wall alone (card §10's fixed budget).
        let gcmd = match b.max_wall_ms {
            Some(_) => None,
            None => gnu.as_ref().map(|g| sh_join(g, &args)),
        };
        let stdin = b.stdin.as_deref().map(container_corpus).transpose()?;
        let (redir, input) = match &stdin {
            Some(f) => (
                format!(" <{}", shell_word(f)),
                format!(" --input {}", shell_word(f)),
            ),
            None => (String::new(), String::new()),
        };
        // writable copies: a host scratch dir mounted read-write at /work
        let work = b
            .writable
            .then(|| ws::target_dir().join(format!("bench-work-{}", std::process::id())));
        let (prep, prepare) = match &work {
            Some(w) => {
                remove_tree_widened(w);
                std::fs::create_dir_all(w)?;
                std::fs::write(w.join(".prep.sh"), prepare_script(&copies))?;
                (
                    "sh /work/.prep.sh && ".to_string(),
                    " --prepare 'sh /work/.prep.sh'".to_string(),
                )
            }
            None => (String::new(), String::new()),
        };
        let mut script = format!(
            "cd /tmp && rss() {{ {prep}/usr/bin/time -f %M sh -c \"$1{r} {o}\" 2>&1 >/dev/null | tail -n1; }}\n\
             echo GVNIX_RSS=$(rss {u})\n",
            r = redir,
            o = if b.output_pipe {
                "| cat >/dev/null"
            } else {
                ">/dev/null"
            },
            u = shell_word(&ucmd)
        );
        let mut hf = format!(
            "hyperfine -N{input}{prepare}{output}{ign} --warmup 3 --min-runs 10 --export-json /tmp/h.json {}",
            shell_word(&ucmd),
            output = if b.output_pipe { " --output=pipe" } else { "" },
            ign = if b.exit_code != 0 { " -i" } else { "" }
        );
        if b.exit_code != 0 {
            for c in std::iter::once(&ucmd).chain(gcmd.as_ref()) {
                script.push_str(&format!(
                    "{prep}sh -c {q} >/dev/null 2>&1; rc=$?; [ $rc = {n} ] || {{ echo {w} exited $rc, not {n} >&2; exit 3; }}\n",
                    q = shell_word(&format!("{c}{redir}")),
                    n = b.exit_code,
                    w = shell_word(c),
                ));
            }
        }
        if let Some(g) = &gcmd {
            script.push_str(&format!("echo GNU_RSS=$(rss {})\n", shell_word(g)));
            hf.push(' ');
            hf.push_str(&shell_word(g));
            // gvnix's start-up (owner, 2026-12-01): this command line planned, parsed (clap
            // included) and wired but not run, less a bare exec (`true`), timed in the same
            // run; it comes off gvnix's time, as a JVM benchmark leaves out the JVM's start.
            let startup = sh_join(
                "gvnix",
                &[
                    vec!["--gvnix-startup-only".to_string(), name.to_string()],
                    args.clone(),
                ]
                .concat(),
            );
            hf.push(' ');
            hf.push_str(&shell_word(&startup));
            hf.push_str(" true");
        }
        // hyperfine's own complaint (a non-zero exit, a bad command) is the failure's reason.
        script.push_str(&format!(
            "{hf} >/dev/null 2>/tmp/h.err || {{ tail -c 2000 /tmp/h.err >&2; exit 3; }}\ncat /tmp/h.json\n"
        ));
        let mounts = vec![
            (bin.clone(), "/usr/local/bin/gvnix"),
            (ws::root().join("tests/corpus"), "/corpus/c"),
            (gen_dir.clone(), "/corpus/gen"),
        ];
        let out = crate::exec::docker_run(
            &mounts,
            work.as_deref(),
            &["sh".into(), "-c".into(), script],
        );
        if let Some(w) = &work {
            remove_tree_widened(w);
        }
        let out = out?;
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        if !out.status.success() {
            let line = format!(
                "{}: benchmark did not run: {}",
                b.id,
                String::from_utf8_lossy(&out.stderr).trim()
            );
            println!("  FAIL {line}");
            lines.push(line);
            ok = false;
            continue;
        }
        let kib = |key: &str| -> f64 {
            text.lines()
                .find_map(|l| l.strip_prefix(key))
                .and_then(|v| v.trim().parse().ok())
                .unwrap_or(0.0)
        };
        let (u_rss, g_rss) = (kib("GVNIX_RSS="), kib("GNU_RSS="));
        let json_start = text.find('{').unwrap_or(0);
        let j: serde_json::Value =
            serde_json::from_str(&text[json_start..]).context("hyperfine JSON")?;
        let mean = |i: usize| j["results"][i]["mean"].as_f64().unwrap_or(0.0);
        let u_mean = mean(0);
        let line = if gcmd.is_some() {
            let g_mean = mean(1);
            let startup = startup_excess(mean(2), mean(3));
            let (wall, raw) = wall_ratio(u_mean, g_mean, startup);
            let rss_limit = b.max_ratio_rss * g_rss + 8.0 * 1024.0;
            let pass = (b.wall_recorded_only || wall <= b.max_ratio_wall) && u_rss <= rss_limit;
            ok &= pass;
            let bar = if b.wall_recorded_only {
                "recorded, not gated: spec card §10".to_string()
            } else {
                format!("max x{}", b.max_ratio_wall)
            };
            let line = format!(
                "{}: wall {:.2} ms vs GNU {:.2} ms (x{wall:.2} less gvnix's start-up {:.3} ms, raw x{raw:.2}; {bar}); RSS {:.0} KiB vs GNU {:.0} KiB (limit {:.0} KiB)",
                b.id,
                u_mean * 1e3,
                g_mean * 1e3,
                startup * 1e3,
                u_rss,
                g_rss,
                rss_limit
            );
            println!("  {} {line}", if pass { "PASS" } else { "FAIL" });
            line
        } else if let Some(limit) = b.max_wall_ms {
            let pass = u_mean * 1e3 <= limit;
            let line = format!(
                "{}: wall {:.2} ms (limit {:.0} ms, absolute; no GNU baseline: the reference cannot read this input — the card's budget, not a ratio); RSS {:.0} KiB (recorded, no baseline)",
                b.id,
                u_mean * 1e3,
                limit,
                u_rss
            );
            println!("  {} {line}", if pass { "PASS" } else { "FAIL" });
            line
        } else {
            let line = format!(
                "{}: wall {:.2} ms, RSS {u_rss:.0} KiB (gvnix-native: recorded, no GNU baseline)",
                b.id,
                u_mean * 1e3
            );
            println!("  REC  {line}");
            line
        };
        lines.push(line);
    }
    println!(
        "bench {name}: {}",
        if ok { "within thresholds" } else { "FAILED" }
    );
    Ok((ok, lines))
}

/// gvnix's start-up: `gvnix --gvnix-startup-only <the benchmark's command line>` less `true`,
/// both timed in the benchmark's own hyperfine run, never below 0 (owner, 2026-12-01;
/// docs/05 §G10).
fn startup_excess(version: f64, true_: f64) -> f64 {
    if version > 0.0 && true_ > 0.0 {
        (version - true_).max(0.0)
    } else {
        0.0
    }
}

/// `(ratio gated, raw ratio)`: gvnix's mean less its startup excess, over GNU's mean.
fn wall_ratio(gvnix: f64, gnu: f64, startup: f64) -> (f64, f64) {
    if gnu <= 0.0 {
        return (0.0, 0.0);
    }
    ((gvnix - startup).max(0.0) / gnu, gvnix / gnu)
}

/// One pipeline benchmark ([`Bench::gvnix_stages`]): `(pass, summary line)`.
fn bench_pipeline(
    b: &Bench,
    bin: &std::path::Path,
    gen_dir: &std::path::Path,
) -> Result<(bool, String)> {
    anyhow::ensure!(
        b.args.is_empty() && b.stdin.is_none() && !b.writable && !b.gnu_stages.is_empty(),
        "{}: a pipeline benchmark gives gvnix_stages and gnu_stages, and no args, stdin or writable",
        b.id
    );
    let expand = |v: &[String], prefix: &str| -> Result<Vec<String>> {
        v.iter()
            .map(|s| Ok(format!("{prefix}{}", container_corpus(s)?)))
            .collect()
    };
    let us = expand(&b.gvnix_stages, "gvnix ")?;
    let gs = expand(&b.gnu_stages, "")?;
    // each stage under its own /usr/bin/time; the side's RSS is their sum
    let rss = |tag: &str, st: &[String]| -> String {
        let timed: Vec<String> = st
            .iter()
            .enumerate()
            .map(|(i, c)| {
                format!(
                    "/usr/bin/time -f %M -o /tmp/{tag}{i} sh -c {}",
                    shell_word(c)
                )
            })
            .collect();
        let sum: Vec<String> = (0..st.len())
            .map(|i| format!("$(tail -n1 /tmp/{tag}{i})"))
            .collect();
        format!(
            "( {} ) >/dev/null 2>/dev/null; echo {tag}_RSS=$(( {} ))\n",
            timed.join(" | "),
            sum.join(" + ")
        )
    };
    let (ucmd, gcmd) = (us.join(" | "), gs.join(" | "));
    let mut script = String::from("cd /tmp\n");
    script.push_str(&rss("GVNIX", &us));
    script.push_str(&rss("GNU", &gs));
    script.push_str(&format!(
        "hyperfine -N --warmup 3 --runs 10 --export-json /tmp/h.json {} {} >/dev/null 2>&1 || exit 3\ncat /tmp/h.json\n",
        shell_word(&format!("sh -c {}", shell_word(&ucmd))),
        shell_word(&format!("sh -c {}", shell_word(&gcmd)))
    ));
    let mounts = vec![
        (bin.to_path_buf(), "/usr/local/bin/gvnix"),
        (ws::root().join("tests/corpus"), "/corpus/c"),
        (gen_dir.to_path_buf(), "/corpus/gen"),
    ];
    let out = crate::exec::docker_run(&mounts, None, &["sh".into(), "-c".into(), script])?;
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    if !out.status.success() {
        let line = format!(
            "{}: benchmark did not run: {}",
            b.id,
            String::from_utf8_lossy(&out.stderr).trim()
        );
        println!("  FAIL {line}");
        return Ok((false, line));
    }
    let kib = |key: &str| -> f64 {
        text.lines()
            .find_map(|l| l.strip_prefix(key))
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(0.0)
    };
    let (u_rss, g_rss) = (kib("GVNIX_RSS="), kib("GNU_RSS="));
    let json_start = text.find('{').unwrap_or(0);
    let j: serde_json::Value =
        serde_json::from_str(&text[json_start..]).context("hyperfine JSON")?;
    let mean = |i: usize| j["results"][i]["mean"].as_f64().unwrap_or(0.0);
    let (u_mean, g_mean) = (mean(0), mean(1));
    let wall = if g_mean > 0.0 { u_mean / g_mean } else { 0.0 };
    let rss_limit = rss_limit_kib(b.max_ratio_rss, g_rss, us.len());
    let pass = wall <= b.max_ratio_wall && u_rss <= rss_limit && u_rss > 0.0 && g_rss > 0.0;
    let line = format!(
        "{}: wall {:.2} ms vs GNU pipeline {:.2} ms (x{wall:.2}, max x{}); RSS {:.0} KiB vs GNU {:.0} KiB summed over {} stages (limit {:.0} KiB)",
        b.id,
        u_mean * 1e3,
        g_mean * 1e3,
        b.max_ratio_wall,
        u_rss,
        g_rss,
        gs.len(),
        rss_limit
    );
    println!("  {} {line}", if pass { "PASS" } else { "FAIL" });
    Ok((pass, line))
}

fn shell_word(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// Removes `p` after giving every directory in it u+rwx (a benchmark may have taken them).
fn remove_tree_widened(p: &std::path::Path) {
    if !p.exists() {
        return;
    }
    let _ = std::process::Command::new("chmod")
        .args(["-R", "u+rwx"])
        .arg(p)
        .status();
    let _ = std::fs::remove_dir_all(p);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_startup_excess_comes_off_gvnix_only() {
        // 0.73 ms against 0.47 ms, gvnix --version 0.33 ms, true 0.31 ms
        let s = startup_excess(0.33e-3, 0.31e-3);
        assert!((s - 0.02e-3).abs() < 1e-9);
        let (wall, raw) = wall_ratio(0.73e-3, 0.47e-3, s);
        assert!((raw - 0.73 / 0.47).abs() < 1e-9);
        assert!((wall - 0.71 / 0.47).abs() < 1e-9);
        // a faster gvnix start deducts nothing; a missing timing deducts nothing
        assert_eq!(startup_excess(0.30e-3, 0.31e-3), 0.0);
        assert_eq!(startup_excess(0.0, 0.31e-3), 0.0);
        assert_eq!(wall_ratio(1.0, 0.0, 0.0), (0.0, 0.0));
    }
}

/// The RSS limit of a row whose stages are separate processes: the ratio to GNU's sum, plus
/// 8 MiB for **each** gvnix process (owner, 2026-12-23). Most of a gvnix process's RSS is
/// the program file's pages, which the kernel shares between the processes but every one of
/// them reports; one allowance for the whole row counted them against the applet.
fn rss_limit_kib(ratio: f64, gnu_kib: f64, gvnix_processes: usize) -> f64 {
    ratio * gnu_kib + 8.0 * 1024.0 * gvnix_processes as f64
}

#[cfg(test)]
mod rss_limit_tests {
    use super::rss_limit_kib;

    #[test]
    fn each_gvnix_process_has_its_allowance() {
        assert_eq!(rss_limit_kib(2.0, 1792.0, 1), 11776.0); // one process: as it always was
        assert_eq!(rss_limit_kib(2.0, 3584.0, 2), 23552.0); // uniq-3
    }
}
