//! `catalog-check` (C0.8): registered applets vs `docs/applets/CATALOG.md`.

use crate::lint::is_reserved_long;
use crate::spec::{CatalogEntry, Spec};
use crate::ws;
use anyhow::Result;
use serde_json::Value;

/// Pure check, so seeded mismatches can be unit-tested. `registered` is `--gvnix-introspect` JSON.
pub fn check(
    catalog: &[CatalogEntry],
    milestone: u32,
    registered: &[Value],
    dirs: &[String],
    has_spec: &dyn Fn(&str) -> bool,
    spec_owner: &dyn Fn(&str) -> Option<String>,
) -> Vec<String> {
    let mut errs = Vec::new();
    let reg_name = |v: &Value| v["name"].as_str().unwrap_or("").to_string();
    let reg: Vec<String> = registered.iter().map(reg_name).collect();
    for e in catalog {
        if !has_spec(&e.name) {
            errs.push(format!(
                "{}: no spec card docs/applets/{}.md",
                e.name, e.name
            ));
        }
        if let Some(o) = spec_owner(&e.name)
            && o != e.owner
        {
            errs.push(format!(
                "{}: owner is {} in CATALOG.md but {o} in the spec card",
                e.name, e.owner
            ));
        }
        if e.milestone < milestone && !reg.contains(&e.name) {
            errs.push(format!(
                "{}: missing (milestone M{} is done, but no applet is registered)",
                e.name, e.milestone
            ));
        }
    }
    for d in dirs {
        if !reg.contains(d) {
            errs.push(format!(
                "{d}: applets/{d}/ exists but registers no applet (register_applet! missing?)"
            ));
        }
    }
    for v in registered {
        let name = reg_name(v);
        let Some(e) = catalog.iter().find(|e| e.name == name) else {
            if !ws::FIXTURE_APPLETS.contains(&name.as_str()) {
                errs.push(format!("{name}: extra (registered, but not in CATALOG.md)"));
            }
            continue;
        };
        let kind = v["kind"].as_str().unwrap_or("");
        if !e.kind.split('/').any(|k| k.trim() == kind) {
            errs.push(format!(
                "{name}: kind is {kind}, CATALOG.md says {}",
                e.kind
            ));
        }
        let gnu = v["gnu_ref"].as_str().unwrap_or("");
        if gnu != e.gnu_ref {
            errs.push(format!(
                "{name}: gnu_ref is `{gnu}`, CATALOG.md says `{}`",
                e.gnu_ref
            ));
        }
        errs.extend(reserved_collisions(v));
    }
    errs
}

/// The options of one registered applet (`--gvnix-introspect` JSON) that take a name the
/// core reserves (04 §8) without claiming it. Reads the real option table, so names built
/// at run time (a loop over a list) are seen too, which the source lint cannot do. Used by
/// `catalog-check` and by gate G2.
pub fn reserved_collisions(v: &Value) -> Vec<String> {
    let name = v["name"].as_str().unwrap_or("");
    let claimed: Vec<&str> = v["claimed_options"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let mut errs = Vec::new();
    for o in v["options"].as_array().into_iter().flatten() {
        let mut longs: Vec<&str> = o["long"].as_str().into_iter().collect();
        longs.extend(
            o["aliases"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str),
        );
        for l in longs {
            if is_reserved_long(l) && !claimed.contains(&l) {
                errs.push(format!(
                    "{name}: option --{l} collides with a reserved core option (04 §8)"
                ));
            }
        }
    }
    errs
}

pub fn catalog_check() -> Result<bool> {
    let catalog = crate::spec::load_catalog()?;
    let registered = ws::introspect(&[])?;
    let registered = registered.as_array().cloned().unwrap_or_default();
    let errs = check(
        &catalog,
        ws::milestone()?,
        &registered,
        &ws::applet_names()?,
        &|n| ws::spec_card(n).exists(),
        &|n| {
            Spec::load(n)
                .ok()
                .and_then(|s| s.get("Owner").map(str::to_string))
        },
    );
    for e in &errs {
        println!("  {e}");
    }
    println!(
        "catalog-check: {} catalog applets, {} registered, {} problems",
        catalog.len(),
        registered.len(),
        errs.len()
    );
    Ok(errs.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn cat() -> Vec<CatalogEntry> {
        vec![
            CatalogEntry {
                name: "cat".into(),
                owner: "Claude".into(),
                milestone: 1,
                kind: "Transform".into(),
                gnu_ref: "GNU coreutils 9.4".into(),
            },
            CatalogEntry {
                name: "head".into(),
                owner: "Qwen".into(),
                milestone: 2,
                kind: "Transform".into(),
                gnu_ref: "GNU coreutils 9.4".into(),
            },
        ]
    }
    fn reg(name: &str, kind: &str, long: &str) -> Value {
        json!({"name": name, "kind": kind, "gnu_ref": "GNU coreutils 9.4", "options": [{"long": long, "aliases": []}]})
    }
    fn run(ms: u32, r: &[Value], dirs: &[&str]) -> Vec<String> {
        let dirs: Vec<String> = dirs.iter().map(|s| s.to_string()).collect();
        check(&cat(), ms, r, &dirs, &|_| true, &|_| None)
    }

    #[test]
    fn clean() {
        assert!(run(2, &[reg("cat", "Transform", "number")], &["cat"]).is_empty());
        assert!(run(0, &[reg("demo", "Effect", "x")], &["demo"]).is_empty());
    }

    #[test]
    fn seeded_missing_extra_mismatch() {
        let e = run(
            3,
            &[reg("cat", "Source", "sql"), reg("bogus", "Source", "x")],
            &["cat", "bogus", "lonely"],
        );
        let all = e.join("\n");
        for needle in [
            "head: missing",
            "bogus: extra",
            "cat: kind is Source",
            "--sql collides",
            "lonely: applets/lonely/ exists",
        ] {
            assert!(all.contains(needle), "{needle} not in:\n{all}");
        }
    }
    #[test]
    fn reserved_names_and_claims() {
        // retry 0.1.0 refused `--seed` through a name built in a loop: only the table shows it.
        let v = json!({"name": "retry", "options": [{"long": "tries", "aliases": []}, {"long": "seed", "aliases": []}]});
        assert_eq!(
            reserved_collisions(&v),
            ["retry: option --seed collides with a reserved core option (04 §8)"]
        );
        let alias = json!({"name": "x", "options": [{"long": "count", "aliases": ["seed"]}]});
        assert_eq!(reserved_collisions(&alias).len(), 1);
        let claimed = json!({"name": "shuf", "claimed_options": ["seed"], "options": [{"long": "seed", "aliases": []}]});
        assert!(reserved_collisions(&claimed).is_empty());
    }
}
