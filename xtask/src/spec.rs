//! Parser for spec cards (`docs/applets/<name>.md`) and `CATALOG.md`.

use anyhow::{Context, Result};
use std::collections::BTreeMap;

/// Sections every spec card must have (G0).
pub const REQUIRED_SECTIONS: &[&str] = &[
    "1. Purpose",
    "1.1 Upstream reuse",
    "2. Flags — in scope",
    "3. Flags — out of scope",
    "4. Schema",
    "5. Actions",
    "6. Platform notes",
    "7. Pitfalls",
    "8. Required golden cases",
    "9. GNU differential matrix",
    "10. Benchmarks",
    "11. Allowed extra dependencies",
    "12. Gate checklist",
];

#[derive(Debug, Clone)]
pub struct Spec {
    pub name: String,
    /// The key/value table at the top of the card.
    pub header: BTreeMap<String, String>,
    /// `## <title>` → body text.
    pub sections: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GoldenCase {
    pub id: String,
    pub what: String,
    pub suite: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ActionRow {
    pub when: String,
    pub name: String,
    pub class: String,
    pub resources: String,
}

impl ActionRow {
    /// Whether the row names an action of this applet (`<applet>.<verb>`). A row such as
    /// `env`'s `(that applet's actions)` describes a delegation (a nested applet's own
    /// actions, authorized when the core plans it): it still needs its `-actions-<n>`
    /// golden case, but there is no manifest entry to look for.
    pub fn is_named(&self) -> bool {
        let mut parts = self.name.splitn(2, '.');
        let ok = |p: Option<&str>| {
            p.is_some_and(|p| {
                !p.is_empty()
                    && p.bytes().all(|b| {
                        b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_'
                    })
            })
        };
        ok(parts.next()) && ok(parts.next())
    }
}

impl Spec {
    pub fn load(name: &str) -> Result<Spec> {
        let p = crate::ws::spec_card(name);
        let text =
            std::fs::read_to_string(&p).with_context(|| format!("reading {}", p.display()))?;
        Ok(Spec::parse(name, &text))
    }

    pub fn parse(name: &str, text: &str) -> Spec {
        let mut header = BTreeMap::new();
        let mut sections: Vec<(String, String)> = Vec::new();
        let mut in_header = true;
        for line in text.lines() {
            if let Some(t) = line.strip_prefix("## ") {
                in_header = false;
                sections.push((t.trim().to_string(), String::new()));
                continue;
            }
            if in_header {
                if let Some(cells) = table_cells(line)
                    && cells.len() >= 2
                    && cells[0] != "Key"
                    && !cells[0].starts_with("---")
                {
                    header.insert(strip_ticks(&cells[0]), cells[1].clone());
                }
            } else if let Some((_, body)) = sections.last_mut() {
                body.push_str(line);
                body.push('\n');
            }
        }
        Spec {
            name: name.to_string(),
            header,
            sections,
        }
    }

    /// The card's `bounded_memory` (the header row's key is stored without its backticks;
    /// a card without the row is bounded). One reading for G0, G9's huge-argument cases and
    /// the scaffold: G0 looked the key up with backticks, so a card saying `false` always
    /// failed G0 (shuf, 2026-11-25).
    pub fn bounded_memory(&self) -> bool {
        // the value's first word: a card may explain itself after it ("false (a record
        // ends only at …)", tac 2026-12-03, read as true until then)
        self.get("bounded_memory").is_none_or(|v| {
            v.trim().split(|c: char| !c.is_ascii_alphanumeric()).next() != Some("false")
        })
    }

    /// Header value whose key starts with `key` (keys look like "Compatible with (`gnu_ref`)").
    pub fn get(&self, key: &str) -> Option<&str> {
        self.header
            .iter()
            .find(|(k, _)| k.starts_with(key))
            .map(|(_, v)| v.as_str())
    }

    pub fn section(&self, prefix: &str) -> Option<&str> {
        self.sections
            .iter()
            .find(|(t, _)| t.starts_with(prefix))
            .map(|(_, b)| b.as_str())
    }

    pub fn missing_sections(&self) -> Vec<&'static str> {
        REQUIRED_SECTIONS
            .iter()
            .filter(|s| {
                let key = s.split(" (").next().unwrap_or(s);
                !self
                    .sections
                    .iter()
                    .any(|(t, b)| t.starts_with(key) && !b.trim().is_empty())
            })
            .copied()
            .collect()
    }

    /// Rows of the "Flags — in scope" table: (flag column, meaning).
    pub fn flags_in_scope(&self) -> Vec<(String, String)> {
        table_rows(self.section("2.").unwrap_or(""))
            .into_iter()
            .filter(|r| r.len() >= 2)
            .map(|r| (r[0].clone(), r[1].clone()))
            .collect()
    }

    /// Card §2 waives G11's "--help lists every in-scope option" check for this applet, in these
    /// words: "G11's help-listing check is waived for `NAME`" (owner 2026-12-08, option A). For
    /// `test`, whose `--help` is an operand (GNU and POSIX: `test --help` is true and silent);
    /// its help belongs to `[`. Only that check: the rest of G11 still applies.
    pub fn help_listing_waived(&self) -> bool {
        let words = format!("G11's help-listing check is waived for `{}`", self.name);
        self.section("2.").is_some_and(|s| s.contains(&words))
    }

    /// Option spellings (`-n`, `--number`) listed in the in-scope flags table.
    pub fn in_scope_options(&self) -> Vec<String> {
        let re = regex::Regex::new(r"(?:^|[\s,`/(])(--?[A-Za-z0-9][A-Za-z0-9-]*)").expect("regex");
        let mut v = Vec::new();
        for (flag, _) in self.flags_in_scope() {
            for c in re.captures_iter(&flag) {
                let o = c[1].to_string();
                if !v.contains(&o) {
                    v.push(o);
                }
            }
        }
        v
    }

    pub fn actions(&self) -> Vec<ActionRow> {
        table_rows(self.section("5.").unwrap_or(""))
            .into_iter()
            .filter(|r| r.len() >= 4)
            .map(|r| ActionRow {
                when: r[0].clone(),
                name: strip_ticks(&r[1]),
                class: strip_ticks(&r[2]),
                resources: r[3].clone(),
            })
            .collect()
    }

    /// True when the card's FILE operands are outputs (§5 has a `Write` row for paths and no
    /// `Read` row): `tee FILE…`. Edge cases that hand a FIFO operand need the other end.
    pub fn operands_are_sinks(&self) -> bool {
        let rows = self.actions();
        let paths = |r: &&ActionRow| r.resources.contains("Path(");
        rows.iter().filter(paths).any(|r| r.class == "Write")
            && !rows.iter().filter(paths).any(|r| r.class == "Read")
    }

    /// The arguments G9's generated stdin rows run with, from a §8 line
    /// `Generated stdin rows run with: `ARG ARG``. None: no arguments (the default). For an
    /// applet whose bare form walks the whole system (`updatedb` indexes `/`), so the row
    /// tests its input handling on a tree of its own instead (CONTRACT_REQUEST of updatedb
    /// 0.1.0, §1; 2026-12-01).
    pub fn edge_stdin_args(&self) -> Option<Vec<String>> {
        let body = self.section("8.")?;
        let line = body
            .lines()
            .find_map(|l| l.trim().strip_prefix("Generated stdin rows run with:"))?;
        let inner = line.trim().strip_prefix('`')?.split('`').next()?;
        Some(inner.split_whitespace().map(str::to_string).collect())
    }

    /// Every golden case id the card requires: the table plus the scaffold's standard lists.
    pub fn required_cases(&self) -> Vec<GoldenCase> {
        let body = self.section("8.").unwrap_or("");
        let mut v: Vec<GoldenCase> = table_rows(body)
            .into_iter()
            .filter(|r| r.len() >= 3)
            .map(|r| GoldenCase {
                id: strip_ticks(&r[0]),
                what: r[1].clone(),
                suite: suite_name(&r[2]),
            })
            .collect();
        let n_actions = self.actions().len();
        let tick = regex::Regex::new(r"`([a-z0-9][a-z0-9<>-]*)`").expect("regex");
        for line in body.lines() {
            let Some(rest) = line.trim().strip_prefix("- ") else {
                continue;
            };
            let Some((label, list)) = rest.split_once(':') else {
                continue;
            };
            let suite = label.split_whitespace().next().unwrap_or("").to_string();
            if !["errors", "structured", "pipeline", "edge"].contains(&suite.as_str()) {
                continue;
            }
            for c in tick.captures_iter(list) {
                let id = &c[1];
                if id.ends_with("-<n>") {
                    let base = id.trim_end_matches("<n>");
                    for i in 1..=n_actions {
                        v.push(GoldenCase {
                            id: format!("{base}{i}"),
                            what: format!("actions table row {i}"),
                            suite: suite.clone(),
                        });
                    }
                } else if !id.contains('<') && id.starts_with(&format!("{}-", self.name)) {
                    // Case ids are `<applet>-…`; other backticked words (e.g. "generated
                    // by `xtask`") are prose.
                    v.push(GoldenCase {
                        id: id.to_string(),
                        what: String::new(),
                        suite: suite.clone(),
                    });
                }
            }
        }
        v
    }

    /// Crates listed under "Allowed extra dependencies" (backticked names).
    pub fn allowed_deps(&self) -> Vec<String> {
        let body = self.section("11.").unwrap_or("");
        let re = regex::Regex::new(r"`([a-z0-9_-]+)`").expect("regex");
        re.captures_iter(body)
            .map(|c| c[1].to_string())
            .filter(|d| d != "gvnix-applet-api")
            .collect()
    }

    /// The GNU program `gnu-diff`/`--record-from-gnu` run: header "GNU command", else the
    /// applet name, or `None` for gvnix-native applets.
    pub fn gnu_command(&self) -> Option<String> {
        if let Some(c) = self.get("GNU command") {
            return Some(strip_ticks(c));
        }
        let gnu = self.get("Compatible with").unwrap_or("");
        if gnu.starts_with("n/a") {
            None
        } else {
            Some(self.name.clone())
        }
    }

    pub fn is_fresh(&self) -> bool {
        self.get("Upstream")
            .is_none_or(|u| u.trim().starts_with("fresh"))
    }
}

fn suite_name(cell: &str) -> String {
    let c = cell.trim().to_lowercase();
    c.split(|ch: char| !ch.is_ascii_alphanumeric())
        .next()
        .unwrap_or("text")
        .to_string()
}

pub fn strip_ticks(s: &str) -> String {
    s.trim().trim_matches('`').trim().to_string()
}

/// Cells of a markdown table row, or `None` when the line isn't one.
pub fn table_cells(line: &str) -> Option<Vec<String>> {
    let l = line.trim();
    if !l.starts_with('|') || !l.ends_with('|') || l.len() < 2 {
        return None;
    }
    // Split on `|` that are not inside backticks and not escaped (`\|`).
    let inner = &l[1..l.len() - 1];
    let mut cells = Vec::new();
    let (mut cur, mut tick, mut prev) = (String::new(), false, '\0');
    for ch in inner.chars() {
        match ch {
            '`' => {
                tick = !tick;
                cur.push(ch);
            }
            '|' if !tick && prev != '\\' => {
                cells.push(cur.trim().to_string());
                cur.clear();
            }
            _ => cur.push(ch),
        }
        prev = ch;
    }
    cells.push(cur.trim().to_string());
    Some(cells)
}

/// Data rows of every table in `body` (header and separator rows dropped).
pub fn table_rows(body: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut header_seen = false;
    for line in body.lines() {
        match table_cells(line) {
            None => header_seen = false,
            Some(c)
                if c.iter()
                    .all(|x| x.chars().all(|ch| ch == '-' || ch == ':' || ch == ' ')) => {}
            Some(c) => {
                if header_seen {
                    rows.push(c);
                } else {
                    header_seen = true;
                }
            }
        }
    }
    rows
}

/// One row of `docs/applets/CATALOG.md`.
#[derive(Debug, Clone, PartialEq)]
pub struct CatalogEntry {
    pub name: String,
    pub owner: String,
    pub milestone: u32,
    pub kind: String,
    pub gnu_ref: String,
}

pub fn load_catalog() -> Result<Vec<CatalogEntry>> {
    let p = crate::ws::root().join("docs/applets/CATALOG.md");
    Ok(parse_catalog(&std::fs::read_to_string(p)?))
}

pub fn parse_catalog(text: &str) -> Vec<CatalogEntry> {
    let link = regex::Regex::new(r"\[`([a-z0-9_-]+)`\]").expect("regex");
    let ms = regex::Regex::new(r"M(\d+)").expect("regex");
    table_rows(text)
        .into_iter()
        .filter(|r| r.len() >= 6)
        .filter_map(|r| {
            Some(CatalogEntry {
                name: link.captures(&r[1])?[1].to_string(),
                owner: r[2].clone(),
                milestone: ms.captures(&r[3])?[1].parse().ok()?,
                kind: r[4].clone(),
                gnu_ref: r[5].clone(),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {

    #[test]
    fn only_the_exact_words_waive_the_help_listing() {
        let card = |name: &str, s2: &str| {
            Spec::parse(
                name,
                &format!("| Key | Value |\n|---|---|\n\n## 2. Flags\n\n{s2}\n"),
            )
        };
        let w = "G11's help-listing check is waived for `test` (the rest applies).";
        assert!(card("test", w).help_listing_waived());
        // the words name the applet: another card quoting them waives nothing
        assert!(!card("ls", w).help_listing_waived());
        // looser wording, or the words outside §2, waive nothing
        assert!(!card("test", "G11 is waived for `test`").help_listing_waived());
        let elsewhere = format!("| Key | Value |\n|---|---|\n\n## 7. Pitfalls\n\n{w}\n");
        assert!(!Spec::parse("test", &elsewhere).help_listing_waived());
        // the real cards: test and netstat only
        assert!(Spec::load("test").unwrap().help_listing_waived());
        let waived: Vec<String> = crate::spec::load_catalog()
            .unwrap()
            .into_iter()
            .filter(|e| Spec::load(&e.name).is_ok_and(|s| s.help_listing_waived()))
            .map(|e| e.name)
            .collect();
        // test (owner 2026-12-08) and netstat (owner 2026-12-10, job 334); a new name
        // here needs the owner's word
        assert_eq!(waived, ["netstat", "test"]);
    }

    #[test]
    fn a_false_with_an_explanation_is_false() {
        let c = Spec::parse(
            "tac",
            "| Key | Value |\n|---|---|\n| `bounded_memory` | false (a record ends only at the next separator) |\n\n## 1. Scope\n",
        );
        assert!(!c.bounded_memory());
        let c = Spec::parse(
            "x",
            "| Key | Value |\n|---|---|\n| `bounded_memory` | falsehood |\n\n## 1. Scope\n",
        );
        assert!(c.bounded_memory());
    }

    #[test]
    fn bounded_memory_is_read_from_the_header_row() {
        let card = |v: &str| {
            Spec::parse(
                "x",
                &format!("| Key | Value |\n|---|---|\n| `bounded_memory` | {v} |\n\n## 1. Scope\n"),
            )
        };
        assert!(!card("false").bounded_memory());
        assert!(card("true").bounded_memory());
        assert!(
            Spec::parse("x", "## 1. Scope\n").bounded_memory(),
            "no row: bounded"
        );
    }
    use super::*;

    const CARD: &str = "# `x` — Applet Spec Card\n\n| Key | Value |\n|---|---|\n| Owner | Qwen |\n\
        | Compatible with (`gnu_ref`) | GNU coreutils 9.4 |\n\n## 2. Flags — in scope\n\n\
        | Flag / operand | Meaning |\n|---|---|\n| `-n, --number` | number |\n| `-A` | all `a\\|b` |\n\n\
        ## 5. Actions\n\n| When | Action | Class | Res |\n|---|---|---|---|\n| always | `x.read` | Read | Path |\n\
        | -w | `x.write` | Write | Path |\n\n## 8. Required golden cases\n\n| Case id | What | Suite |\n|---|---|---|\n\
        | `x-basic` | basic | text |\n| `x-jsonl` | j | structured (skip_gnu) |\n\n\
        - errors (G8): `x-err-missing-file`, plus one `x-actions-<n>` case per row of §5\n";

    #[test]
    fn a_card_can_pin_the_generated_stdin_rows_arguments() {
        assert_eq!(Spec::parse("x", CARD).edge_stdin_args(), None);
        let pinned = CARD.replace(
            "- errors (G8)",
            "Generated stdin rows run with: `-U . -o edge.db`\n\n- errors (G8)",
        );
        assert_eq!(
            Spec::parse("x", &pinned).edge_stdin_args(),
            Some(vec!["-U".into(), ".".into(), "-o".into(), "edge.db".into()])
        );
        // the case table still parses around it
        assert_eq!(
            Spec::parse("x", &pinned).required_cases().len(),
            Spec::parse("x", CARD).required_cases().len()
        );
    }

    #[test]
    fn parses_header_flags_actions_cases() {
        let s = Spec::parse("x", CARD);
        assert_eq!(s.get("Compatible with"), Some("GNU coreutils 9.4"));
        assert_eq!(s.in_scope_options(), vec!["-n", "--number", "-A"]);
        assert_eq!(s.actions().len(), 2);
        assert!(s.actions().iter().all(ActionRow::is_named));
        let ids: Vec<_> = s
            .required_cases()
            .into_iter()
            .map(|c| (c.id, c.suite))
            .collect();
        assert_eq!(
            ids,
            vec![
                ("x-basic".into(), "text".into()),
                ("x-jsonl".into(), "structured".into()),
                ("x-err-missing-file".into(), "errors".into()),
                ("x-actions-1".into(), "errors".into()),
                ("x-actions-2".into(), "errors".into()),
            ]
        );
        assert_eq!(s.gnu_command().as_deref(), Some("x"));
    }

    #[test]
    fn every_real_card_parses() {
        for e in load_catalog().unwrap() {
            let s = Spec::load(&e.name).unwrap();
            assert!(
                s.missing_sections().is_empty(),
                "{}: {:?}",
                e.name,
                s.missing_sections()
            );
            assert!(!s.actions().is_empty(), "{}: no actions", e.name);
            assert!(!s.required_cases().is_empty(), "{}: no cases", e.name);
        }
    }

    #[test]
    fn catalog_has_119() {
        let c = load_catalog().unwrap();
        assert_eq!(c.len(), 119);
        assert_eq!(c[0].name, "cat");
        assert_eq!(c[0].milestone, 1);
    }
    /// api-0.62 (env's review): a delegation row is an Actions row, not an action name.
    #[test]
    fn a_delegation_row_is_not_a_named_action() {
        let row = |name: &str| ActionRow {
            when: String::new(),
            name: name.into(),
            class: "—".into(),
            resources: String::new(),
        };
        assert!(row("env.exec").is_named());
        assert!(row("find.exec-dir").is_named());
        assert!(!row("(that applet's actions)").is_named());
        assert!(!row("env").is_named());
        assert!(!row("env.").is_named());
        assert!(!row(".read").is_named());
    }
}
