//! The examples of an applet's USAGE.md (api-0.140, `--examples`, owner 2026-12-09): no
//! dependencies, so the `gvnix` binary's build script includes this file (`#[path]`) and
//! embeds every page's examples, and `cargo xtask` checks the pages with the same rules.
//!
//! A group is a `##` or `###` heading (its number dropped: `## 2. With --sql` → `With
//! --sql`); a section whose heading says "Planned" is left out (not built yet). An example
//! is a command in a fenced block (```` ```sh ````, `bash`, `console`, `shell` or none), or
//! in an indented one (four spaces, after a blank line), that
//! runs gvnix (`gvnix` as a word): a leading `$ ` is dropped, a line ending in `\` goes on,
//! a here-document's body is part of it, and its comment is what follows ` # ` outside
//! quotes. Lines starting with `#` (the outputs) and lines that do not run gvnix (setting
//! up files) are not examples.

/// `(group, [(command, comment)])`; the comment may be empty.
pub type Group = (String, Vec<(String, String)>);

/// The groups of a USAGE.md, in page order; groups without examples are left out.
pub fn parse(md: &str) -> Vec<Group> {
    let mut groups: Vec<Group> = Vec::new();
    let mut cur = String::new();
    let mut skip = false;
    let mut fence: Option<String> = None;
    // the previous line: blank, or a line of an indented code block
    let (mut prev_blank, mut indented) = (true, false);
    let mut lines = md.lines().peekable();
    while let Some(line) = lines.next() {
        let t = line.trim_start();
        let code_line = fence.is_none()
            && (line.starts_with("    ") || line.starts_with('\t'))
            && (prev_blank || indented)
            && !t.is_empty();
        indented = code_line || (indented && line.trim().is_empty());
        prev_blank = line.trim().is_empty();
        if let Some(f) = &fence
            && t.trim_end() == f.as_str()
        {
            fence = None;
            continue;
        }
        if fence.is_some() || code_line {
            if skip {
                continue;
            }
            let body = t.strip_prefix("$ ").unwrap_or(t);
            if body.is_empty() || body.starts_with('#') {
                continue;
            }
            let mut cmd = body.to_string();
            // The lines that belong to the command: `\` continuations, and, for a command
            // that runs gvnix, a quote open at the line's end and a here-document. Never past
            // the block's end (an output line such as "the kernel's" opens no quote: the job
            // 303 pilot found pages whose later groups vanished).
            let ends_block = |next: &str| match &fence {
                Some(f) => next.trim() == f.as_str(),
                None => {
                    !next.trim().is_empty() && !next.starts_with("    ") && !next.starts_with('\t')
                }
            };
            loop {
                let more =
                    cmd.ends_with('\\') || (open_quote(&cmd) && runs_gvnix(&split_comment(&cmd).0));
                if !more || lines.peek().is_none_or(|n| ends_block(n)) {
                    break;
                }
                let next = lines.next().unwrap_or_default();
                if cmd.ends_with('\\') {
                    cmd.pop();
                    cmd = format!("{} {}", cmd.trim_end(), next.trim());
                } else {
                    cmd.push('\n');
                    cmd.push_str(next);
                }
            }
            if runs_gvnix(&split_comment(&cmd).0)
                && let Some(end) = heredoc_end(&cmd)
            {
                while let Some(next) = lines.next_if(|n| !ends_block(n)) {
                    cmd.push('\n');
                    cmd.push_str(next);
                    if next.trim() == end {
                        break;
                    }
                }
            }
            let (c, comment) = split_comment(&cmd);
            if !runs_gvnix(&c) {
                continue;
            }
            match groups.last_mut() {
                Some((g, ex)) if *g == cur => ex.push((c, comment)),
                _ => groups.push((cur.clone(), vec![(c, comment)])),
            }
            continue;
        }
        if t.starts_with("```") {
            let ticks = t.chars().take_while(|c| *c == '`').count();
            let lang = t[ticks..].trim().to_ascii_lowercase();
            if ["", "sh", "bash", "console", "shell", "shell-session"].contains(&lang.as_str()) {
                fence = Some("`".repeat(ticks));
            } else {
                // another language (yaml, json, text): skipped to its end
                let close = "`".repeat(ticks);
                for next in lines.by_ref() {
                    if next.trim() == close {
                        break;
                    }
                }
            }
            continue;
        }
        if let Some(h) = t.strip_prefix("## ").or_else(|| t.strip_prefix("### ")) {
            cur = heading(h);
            skip = cur.to_ascii_lowercase().contains("planned");
        }
    }
    groups
}

/// `2. With \`--sql\`` → `With \`--sql\``; `2.1 X` → `X`.
fn heading(h: &str) -> String {
    let h = h.trim();
    let rest = h.trim_start_matches(|c: char| c.is_ascii_digit() || c == '.');
    if rest.len() < h.len() && rest.starts_with(' ') {
        rest.trim().to_string()
    } else {
        h.to_string()
    }
}

/// Programs that run the command after them: `sudo gvnix find …` is an example.
const WRAPPERS: &[&str] = &["sudo", "doas", "env", "nice", "nohup", "time", "exec"];

/// Whether a quote (`'` or `"`) is still open at the end of `c`.
fn open_quote(c: &str) -> bool {
    let (mut sq, mut dq, mut prev) = (false, false, ' ');
    for ch in c.chars() {
        match ch {
            '\'' if !dq => sq = !sq,
            '"' if !sq && prev != '\\' => dq = !dq,
            '#' if !sq && !dq && prev.is_whitespace() => return false,
            _ => {}
        }
        prev = ch;
    }
    sq || dq
}

/// Whether a command runs gvnix: a part of it (split at `|`, `;`, `&&`, `||`, `$(`, a
/// backquote) starts with `gvnix` (or a path to it), after any `VAR=value` words. An
/// output line that only mentions gvnix (`yes (gvnix 0.1.0)`) is not a command.
fn runs_gvnix(c: &str) -> bool {
    let first = c.lines().next().unwrap_or("");
    first
        .split(['|', ';', '&', '`'])
        .flat_map(|p| p.split("$("))
        .any(|part| {
            // the command word: after `VAR=value` words and a wrapper (`sudo`, `env`, …)
            // with its options
            let mut wrapped = false;
            let w = part
                .split_whitespace()
                .find(|w| {
                    if w.contains('=') && !w.starts_with('-') && !w.starts_with('=') {
                        return false;
                    }
                    if WRAPPERS.contains(w) {
                        wrapped = true;
                        return false;
                    }
                    !(wrapped && w.starts_with('-'))
                })
                .unwrap_or("");
            let base = w.rsplit('/').next().unwrap_or(w);
            base == "gvnix" || base == "gvnix-dev"
        })
}

/// A here-document's terminator (`<<EOF`, `<<'EOF'`, `<<-"EOF"`), if the command has one.
fn heredoc_end(c: &str) -> Option<String> {
    let first = split_comment(c).0;
    let (_, rest) = first.split_once("<<")?;
    let rest = rest.trim_start_matches('-').trim_start();
    if rest.starts_with('<') {
        return None; // `<<<`: a here-string
    }
    let w: String = rest
        .trim_start_matches(['\'', '"'])
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
        .collect();
    (!w.is_empty()).then_some(w)
}

/// `cmd  # what it does` → (`cmd`, `what it does`): the first ` #` outside quotes (on the
/// first line only when a here-document follows it, whose body is data).
fn split_comment(c: &str) -> (String, String) {
    let first_end = c.find('\n').unwrap_or(c.len());
    let scan = if c[..first_end].contains("<<") {
        first_end
    } else {
        c.len()
    };
    let (mut sq, mut dq, mut prev) = (false, false, ' ');
    for (i, ch) in c[..scan].char_indices() {
        match ch {
            '\'' if !dq => sq = !sq,
            '"' if !sq && prev != '\\' => dq = !dq,
            '#' if !sq && !dq && prev.is_whitespace() => {
                let end = c[i..].find('\n').map_or(c.len(), |e| i + e);
                let cmd = format!("{}{}", c[..i].trim_end(), &c[end..]);
                return (cmd, c[i + 1..end].trim().to_string());
            }
            _ => {}
        }
        prev = ch;
    }
    (c.trim_end().to_string(), String::new())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_commands_and_comments() {
        let md = "# `sort` usage\n\nintro gvnix sort x\n\n```sh\n$ cat fruit.txt   # setup\n```\n\
                  ## 1. As GNU `sort`\n\n```sh\n$ gvnix sort fruit.txt                    # whole lines\n\
                  # apple 1\n$ gvnix sort -k2n f   # -k: field 2; '#' in a comment\n\
                  echo 'a # b' | gvnix sort\nprintf 'x\\n' > y.txt\n```\n\
                  ### 1.1 Keys\n```bash\ngvnix sort -t: \\\n  -k3,3n pw.txt  # -t: a separator\n```\n\
                  ```yaml\ngvnix: not a command\n```\n\
                  ## 2. Planned\n```sh\ngvnix sort --future\n```\n\
                  ## 3. With `--sql`\n```sh\ngvnix run 'ls | sort' --sql \"SELECT name # not a comment\"\n\
                  gvnix sort <<'EOF'\nb\na\nEOF\n\
                  gvnix ls --sql \"SELECT a,\n   b\"   # two lines\n```\n\
                  ## Indented\n\n    gvnix curl -sS https://x/ -o y   # get\n    # a comment\n\
                  \n    gvnix curl -I https://x/\nText again:\n    gvnix not code\n\n\
                  1. A list\n   gvnix in a list\n";
        let g = parse(md);
        let names: Vec<&str> = g.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, ["As GNU `sort`", "Keys", "With `--sql`", "Indented"]);
        assert_eq!(
            g[0].1,
            [
                ("gvnix sort fruit.txt".into(), "whole lines".into()),
                (
                    "gvnix sort -k2n f".into(),
                    "-k: field 2; '#' in a comment".into()
                ),
                ("echo 'a # b' | gvnix sort".into(), String::new()),
            ]
        );
        assert_eq!(
            g[1].1,
            [(
                "gvnix sort -t: -k3,3n pw.txt".into(),
                "-t: a separator".into()
            )]
        );
        assert_eq!(
            g[2].1[0].0,
            "gvnix run 'ls | sort' --sql \"SELECT name # not a comment\""
        );
        assert_eq!(g[2].1[1].0, "gvnix sort <<'EOF'\nb\na\nEOF");
        assert_eq!(
            g[3].1,
            [
                ("gvnix curl -sS https://x/ -o y".into(), "get".into()),
                ("gvnix curl -I https://x/".into(), String::new()),
            ]
        );
        assert_eq!(
            g[2].1[2],
            (
                "gvnix ls --sql \"SELECT a,\n   b\"".into(),
                "two lines".into()
            )
        );
    }

    #[test]
    fn an_apostrophe_in_an_output_line_hides_nothing() {
        let md = "## A\n```sh\ngvnix help x --schema   # fields\nline  text  a command's output\n```\n\
                  ## B\n```sh\ngvnix x -n   # numbers\n```\n";
        let g = parse(md);
        assert_eq!(g.len(), 2, "{g:?}");
        assert_eq!(g[1].1, [("gvnix x -n".into(), "numbers".into())]);
        // a command's open quote stops at the block's end
        let md = "## A\n```sh\ngvnix x 'oops\n```\n## B\n```sh\ngvnix y   # y\n```\n";
        assert_eq!(parse(md).len(), 2);
    }

    #[test]
    fn gvnix_as_a_word() {
        assert!(runs_gvnix("gvnix ls"));
        assert!(runs_gvnix("GVNIX_SEED=7 gvnix sort -R f"));
        assert!(runs_gvnix("sudo gvnix find / -perm /6000"));
        assert!(runs_gvnix("sudo -E env X=1 gvnix ls"));
        assert!(!runs_gvnix("sudo find / -perm /6000"));
        assert!(runs_gvnix("x=$(gvnix ls) && echo"));
        assert!(!runs_gvnix("yes (gvnix 0.1.0)"));
        assert!(!runs_gvnix("Copyright (C) 2026 gvnix authors."));
        assert!(runs_gvnix("seq 3 | gvnix sort"));
        assert!(runs_gvnix("./target/debug/gvnix ls"));
        assert!(!runs_gvnix("my-ci check gvnix-ci"));
        assert!(!runs_gvnix("cat gvnix.txt"));
        assert!(!runs_gvnix("echo gvnix"));
    }
}
