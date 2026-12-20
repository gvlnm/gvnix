//! `--examples[=WORD]` (api-0.140, owner 2026-12-09): every applet prints the examples of
//! its USAGE.md, grouped by the page's sections, as commands with their comments. Systems
//! in the field have no .md files, so the `gvnix` binary embeds them (its build script,
//! with [`crate::usage_examples`]'s rules) and installs them here.

use std::sync::OnceLock;

/// `[(group, [(command, comment)])]`.
pub type Examples = &'static [(&'static str, &'static [(&'static str, &'static str)])];

/// An applet's examples by name; `""` is the shared page's (`gvnix --examples`).
pub type ExamplesFor = fn(&str) -> Option<Examples>;

static HOOK: OnceLock<ExamplesFor> = OnceLock::new();

/// The `gvnix` binary installs its embedded examples (a binary without them, such as a
/// test, has none).
pub fn install(f: ExamplesFor) {
    let _ = HOOK.set(f);
}

/// The examples of `name`, if the binary has any.
pub fn of(name: &str) -> Option<Examples> {
    HOOK.get().and_then(|f| f(name))
}

/// A one-line command and its comment side by side up to this width; longer ones get the
/// comment on the line above.
const SIDE_BY_SIDE: usize = 48;

/// The text `NAME --examples[=WORD]` prints: every group (or, with a word, the groups whose
/// name has it, whole, and the examples whose command or comment has it; case ignored).
/// `Err`: the message when there are none.
pub fn render(name: &str, ex: Option<Examples>, word: &str) -> Result<String, String> {
    let shown = if name.is_empty() { "gvnix" } else { name };
    let Some(ex) = ex.filter(|e| !e.is_empty()) else {
        return Err(format!("{shown}: no examples yet; see '{shown} --help'"));
    };
    let w = word.to_lowercase();
    let has = |s: &str| w.is_empty() || s.to_lowercase().contains(&w);
    let mut out = String::new();
    for (group, items) in ex {
        let pick: Vec<&(&str, &str)> = if has(group) {
            items.iter().collect()
        } else {
            items.iter().filter(|(c, m)| has(c) || has(m)).collect()
        };
        if pick.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push('\n');
        }
        if !group.is_empty() {
            out.push_str(group);
            out.push('\n');
        }
        let width = pick
            .iter()
            .map(|(c, _)| c.chars().count())
            .filter(|n| *n <= SIDE_BY_SIDE)
            .max()
            .unwrap_or(0);
        for (c, m) in pick {
            let n = c.chars().count();
            if m.is_empty() {
                push_cmd(&mut out, c);
            } else if !c.contains('\n') && n <= SIDE_BY_SIDE {
                out.push_str(&format!("  {c}{} # {m}\n", " ".repeat(width - n + 1)));
            } else {
                out.push_str(&format!("  # {m}\n"));
                push_cmd(&mut out, c);
            }
        }
    }
    if out.is_empty() {
        return Err(format!("{shown}: no example matches '{word}'"));
    }
    let how = if name.is_empty() {
        "gvnix --examples=WORD".to_string()
    } else {
        format!("{name} --examples=WORD")
    };
    Ok(format!(
        "Examples of {shown} (`{how}` shows the ones that match WORD):\n\n{out}"
    ))
}

fn push_cmd(out: &mut String, c: &str) {
    for l in c.lines() {
        out.push_str("  ");
        out.push_str(l);
        out.push('\n');
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    static EX: &[(&str, &[(&str, &str)])] = &[
        (
            "As GNU `sort`",
            &[
                ("gvnix sort fruit.txt", "whole lines"),
                ("gvnix sort -k2n fruit.txt", "-k: from field 2"),
            ],
        ),
        (
            "With `--sql`",
            &[
                (
                    "gvnix sort fruit.txt --sql \"SELECT line WHERE line LIKE 'a%' ORDER BY line DESC\"",
                    "a long one",
                ),
                ("gvnix sort <<'EOF'\nb\nEOF", ""),
            ],
        ),
    ];

    #[test]
    fn renders_groups_and_filters() {
        let t = render("sort", Some(EX), "").unwrap();
        assert!(
            t.starts_with("Examples of sort (`sort --examples=WORD` shows"),
            "{t}"
        );
        assert!(t.contains("As GNU `sort`\n  gvnix sort fruit.txt       # whole lines\n  gvnix sort -k2n fruit.txt  # -k: from field 2\n"), "{t}");
        assert!(
            t.contains("  # a long one\n  gvnix sort fruit.txt --sql"),
            "{t}"
        );
        assert!(t.contains("  gvnix sort <<'EOF'\n  b\n  EOF\n"), "{t}");
        // a word in a group's name shows the group whole; else the matching examples
        let t = render("sort", Some(EX), "SQL").unwrap();
        assert!(!t.contains("As GNU") && t.contains("<<'EOF'"), "{t}");
        let t = render("sort", Some(EX), "field").unwrap();
        assert!(t.contains("-k2n") && !t.contains("whole lines"), "{t}");
        assert_eq!(
            render("sort", Some(EX), "zzz").unwrap_err(),
            "sort: no example matches 'zzz'"
        );
        assert_eq!(
            render("yes", None, "").unwrap_err(),
            "yes: no examples yet; see 'yes --help'"
        );
    }
}
