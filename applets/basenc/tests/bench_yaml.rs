//! Regression case for the deep-stage red of job 214 (commit 59899429): the
//! `--base58` benchmark rows named corpus items (`bin-256kib`, `base58-256kib`) that
//! `xtask/src/corpus.rs` does not generate, and the harness failed the whole of G10
//! with `unknown corpus item` — but only in the DEEP stage, after the fast gates had
//! gone green and the job was reported done. This test runs in the FAST stage
//! (`cargo test -p applet-basenc`, G3): every `{corpus:<item>}` reference in an active
//! (non-comment) bench row must be an item xtask knows, checked against the corpus
//! module's own COMMITTED/GENERATED lists. Commented-out references are ignored — the
//! pending 256 KiB rows stay commented in `benches/bench.yaml` until their items land
//! on main, and must not fail the gate meanwhile.

use std::path::Path;

fn applet_file(rel: &str) -> Option<String> {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(manifest.join(rel)).ok()
}

/// The item names inside the `pub const COMMITTED` / `pub const GENERATED` arrays of
/// the xtask corpus module.
fn known_items(xtask_corpus_rs: &str) -> Vec<String> {
    let mut items = Vec::new();
    for key in ["pub const COMMITTED", "pub const GENERATED"] {
        let Some(start) = xtask_corpus_rs.find(key) else {
            continue;
        };
        let rest = &xtask_corpus_rs[start..];
        let Some(end) = rest.find("];") else {
            continue;
        };
        for piece in rest[..end].split('"') {
            let name = piece.trim();
            if !name.is_empty()
                && name
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
            {
                items.push(name.to_string());
            }
        }
    }
    items
}

/// One bench.yaml line without its YAML comment: from the first unquoted `#` to the
/// end. (No bench row puts a `#` inside a quoted argument.)
fn active(line: &str) -> String {
    let mut out = String::new();
    let mut quote: Option<char> = None;
    for c in line.chars() {
        match quote {
            Some(q) => {
                out.push(c);
                if c == q {
                    quote = None;
                }
            }
            None => match c {
                '#' => break,
                q @ ('"' | '\'') => {
                    quote = Some(q);
                    out.push(c);
                }
                _ => out.push(c),
            },
        }
    }
    out
}

#[test]
fn bench_rows_name_only_known_corpus_items() {
    let Some(xtask) = applet_file("../../xtask/src/corpus.rs") else {
        // The applet is developed inside the workspace, where this file is always
        // there; outside it there is nothing to check against.
        eprintln!("xtask/src/corpus.rs not found; skipping the corpus-reference check");
        return;
    };
    let items = known_items(&xtask);
    assert!(
        items.iter().any(|k| k == "random-1mib"),
        "could not parse the corpus module's item lists from xtask/src/corpus.rs"
    );
    let bench = applet_file("benches/bench.yaml").expect("benches/bench.yaml");
    let mut refs = 0;
    for (n, line) in bench.lines().enumerate() {
        let line_active = active(line);
        let mut rest = line_active.as_str();
        while let Some(i) = rest.find("{corpus:") {
            let after = &rest[i + "{corpus:".len()..];
            let Some(end) = after.find('}') else {
                panic!(
                    "benches/bench.yaml line {}: unterminated {{{{corpus: reference",
                    n + 1
                );
            };
            let item = &after[..end];
            assert!(
                items.iter().any(|k| k == item),
                "benches/bench.yaml line {}: names corpus item '{item}', which xtask \
                 does not generate (known: {items:?}). G10 only runs in the deep stage, \
                 so this would pass fast and fail deep with 'unknown corpus item' \
                 (job 214, deep round 1); restore or fix the row first",
                n + 1
            );
            refs += 1;
            rest = &after[end + 1..];
        }
    }
    assert!(
        refs > 0,
        "no {{corpus:…}} references found in benches/bench.yaml — the parser is broken"
    );
}
