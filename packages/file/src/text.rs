//! Names and lines as `file` writes them, and what it says about a text.

use crate::encoding::Found;
use std::fmt::Write as _;
use unicode_width::UnicodeWidthStr as _;

/// A name for a terminal: UTF-8 stays, control characters and bytes that are no UTF-8 become
/// `\ooo`.
pub fn printable(b: &[u8]) -> String {
    let mut out = String::with_capacity(b.len());
    for part in b.utf8_chunks() {
        for c in part.valid().chars() {
            if hidden(c) {
                let mut b = [0; 4];
                escape(c.encode_utf8(&mut b).as_bytes(), &mut out);
            } else {
                out.push(c);
            }
        }
        escape(part.invalid(), &mut out);
    }
    out
}

/// Control characters, and those that change the order or the look of what follows.
fn hidden(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
}

fn escape(b: &[u8], out: &mut String) {
    for c in b {
        let _ = write!(out, "\\{c:03o}");
    }
}

/// Columns on a terminal.
pub fn width(s: &str) -> usize {
    s.width()
}

/// Longer lines are worth a word.
const LONG: usize = 300;

/// What `file` says of a text whose rule said `found`: the encoding, long lines, line ends.
/// `cut`: the text goes on after the part that was looked at.
pub fn describe(found: &str, t: &Found, cut: bool) -> String {
    let (mut lf, mut cr, mut crlf, mut nel) = (0usize, 0usize, 0usize, 0usize);
    let (mut long, mut end) = (0usize, None::<usize>);
    let (mut esc, mut back, mut after_cr) = (false, false, false);
    for (i, &c) in t.chars.iter().enumerate() {
        if c == 0x0a {
            if after_cr {
                crlf += 1;
            } else {
                lf += 1;
            }
            end = Some(i);
        } else if after_cr {
            cr += 1;
        }
        after_cr = c == 0x0d;
        if after_cr {
            end = Some(i);
        }
        if c == 0x85 {
            nel += 1;
            end = Some(i);
        }
        let line = i + 1 - end.map_or(0, |e| e + 1);
        if line > LONG {
            long = long.max(line);
        }
        esc |= c == 0x1b;
        back |= c == 0x08;
    }
    if after_cr && !cut {
        cr += 1;
    }

    let mut out = String::new();
    let mut runs = false;
    if let Some(s) = found.strip_suffix(" text executable") {
        runs = true;
        out = format!("{s}, ");
    } else if !found.is_empty() {
        out = format!("{}, ", found.strip_suffix(" text").unwrap_or(found));
    }
    out.push_str(t.encoding.words());
    out.push_str(" text");
    if runs {
        out.push_str(" executable");
    }
    if long > 0 {
        let _ = write!(out, ", with very long lines ({long})");
    }
    let ends = [(crlf, "CRLF"), (cr, "CR"), (lf, "LF"), (nel, "NEL")];
    if crlf + cr + nel > 0 || lf == 0 {
        let used: Vec<&str> = ends.iter().filter(|e| e.0 > 0).map(|e| e.1).collect();
        let used = if used.is_empty() {
            "no".to_string()
        } else {
            used.join(", ")
        };
        let _ = write!(out, ", with {used} line terminators");
    }
    if esc {
        out.push_str(", with escape sequences");
    }
    if back {
        out.push_str(", with overstriking");
    }
    out
}
