//! iproute2 6.1.0's own output (tests/fixtures/expect.txt) for the cases of the text and
//! errors suites, against this applet run in-process — over the recording made in the same
//! container run as the expectations (tests/fixtures/net.txt) for the dump cases, and over no
//! network at all for the option and FILTER cases. The live comparison is G5's netdiff; this
//! one runs anywhere, without a container, and it is what drives `run()`'s dump —
//! `socket_line`, the render, `print_summary`, the FILTER's `eval` — in G3's count.
//! Model: applet/ip's src/iproute2_cases.rs.

use crate::Ss;

#[cfg(test)]
struct Case {
    id: String,
    args: Vec<String>,
    /// `plain`: the recording, `/etc/services` and the cgroup fixture.
    /// `proc`: the same plus the `/proc` tree (ss's `-p` owners and `-s`'s `Tcp: CurrEstab`).
    /// `none`: no hooks, because the case answers before the run opens netlink.
    env: &'static str,
    code: u8,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
}

#[cfg(test)]
fn fixture(name: &str) -> String {
    format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"))
}

#[cfg(test)]
/// The env of one case: the four hooks of the card §8 fixture, plus the `/proc` tree for a
/// `proc` case. Paths are absolute, as the run's cwd is the crate directory.
fn case_env(kind: &str) -> Vec<(&'static str, String)> {
    if kind == "none" {
        return Vec::new();
    }
    let mut v = vec![
        ("GVNIX_TEST_NETLINK", fixture("net.txt")),
        ("GVNIX_TEST_ETC_SERVICES", fixture("services")),
        ("GVNIX_TEST_CGROUP", fixture("cgroups")),
        ("COLUMNS", "200".into()),
    ];
    if kind == "proc" {
        v.push(("GVNIX_TEST_PROC", fixture("proc")));
    }
    v
}

#[cfg(test)]
/// `=== ID` / `args: …` / `env: plain|proc` / `code: N` / `--- stdout LEN` LEN bytes /
/// `--- stderr LEN` LEN bytes.
fn cases() -> Vec<Case> {
    let b = std::fs::read(fixture("expect.txt")).expect("expect.txt");
    let mut v = Vec::new();
    let mut i = 0;
    let line = |i: &mut usize| -> String {
        let end = b[*i..]
            .iter()
            .position(|&c| c == b'\n')
            .map_or(b.len(), |p| *i + p);
        // lint: allow(lossy) the fixture's headers are ASCII by construction
        let l = String::from_utf8_lossy(&b[*i..end]).into_owned();
        *i = end + 1;
        l
    };
    let block = |i: &mut usize, h: &str| -> Vec<u8> {
        let n: usize = h
            .rsplit(' ')
            .next()
            .and_then(|x| x.parse().ok())
            .expect("length");
        let d = b[*i..*i + n].to_vec();
        *i += n + 1;
        d
    };
    while i < b.len() {
        let l = line(&mut i);
        if !l.starts_with("=== ") || l[4..].starts_with('#') {
            continue; // the file's comment block
        }
        let id = l[4..].to_string();
        let args = line(&mut i);
        let env = line(&mut i);
        let code = line(&mut i);
        let h = line(&mut i);
        let stdout = block(&mut i, &h);
        let h = line(&mut i);
        let stderr = block(&mut i, &h);
        v.push(Case {
            id,
            args: args
                .trim_start_matches("args:")
                .split_whitespace()
                .map(String::from)
                .collect(),
            env: match env.trim_start_matches("env:").trim() {
                "proc" => "proc",
                "none" => "none",
                _ => "plain",
            },
            code: code
                .trim_start_matches("code:")
                .trim()
                .parse()
                .expect("code"),
            stdout,
            stderr,
        });
    }
    v
}

/// Every case prints what iproute2 printed: in the network the recording captured for the
/// dump cases, and word for word for the option and FILTER cases. The
/// recording fixes the sockets, their inodes and every counter, so the line order is
/// ss's own database order and needs no normalisation here (two runs of this test over the
/// same recording agree; NOTES.md 1 is about the live dump, not the replay).
#[test]
fn every_case_prints_what_iproute2_printed() {
    let all = cases();
    assert!(all.len() > 30, "{} cases", all.len());
    let mut bad = Vec::new();
    for c in &all {
        let args: Vec<&str> = c.args.iter().map(String::as_str).collect();
        let env = case_env(c.env);
        let env: Vec<(&str, &str)> = env.iter().map(|(k, v)| (*k, v.as_str())).collect();
        let out = gvnix_applet_api::testing::run_env::<Ss>(&args, b"", &env);
        let same = out.code == c.code && out.stdout == c.stdout && out.stderr == c.stderr;
        if !same {
            bad.push(format!(
                "{} ({}): code {} want {}\n--- got\n{}--- want\n{}--- stderr got\n{}--- stderr want\n{}",
                c.id,
                c.args.join(" "),
                out.code,
                c.code,
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&c.stdout),
                String::from_utf8_lossy(&out.stderr),
                String::from_utf8_lossy(&c.stderr),
            ));
        }
    }
    assert!(
        bad.is_empty(),
        "{} of {} differ:\n{}",
        bad.len(),
        all.len(),
        bad.join("\n")
    );
}
