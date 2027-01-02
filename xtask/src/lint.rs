//! `lint-applet <name>` (C0.5, C0.14): conventions that the compiler can't enforce.

use crate::scaffold::{PLATFORM_FILES, PLATFORM_MOD};
use crate::spec::Spec;
use anyhow::{Context, Result};
use std::collections::BTreeSet;
use std::fmt;
use std::path::{Path, PathBuf};
use syn::spanned::Spanned;
use syn::visit::{self, Visit};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Finding {
    pub file: String,
    pub line: usize,
    pub rule: &'static str,
    pub msg: String,
}

impl fmt::Display for Finding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.line > 0 {
            write!(
                f,
                "{}:{}: [{}] {}",
                self.file, self.line, self.rule, self.msg
            )
        } else {
            write!(f, "{}: [{}] {}", self.file, self.rule, self.msg)
        }
    }
}

/// Options owned by the core (04 §8): exact names …
pub const RESERVED_EXACT: &[&str] = &[
    "sql",
    "select",
    "port",
    "emit",
    "in",
    "profile",
    "routes",
    "dry-run",
    "stats",
    "explain",
    "crlf",
    "seed",
    "schema",
    // `--schema-required` (api-0.171)
    "schema-required",
    "store",
    "allow-inline-secrets",
    // 01 M5.7 (api-0.104)
    "snapshot",
    "diff",
    "diff-ignore",
    "fail-on-change",
    // `--snapshot-force` (api-0.143)
    "snapshot-force",
    // `--examples` (api-0.140)
    "examples",
];
/// … and prefixes.
pub const RESERVED_PREFIX: &[&str] = &["out_", "err_", "gvnix-"];

pub fn is_reserved_long(long: &str) -> bool {
    RESERVED_EXACT.contains(&long) || RESERVED_PREFIX.iter().any(|p| long.starts_with(p))
}

/// Crates an applet may depend on (04 §1); the second list only if its spec card names them.
const ALWAYS_ALLOWED: &[&str] = &["gvnix-applet-api", "cfg-if"];
const ALLOWED_IF_LISTED: &[&str] = &[
    // curl (Claude, 0.1): the core's HTTP/1.1 + TLS client
    "gvnix-http",
    // gzip and its family: the program they share
    "gvnix-compress",
    // tar, zip, unzip: the formats and the programs
    "gvnix-archive",
    "sha2",
    "md-5",
    "base64",
    "blake3",
    "filetime",
    "walkdir",
    "glob",
    "data-encoding",
    // basenc --base58/--base36 (owner 2026-12-05, A): already in the build through
    // brush -> uucore -> bigdecimal, so no new crate and no size cost
    "num-bigint",
    // batch 7 cards (owner 2026-12-06): factor's factorisation, expr's back-references
    "num-prime",
    "num-traits",
    "fancy-regex",
];
/// A sibling applet's crate, which 04 §1 allows only for an applet whose spec card §11 names it
/// (`Spec::allowed_deps` is what the card lists). Upstream shares one `process_matcher.rs`
/// between `pgrep`, `pkill` and `pidwait`; a card that says so (`docs/applets/pkill.md` §11,
/// "`gvnix-applet-api` (+ `applet-pgrep` for the matcher)") is the approval for exactly that
/// dependency, and the card is where a reviewer can see it. Anything else is refused.
const APPLET_CRATE_PREFIX: &str = "applet-";
const DEV_ALLOWED: &[&str] = &["gvnix-test", "gvnix-applet-api"];

/// Forbidden paths (04 §7), as contiguous segment sequences.
const FORBIDDEN_PATHS: &[(&[&str], &str)] = &[
    (&["process", "exit"], "return a Status instead"),
    (&["process", "abort"], "return a Status instead"),
    (&["std", "process"], "use ctx.spawn_external() (M1)"),
    (&["io", "stdin"], "use StageIo inputs"),
    (&["io", "stdout"], "use io.out()"),
    (&["io", "stderr"], "use StageIo error output"),
    (&["env", "var"], "use ctx.env()"),
    (&["env", "var_os"], "use ctx.env()"),
    (&["env", "vars"], "use ctx.env()"),
    (&["env", "vars_os"], "use ctx.env()"),
    (&["env", "set_var"], "applets never change the environment"),
    (
        &["env", "remove_var"],
        "applets never change the environment",
    ),
    (&["env", "current_dir"], "use ctx.cwd()"),
    (&["env", "set_current_dir"], "applets never change the cwd"),
    (&["env", "args"], "use the parsed args"),
    (&["env", "args_os"], "use the parsed args"),
    (&["SystemTime", "now"], "use ctx.now()"),
    (&["Instant", "now"], "use ctx.now()"),
    (&["thread", "spawn"], "ask for a core helper"),
    (&["thread", "sleep"], "use ctx.sleep()"),
    (&["std", "fs"], "use ctx.fs() / io.open_operands()"),
];
const FORBIDDEN_MACROS: &[(&str, &str)] = &[
    ("print", "use io.out()"),
    ("println", "use io.out()"),
    ("eprint", "use StageIo"),
    ("eprintln", "use StageIo"),
    ("dbg", "remove debugging output"),
    ("panic", "return a typed error"),
    ("unreachable", "return a typed error"),
    ("todo", "finish the implementation"),
    (
        "unimplemented",
        "return UsageError::unsupported / RunError::unsupported",
    ),
];
const PLATFORM_CFG_WORDS: &[&str] = &["target_os", "unix", "windows", "target_family"];
const GLOBAL_STATE_TYPES: &[&str] = &[
    "Mutex",
    "RwLock",
    "RefCell",
    "Cell",
    "AtomicBool",
    "AtomicU8",
    "AtomicU16",
    "AtomicU32",
    "AtomicU64",
    "AtomicUsize",
    "AtomicI8",
    "AtomicI16",
    "AtomicI32",
    "AtomicI64",
    "AtomicIsize",
];

/// Files every applet must have (08 §3).
pub const LAYOUT: &[&str] = &[
    "Cargo.toml",
    "CHANGELOG.md",
    "NOTES.md",
    "UPSTREAM.md",
    "src/lib.rs",
    "src/args.rs",
    "src/actions.rs",
    "src/plan.rs",
    "src/run.rs",
    "src/schema.rs",
    "tests/uutils.rs",
    "tests/golden/text.yaml",
    "tests/golden/structured.yaml",
    "tests/golden/pipeline.yaml",
    "tests/golden/errors.yaml",
    "tests/golden/edge.yaml",
    "benches/bench.yaml",
];

pub fn lint_applet(name: &str) -> Result<Vec<Finding>> {
    let spec = Spec::load(name).ok();
    lint_dir(&crate::ws::applet_dir(name), name, spec.as_ref())
}

pub fn lint_dir(dir: &Path, name: &str, spec: Option<&Spec>) -> Result<Vec<Finding>> {
    let mut out = Vec::new();
    let rel = |p: &Path| p.strip_prefix(dir).unwrap_or(p).display().to_string();
    let mut add = |file: String, line: usize, rule: &'static str, msg: String| {
        out.push(Finding {
            file,
            line,
            rule,
            msg,
        });
    };

    for f in LAYOUT {
        if !dir.join(f).exists() {
            add(
                (*f).into(),
                0,
                "layout",
                "missing (see 08 §3; `cargo xtask new-applet` creates it)".into(),
            );
        }
    }
    if dir.join("build.rs").exists() {
        add(
            "build.rs".into(),
            0,
            "layout",
            "applets may not have build scripts".into(),
        );
    }
    for f in PLATFORM_FILES {
        if !dir.join("src/platform").join(f).exists() {
            add(
                format!("src/platform/{f}"),
                0,
                "platform",
                "missing platform file (04 §6)".into(),
            );
        }
    }
    if let Ok(m) = std::fs::read_to_string(dir.join("src/platform/mod.rs"))
        && normalize(&m) != normalize(PLATFORM_MOD)
    {
        add(
            "src/platform/mod.rs".into(),
            0,
            "platform",
            "must be exactly the 04 §6 template".into(),
        );
    }

    // Cargo.toml dependencies.
    match std::fs::read_to_string(dir.join("Cargo.toml")).map(|t| t.parse::<toml::Table>()) {
        Ok(Ok(t)) => {
            // the version people are told is META's; a second copy of the number goes stale
            let cargo = t
                .get("package")
                .and_then(|p| p.get("version"))
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            if let Ok(lib) = std::fs::read_to_string(dir.join("src/lib.rs"))
                && let Some((n, v)) = lib.lines().enumerate().find_map(|(i, l)| {
                    let v = l.trim().strip_prefix("version: \"")?.strip_suffix("\",")?;
                    Some((i + 1, v))
                })
                && v != cargo
            {
                add(
                    "src/lib.rs".into(),
                    n,
                    "version",
                    format!(
                        "META says {v} and Cargo.toml {cargo}: write env!(\"CARGO_PKG_VERSION\")"
                    ),
                );
            }
            let listed = spec.map(Spec::allowed_deps).unwrap_or_default();
            for (sect, allowed) in [
                ("dependencies", None),
                ("dev-dependencies", Some(DEV_ALLOWED)),
                ("build-dependencies", Some(&[][..])),
            ] {
                let Some(deps) = t.get(sect).and_then(|d| d.as_table()) else {
                    continue;
                };
                for dep in deps.keys() {
                    let ok = match allowed {
                        Some(list) => list.contains(&dep.as_str()),
                        None => {
                            ALWAYS_ALLOWED.contains(&dep.as_str())
                                || (ALLOWED_IF_LISTED.contains(&dep.as_str())
                                    && listed.iter().any(|l| l == dep))
                                || (dep.starts_with(APPLET_CRATE_PREFIX)
                                    && listed.iter().any(|l| l == dep))
                        }
                    };
                    if dep == "uucore" || dep.starts_with("uu_") {
                        add(
                            "Cargo.toml".into(),
                            0,
                            "deps",
                            format!(
                                "`{dep}`: uutils crates are forbidden; copy into src/upstream/ (04 §1)"
                            ),
                        );
                    } else if !ok {
                        add(
                            "Cargo.toml".into(),
                            0,
                            "deps",
                            format!("[{sect}] `{dep}` is not allowed (04 §1, spec card §11)"),
                        );
                    }
                }
            }
            if t.get("target").is_some() {
                add(
                    "Cargo.toml".into(),
                    0,
                    "deps",
                    "target-specific dependencies are not allowed in applets".into(),
                );
            }
        }
        Ok(Err(e)) => add("Cargo.toml".into(), 0, "deps", format!("unparsable: {e}")),
        Err(_) => {}
    }

    // Upstream copies.
    let up = dir.join("src/upstream");
    let has_upstream_code = walk_rs(&up)
        .iter()
        .any(|p| p.file_name().is_some_and(|f| f != "mod.rs"));
    if has_upstream_code && !dir.join("UPSTREAM.md").exists() {
        add(
            "UPSTREAM.md".into(),
            0,
            "upstream",
            "required when src/upstream/ has code".into(),
        );
    }
    let marker = regex::Regex::new(r"// upstream: \S+@[0-9a-f]{40}")?;
    for p in walk_rs(&up) {
        if p.file_name().is_some_and(|f| f == "mod.rs") {
            continue;
        }
        let text = std::fs::read_to_string(&p)?;
        let head: String = text.lines().take(15).collect::<Vec<_>>().join("\n");
        if !(head.contains("uutils") && (head.contains("LICENSE") || head.contains("MIT"))) {
            add(
                rel(&p),
                1,
                "upstream",
                "copied upstream file must keep the uutils MIT header".into(),
            );
        }
        if !marker.is_match(&text) {
            add(
                rel(&p),
                1,
                "upstream",
                "missing `// upstream: <path>@<commit>` marker".into(),
            );
        }
    }

    // Licence (owner 2026-12-07: gvnix is GPL-3.0-or-later; 08 §2): the --version texts carry
    // gvnix's licence line and never claim to be the upstream program. Comments are exempt: a
    // file derived from GNU code names GNU and the FSF in its header.
    let mut texts: Vec<PathBuf> = walkdir::WalkDir::new(dir.join("src"))
        .into_iter()
        .filter_map(Result::ok)
        .filter(|e| {
            e.path()
                .extension()
                .is_some_and(|x| x == "rs" || x == "txt")
        })
        .map(|e| e.into_path())
        .collect();
    texts.sort();
    for p in texts {
        let Ok(text) = std::fs::read_to_string(&p) else {
            continue;
        };
        let is_rs = p.extension().is_some_and(|x| x == "rs");
        for (i, l) in text.lines().enumerate() {
            if is_rs && l.trim_start().starts_with("//") {
                continue;
            }
            if let Some(m) = LICENCE_WRONG.iter().find(|(pat, _)| l.contains(pat)) {
                add(rel(&p), i + 1, "licence", m.1.into());
            }
        }
    }

    // Source scan.
    let mut action_names: Vec<(String, usize, String)> = Vec::new();
    let mut manifest: Vec<(String, String)> = Vec::new();
    let mut register_count = 0usize;
    let mut infer_long = false;
    for p in walk_rs(&dir.join("src")) {
        let text = std::fs::read_to_string(&p)?;
        let file = syn::parse_file(&text).with_context(|| format!("parsing {}", p.display()))?;
        let r = rel(&p);
        let in_platform = r.starts_with("src/platform/");
        let mut v = Visitor {
            file: r.clone(),
            lines: text.lines().collect(),
            in_platform,
            test_depth: 0,
            findings: Vec::new(),
            action_names: Vec::new(),
            manifest: Vec::new(),
            register_count: 0,
            infer_long: false,
        };
        v.visit_file(&file);
        for a in &file.attrs {
            v.check_attr(a);
        }
        out.extend(v.findings);
        action_names.extend(v.action_names.into_iter().map(|(n, l)| (n, l, r.clone())));
        manifest.extend(v.manifest);
        register_count += v.register_count;
        infer_long |= v.infer_long;
    }
    let mut add = |file: String, line: usize, rule: &'static str, msg: String| {
        out.push(Finding {
            file,
            line,
            rule,
            msg,
        });
    };
    if register_count != 1 {
        add(
            "src/lib.rs".into(),
            0,
            "register",
            format!("register_applet! must appear exactly once (found {register_count})"),
        );
    }
    if !infer_long {
        add(
            "src/args.rs".into(),
            0,
            "args",
            "command() must use .infer_long_args(true) (04 §8)".into(),
        );
    }
    let mut seen = BTreeSet::new();
    for (n, doc) in &manifest {
        if !seen.insert(n.clone()) {
            add(
                "src/actions.rs".into(),
                0,
                "actions",
                format!("duplicate manifest entry `{n}`"),
            );
        }
        if !n.starts_with(&format!("{name}.")) {
            add(
                "src/actions.rs".into(),
                0,
                "actions",
                format!("action `{n}` must be named `{name}.<verb>`"),
            );
        }
        if doc.trim().is_empty() {
            add(
                "src/actions.rs".into(),
                0,
                "actions",
                format!("action `{n}` has an empty doc string"),
            );
        }
    }
    if manifest.is_empty() {
        add(
            "src/actions.rs".into(),
            0,
            "actions",
            "manifest() lists no ActionDef".into(),
        );
    }
    for (n, line, file) in action_names {
        if !manifest.iter().any(|(m, _)| *m == n) {
            add(
                file,
                line,
                "actions",
                format!("Action::new(\"{n}\") is not in manifest()"),
            );
        }
    }
    if let Some(spec) = spec {
        for row in spec.actions() {
            // a delegation row (`(that applet's actions)`) has no manifest entry
            if row.is_named() && !manifest.iter().any(|(m, _)| *m == row.name) {
                add(
                    "src/actions.rs".into(),
                    0,
                    "actions",
                    format!("spec card action `{}` is missing from manifest()", row.name),
                );
            }
        }
    }
    // Claimed reserved names (`AppletImpl::CLAIMED_OPTIONS`, 04 §8): allowed as the
    // applet's own options; a claim outside the claimable names is itself a finding.
    let claimed = claimed_options(dir);
    out.retain(|f| {
        f.rule != "reserved-option"
            || !claimed
                .iter()
                .any(|c| f.msg.starts_with(&format!("`--{c}` ")))
    });
    for c in &claimed {
        if !CLAIMABLE.contains(&c.as_str()) {
            out.push(Finding {
                file: "src/lib.rs".into(),
                line: 0,
                rule: "reserved-option",
                msg: format!(
                    "CLAIMED_OPTIONS: `{c}` cannot be claimed (only the exact names: {})",
                    CLAIMABLE.join(", ")
                ),
            });
        }
    }
    out.sort();
    out.dedup();
    Ok(out)
}

/// The reserved names an applet may claim (`gvnix_runner::split::CLAIMABLE`).
pub const CLAIMABLE: &[&str] = RESERVED_EXACT;

/// The names in `const CLAIMED_OPTIONS: … = &[…];` in the applet's `src/lib.rs`.
pub fn claimed_options(dir: &Path) -> Vec<String> {
    let Ok(src) = std::fs::read_to_string(dir.join("src/lib.rs")) else {
        return Vec::new();
    };
    let re = regex::Regex::new(r"const\s+CLAIMED_OPTIONS\s*:[^=]*=\s*&\[([^\]]*)\]")
        .expect("valid regex");
    let Some(list) = re.captures(&src).and_then(|c| c.get(1)) else {
        return Vec::new();
    };
    let item = regex::Regex::new(r#""([^"]*)""#).expect("valid regex");
    item.captures_iter(list.as_str())
        .map(|c| c[1].to_string())
        .collect()
}

fn normalize(s: &str) -> String {
    s.lines()
        .map(str::trim_end)
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_string()
}

/// Text an applet's sources must not print (08 §2 "Licence and other projects' code").
const LICENCE_WRONG: &[(&str, &str)] = &[
    (
        "MIT OR Apache-2.0",
        "gvnix is GPL-3.0-or-later: the licence line is `License GPLv3+: GNU GPL version 3 or later <https://gnu.org/licenses/gpl.html>.`",
    ),
    (
        "(GNU coreutils)",
        "`--version` is the core's text (gvnix_applet_api::version_text), never the upstream program's",
    ),
    // api-0.137 (owner 2026-12-08): the core writes every --version text; a copy drifts
    (
        "There is NO WARRANTY",
        "`--version` is the core's text: call gvnix_applet_api::version_text(&META) (08 §2)",
    ),
    (
        "(gvnix {",
        "`--version` is the core's text: call gvnix_applet_api::version_text(&META) (08 §2)",
    ),
    (
        "from procps-ng 4",
        "`--version` is the core's text, never procps-ng's: call gvnix_applet_api::version_text(&META) (08 §2)",
    ),
];

fn walk_rs(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = walkdir::WalkDir::new(dir)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|e| e.path().extension().is_some_and(|x| x == "rs"))
        .map(|e| e.into_path())
        .collect();
    v.sort();
    v
}

struct Visitor<'a> {
    file: String,
    lines: Vec<&'a str>,
    in_platform: bool,
    test_depth: usize,
    findings: Vec<Finding>,
    action_names: Vec<(String, usize)>,
    manifest: Vec<(String, String)>,
    register_count: usize,
    infer_long: bool,
}

fn is_test_attr(a: &syn::Attribute) -> bool {
    let p = a.path();
    if p.is_ident("test") {
        return true;
    }
    if p.is_ident("cfg") {
        let t = a.meta.to_token_stream_string();
        return t.contains("test");
    }
    false
}

trait TokStr {
    fn to_token_stream_string(&self) -> String;
}
impl TokStr for syn::Meta {
    fn to_token_stream_string(&self) -> String {
        quote::ToTokens::to_token_stream(self).to_string()
    }
}

fn path_segments(p: &syn::Path) -> Vec<String> {
    p.segments.iter().map(|s| s.ident.to_string()).collect()
}

fn contains_seq(hay: &[String], needle: &[&str]) -> bool {
    hay.windows(needle.len())
        .any(|w| w.iter().zip(needle).all(|(a, b)| a == b))
}

impl Visitor<'_> {
    fn line_of(&self, s: proc_macro2::Span) -> usize {
        s.start().line
    }

    fn push(&mut self, line: usize, rule: &'static str, msg: String) {
        if self.test_depth == 0 {
            self.findings.push(Finding {
                file: self.file.clone(),
                line,
                rule,
                msg,
            });
        }
    }

    /// `// lint: allow(<rule>) <reason>` on the line or the line above.
    fn allowed(&self, line: usize, rule: &str) -> bool {
        let tag = format!("lint: allow({rule})");
        [line, line.saturating_sub(1)]
            .iter()
            .filter(|l| **l >= 1)
            .any(|l| self.lines.get(l - 1).is_some_and(|t| t.contains(&tag)))
    }

    fn check_path(&mut self, segs: &[String], line: usize) {
        for (pat, hint) in FORBIDDEN_PATHS {
            if contains_seq(segs, pat) {
                self.push(
                    line,
                    "forbidden-api",
                    format!("`{}` is forbidden in applets: {hint}", segs.join("::")),
                );
                return;
            }
        }
        if !self.in_platform && contains_seq(segs, &["std", "os"]) {
            self.push(
                line,
                "platform",
                format!("`{}` only in src/platform/ (04 §6)", segs.join("::")),
            );
        }
    }

    fn check_cfg_tokens(&mut self, what: &str, tokens: &str, line: usize) {
        if self.in_platform {
            return;
        }
        let words: Vec<&str> = tokens
            .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .collect();
        if PLATFORM_CFG_WORDS.iter().any(|w| words.contains(w)) {
            // test_depth doesn't exempt this rule: platform cfg is never allowed outside platform/.
            self.findings.push(Finding {
                file: self.file.clone(),
                line,
                rule: "platform",
                msg: format!("platform {what} outside src/platform/ (04 §6): {tokens}"),
            });
        }
    }

    fn check_attr(&mut self, a: &syn::Attribute) {
        let p = a.path();
        if p.is_ident("cfg") || p.is_ident("cfg_attr") {
            let t = a.meta.to_token_stream_string();
            let line = self.line_of(a.span());
            self.check_cfg_tokens("#[cfg]", &t, line);
        }
    }

    fn check_unsafe(&mut self, line: usize) {
        if !self.in_platform {
            self.push(
                line,
                "unsafe",
                "`unsafe` is only allowed in src/platform/, with a // SAFETY: comment".into(),
            );
            return;
        }
        let lo = line.saturating_sub(4).max(1);
        let ok = (lo..=line).any(|l| self.lines.get(l - 1).is_some_and(|t| t.contains("SAFETY:")));
        if !ok {
            self.push(
                line,
                "unsafe",
                "unsafe block needs a `// SAFETY:` comment just above it".into(),
            );
        }
    }

    fn visit_item_with_attrs(&mut self, attrs: &[syn::Attribute], f: impl FnOnce(&mut Self)) {
        for a in attrs {
            self.check_attr(a);
        }
        let test = attrs.iter().any(is_test_attr);
        if test {
            self.test_depth += 1;
        }
        f(self);
        if test {
            self.test_depth -= 1;
        }
    }
}

fn use_paths(prefix: &mut Vec<String>, t: &syn::UseTree, out: &mut Vec<Vec<String>>) {
    match t {
        syn::UseTree::Path(p) => {
            prefix.push(p.ident.to_string());
            use_paths(prefix, &p.tree, out);
            prefix.pop();
        }
        syn::UseTree::Name(n) => {
            let mut v = prefix.clone();
            v.push(n.ident.to_string());
            out.push(v);
        }
        syn::UseTree::Rename(r) => {
            let mut v = prefix.clone();
            v.push(r.ident.to_string());
            out.push(v);
        }
        syn::UseTree::Glob(_) => out.push(prefix.clone()),
        syn::UseTree::Group(g) => {
            for i in &g.items {
                use_paths(prefix, i, out);
            }
        }
    }
}

fn type_mentions(ty: &syn::Type, names: &[&str]) -> Option<String> {
    let s = quote::ToTokens::to_token_stream(ty).to_string();
    names
        .iter()
        .find(|n| {
            s.split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                .any(|w| w == **n)
        })
        .map(|n| (*n).to_string())
}

impl<'ast> Visit<'ast> for Visitor<'_> {
    fn visit_item(&mut self, i: &'ast syn::Item) {
        let attrs: &[syn::Attribute] = match i {
            syn::Item::Fn(x) => &x.attrs,
            syn::Item::Mod(x) => &x.attrs,
            syn::Item::Impl(x) => &x.attrs,
            syn::Item::Use(x) => &x.attrs,
            syn::Item::Static(x) => &x.attrs,
            syn::Item::Const(x) => &x.attrs,
            syn::Item::Struct(x) => &x.attrs,
            syn::Item::Enum(x) => &x.attrs,
            syn::Item::Trait(x) => &x.attrs,
            syn::Item::Macro(x) => &x.attrs,
            _ => &[],
        };
        let attrs = attrs.to_vec();
        self.visit_item_with_attrs(&attrs, |v| {
            match i {
                syn::Item::Static(s) => {
                    let line = v.line_of(s.static_token.span);
                    if matches!(s.mutability, syn::StaticMutability::Mut(_)) {
                        v.push(
                            line,
                            "global-state",
                            "`static mut` is forbidden (04 §7)".into(),
                        );
                    } else if let Some(t) = type_mentions(&s.ty, GLOBAL_STATE_TYPES) {
                        v.push(
                            line,
                            "global-state",
                            format!("global `{t}` state is forbidden; use args/ctx (04 §7)"),
                        );
                    }
                }
                syn::Item::Fn(f) if f.sig.unsafety.is_some() => {
                    let line = v.line_of(f.sig.fn_token.span);
                    v.check_unsafe(line);
                }
                syn::Item::Impl(im) if im.unsafety.is_some() => {
                    let line = v.line_of(im.impl_token.span);
                    v.check_unsafe(line);
                }
                syn::Item::Use(u) => {
                    let mut out = Vec::new();
                    use_paths(&mut Vec::new(), &u.tree, &mut out);
                    let line = v.line_of(u.use_token.span);
                    for p in out {
                        v.check_path(&p, line);
                    }
                }
                syn::Item::Macro(m) => {
                    let segs = path_segments(&m.mac.path);
                    if segs.last().is_some_and(|s| s == "thread_local") {
                        let line = v.line_of(m.mac.path.span());
                        v.push(
                            line,
                            "global-state",
                            "thread_local! state is forbidden (04 §7)".into(),
                        );
                    }
                }
                _ => {}
            }
            visit::visit_item(v, i);
        });
    }

    fn visit_impl_item_fn(&mut self, f: &'ast syn::ImplItemFn) {
        let attrs = f.attrs.clone();
        self.visit_item_with_attrs(&attrs, |v| {
            if f.sig.unsafety.is_some() {
                let line = v.line_of(f.sig.fn_token.span);
                v.check_unsafe(line);
            }
            visit::visit_impl_item_fn(v, f)
        });
    }

    fn visit_expr_unsafe(&mut self, e: &'ast syn::ExprUnsafe) {
        let line = self.line_of(e.unsafe_token.span);
        self.check_unsafe(line);
        visit::visit_expr_unsafe(self, e);
    }

    fn visit_path(&mut self, p: &'ast syn::Path) {
        let segs = path_segments(p);
        let line = self.line_of(p.span());
        self.check_path(&segs, line);
        visit::visit_path(self, p);
    }

    fn visit_macro(&mut self, m: &'ast syn::Macro) {
        let segs = path_segments(&m.path);
        let line = self.line_of(m.path.span());
        if let Some(last) = segs.last() {
            if let Some((_, hint)) = FORBIDDEN_MACROS.iter().find(|(n, _)| n == last) {
                self.push(
                    line,
                    "forbidden-api",
                    format!("`{last}!` is forbidden outside tests: {hint}"),
                );
            }
            if last == "cfg" {
                let t = m.tokens.to_string();
                self.check_cfg_tokens("cfg!()", &t, line);
            }
            if last == "register_applet" {
                self.register_count += 1;
            }
        }
        // Look inside macro bodies that parse as expressions (format args etc.).
        if let Ok(args) = m.parse_body_with(
            syn::punctuated::Punctuated::<syn::Expr, syn::Token![,]>::parse_terminated,
        ) {
            for a in args {
                self.visit_expr(&a);
            }
        }
    }

    fn visit_expr_method_call(&mut self, c: &'ast syn::ExprMethodCall) {
        let m = c.method.to_string();
        let line = self.line_of(c.method.span());
        match m.as_str() {
            "unwrap" | "expect" | "unwrap_unchecked" => {
                self.push(
                    line,
                    "panic",
                    format!("`.{m}()` outside tests: use `?` with typed errors"),
                );
            }
            "to_string_lossy" if !self.allowed(line, "lossy") => {
                self.push(line, "lossy", "lossy UTF-8 conversion: keep Bytes/OsStr (only error messages may be lossy; mark them `// lint: allow(lossy) <why>`)".into());
            }
            "infer_long_args" => self.infer_long = true,
            "long" | "alias" | "visible_alias" => {
                if let Some(syn::Expr::Lit(syn::ExprLit {
                    lit: syn::Lit::Str(s),
                    ..
                })) = c.args.first()
                {
                    let v = s.value();
                    if is_reserved_long(&v) {
                        self.push(
                            line,
                            "reserved-option",
                            format!("`--{v}` is reserved by the core (04 §8)"),
                        );
                    }
                }
            }
            "aliases" | "visible_aliases" => {
                if let Some(syn::Expr::Array(arr)) = c.args.first() {
                    for e in &arr.elems {
                        if let syn::Expr::Lit(syn::ExprLit {
                            lit: syn::Lit::Str(s),
                            ..
                        }) = e
                            && is_reserved_long(&s.value())
                        {
                            self.push(
                                line,
                                "reserved-option",
                                format!("`--{}` is reserved by the core (04 §8)", s.value()),
                            );
                        }
                    }
                }
            }
            _ => {}
        }
        visit::visit_expr_method_call(self, c);
    }

    fn visit_expr_call(&mut self, c: &'ast syn::ExprCall) {
        if let syn::Expr::Path(p) = &*c.func {
            let segs = path_segments(&p.path);
            if segs.ends_with(&["Action".to_string(), "new".to_string()])
                && self.test_depth == 0
                && let Some(syn::Expr::Lit(syn::ExprLit {
                    lit: syn::Lit::Str(s),
                    ..
                })) = c.args.first()
            {
                let line = self.line_of(s.span());
                self.action_names.push((s.value(), line));
            }
        }
        visit::visit_expr_call(self, c);
    }

    fn visit_expr_struct(&mut self, s: &'ast syn::ExprStruct) {
        if s.path
            .segments
            .last()
            .is_some_and(|x| x.ident == "ActionDef")
            && self.test_depth == 0
        {
            let mut name = None;
            let mut doc = None;
            for f in &s.fields {
                if let (
                    syn::Member::Named(id),
                    syn::Expr::Lit(syn::ExprLit {
                        lit: syn::Lit::Str(v),
                        ..
                    }),
                ) = (&f.member, &f.expr)
                {
                    if id == "name" {
                        name = Some(v.value());
                    } else if id == "doc" {
                        doc = Some(v.value());
                    }
                }
            }
            if let Some(n) = name {
                self.manifest.push((n, doc.unwrap_or_default()));
            }
        }
        visit::visit_expr_struct(self, s);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scaffold_into(dir: &Path) -> Spec {
        let spec = Spec::load("demo").unwrap();
        for (rel, content) in crate::scaffold::generate(&spec).unwrap() {
            let p = dir.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, content).unwrap();
        }
        spec
    }

    #[test]
    fn fresh_scaffold_is_clean() {
        let t = tempfile::tempdir().unwrap();
        let spec = scaffold_into(t.path());
        let f = lint_dir(t.path(), "demo", Some(&spec)).unwrap();
        assert!(f.is_empty(), "{f:#?}");
    }

    #[test]
    fn the_two_versions_agree() {
        let t = tempfile::tempdir().unwrap();
        let spec = scaffold_into(t.path());
        let p = t.path().join("Cargo.toml");
        let ct = std::fs::read_to_string(&p).unwrap();
        let new = ct.replacen("version = \"0.1.0\"", "version = \"0.1.1\"", 1);
        assert_ne!(ct, new);
        std::fs::write(&p, new).unwrap();
        let l = t.path().join("src/lib.rs");
        let lib = std::fs::read_to_string(&l).unwrap();
        let own = "version: env!(\"CARGO_PKG_VERSION\"),";
        std::fs::write(&l, lib.replace(own, "version: \"0.1.0\",")).unwrap();
        let rules = |spec| -> Vec<&str> {
            let f = lint_dir(t.path(), "demo", Some(spec)).unwrap();
            f.iter().map(|f| f.rule).collect()
        };
        assert_eq!(rules(&spec), ["version"]);
        std::fs::write(&l, lib.replace("version: \"0.1.0\",", own)).unwrap();
        assert_eq!(rules(&spec), [""; 0]);
    }

    /// 04 §1's last row: a dependency on a sibling applet's crate is approved by name in the
    /// spec card, which is the one place a reviewer can see it. `demo`'s card names no crate, so
    /// declaring one there is still a finding.
    #[test]
    fn a_sibling_applet_crate_needs_the_card_to_name_it() {
        let t = tempfile::tempdir().unwrap();
        let spec = scaffold_into(t.path());
        let ct = std::fs::read_to_string(t.path().join("Cargo.toml")).unwrap();
        std::fs::write(
            t.path().join("Cargo.toml"),
            ct.replace(
                "[dependencies]",
                "[dependencies]\napplet-pgrep = { path = \"../pgrep\" }",
            ),
        )
        .unwrap();
        let f = lint_dir(t.path(), "demo", Some(&spec)).unwrap();
        assert!(
            f.iter()
                .any(|x| x.rule == "deps" && x.msg.contains("applet-pgrep")),
            "{f:#?}"
        );
    }

    #[test]
    fn seeded_violations_are_found() {
        let t = tempfile::tempdir().unwrap();
        let spec = scaffold_into(t.path());
        let d = t.path();
        std::fs::write(
            d.join("src/run.rs"),
            r#"use std::io::Write;
use gvnix_applet_api::prelude::*;
static COUNT: std::sync::Mutex<u32> = std::sync::Mutex::new(0);
#[cfg(unix)]
fn only_unix() {}
pub fn run(_: &crate::args::DemoArgs, _: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    println!("hi");
    let _ = std::env::var("HOME");
    let _ = std::fs::read("x");
    let v: Option<u8> = None;
    v.unwrap();
    unsafe { std::hint::unreachable_unchecked() };
    let _ = std::path::Path::new("x").to_string_lossy();
    let _ = Action::new("demo.bogus");
    std::process::exit(3);
}
#[cfg(test)]
mod tests {
    #[test]
    fn t() { Some(1).unwrap(); println!("ok in tests"); }
}
"#,
        )
        .unwrap();
        std::fs::write(d.join("src/platform/mod.rs"), "mod linux;\n").unwrap();
        std::fs::remove_file(d.join("src/platform/windows.rs")).unwrap();
        let ct = std::fs::read_to_string(d.join("Cargo.toml")).unwrap();
        std::fs::write(
            d.join("Cargo.toml"),
            ct.replace(
                "[dependencies]",
                "[dependencies]\nuucore = \"0.1\"\nserde = \"1\"",
            ),
        )
        .unwrap();
        std::fs::create_dir_all(d.join("src/upstream")).unwrap();
        std::fs::write(d.join("src/upstream/copied.rs"), "pub fn f() {}\n").unwrap();
        let a = std::fs::read_to_string(d.join("src/args.rs")).unwrap();
        std::fs::write(
            d.join("src/args.rs"),
            a.replace(
                ".infer_long_args(true)",
                ".arg(Arg::new(\"x\").long(\"sql\"))",
            ),
        )
        .unwrap();

        let f = lint_dir(d, "demo", Some(&spec)).unwrap();
        let rules: BTreeSet<&str> = f.iter().map(|x| x.rule).collect();
        for r in [
            "forbidden-api",
            "global-state",
            "platform",
            "panic",
            "unsafe",
            "lossy",
            "actions",
            "deps",
            "upstream",
            "reserved-option",
            "args",
        ] {
            assert!(rules.contains(r), "rule {r} did not fire: {f:#?}");
        }
        let msgs = f
            .iter()
            .map(|x| x.to_string())
            .collect::<Vec<_>>()
            .join("\n");
        for needle in [
            "println!",
            "env::var",
            "std::fs",
            "process::exit",
            "demo.bogus",
            "uucore",
            "`serde`",
            "--sql",
            "windows.rs",
            "04 §6 template",
            "MIT header",
            "#[cfg]",
        ] {
            assert!(msgs.contains(needle), "missing {needle}:\n{msgs}");
        }
        // Test code is exempt from the panic/print rules.
        assert!(!msgs.contains("run.rs:21"), "{msgs}");
    }

    #[test]
    fn claimed_options_are_read_from_lib_rs() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("src")).unwrap();
        std::fs::write(
            d.path().join("src/lib.rs"),
            "impl AppletImpl for T {\n    const CLAIMED_OPTIONS: &'static [&'static str] = &[\"sql\", \"in\"];\n}\n",
        )
        .unwrap();
        assert_eq!(super::claimed_options(d.path()), ["sql", "in"]);
        std::fs::write(d.path().join("src/lib.rs"), "// none\n").unwrap();
        assert!(super::claimed_options(d.path()).is_empty());
    }

    #[test]
    fn reserved_options() {
        assert!(is_reserved_long("sql"));
        assert!(is_reserved_long("out_Logs"));
        assert!(is_reserved_long("gvnix-legacy"));
        assert!(!is_reserved_long("output"));
        assert!(!is_reserved_long("out"));
        assert!(!is_reserved_long("interactive"));
    }
}
