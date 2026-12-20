//! The generated part of the edge suite (G9, 05): hostile inputs that must never crash,
//! hang, or panic the applet. Cases in `tests/golden/edge.yaml` run in addition.

use crate::exec::{self, Job};
use crate::golden::{CaseResult, Verdict};
use crate::ws;
use anyhow::Result;
use std::path::Path;

const TIMEOUT_MS: u64 = 30_000;

/// Whether a status in the shell's encoding (128 + n for a signal) is a death by signal.
/// Signals stop at 64 (`SIGRTMAX` on Linux), so 193–255 are exit codes an applet chose:
/// iproute2's `exit(-1)` is 255, and `ip` keeps it (2026-11-30: ip's G9 read it as
/// "signal 127").
fn is_signal(code: i32) -> bool {
    (129..=128 + 64).contains(&code)
}

/// Killed by SIGPIPE after its output reached the cap ([`HUGE_STDOUT`]): how `| head` ends
/// a stream, not a finding (an endless applet such as `yes`; yes's CONTRACT_REQUEST 1).
fn cut_then_sigpipe(out: &exec::Outcome) -> bool {
    out.code == 141 && out.stdout.len() >= HUGE_STDOUT
}

fn check(id: &str, out: &exec::Outcome) -> CaseResult {
    let stderr = String::from_utf8_lossy(&out.stderr);
    let mut f = Vec::new();
    if out.timed_out {
        f.push(format!("hang: no exit within {TIMEOUT_MS} ms"));
    }
    if out.code == 101 || stderr.contains("panicked at") {
        f.push(format!(
            "panic: {}",
            stderr.lines().take(3).collect::<Vec<_>>().join(" | ")
        ));
    } else if is_signal(out.code) && !out.timed_out && !cut_then_sigpipe(out) {
        f.push(format!("killed by signal {}", out.code - 128));
    }
    CaseResult {
        id: id.to_string(),
        verdict: if f.is_empty() {
            Verdict::Pass
        } else {
            Verdict::Fail(f)
        },
    }
}

pub fn run_generated(name: &str) -> Result<Vec<CaseResult>> {
    let bin = ws::gvnix_bin()?;
    let scratch = exec::scratch(&format!("edge-{name}-"))?;
    let mut results = Vec::new();
    let mut n = 0;
    let mut run = |id: String,
                   files: &[(&str, &[u8])],
                   args: Vec<String>,
                   stdin: Option<Vec<u8>>|
     -> Result<()> {
        n += 1;
        let dir = scratch.path().join(format!("e{n}"));
        std::fs::create_dir_all(&dir)?;
        for (f, c) in files {
            std::fs::write(dir.join(f), c)?;
        }
        let mut job = job(&dir, name, args);
        job.stdin = stdin;
        results.push(check(&id, &exec::run_host(&job, &bin)?));
        Ok(())
    };
    let long = std::fs::read(crate::corpus::path("long-line-64mib")?)?;
    let inputs: Vec<(&str, Vec<u8>)> = vec![
        ("empty", Vec::new()),
        ("no-trailing-newline", b"a\nb".to_vec()),
        ("long-line-64mib", long),
        ("invalid-utf8", b"\xff\xfe\xc3\x28\n\x80\n".to_vec()),
        ("nul-bytes", b"a\0b\n\0\n".to_vec()),
    ];
    // a card can pin the stdin rows' arguments (a bare `updatedb` would walk `/`)
    let stdin_args = crate::spec::Spec::load(name)?
        .edge_stdin_args()
        .unwrap_or_default();
    for (label, data) in &inputs {
        run(
            format!("edge-stdin-{label}"),
            &[],
            stdin_args.clone(),
            Some(data.clone()),
        )?;
        run(
            format!("edge-operand-{label}"),
            &[("input", data)],
            vec!["input".into()],
            None,
        )?;
    }
    run(
        "edge-operand-dev-null".into(),
        &[],
        vec!["/dev/null".into()],
        None,
    )?;
    for fname in ["with space", "-leading-dash", "new\nline"] {
        let arg = if fname.starts_with('-') {
            format!("./{fname}")
        } else {
            fname.to_string()
        };
        run(
            format!("edge-name-{}", fname.replace(['\n', ' '], "_")),
            &[(fname, b"x\n")],
            vec![arg],
            None,
        )?;
    }
    results.extend(huge_arguments(name, &bin, scratch.path())?);
    let sinks = crate::spec::Spec::load(name)?.operands_are_sinks();
    results.extend(crate::platform_edge::special_cases(
        name,
        &bin,
        scratch.path(),
        sinks,
    )?);
    Ok(results)
}

#[cfg_attr(not(unix), allow(dead_code))] // used by the Unix-only edge cases
pub fn result_for(id: &str, out: &exec::Outcome) -> CaseResult {
    check(id, out)
}

#[cfg_attr(not(unix), allow(dead_code))]
/// An edge case's job: `gvnix <name> args…` in `dir`. A case checks only for crashes and
/// hangs, so it also gets `TMPDIR`/`TMP`/`TEMP` = `dir`: an applet that falls back to the
/// temporary directory (`mktemp` with no TEMPLATE, `sort`'s spill files) writes into the
/// case's own directory, which is removed with the suite, never into the host's `/tmp`.
pub fn job(dir: &Path, name: &str, args: Vec<String>) -> Job {
    let mut argv = vec!["gvnix".to_string(), name.to_string()];
    argv.extend(args);
    let d = dir.display().to_string();
    Job {
        dir: dir.to_path_buf(),
        argv,
        stdin: None,
        env: ["TMPDIR", "TMP", "TEMP"]
            .into_iter()
            .map(|k| (k.to_string(), d.clone()))
            // No generated case reaches the network (2026-12-07: `curl 1 …` connected to
            // 0.0.0.1, which never answers): names resolve to nothing, and a literal
            // address of any class is refused by the policy (curl exits 6 or 7 at once).
            .chain([
                ("GVNIX_TEST_RESOLVE".to_string(), String::new()),
                (
                    "GVNIX_TEST_POLICY".to_string(),
                    "deny-net:loopback,private,link-local,cgnat,multicast,reserved,public"
                        .to_string(),
                ),
            ])
            .collect(),
        timeout_ms: TIMEOUT_MS,
        signal_after_ms: None,
        // Output is cut at 1 MiB, as `| head -c` would (yes's CONTRACT_REQUEST 1, 2026-12-02):
        // a case looks for crashes, panics and hangs, never at output bytes, and an applet
        // with no end (`yes`) would otherwise run into the timeout as a "hang".
        max_stdout: Some(HUGE_STDOUT),
        during: Vec::new(),
        pty: false,
    }
}

/// Values that ask for an astronomical amount of something: a count, width, precision,
/// exponent, range end, or a printf field. GNU accepts many of them, so applets may too;
/// what they may not do is allocate in proportion to the number (05 §G9, 08 §"Huge
/// arguments"). Output is cut at [`HUGE_STDOUT`], as `| head -c` would.
const HUGE_VALUES: &[&str] = &[
    "2147483647",
    "18446744073709551615",
    "99999999999999999999999999",
    "-9223372036854775808",
    "1e999999999",
    "1e-999999999",
    "1-18446744073709551615",
    "%2147483646d",
    "%.2147483646f",
    "%01000000000g",
];
const HUGE_STDOUT: usize = 1 << 20;
const HUGE_TIMEOUT_MS: u64 = 10_000;
/// Files a huge-argument case may create (`GVNIX_TEST_MAX_FILES`, api-0.97).
const HUGE_FILES: u64 = 4096;
/// Peak RSS growth over `gvnix --version` allowed for a `bounded_memory` applet.
const HUGE_RSS_MIB: u64 = 64;

fn huge_arguments(name: &str, bin: &Path, scratch: &Path) -> Result<Vec<CaseResult>> {
    let spec = crate::spec::Spec::load(name)?;
    let bounded = spec.bounded_memory();
    // Long options that take a value (`--width=WIDTH`, `--numeric-suffixes[=FROM]`).
    let re = regex::Regex::new(r"(--[A-Za-z0-9][A-Za-z0-9-]*)\[?=").expect("regex");
    let mut opts: Vec<String> = Vec::new();
    for (flag, _) in spec.flags_in_scope() {
        for c in re.captures_iter(&flag) {
            if !opts.contains(&c[1].to_string()) {
                opts.push(c[1].to_string());
            }
        }
    }
    let base = crate::golden::rss_baseline_kib();
    let mut out = Vec::new();
    let mut n = 0;
    let mut cases: Vec<(String, Vec<String>)> = Vec::new();
    for v in HUGE_VALUES {
        cases.push((format!("operand {v}"), vec![(*v).to_string()]));
        cases.push((
            format!("operands 1 {v}"),
            vec!["1".into(), (*v).to_string()],
        ));
        cases.push((
            format!("operands {v} 1"),
            vec![(*v).to_string(), "1".into()],
        ));
        for o in &opts {
            // a file operand (cut, fold, head) and a numeric one (seq, sleep)
            for operand in ["input", "1"] {
                cases.push((
                    format!("{o}={v} {operand}"),
                    vec![format!("{o}={v}"), operand.into()],
                ));
            }
        }
    }
    for (label, args) in cases {
        n += 1;
        let dir = scratch.join(format!("huge{n}"));
        std::fs::create_dir_all(&dir)?;
        std::fs::write(dir.join("input"), b"a\nb\n")?;
        let mut job = job(&dir, name, args);
        job.stdin = Some(b"a\nb\n".to_vec());
        job.timeout_ms = HUGE_TIMEOUT_MS;
        job.max_stdout = Some(HUGE_STDOUT);
        // `sleep 1e999999999` is a legitimate wait, not a hang.
        job.env.push(("GVNIX_TEST_MAX_SLEEP".into(), "10".into()));
        // An argument that names endless files (`split -n 18446744073709551615`) is cut the
        // way stdout is: past HUGE_FILES new files, creation fails with EDQUOT (api-0.97).
        job.env
            .push(("GVNIX_TEST_MAX_FILES".into(), HUGE_FILES.to_string()));
        let o = exec::run_host(&job, bin)?;
        let id = format!("edge-huge {label}");
        let mut r = check(&id, &o);
        if o.timed_out {
            r.verdict = Verdict::Fail(vec![format!(
                "hang: no exit within {HUGE_TIMEOUT_MS} ms (output is cut at 1 MiB, so a \
                 streaming applet stops on EPIPE)"
            )]);
        } else if o.code == 141 && r.verdict != Verdict::Pass {
            // killed by SIGPIPE after the cut: that is how `| head` ends a stream
            r.verdict = Verdict::Pass;
        }
        if bounded
            && r.verdict == Verdict::Pass
            && let (Some(peak), Some(b)) = (o.max_rss_kib, base)
            && peak.saturating_sub(b) > HUGE_RSS_MIB * 1024
        {
            r.verdict = Verdict::Fail(vec![format!(
                "peak RSS grew by {} MiB for a {}-byte argument (limit {HUGE_RSS_MIB} MiB): \
                 memory must not scale with a numeric argument",
                peak.saturating_sub(b) / 1024,
                label.len()
            )]);
        }
        out.push(r);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outcome(code: i32, stdout: usize) -> exec::Outcome {
        exec::Outcome {
            stdout: vec![b'y'; stdout],
            code,
            ..Default::default()
        }
    }

    /// yes's CONTRACT_REQUEST 1: an endless stream cut at the cap ends by SIGPIPE, which is
    /// no finding; a SIGPIPE before the cap still is.
    #[test]
    fn a_sigpipe_after_the_cut_is_not_a_finding() {
        assert_eq!(
            check("c", &outcome(141, HUGE_STDOUT)).verdict,
            Verdict::Pass
        );
        assert_ne!(check("c", &outcome(141, 10)).verdict, Verdict::Pass);
        assert_ne!(
            check("c", &outcome(139, HUGE_STDOUT)).verdict,
            Verdict::Pass
        );
    }

    #[test]
    fn only_129_to_192_are_signals() {
        assert!(is_signal(130) && is_signal(137) && is_signal(141) && is_signal(192));
        assert!(!is_signal(128) && !is_signal(255) && !is_signal(193) && !is_signal(1));
    }
}
