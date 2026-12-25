//! docs/guides/21-wait-for-a-job.md: every ```console example in it is run, and must print what
//! the guide shows. A comment `<!-- answers: A | B -->` above a block is what `gh` and
//! `kubectl` answer there, one for each call (docs/guides/examples/wait-for-a-job/stand-ins).
#![cfg(target_os = "linux")]

use std::path::Path;
use std::process::Command;

struct Block {
    line: usize,
    answers: Option<String>,
    /// Each command with the output that follows it.
    steps: Vec<(String, String)>,
}

fn blocks(guide: &str) -> Vec<Block> {
    let mut out = Vec::new();
    let mut answers = None;
    let mut lines = guide.lines().enumerate();
    while let Some((n, l)) = lines.next() {
        if let Some(a) = l.strip_prefix("<!-- answers:") {
            let a = a.strip_suffix("-->").expect("one line");
            let a: Vec<&str> = a.split(" | ").map(str::trim).collect();
            answers = Some(a.join("\n") + "\n");
        }
        if l != "```console" {
            continue;
        }
        let mut steps: Vec<(String, String)> = Vec::new();
        for (_, l) in lines.by_ref().take_while(|(_, l)| *l != "```") {
            match (l.strip_prefix("$ "), steps.last_mut()) {
                (Some(c), _) => steps.push((c.to_string(), String::new())),
                (None, Some((_, o))) => *o += &format!("{l}\n"),
                (None, None) => panic!("line {}: output before a command", n + 1),
            }
        }
        out.push(Block {
            line: n + 1,
            answers: answers.take(),
            steps,
        });
    }
    out
}

/// The numbers after these keys differ from run to run.
fn without_times(s: &str) -> String {
    let mut s = s.to_string();
    for k in ["started", "ended", "elapsed_ms", "slept_ms"] {
        let key = format!("\"{k}\":");
        let parts: Vec<&str> = s.split(&key).collect();
        let cut = |p: &&str| {
            p.trim_start_matches(|c: char| c.is_ascii_digit())
                .to_string()
        };
        let rest: Vec<String> = parts.iter().skip(1).map(cut).collect();
        let first = parts.first().map_or(String::new(), |p| (*p).to_string());
        s = std::iter::once(first)
            .chain(rest)
            .collect::<Vec<_>>()
            .join(&key);
    }
    s
}

#[test]
fn the_guide_prints_what_it_shows() {
    let guides = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/guides");
    let guide = std::fs::read_to_string(guides.join("21-wait-for-a-job.md")).unwrap();
    let t = tempfile::tempdir().unwrap();
    let dir = t.path().join("examples/wait-for-a-job");
    std::fs::create_dir_all(dir.join("bin")).unwrap();
    let from = guides.join("examples/wait-for-a-job");
    for sub in ["", "stand-ins"] {
        std::fs::create_dir_all(dir.join(sub)).unwrap();
        for e in std::fs::read_dir(from.join(sub)).unwrap() {
            let e = e.unwrap();
            if e.file_type().unwrap().is_file() {
                std::fs::copy(e.path(), dir.join(sub).join(e.file_name())).unwrap();
            }
        }
    }
    std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_gvnix"), dir.join("bin/gvnix")).unwrap();
    let path = format!(
        "{0}/bin:{0}/stand-ins:{1}",
        dir.display(),
        std::env::var("PATH").unwrap()
    );

    let blocks = blocks(&guide);
    let mut ran = 0;
    for b in &blocks {
        let answers = dir.join("answers");
        std::fs::write(&answers, b.answers.as_deref().unwrap_or("")).unwrap();
        for (command, shown) in &b.steps {
            if command.starts_with("cd ") {
                continue;
            }
            let o = Command::new("sh")
                .args(["-c", &format!("exec 2>&1; {command}")])
                .current_dir(&dir)
                .env_clear()
                .env("PATH", &path)
                .env("LC_ALL", "C.UTF-8")
                .env("HOME", t.path())
                .env("ANSWERS", &answers)
                .output()
                .unwrap();
            let got = String::from_utf8_lossy(&o.stdout);
            assert_eq!(
                without_times(&got),
                without_times(shown),
                "the block at line {}: {command}",
                b.line
            );
            ran += 1;
        }
        let left = std::fs::read_to_string(&answers).unwrap();
        assert_eq!(left, "", "line {}: answers not asked for", b.line);
    }
    assert!(ran >= 11, "only {ran} commands found in the guide");
}
