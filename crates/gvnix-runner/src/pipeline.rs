//! `gvnix run '<pipeline>'` syntax (linear only, M1–M8): stages separated by `|`, words with
//! `'…'`, `"…"` (with `\"`, `\\`, `\$`, `` \` `` escapes) and `\x` quoting, and per-stage
//! redirections `< f`, `> f`, `>> f`, `2> f`, `2>> f`. No variables, globs, or subshells:
//! this is a pipeline, not a shell.

use std::ffi::{OsStr, OsString};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RedirKind {
    /// `< f` (fd 0)
    In,
    /// `> f` / `2> f`
    Out,
    /// `>> f` / `2>> f`
    Append,
    /// `2>&1` (api-0.87, paste's CONTRACT_REQUEST §1): stderr goes where stdout goes, as a
    /// shell's descriptor duplication. No file name.
    DupOut,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Redir {
    pub fd: u8,
    pub kind: RedirKind,
    pub path: OsString,
}

/// One stage as written.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StageSpec {
    pub argv: Vec<OsString>,
    pub redirs: Vec<Redir>,
}

#[derive(Debug)]
enum Tok {
    Word(String),
    Pipe,
    Redir(u8, RedirKind),
}

fn tokenize(s: &str) -> Result<Vec<Tok>, String> {
    let mut toks = Vec::new();
    let mut cs = s.chars().peekable();
    let mut word: Option<String> = None;
    let flush = |word: &mut Option<String>, toks: &mut Vec<Tok>| {
        if let Some(w) = word.take() {
            toks.push(Tok::Word(w));
        }
    };
    while let Some(c) = cs.next() {
        match c {
            ' ' | '\t' | '\n' => flush(&mut word, &mut toks),
            '|' => {
                flush(&mut word, &mut toks);
                if cs.peek() == Some(&'|') {
                    return Err("'||' is not supported (pipelines only)".into());
                }
                toks.push(Tok::Pipe);
            }
            '<' | '>' => {
                // `2>` / `2>>`: a bare `2` word right before the operator is the fd.
                let fd = if c == '>' && word.as_deref() == Some("2") {
                    word = None;
                    2
                } else {
                    flush(&mut word, &mut toks);
                    if c == '<' { 0 } else { 1 }
                };
                let kind = if c == '<' {
                    if cs.peek() == Some(&'<') {
                        return Err("here-documents are not supported".into());
                    }
                    RedirKind::In
                } else if cs.peek() == Some(&'>') {
                    cs.next();
                    RedirKind::Append
                } else {
                    RedirKind::Out
                };
                if cs.peek() == Some(&'&') {
                    cs.next();
                    // only `2>&1`: the stage's errors into its output
                    if fd == 2 && kind == RedirKind::Out && cs.peek() == Some(&'1') {
                        cs.next();
                        if matches!(cs.peek(), None | Some(' ' | '\t' | '\n' | '|')) {
                            toks.push(Tok::Redir(2, RedirKind::DupOut));
                            continue;
                        }
                    }
                    return Err("descriptor duplication: only 2>&1 is supported".into());
                }
                toks.push(Tok::Redir(fd, kind));
            }
            '\'' => {
                let w = word.get_or_insert_with(String::new);
                loop {
                    match cs.next() {
                        Some('\'') => break,
                        Some(x) => w.push(x),
                        None => return Err("unterminated single quote".into()),
                    }
                }
            }
            '"' => {
                let w = word.get_or_insert_with(String::new);
                loop {
                    match cs.next() {
                        Some('"') => break,
                        Some('\\') => match cs.next() {
                            Some(x @ ('"' | '\\' | '$' | '`')) => w.push(x),
                            Some('\n') => {}
                            Some(x) => {
                                w.push('\\');
                                w.push(x);
                            }
                            None => return Err("unterminated double quote".into()),
                        },
                        Some(x) => w.push(x),
                        None => return Err("unterminated double quote".into()),
                    }
                }
            }
            '\\' => match cs.next() {
                Some('\n') => {}
                Some(x) => word.get_or_insert_with(String::new).push(x),
                None => word.get_or_insert_with(String::new).push('\\'),
            },
            ';' | '&' | '(' | ')' | '`' => {
                return Err(format!("'{c}' is not supported (pipelines only)"));
            }
            '$' if matches!(cs.peek(), Some(x) if x.is_ascii_alphabetic() || *x == '{' || *x == '(') =>
            {
                return Err("variables and command substitution are not supported".into());
            }
            x => word.get_or_insert_with(String::new).push(x),
        }
    }
    flush(&mut word, &mut toks);
    Ok(toks)
}

/// Parses a linear pipeline.
pub fn parse(s: &str) -> Result<Vec<StageSpec>, String> {
    let mut stages = vec![StageSpec::default()];
    let mut it = tokenize(s)?.into_iter();
    while let Some(t) = it.next() {
        let cur = stages.last_mut().ok_or("empty pipeline")?;
        match t {
            Tok::Word(w) => cur.argv.push(w.into()),
            Tok::Pipe => {
                if cur.argv.is_empty() {
                    return Err("syntax error near '|'".into());
                }
                stages.push(StageSpec::default());
            }
            Tok::Redir(fd, RedirKind::DupOut) => cur.redirs.push(Redir {
                fd,
                kind: RedirKind::DupOut,
                path: OsString::new(),
            }),
            Tok::Redir(fd, kind) => match it.next() {
                Some(Tok::Word(p)) => cur.redirs.push(Redir {
                    fd,
                    kind,
                    path: p.into(),
                }),
                _ => return Err("syntax error: redirection without a file name".into()),
            },
        }
    }
    if stages.last().is_some_and(|s| s.argv.is_empty()) {
        return Err(if stages.len() == 1 {
            "empty pipeline".into()
        } else {
            "syntax error: pipeline ends with '|'".into()
        });
    }
    let n = stages.len();
    for (i, st) in stages.iter().enumerate() {
        for r in &st.redirs {
            if r.fd == 0 && i != 0 {
                return Err("'<' is only allowed on the first stage".into());
            }
            if r.fd == 1 && i + 1 != n {
                return Err("'>' is only allowed on the last stage".into());
            }
        }
        // `2>&1 > f` sends stderr where stdout was before the `>` (a shell's order); only
        // the usual `> f 2>&1` is taken, so a stage's errors always go with its output.
        if let Some(d) = st.redirs.iter().rposition(|r| r.kind == RedirKind::DupOut)
            && st.redirs[d..].iter().any(|r| r.fd == 1)
        {
            return Err("write '> FILE 2>&1': 2>&1 before > is not supported".into());
        }
    }
    Ok(stages)
}

/// The default word that separates stages on a command line (owner, 2026-11-23): `gvnix cat f
/// __p__ sort __p__ head` is the pipeline `cat f | sort | head`, run in one process with a
/// thread per stage, from any shell, because no shell gives the word a meaning. The words
/// arrive as the shell left them and are never re-parsed, so nothing is quoted twice.
/// There is no escape: a command that needs `__p__` as an argument sets `GVNIX_PIPE` to
/// another word ([`pipe_word`]).
pub const PIPE_WORD: &str = "__p__";

/// The separator in effect: `GVNIX_PIPE` when it is set and not empty, else [`PIPE_WORD`].
pub fn pipe_word(env: &std::collections::BTreeMap<OsString, OsString>) -> OsString {
    match env.get(&OsString::from("GVNIX_PIPE")) {
        Some(w) if !w.is_empty() => w.clone(),
        _ => OsString::from(PIPE_WORD),
    }
}

/// A command line split at every word equal to `sep` into stages. The stages carry no
/// redirections: the shell has already applied its own to the one process. An empty stage
/// (the word first, last, or twice in a row) is an error.
pub fn split_argv(args: Vec<OsString>, sep: &OsStr) -> Result<Vec<StageSpec>, String> {
    let shown = sep.to_string_lossy(); // lint: allow(lossy) the separator, in a message only
    let mut stages = vec![StageSpec::default()];
    for a in args {
        if a == sep {
            if stages.last().is_some_and(|s| s.argv.is_empty()) {
                return Err(format!("syntax error near '{shown}'"));
            }
            stages.push(StageSpec::default());
        } else if let Some(cur) = stages.last_mut() {
            cur.argv.push(a);
        }
    }
    if stages.last().is_some_and(|s| s.argv.is_empty()) {
        return Err(if stages.len() == 1 {
            "empty pipeline".into()
        } else {
            format!("syntax error: pipeline ends with '{shown}'")
        });
    }
    Ok(stages)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn os(v: &[&str]) -> Vec<OsString> {
        v.iter().map(OsString::from).collect()
    }

    #[test]
    fn a_command_line_splits_at_the_pipe_word() {
        let sep = OsStr::new(PIPE_WORD);
        let st = split_argv(
            os(&["cat", "a b", "__p__", "sort", "-r", "__p__", "head"]),
            sep,
        )
        .expect("three stages");
        let argv: Vec<Vec<OsString>> = st.iter().map(|s| s.argv.clone()).collect();
        assert_eq!(
            argv,
            vec![os(&["cat", "a b"]), os(&["sort", "-r"]), os(&["head"])]
        );
        assert!(
            st.iter().all(|s| s.redirs.is_empty()),
            "the shell did the redirections"
        );
        // A word is the separator only when it is the whole word.
        let st = split_argv(os(&["grep", "x__p__", "__p___"]), sep).expect("one stage");
        assert_eq!(st.len(), 1);
        // `|` and `<` are ordinary words here: nothing is re-parsed.
        let st = split_argv(os(&["printf", "|<%s>", "__p__", "cat"]), sep).expect("two");
        assert_eq!(st[0].argv, os(&["printf", "|<%s>"]));
    }

    #[test]
    fn an_empty_stage_is_an_error() {
        let sep = OsStr::new(PIPE_WORD);
        for (v, want) in [
            (vec!["__p__", "cat"], "syntax error near '__p__'"),
            (
                vec!["cat", "__p__", "__p__", "cat"],
                "syntax error near '__p__'",
            ),
            (
                vec!["cat", "__p__"],
                "syntax error: pipeline ends with '__p__'",
            ),
            (vec![], "empty pipeline"),
        ] {
            assert_eq!(split_argv(os(&v), sep).unwrap_err(), want, "{v:?}");
        }
    }

    #[test]
    fn gvnix_pipe_changes_the_word() {
        let mut env = std::collections::BTreeMap::new();
        assert_eq!(pipe_word(&env), OsString::from("__p__"));
        env.insert(OsString::from("GVNIX_PIPE"), OsString::new());
        assert_eq!(
            pipe_word(&env),
            OsString::from("__p__"),
            "empty is the default"
        );
        env.insert(OsString::from("GVNIX_PIPE"), OsString::from("::"));
        let sep = pipe_word(&env);
        assert_eq!(sep, OsString::from("::"));
        let st = split_argv(os(&["grep", "__p__", "f", "::", "wc"]), &sep).expect("two");
        assert_eq!(
            st[0].argv,
            os(&["grep", "__p__", "f"]),
            "the default word is literal now"
        );
    }

    fn argvs(s: &str) -> Vec<Vec<String>> {
        parse(s)
            .unwrap()
            .into_iter()
            .map(|st| {
                st.argv
                    .into_iter()
                    .map(|a| a.into_string().unwrap())
                    .collect()
            })
            .collect()
    }

    #[test]
    fn stages_and_quotes() {
        assert_eq!(
            argvs("cat f | cat -n|cat"),
            vec![vec!["cat", "f"], vec!["cat", "-n"], vec!["cat"]]
        );
        assert_eq!(
            argvs(r#"x 'a b' "c \"d\" \$e \n" f\ g ''"#),
            vec![vec!["x", "a b", "c \"d\" $e \\n", "f g", ""]]
        );
        assert_eq!(argvs("x a'b'c\"d\""), vec![vec!["x", "abcd"]]);
        assert_eq!(argvs("x '|' \">\""), vec![vec!["x", "|", ">"]]);
    }

    #[test]
    fn redirections() {
        let st = parse("cat < in.txt 2>err | cat >> out.txt 2>> e2").unwrap();
        assert_eq!(
            st[0].redirs[0],
            Redir {
                fd: 0,
                kind: RedirKind::In,
                path: "in.txt".into()
            }
        );
        assert_eq!(st[0].redirs[1].fd, 2);
        assert_eq!(
            st[1].redirs[0],
            Redir {
                fd: 1,
                kind: RedirKind::Append,
                path: "out.txt".into()
            }
        );
        assert_eq!(st[1].redirs[1].kind, RedirKind::Append);
        assert_eq!(parse("cat >o").unwrap()[0].redirs[0].kind, RedirKind::Out);
        // `2` glued to a word is part of the word.
        assert_eq!(argvs("echo a2 > f")[0], vec!["echo", "a2"]);
    }

    #[test]
    fn errors() {
        for bad in [
            "",
            "|",
            "cat |",
            "| cat",
            "cat || x",
            "cat ; x",
            "cat &",
            "cat 'x",
            "cat \"x",
            "cat >",
            "cat | cat < f",
            "cat > f | cat",
            "cat $HOME",
            "cat 2>&2", // only 2>&1 is a duplication gvnix takes (api-0.87)
            "cat <<EOF",
        ] {
            assert!(parse(bad).is_err(), "{bad:?} should fail");
        }
        assert!(parse("cat '$HOME'").is_ok());
    }

    /// api-0.87 (paste's CONTRACT_REQUEST §1): `2>&1`, and only that duplication.
    #[test]
    fn stderr_to_stdout() {
        let st = parse("cat f 2>&1 | wc -l").unwrap();
        assert_eq!(st[0].redirs[0].kind, RedirKind::DupOut);
        assert_eq!((st[0].redirs[0].fd, st[0].argv.len()), (2, 2));
        assert!(parse("cat f > o 2>&1").is_ok());
        assert!(
            parse("cat f 2>&1 > o")
                .unwrap_err()
                .contains("2>&1 before >")
        );
        for bad in ["cat f 2>&2", "cat f >&1", "cat f 2>&1x", "cat f 2>>&1"] {
            assert!(parse(bad).unwrap_err().contains("only 2>&1"), "{bad}");
        }
    }
}
