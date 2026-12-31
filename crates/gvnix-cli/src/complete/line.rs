//! A command line up to the cursor, as a shell reads it: enough of its rules to know the words
//! of the last command.

#[derive(Debug, Default, PartialEq)]
pub struct Line {
    /// The last command's words without their quotes; the cursor is at the end of the last one.
    pub words: Vec<String>,
    /// The last word is the file of a `<` or `>`.
    pub redirect: bool,
    /// Where the last word begins, in bytes.
    pub start: usize,
    /// The quote that is still open in it, and how much of the word came before it.
    pub quote: Option<(char, usize)>,
    /// The word's length after each character that was not quoted, with that character.
    unquoted: Vec<(char, usize)>,
}

impl Line {
    /// How much of the last word stands before what bash would replace.
    pub fn typed_before_break(&self, breaks: &str) -> usize {
        if let Some((_, at)) = self.quote {
            return at;
        }
        let last = self
            .unquoted
            .iter()
            .rev()
            .find(|(c, _)| breaks.contains(*c));
        last.map_or(0, |(_, end)| *end)
    }
}

pub fn read(text: &str) -> Line {
    let mut l = Line::default();
    let mut word: Option<String> = None;
    let mut next_is_file = false;
    let mut it = text.char_indices().peekable();
    let begin = |l: &mut Line, word: &mut Option<String>, i: usize| {
        if word.is_none() {
            *word = Some(String::new());
            l.start = i;
            l.unquoted.clear();
        }
    };
    while let Some((i, c)) = it.next() {
        match c {
            ' ' | '\t' | '\n' | '|' | ';' | '&' | '(' | ')' | '<' | '>' => {
                let digits = |w: &String| !w.is_empty() && w.bytes().all(|b| b.is_ascii_digit());
                if let Some(w) = word.take() {
                    // `2>`: the number belongs to the redirection
                    let number = matches!(c, '<' | '>') && digits(&w);
                    if !(next_is_file || number) {
                        l.words.push(w);
                    }
                    next_is_file = false;
                }
                match c {
                    '<' | '>' => next_is_file = true,
                    // `>&2`, `>|file`
                    '&' | '|' if next_is_file && text[..i].ends_with('>') => {}
                    ' ' | '\t' => {}
                    _ => {
                        l.words.clear();
                        next_is_file = false;
                    }
                }
            }
            '\\' => {
                begin(&mut l, &mut word, i);
                if let (Some((_, c)), Some(w)) = (it.next(), &mut word) {
                    w.push(c);
                }
            }
            '\'' | '"' => {
                begin(&mut l, &mut word, i);
                let w = word.get_or_insert_default();
                l.quote = Some((c, w.len()));
                while let Some((_, d)) = it.next() {
                    if d == c {
                        l.quote = None;
                        break;
                    }
                    if d == '\\' && c == '"' && it.peek().is_some_and(|n| "\"\\$`".contains(n.1)) {
                        w.extend(it.next().map(|n| n.1));
                    } else {
                        w.push(d);
                    }
                }
            }
            _ => {
                begin(&mut l, &mut word, i);
                let w = word.get_or_insert_default();
                w.push(c);
                l.unquoted.push((c, w.len()));
            }
        }
    }
    if word.is_none() {
        l.start = text.len();
        l.unquoted.clear();
    }
    l.redirect = next_is_file;
    // `LANG=C ls …`
    let is_set = |w: &String| {
        let name = w.split_once('=').map(|(n, _)| n);
        name.is_some_and(|n| {
            !n.is_empty() && n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        })
    };
    let n = l.words.iter().take_while(|w| is_set(w)).count();
    l.words.drain(..n);
    l.words.push(word.unwrap_or_default());
    l
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_command_and_its_words() {
        for (text, words) in [
            ("ls -l", &["ls", "-l"][..]),
            ("ls ", &["ls", ""]),
            ("", &[""]),
            ("cat x | ls -", &["ls", "-"]),
            ("a; b && LANG=C X=1 ls f", &["ls", "f"]),
            (
                "ls 'a b' \"c \\\" d\" e\\ f g",
                &["ls", "a b", "c \" d", "e f", "g"],
            ),
            ("ls --sql \"WHERE si", &["ls", "--sql", "WHERE si"]),
            ("ls 2>/dev/null -", &["ls", "-"]),
            ("ls 2>&1 -", &["ls", "-"]),
            ("ls > out -", &["ls", "-"]),
            ("ls 5 ", &["ls", "5", ""]),
            ("x=$(ls -", &["ls", "-"]),
            ("ls päth ü", &["ls", "päth", "ü"]),
        ] {
            assert_eq!(read(text).words, words, "{text:?}");
        }
        assert!(read("ls > ou").redirect && read("ls <").redirect && !read("ls > a ").redirect);
    }

    #[test]
    fn what_bash_replaces() {
        let b = " \t\n\"'><=;|&(:";
        for (text, start, cut) in [
            ("ls --sort=si", 3, 7),
            ("ls --so", 3, 0),
            ("ls --sql=\"WHERE x=1 AND si", 3, 6),
            ("ls --sql \"WHERE a=", 9, 0),
            ("ls --port out=s3:", 10, 7),
            ("ls 'a=b'=c", 3, 4),
            ("ls é=", 3, 3),
            ("ls ", 3, 0),
        ] {
            let l = read(text);
            assert_eq!((l.start, l.typed_before_break(b)), (start, cut), "{text:?}");
        }
    }
}
