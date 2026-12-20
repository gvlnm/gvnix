//! iproute2 6.1.0's own output (tests/fixtures/expect.txt) for every case of the network
//! differential, against this applet run in-process over the recording made in the same
//! container run (tests/fixtures/net.txt). The live comparison is G5's netdiff; this one
//! runs anywhere, without a container.

use crate::Ip;

#[cfg(test)]
struct Case {
    id: String,
    args: Vec<String>,
    code: u8,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
}

#[cfg(test)]
fn fixture(name: &str) -> String {
    format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"))
}

#[cfg(test)]
/// `=== ID` / `args: …` / `code: N` / `--- stdout LEN` LEN bytes / `--- stderr LEN` LEN bytes.
fn cases() -> Vec<Case> {
    let b = std::fs::read(fixture("expect.txt")).expect("expect.txt");
    let mut v = Vec::new();
    let mut i = 0;
    let line = |i: &mut usize| -> String {
        let end = b[*i..]
            .iter()
            .position(|&c| c == b'\n')
            .map_or(b.len(), |p| *i + p);
        let l = String::from_utf8(b[*i..end].to_vec()).expect("utf-8 header");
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
        let Some(id) = l.strip_prefix("=== ") else {
            continue;
        };
        let args = line(&mut i);
        let code = line(&mut i);
        let h = line(&mut i);
        let stdout = block(&mut i, &h);
        let h = line(&mut i);
        let stderr = block(&mut i, &h);
        v.push(Case {
            id: id.to_string(),
            args: args
                .trim_start_matches("args:")
                .split_whitespace()
                .map(String::from)
                .collect(),
            code: code.trim_start_matches("code: ").parse().expect("code"),
            stdout,
            stderr,
        });
    }
    v
}

#[test]
fn every_case_prints_what_iproute2_printed_in_the_recorded_network() {
    let net = fixture("net.txt");
    let names = fixture("iproute2");
    let env = [
        ("GVNIX_TEST_NETLINK", net.as_str()),
        ("GVNIX_TEST_IPROUTE2_DIR", names.as_str()),
        ("COLUMNS", "200"),
    ];
    let all = cases();
    assert!(all.len() > 100, "{} cases", all.len());
    let mut bad = Vec::new();
    for c in &all {
        let args: Vec<&str> = c.args.iter().map(String::as_str).collect();
        let out = gvnix_applet_api::testing::run_env::<Ip>(&args, b"", &env);
        // the version text is the core's (08 §2, api-0.137; netdiff's `version: true`)
        if c.id == "ip-version" || c.id == "ip-Version" {
            let want = crate::run::version_text();
            assert_eq!(
                (out.code, out.stdout.as_slice(), out.stderr.as_slice()),
                (c.code, want.as_bytes(), c.stderr.as_slice()),
                "{}",
                c.id
            );
            continue;
        }
        // neighbours come in the kernel's hash order, which can change between two dumps
        // an expiry counts down between the recording and iproute2's run: its digits compare
        // by shape
        let norm = |b: &[u8]| -> Vec<u8> {
            let b = expiry_shape(b);
            if !c
                .args
                .iter()
                .any(|a| crate::args::matches(a, "neighbour") || a == "n")
            {
                return b;
            }
            let mut l: Vec<&[u8]> = b.split(|&x| x == b'\n').collect();
            l.sort();
            l.join(&b'\n')
        };
        let same =
            out.code == c.code && norm(&out.stdout) == norm(&c.stdout) && out.stderr == c.stderr;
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

/// `expires 3598sec` → `expires 9sec`, `"expires": 3598` → `"expires": 9`.
#[cfg(test)]
fn expiry_shape(b: &[u8]) -> Vec<u8> {
    let t = String::from_utf8_lossy(b); // lint: allow(lossy) test normalisation
    let mut out = String::new();
    let mut rest: &str = &t;
    while let Some(k) = rest.find("expires") {
        out.push_str(&rest[..k + 7]);
        rest = &rest[k + 7..];
        let pre: String = rest
            .chars()
            .take_while(|c| *c == ' ' || *c == '"' || *c == ':')
            .collect();
        out.push_str(&pre);
        rest = &rest[pre.len()..];
        let digits = rest.chars().take_while(|c| c.is_ascii_digit()).count();
        if digits > 0 {
            out.push('9');
            rest = &rest[digits..];
        }
    }
    out.push_str(rest);
    out.into_bytes()
}
