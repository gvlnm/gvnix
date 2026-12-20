//! `upstream <name> [--tests]` (C0.11) and `uutils-tests <name>` (C0.13).

use crate::spec::Spec;
use crate::ws;
use anyhow::{Context, Result, bail};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

#[derive(Debug)]
pub struct Upstream {
    /// Vendored tree, e.g. `vendor/uutils-coreutils`.
    pub tree: PathBuf,
    /// Source directory of this utility.
    pub src: PathBuf,
    /// Upstream test files for this utility.
    pub tests: Vec<PathBuf>,
}

/// Locates the vendored upstream of `name` from its spec card (`None` = fresh/gvnix-native).
pub fn locate(name: &str) -> Result<Option<Upstream>> {
    let spec = Spec::load(name)?;
    let cell = spec.get("Upstream").unwrap_or("fresh");
    let re = regex::Regex::new(r"`(vendor/uutils-[a-z-]+)(/[^`]*)?`")?;
    let (tree, src) = match re.captures(cell) {
        Some(c) => {
            let tree = ws::root().join(&c[1]);
            let src = match c.get(2) {
                Some(p) if p.as_str().len() > 1 => {
                    ws::root().join(format!("{}{}", &c[1], p.as_str()))
                }
                _ => default_src(&tree, name),
            };
            (tree, src)
        }
        None => return Ok(None),
    };
    if !src.exists() {
        bail!(
            "upstream source {} (from the spec card) does not exist",
            src.display()
        );
    }
    let mut tests = Vec::new();
    for e in walkdir::WalkDir::new(tree.join("tests"))
        .max_depth(2)
        .into_iter()
        .filter_map(Result::ok)
    {
        let f = e.file_name().to_string_lossy();
        if f == format!("test_{name}.rs")
            || (f.starts_with(&format!("{name}_")) && f.ends_with("tests.rs"))
        {
            tests.push(e.into_path());
        }
    }
    tests.sort();
    Ok(Some(Upstream { tree, src, tests }))
}

fn default_src(tree: &Path, name: &str) -> PathBuf {
    for c in [
        tree.join("src/uu").join(name),
        tree.join("src").join(name),
        tree.join("src"),
    ] {
        if c.exists() {
            return c;
        }
    }
    tree.join("src")
}

pub fn rs_files(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = walkdir::WalkDir::new(dir)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|e| e.path().extension().is_some_and(|x| x == "rs"))
        .map(|e| e.into_path())
        .collect();
    v.sort();
    v
}

/// Names of `#[test]` functions in a Rust file (including inside modules).
pub fn test_fns(path: &Path) -> Result<Vec<String>> {
    let text = std::fs::read_to_string(path)?;
    let file = syn::parse_file(&text).with_context(|| format!("parsing {}", path.display()))?;
    let mut out = Vec::new();
    fn walk(items: &[syn::Item], out: &mut Vec<String>) {
        for i in items {
            match i {
                syn::Item::Fn(f)
                    if f.attrs.iter().any(|a| {
                        a.path().is_ident("test")
                            || a.path().segments.last().is_some_and(|s| s.ident == "test")
                    }) =>
                {
                    out.push(f.sig.ident.to_string());
                }
                syn::Item::Mod(m) => {
                    if let Some((_, items)) = &m.content {
                        walk(items, out);
                    }
                }
                _ => {}
            }
        }
    }
    walk(&file.items, &mut out);
    Ok(out)
}

/// The text of `pub fn uu_app()` in `src`, if any.
fn uu_app(src: &Path) -> Result<Option<(PathBuf, String)>> {
    for f in rs_files(src) {
        let text = std::fs::read_to_string(&f)?;
        if let Some(i) = text.find("pub fn uu_app()") {
            let start = text[..i].rfind("\n\n").map(|j| j + 2).unwrap_or(i);
            let open = text[i..].find('{').map(|j| i + j).unwrap_or(i);
            let (mut depth, mut end) = (0i32, open);
            for (k, ch) in text[open..].char_indices() {
                match ch {
                    '{' => depth += 1,
                    '}' => {
                        depth -= 1;
                        if depth == 0 {
                            end = open + k + 1;
                            break;
                        }
                    }
                    _ => {}
                }
            }
            return Ok(Some((f, text[start..end].to_string())));
        }
    }
    Ok(None)
}

pub fn show(name: &str, tests: bool) -> Result<()> {
    let Some(u) = locate(name)? else {
        println!("{name}: no vendored upstream (spec card says fresh / gvnix-native)");
        return Ok(());
    };
    let rel = |p: &Path| {
        p.strip_prefix(ws::root())
            .unwrap_or(p)
            .display()
            .to_string()
    };
    println!("# upstream of `{name}` (pinned commit: see vendor/UPSTREAM.md)\n");
    println!("tree: {}\nsource files:", rel(&u.tree));
    for f in rs_files(&u.src) {
        let lines = std::fs::read_to_string(&f)
            .map(|t| t.lines().count())
            .unwrap_or(0);
        println!("  {} ({lines} lines)", rel(&f));
    }
    match uu_app(&u.src)? {
        Some((f, body)) => println!("\n# uu_app() in {}\n\n{body}\n", rel(&f)),
        None => println!("\n(no uu_app() found)\n"),
    }
    println!("test files:");
    for t in &u.tests {
        println!("  {}", rel(t));
    }
    if tests {
        println!(
            "\n# upstream test functions (port each in-scope one into tests/uutils.rs, same name;"
        );
        println!(
            "# list the rest under \"Excluded upstream tests\" in applets/{name}/UPSTREAM.md)\n"
        );
        for t in &u.tests {
            for f in test_fns(t)? {
                println!("{f}");
            }
        }
    }
    Ok(())
}

/// Names listed under "Excluded upstream tests" in an applet's UPSTREAM.md.
pub fn excluded(upstream_md: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut inside = false;
    let name =
        regex::Regex::new(r"^\s*(?:[-*]\s*|\|\s*)`?([A-Za-z_][A-Za-z0-9_]*)`?").expect("regex");
    for line in upstream_md.lines() {
        if line.starts_with('#') {
            inside = line
                .to_ascii_lowercase()
                .contains("excluded upstream tests");
            continue;
        }
        if inside && let Some(c) = name.captures(line) {
            let n = &c[1];
            if n != "Test" && !n.chars().all(|ch| ch == '-') {
                out.insert(n.to_string());
            }
        }
    }
    out
}

/// Upstream tests that are neither ported nor excluded.
pub fn unaccounted(
    upstream: &[String],
    ported: &BTreeSet<String>,
    excluded: &BTreeSet<String>,
) -> Vec<String> {
    upstream
        .iter()
        .filter(|t| !ported.contains(*t) && !excluded.contains(*t))
        .cloned()
        .collect()
}

pub fn uutils_tests(name: &str) -> Result<bool> {
    let dir = ws::applet_dir(name);
    let Some(u) = locate(name)? else {
        println!("uutils-tests {name}: n/a (no upstream)");
        return run_ported(name);
    };
    let mut upstream = Vec::new();
    for t in &u.tests {
        upstream.extend(test_fns(t)?);
    }
    let ported_file = dir.join("tests/uutils.rs");
    let ported: BTreeSet<String> = if ported_file.exists() {
        test_fns(&ported_file)?.into_iter().collect()
    } else {
        BTreeSet::new()
    };
    let excl = excluded(&std::fs::read_to_string(dir.join("UPSTREAM.md")).unwrap_or_default());
    let missing = unaccounted(&upstream, &ported, &excl);
    println!(
        "uutils-tests {name}: {} upstream tests, {} ported, {} excluded, {} unaccounted",
        upstream.len(),
        upstream.iter().filter(|t| ported.contains(*t)).count(),
        upstream.iter().filter(|t| excl.contains(*t)).count(),
        missing.len()
    );
    for m in &missing {
        println!(
            "  MISSING {m}: port it into tests/uutils.rs or list it under \"Excluded upstream tests\" in UPSTREAM.md"
        );
    }
    let ran = run_ported(name)?;
    Ok(missing.is_empty() && ran)
}

fn run_ported(name: &str) -> Result<bool> {
    let bin = ws::gvnix_bin()?;
    let mut cmd = ws::cargo();
    cmd.args([
        "test",
        "--quiet",
        "-p",
        &format!("applet-{name}"),
        "--test",
        "uutils",
    ])
    .env("GVNIX_TEST_BIN", &bin);
    let (ok, out) = ws::run_capture(&mut cmd)?;
    for l in out
        .lines()
        .filter(|l| l.contains("test result") || l.contains("FAILED") || l.contains("panicked"))
    {
        println!("  {l}");
    }
    Ok(ok)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_upstream_card_resolves() {
        for e in crate::spec::load_catalog().unwrap() {
            let fresh = Spec::load(&e.name).unwrap().is_fresh();
            let u = locate(&e.name).unwrap();
            assert_eq!(u.is_none(), fresh, "{}", e.name);
            if let Some(u) = u {
                assert!(u.src.exists(), "{}", e.name);
                assert!(!u.tests.is_empty(), "{}: no upstream test file", e.name);
                let n: usize = u.tests.iter().map(|t| test_fns(t).unwrap().len()).sum();
                assert!(n > 0, "{}: no test functions", e.name);
            }
        }
    }

    #[test]
    fn excluded_parses_table_and_bullets() {
        let md = "# x\n## Excluded upstream tests\n\n| Test | Reason |\n|---|---|\n| `test_a` | locale |\n- test_b: out of scope\n\n## Upstream bugs found\n- test_c\n";
        let e = excluded(md);
        assert_eq!(e.into_iter().collect::<Vec<_>>(), vec!["test_a", "test_b"]);
    }

    #[test]
    fn seeded_missing_test_is_reported() {
        let up = vec![
            "test_a".to_string(),
            "test_b".to_string(),
            "test_c".to_string(),
        ];
        let ported: BTreeSet<String> = ["test_a".to_string()].into();
        let excl: BTreeSet<String> = ["test_b".to_string()].into();
        assert_eq!(unaccounted(&up, &ported, &excl), vec!["test_c"]);
    }
}
