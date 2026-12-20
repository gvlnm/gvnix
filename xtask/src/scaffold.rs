//! `new-applet <name>`: scaffold `applets/<name>/` from its spec card (C0.6), and
//! `sync-applets`: link every applet into `crates/gvnix-cli`.

use crate::spec::{Spec, strip_ticks};
use crate::ws;
use anyhow::{Context, Result, bail};
use std::collections::BTreeMap;
use std::fmt::Write as _;

/// The exact `src/platform/mod.rs` template (04 §6). `lint-applet` compares against it.
pub const PLATFORM_MOD: &str = r#"cfg_if::cfg_if! {
    if #[cfg(target_os = "linux")]      { mod linux;       pub use linux::*; }
    else if #[cfg(unix)]                { mod unix;        pub use unix::*; }
    else if #[cfg(windows)]             { mod windows;     pub use windows::*; }
    else                                { mod unsupported; pub use unsupported::*; }
}
"#;

pub const PLATFORM_FILES: &[&str] = &[
    "mod.rs",
    "linux.rs",
    "unix.rs",
    "windows.rs",
    "unsupported.rs",
];

/// Files the generator owns completely: `selftest` checks the committed `demo` still equals
/// the generator output for these. (Tests, YAML, and docs are filled in after scaffolding.)
pub const GENERATED_SOURCES: &[&str] = &[
    "Cargo.toml",
    "src/lib.rs",
    "src/args.rs",
    "src/actions.rs",
    "src/plan.rs",
    "src/run.rs",
    "src/schema.rs",
    "src/upstream/mod.rs",
    "src/platform/mod.rs",
    "src/platform/linux.rs",
    "src/platform/unix.rs",
    "src/platform/windows.rs",
    "src/platform/unsupported.rs",
    "fuzz/Cargo.toml",
    "fuzz/fuzz_targets/fuzz_args.rs",
    "fuzz/fuzz_targets/fuzz_input.rs",
];

pub fn type_name(name: &str) -> String {
    name.split(['-', '_'])
        .map(|p| {
            let mut c = p.chars();
            c.next()
                .map(|f| f.to_ascii_uppercase().to_string() + c.as_str())
                .unwrap_or_default()
        })
        .collect()
}

pub fn crate_ident(name: &str) -> String {
    format!("applet_{}", name.replace('-', "_"))
}

/// Generates every scaffold file for `name`: relative path → content.
pub fn generate(spec: &Spec) -> Result<BTreeMap<String, String>> {
    let name = spec.name.as_str();
    if !regex::Regex::new(r"^[a-z0-9][a-z0-9_-]*$")?.is_match(name) {
        bail!("invalid applet name '{name}'");
    }
    let ty = type_name(name);
    let mut f = BTreeMap::new();
    let actions = spec.actions();
    if actions.is_empty() {
        bail!("spec card §5 has no actions table");
    }
    let input = first_word(spec.get("Input").unwrap_or("None"));
    let input = match input.to_ascii_lowercase().as_str() {
        "bytes" => "Bytes",
        "rows" => "Rows",
        "either" => "Either",
        _ => "None",
    };
    let kind = match first_word(spec.get("Kind").unwrap_or("Transform"))
        .split('/')
        .next()
        .unwrap_or("")
    {
        "Source" => "Source",
        "Sink" => "Sink",
        "Effect" => "Effect",
        _ => "Transform",
    };
    let platforms = {
        let p = spec.get("Platforms").unwrap_or("ALL");
        if p.starts_with("ALL") {
            "ALL"
        } else if p.starts_with("UNIX") {
            "UNIX"
        } else if p.starts_with("Linux") {
            "LINUX"
        } else {
            "ALL"
        }
    };
    let bounded = spec.bounded_memory();
    let gnu_ref = spec.get("Compatible with").unwrap_or("").to_string();
    let upstream = upstream_meta(spec.get("Upstream").unwrap_or("fresh"));
    let version = spec
        .get("Initial version")
        .unwrap_or("0.1.0")
        .trim()
        .to_string();
    let inputs = port_list(spec.get("Input ports").unwrap_or("none"), true);
    let outputs = port_list(spec.get("Output ports").unwrap_or("`out`, `err`"), false);
    let purpose = spec
        .section("1. Purpose")
        .unwrap_or("")
        .trim()
        .lines()
        .next()
        .unwrap_or("")
        .to_string();

    f.insert(
        "Cargo.toml".into(),
        format!(
            r#"[package]
name = "applet-{name}"
version = "{version}"
description = "gvnix applet `{name}` (spec card: docs/applets/{name}.md)"
edition.workspace = true
rust-version.workspace = true
license.workspace = true
publish.workspace = true

[dependencies]
gvnix-applet-api.workspace = true
cfg-if.workspace = true

[dev-dependencies]
gvnix-test.workspace = true

[[test]]
name = "uutils"
path = "tests/uutils.rs"

[lints]
workspace = true
"#
        ),
    );

    f.insert(
        "src/lib.rs".into(),
        format!(
            r#"//! `{name}`: {purpose}
//!
//! Spec card: `docs/applets/{name}.md`. Contract: `docs/04-linkage-contract.md`.

mod actions;
mod args;
mod plan;
/// `pub`, so the 04 §6 `pub use` re-exports never warn as unused.
pub mod platform;
mod run;
mod schema;
mod upstream;

use gvnix_applet_api::prelude::*;

pub struct {ty};

impl AppletImpl for {ty} {{
    type Args = args::{ty}Args;

    const META: AppletMeta = AppletMeta {{
        name: "{name}",
        version: "{version}",
        gnu_ref: "{gnu_ref}",
        upstream: "{upstream}",
        kind: AppletKind::{kind},
        input: InputKind::{input},
        platforms: PlatformSet::{platforms},
        bounded_memory: {bounded},
        inputs: {inputs},
        outputs: {outputs},
    }};

    fn command() -> clap::Command {{
        args::command()
    }}

    fn parse(m: &clap::ArgMatches, c: &ParseCtx) -> Result<Self::Args, UsageError> {{
        args::parse(m, c)
    }}

    fn manifest() -> &'static [ActionDef] {{
        actions::MANIFEST
    }}

    fn actions(a: &Self::Args, c: &PlanCtx) -> Vec<Action> {{
        actions::actions(a, c)
    }}

    fn describe(
        a: &Self::Args,
        i: &[Arc<Schema>],
        r: &Requirements,
        c: &PlanCtx,
    ) -> Result<Described, PlanError> {{
        plan::describe(a, i, r, c)
    }}

    fn run(a: &Self::Args, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {{
        run::run(a, ctx, io)
    }}
}}

register_applet!({ty});

#[cfg(test)]
mod tests {{
    use super::*;

    #[test]
    fn command_is_valid() {{
        args::command().debug_assert();
    }}

    #[test]
    fn manifest_entries_are_named_and_documented() {{
        for d in {ty}::manifest() {{
            assert!(d.name.starts_with("{name}."), "{{}}", d.name);
            assert!(!d.doc.is_empty(), "{{}}", d.name);
        }}
    }}

    #[test]
    fn default_actions_are_in_manifest() {{
        let m = args::command().get_matches_from(["{name}"]);
        let a = {ty}::parse(&m, &ParseCtx::default()).expect("parse");
        for act in {ty}::actions(&a, &PlanCtx::default()) {{
            assert!({ty}::manifest().iter().any(|d| d.name == act.name), "{{}}", act.name);
        }}
    }}

    #[test]
    fn describe_is_ok_with_defaults() {{
        let m = args::command().get_matches_from(["{name}"]);
        let a = {ty}::parse(&m, &ParseCtx::default()).expect("parse");
        assert!({ty}::describe(&a, &[], &Requirements::default(), &PlanCtx::default()).is_ok());
    }}

    #[test]
    fn runs_in_process() {{
        let out = gvnix_applet_api::testing::run::<{ty}>(&[], b"");
        assert_eq!(out.code, 0, "stderr: {{}}", String::from_utf8_lossy(&out.stderr));
    }}
}}
"#
        ),
    );

    let mut flag_list = String::new();
    for (flag, meaning) in spec.flags_in_scope() {
        let _ = writeln!(
            flag_list,
            "//   {} — {}",
            strip_ticks(&flag),
            meaning.replace('\n', " ")
        );
    }
    f.insert(
        "src/args.rs".into(),
        format!(
            r#"use gvnix_applet_api::prelude::*;

// In-scope flags (spec card §2). Start `command()` from upstream `uu_app()` (08 §1.1):
{flag_list}
#[derive(Clone, Debug)]
pub struct {ty}Args {{
    pub operands: Vec<OsString>,
}}

pub fn command() -> clap::Command {{
    clap::Command::new("{name}").infer_long_args(true).arg(
        Arg::new("operands")
            .num_args(0..)
            .value_parser(value_parser!(OsString)),
    )
}}

pub fn parse(m: &clap::ArgMatches, _: &ParseCtx) -> Result<{ty}Args, UsageError> {{
    Ok({ty}Args {{
        operands: m
            .get_many::<OsString>("operands")
            .map(|v| v.cloned().collect())
            .unwrap_or_default(),
    }})
}}
"#
        ),
    );

    let mut manifest = String::new();
    for a in &actions {
        let class = match a.class.as_str() {
            "Read" | "Write" | "Delete" | "Exec" | "Net" | "Admin" => a.class.as_str(),
            _ => "Read",
        };
        let doc = a.when.replace('`', "").replace('"', "'");
        let _ = writeln!(
            manifest,
            "    ActionDef {{ name: \"{}\", class: ActionClass::{class}, doc: \"{doc}\" }},",
            a.name
        );
    }
    let default_action = &actions[0].name;
    f.insert(
        "src/actions.rs".into(),
        format!(
            r#"use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5).
pub static MANIFEST: &[ActionDef] = &[
{manifest}];

/// The actions of this invocation, exactly as the spec card's Actions table maps them.
pub fn actions(a: &crate::args::{ty}Args, _: &PlanCtx) -> Vec<Action> {{
    vec![Action::new("{default_action}").paths(&a.operands)]
}}
"#
        ),
    );

    let base = if input == "None" {
        "text_source"
    } else {
        "text_transform"
    };
    f.insert(
        "src/plan.rs".into(),
        format!(
            r#"use gvnix_applet_api::prelude::*;

/// Output schema, presence mask, and plan lowering (spec card §4). Pure: no I/O.
pub fn describe(
    _: &crate::args::{ty}Args,
    _: &[Arc<Schema>],
    _: &Requirements,
    _: &PlanCtx,
) -> Result<Described, PlanError> {{
    Ok(Described {{ schema: crate::schema::schema(), ..Described::{base}() }})
}}
"#
        ),
    );

    f.insert(
        "src/run.rs".into(),
        format!(
            r#"use gvnix_applet_api::prelude::*;

pub fn run(_: &crate::args::{ty}Args, _: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {{
    Ok(io.status())
}}
"#
        ),
    );

    f.insert(
        "src/schema.rs".into(),
        r#"use gvnix_applet_api::prelude::*;

/// The output schema (spec card §4).
pub fn schema() -> Arc<Schema> {
    Schema::text()
}
"#
        .into(),
    );

    f.insert(
        "src/upstream/mod.rs".into(),
        "// Code copied from vendor/uutils-* goes in this directory (08 §1.1): keep the MIT\n\
         // header and add `// upstream: <path>@<commit>` markers to every copied item.\n"
            .into(),
    );
    f.insert("src/platform/mod.rs".into(), PLATFORM_MOD.into());
    for p in ["linux.rs", "unix.rs", "windows.rs", "unsupported.rs"] {
        f.insert(format!("src/platform/{p}"), "pub fn _none() {}\n".into());
    }

    f.insert(
        "tests/uutils.rs".into(),
        format!(
            r#"//! Upstream tests ported from uutils (08 §4 step 9.2). `cargo xtask upstream {name} --tests`
//! lists them; port each one for an in-scope flag here under its upstream name, and list the
//! rest under "Excluded upstream tests" in UPSTREAM.md. Run with `cargo xtask uutils-tests {name}`.

#[allow(unused_imports)]
use gvnix_test::util::TestScenario;
#[allow(unused_imports)]
use gvnix_test::{{at_and_ucmd, new_ucmd, util_name}};
"#
        ),
    );

    // Golden skeletons, one file per suite.
    let mut suites: BTreeMap<&str, Vec<crate::spec::GoldenCase>> = BTreeMap::new();
    for s in ["text", "structured", "pipeline", "errors", "edge"] {
        suites.insert(s, Vec::new());
    }
    for c in spec.required_cases() {
        let key = match c.suite.as_str() {
            "text" | "structured" | "pipeline" | "errors" | "edge" => c.suite.clone(),
            _ => "text".to_string(),
        };
        if let Some(v) = suites.get_mut(key.as_str()) {
            v.push(c);
        }
    }
    for (suite, cases) in suites {
        f.insert(
            format!("tests/golden/{suite}.yaml"),
            golden_skeleton(name, suite, &cases),
        );
    }

    f.insert("tests/gnu-diff.yaml".into(), gnu_diff_skeleton(spec));
    f.insert("benches/bench.yaml".into(), bench_skeleton(spec));

    f.insert(
        "CHANGELOG.md".into(),
        format!("# `{name}` changelog\n\n## {version} — unreleased\n\n- Initial implementation.\n"),
    );
    f.insert(
        "NOTES.md".into(),
        format!(
            "# `{name}` notes\n\n## Known differences from GNU\n\nNone.\n\n\
             ## Deliberate deviations (approved by Claude)\n\nNone.\n\n## Open questions for review\n\nNone.\n"
        ),
    );
    f.insert(
        "UPSTREAM.md".into(),
        format!(
            "# `{name}` upstream reuse record (08 §1.1)\n\n\
             Upstream: {}\n\n## Approach per function\n\n\
             | Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |\n|---|---|---|---|\n\n\
             ## Excluded upstream tests\n\n\
             | Test | Reason |\n|---|---|\n\n## Upstream bugs found\n\nNone.\n",
            spec.get("Upstream").unwrap_or("fresh")
        ),
    );
    f.insert(
        "GATES.md".into(),
        format!("# `{name}` gates\n\nNot run yet. Generated by `cargo xtask gate {name}`; never edit by hand.\n"),
    );

    let ci = crate_ident(name);
    f.insert(
        "fuzz/Cargo.toml".into(),
        format!(
            r#"[package]
name = "applet-{name}-fuzz"
version = "0.0.0"
edition = "2024"
publish = false

[package.metadata]
cargo-fuzz = true

[dependencies]
libfuzzer-sys = "0.4"
applet-{name} = {{ path = ".." }}
gvnix-applet-api = {{ path = "../../../crates/gvnix-applet-api" }}

[[bin]]
name = "fuzz_args"
path = "fuzz_targets/fuzz_args.rs"
test = false
doc = false
bench = false

[[bin]]
name = "fuzz_input"
path = "fuzz_targets/fuzz_input.rs"
test = false
doc = false
bench = false

[workspace]
members = ["."]
"#
        ),
    );
    f.insert(
        "fuzz/fuzz_targets/fuzz_args.rs".into(),
        format!(
            r#"#![no_main]
// G9: mutate argument vectors (NUL-separated) with empty stdin.
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {{
    let text = String::from_utf8_lossy(data);
    let args: Vec<&str> = text.split('\0').filter(|a| !a.is_empty()).take(16).collect();
    let _ = gvnix_applet_api::testing::run::<{ci}::{ty}>(&args, b"");
}});
"#
        ),
    );
    f.insert(
        "fuzz/fuzz_targets/fuzz_input.rs".into(),
        format!(
            r#"#![no_main]
// G9: random stdin bytes with a fixed argument set from the spec card.
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {{
    let _ = gvnix_applet_api::testing::run::<{ci}::{ty}>(&[], data);
}});
"#
        ),
    );
    for (rel, content) in f.iter_mut() {
        if rel.ends_with(".rs") {
            *content = rustfmt(content)?;
        }
    }
    Ok(f)
}

/// Formats Rust source with the workspace rustfmt config, so scaffolds pass G2 as generated.
pub fn rustfmt(src: &str) -> Result<String> {
    use std::io::Write as _;
    use std::process::{Command, Stdio};
    let mut child = Command::new("rustfmt")
        .current_dir(ws::root())
        .args(["--edition", "2024", "--emit", "stdout", "--config-path"])
        .arg(ws::root().join("rustfmt.toml"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("running rustfmt")?;
    child
        .stdin
        .take()
        .context("rustfmt stdin")?
        .write_all(src.as_bytes())?;
    let out = child.wait_with_output()?;
    if !out.status.success() {
        bail!(
            "rustfmt failed on generated code:\n{}\n{}",
            String::from_utf8_lossy(&out.stderr),
            src
        );
    }
    Ok(String::from_utf8(out.stdout)?)
}

fn first_word(s: &str) -> String {
    s.split_whitespace()
        .next()
        .unwrap_or("")
        .trim_matches('`')
        .to_string()
}

fn upstream_meta(cell: &str) -> String {
    let re = regex::Regex::new(r"uutils/([a-z-]+).*?`([0-9a-f]{40})`").expect("regex");
    match re.captures(cell) {
        Some(c) => format!("uutils/{}@{}", &c[1], &c[2]),
        None => "fresh".into(),
    }
}

fn port_list(cell: &str, input: bool) -> String {
    let c = cell.trim();
    if c.to_ascii_lowercase().starts_with("none") {
        return "&[]".into();
    }
    let re = regex::Regex::new(r"`([a-z][a-z0-9_]*)`").expect("regex");
    let names: Vec<String> = re.captures_iter(c).map(|m| m[1].to_string()).collect();
    let variadic = c.contains("variadic");
    let mut v = Vec::new();
    for n in names
        .iter()
        .filter(|n| !n.starts_with("in0") && !n.starts_with("in1"))
    {
        v.push(match (n.as_str(), input, variadic) {
            ("in", true, false) => "PortDef::IN".to_string(),
            ("out", false, _) => "PortDef::OUT".to_string(),
            ("err", false, _) => "PortDef::ERR".to_string(),
            (n, _, var) => format!("PortDef {{ name: \"{n}\", doc: \"{n}\", variadic: {var} }}"),
        });
    }
    format!("&[{}]", v.join(", "))
}

fn golden_skeleton(name: &str, suite: &str, cases: &[crate::spec::GoldenCase]) -> String {
    let mut s = format!(
        "# Golden cases, suite `{suite}` (06 §4). Fill in args/files/stdin, then record the\n\
         # expectation from GNU: `cargo xtask golden {name} --record-from-gnu <id>`.\n\
         # Never write expected output by hand (except `skip_gnu: true` cases, reviewed by Claude).\n\
         applet: {name}\nsuite: {suite}\ncases:\n"
    );
    if cases.is_empty() {
        s.push_str("  []\n");
        return s.replace("cases:\n  []\n", "cases: []\n");
    }
    for c in cases {
        let what = if c.what.is_empty() {
            String::new()
        } else {
            format!("  # {}", c.what.replace('\n', " "))
        };
        let _ = writeln!(s, "  - id: {}{what}", c.id);
        match suite {
            "pipeline" => {
                let _ = writeln!(s, "    pipeline: \"cat a.txt | {name} | cat\"");
                let _ = writeln!(s, "    files: {{}}");
                let _ = writeln!(s, "    expect: null");
            }
            "structured" => {
                let _ = writeln!(s, "    args: []");
                let _ = writeln!(s, "    skip_gnu: true");
                let _ = writeln!(s, "    expect: null");
            }
            _ if c.id.ends_with("-auth-denied") => {
                // 05 G8.5: with the deny-all test policy nothing runs and the exit code is 126.
                let _ = writeln!(s, "    args: []");
                let _ = writeln!(s, "    env: {{ GVNIX_TEST_POLICY: deny }}");
                let _ = writeln!(s, "    skip_gnu: true");
                let _ = writeln!(s, "    expect: {{ stdout: \"\", code: 126 }}");
            }
            _ if c.id.contains("-actions-") => {
                // `gvnix actions <applet> ARGS` → JSON; write the expected actions by hand.
                let _ = writeln!(s, "    actions: []");
                let _ = writeln!(s, "    skip_gnu: true");
                let _ = writeln!(s, "    expect: null");
            }
            _ => {
                let _ = writeln!(s, "    args: []");
                let _ = writeln!(s, "    files: {{}}");
                let _ = writeln!(s, "    stdin: null");
                let _ = writeln!(s, "    expect: null");
            }
        }
    }
    s
}

fn gnu_diff_skeleton(spec: &Spec) -> String {
    let name = &spec.name;
    let mut s = format!(
        "# GNU differential matrix (G5, spec card §9). Each `matrix` entry is one argument\n\
         # vector, run against every `inputs` corpus item on stdin (and as a FILE operand when\n\
         # `operand: true`) in the GNU reference container; stdout, normalized stderr, and the\n\
         # exit code must be identical. Generated as a draft from the spec card: check it.\n\
         applet: {name}\noperand: true\ninputs: [empty, one-line, no-trailing-nl, crlf, utf8-multibyte, invalid-utf8, nul-bytes, random-1mib]\nmatrix:\n  - []\n"
    );
    let body = spec.section("9.").unwrap_or("");
    let mut seen = vec![String::new()];
    let mut push = |s: &mut String, args: Vec<String>| {
        let key = args.join(" ");
        if !seen.contains(&key) {
            let quoted: Vec<String> = args.iter().map(|a| format!("{a:?}")).collect();
            let _ = writeln!(s, "  - [{}]", quoted.join(", "));
            seen.push(key);
        }
    };
    for line in body.lines() {
        let Some(item) = line.trim().strip_prefix("- ") else {
            continue;
        };
        if item.starts_with("each flag alone") {
            for o in spec.in_scope_options() {
                push(&mut s, vec![o]);
            }
        } else if item.starts_with('-') || item.starts_with('`') {
            let args: Vec<String> = item
                .trim_matches('`')
                .split_whitespace()
                .map(str::to_string)
                .collect();
            if args.iter().all(|a| !a.contains('{')) {
                push(&mut s, args);
            }
        }
    }
    s
}

fn bench_skeleton(spec: &Spec) -> String {
    let name = &spec.name;
    let mut s = "# G10 benchmarks (06 §9), from spec card §10. `args` exclude the program name;\n\
         # `{corpus:<item>}` expands to a generated corpus file.\n\
         # Defaults: wall time <= 1.5x GNU, peak RSS <= 2x GNU + 8 MiB.\nbenches:\n"
        .to_string();
    let re = regex::Regex::new(r"^- `([^`]+)`").expect("regex");
    let mut n = 0;
    for line in spec.section("10.").unwrap_or("").lines() {
        if let Some(c) = re.captures(line.trim()) {
            n += 1;
            let words: Vec<String> = c[1]
                .split_whitespace()
                .skip(1)
                .map(|w| format!("{w:?}"))
                .collect();
            let _ = writeln!(s, "  # from the spec card: {}", &c[1]);
            let _ = writeln!(
                s,
                "  - id: {name}-{n}\n    args: [{}]\n    max_ratio_wall: 1.5\n    max_ratio_rss: 2.0",
                words.join(", ")
            );
        }
    }
    if n == 0 {
        s.push_str("  []\n");
        s = s.replace("benches:\n  []\n", "benches: []\n");
    }
    s
}

pub fn new_applet(name: &str, force: bool) -> Result<()> {
    let spec = Spec::load(name).with_context(|| format!("no spec card docs/applets/{name}.md"))?;
    let missing = spec.missing_sections();
    if !missing.is_empty() {
        bail!("spec card docs/applets/{name}.md is incomplete; missing sections: {missing:?}");
    }
    let dir = ws::applet_dir(name);
    if dir.exists() && !force {
        bail!(
            "{} already exists (use --force to overwrite generated files)",
            dir.display()
        );
    }
    for (rel, content) in generate(&spec)? {
        let p = dir.join(&rel);
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d)?;
        }
        std::fs::write(&p, content)?;
    }
    std::fs::create_dir_all(dir.join("tests/fixtures").join(name))?;
    std::fs::write(dir.join("tests/fixtures").join(name).join(".keep"), "")?;
    println!("scaffolded {}", dir.display());
    println!(
        "next: cargo xtask gate {name} --only G0   (then follow docs/08-qwen-applet-playbook.md)"
    );
    if !ws::linked_applets()?.contains(&name.to_string()) {
        println!(
            "note: `{name}` is not linked into crates/gvnix-cli yet; xtask builds a dev binary that includes it."
        );
        println!("      Claude runs `cargo xtask sync-applets` when merging.");
    }
    Ok(())
}

/// Compares the committed scaffold-owned sources of `name` with fresh generator output.
pub fn check_generated(name: &str) -> Result<Vec<String>> {
    let spec = Spec::load(name)?;
    let generated = generate(&spec)?;
    let dir = ws::applet_dir(name);
    let mut diffs = Vec::new();
    for rel in GENERATED_SOURCES {
        let want = generated.get(*rel).map(String::as_str).unwrap_or("");
        let have = std::fs::read_to_string(dir.join(rel)).unwrap_or_default();
        if want != have {
            diffs.push((*rel).to_string());
        }
    }
    Ok(diffs)
}

/// Rewrites the generated applet blocks in crates/gvnix-cli. With `check`, only reports.
pub fn sync_applets(check: bool) -> Result<()> {
    let names = ws::applet_names()?;
    let root = ws::root();
    let toml_path = root.join("crates/gvnix-cli/Cargo.toml");
    let rs_path = root.join("crates/gvnix-cli/src/linked.rs");
    let toml = std::fs::read_to_string(&toml_path)?;
    let rs = std::fs::read_to_string(&rs_path)?;
    let (a, _, c) = ws::split_block(&toml, "# ")?;
    let deps: String = names
        .iter()
        .map(|n| format!("applet-{n} = {{ path = \"../../applets/{n}\" }}\n"))
        .collect();
    let new_toml = format!("{a}{deps}{c}");
    let (a, _, c) = ws::split_block(&rs, "// ")?;
    let uses: String = names
        .iter()
        .map(|n| format!("use {} as _;\n", crate_ident(n)))
        .collect();
    let new_rs = format!("{a}{uses}{c}");
    if check {
        if new_toml != toml || new_rs != rs {
            bail!("crates/gvnix-cli is not linked to every applet: run `cargo xtask sync-applets`");
        }
        println!("sync-applets: gvnix-cli links all {} applets", names.len());
        opt_tables(true)?;
        return sql_functions(true);
    }
    ws::write_if_changed(&toml_path, &new_toml)?;
    ws::write_if_changed(&rs_path, &new_rs)?;
    println!(
        "sync-applets: linked {} applets: {}",
        names.len(),
        names.join(" ")
    );
    opt_tables(false)?;
    sql_functions(false)
}

/// The function tables of docs/SQL.md (2026-12-10), between the two marker lines that
/// `crates/gvnix-cli/src/query.rs` (`FUNCTIONS_BEGIN`/`FUNCTIONS_END`) also splits on:
/// `gvnix help functions --markdown` of a fresh build, so the page lists every function
/// the registry has. `--check` (ci-full) wants it current.
fn sql_functions(check: bool) -> Result<()> {
    const BEGIN: &str =
        "<!-- BEGIN functions (generated by `cargo xtask sync-applets`; do not edit) -->\n";
    const END: &str = "<!-- END functions -->";
    let path = ws::root().join("docs/SQL.md");
    let bin = ws::gvnix_bin()?;
    let out = std::process::Command::new(&bin)
        .args(["help", "functions", "--markdown"])
        .output()
        .with_context(|| format!("running {} help functions --markdown", bin.display()))?;
    if !out.status.success() {
        bail!("{} help functions --markdown failed", bin.display());
    }
    let table = String::from_utf8(out.stdout).context("help functions --markdown output")?;
    let old = std::fs::read_to_string(&path).context("docs/SQL.md")?;
    let i = old
        .find(BEGIN)
        .context("docs/SQL.md: functions start marker missing")?
        + BEGIN.len();
    let j = old[i..]
        .find(END)
        .context("docs/SQL.md: functions end marker missing")?
        + i;
    let new = format!("{}{table}{}", &old[..i], &old[j..]);
    if check {
        if new != old {
            bail!("docs/SQL.md's function list is stale: run `cargo xtask sync-applets`");
        }
        println!("sync-applets: docs/SQL.md lists every SQL function");
        return Ok(());
    }
    ws::write_if_changed(&path, &new)?;
    println!(
        "sync-applets: docs/SQL.md functions {}",
        if new == old { "current" } else { "written" }
    );
    Ok(())
}

/// `crates/gvnix-cli/src/applet_tables.rs` (api-0.106): every applet's option table with
/// the hash of its sources, as `gvnix --gvnix-opt-tables` of a fresh build writes it. The
/// binary uses an entry only while the applet's sources still hash the same, so a stale
/// file is slower, never wrong; `--check` (ci-full) still wants it current on main.
fn opt_tables(check: bool) -> Result<()> {
    let path = ws::root().join("crates/gvnix-cli/src/applet_tables.rs");
    let bin = ws::gvnix_bin()?;
    let out = std::process::Command::new(&bin)
        .arg("--gvnix-opt-tables")
        .output()
        .with_context(|| format!("running {} --gvnix-opt-tables", bin.display()))?;
    if !out.status.success() {
        bail!("{} --gvnix-opt-tables failed", bin.display());
    }
    let new = String::from_utf8(out.stdout).context("--gvnix-opt-tables output")?;
    let old = std::fs::read_to_string(&path).unwrap_or_default();
    if check {
        if new != old {
            bail!("crates/gvnix-cli/src/applet_tables.rs is stale: run `cargo xtask sync-applets`");
        }
        println!("sync-applets: option tables current");
        return Ok(());
    }
    ws::write_if_changed(&path, &new)?;
    println!(
        "sync-applets: option tables {}",
        if new == old { "current" } else { "written" }
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_catalog_card_scaffolds() {
        for e in crate::spec::load_catalog().unwrap() {
            let spec = Spec::load(&e.name).unwrap();
            let files = generate(&spec).unwrap();
            assert!(files.contains_key("src/lib.rs"), "{}", e.name);
            assert!(files["src/actions.rs"].contains("ActionDef"), "{}", e.name);
        }
    }

    #[test]
    fn helpers() {
        assert_eq!(type_name("sha256sum"), "Sha256sum");
        assert_eq!(type_name("my-tool"), "MyTool");
        assert_eq!(port_list("none", true), "&[]");
        assert_eq!(port_list("`in` (stdin / operands)", true), "&[PortDef::IN]");
        assert_eq!(
            port_list("`out`, `err`", false),
            "&[PortDef::OUT, PortDef::ERR]"
        );
        assert!(port_list("`left` (FILE1), `right` (FILE2)", true).contains("\"right\""));
        assert_eq!(
            upstream_meta(
                "uutils/coreutils `src/uu/cat` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag)"
            ),
            "uutils/coreutils@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69"
        );
        assert_eq!(upstream_meta("fresh"), "fresh");
    }
}
