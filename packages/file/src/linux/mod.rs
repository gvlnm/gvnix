//! `gvnix file`: what files hold, by their content. gvnix has checked the options and prints
//! the rows; this program only looks at files.

mod elf;
mod encoding;
mod inode;
mod look;
#[cfg(test)]
mod tests;
mod text;
mod zip;

use gvnix_program::{Input, Request, Rows, is_stdin, next_name};
use inode::What;
use look::{Kind, Rules};
use std::ffi::OsStr;
use std::io::{self, BufReader, Read as _, Write};
use std::process::ExitCode;

/// A path of the system is shorter.
const NAME_MAX: usize = 64 * 1024;

/// How much of standard input is looked at; `file` itself takes less.
const STDIN_MAX: u64 = 1024 * 1024;

pub fn main() -> ExitCode {
    gvnix_program::run("file", |q, input, rows| {
        look::on_a_large_stack(|| run(q, input, rows))
    })
}

/// What is asked for.
struct Ask {
    follow: bool,
    brief: bool,
    form: Form,
    /// Something that only the content tells.
    content: bool,
    size: bool,
    line: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Form {
    Description,
    Mime,
    MimeType,
    Encoding,
}

fn run(q: &Request, input: &mut Input, rows: &mut Rows<io::Stdout>) -> io::Result<u8> {
    let (t, e) = (q.flag("mime-type"), q.flag("mime-encoding"));
    let ask = Ask {
        follow: q.flag("dereference"),
        brief: q.flag("brief"),
        form: match (q.flag("mime") || (t && e), t, e) {
            (true, ..) => Form::Mime,
            (_, true, _) => Form::MimeType,
            (_, _, true) => Form::Encoding,
            _ => Form::Description,
        },
        content: [
            "mime",
            "encoding",
            "description",
            "extensions",
            "line",
            "error",
        ]
        .iter()
        .any(|f| q.wants(f)),
        size: q.wants("size"),
        line: q.wants("line"),
    };
    let list = q.text("files0-from");
    if list.is_some() != q.operands().is_empty() {
        return Err(io::Error::other(match list {
            Some(_) => "file operands cannot be combined with --files0-from",
            None => "missing file operand",
        }));
    }
    let rules = match q.need("file-rules") {
        Some(d) if ask.content => Some(Rules::load(&d.join("data/magic.db"))?),
        _ => None,
    };
    let mut file = File {
        ask,
        rules,
        width: 0,
        input,
        input_used: false,
    };
    if let Some(from) = list {
        file.list(&from, rows)?;
        return Ok(0);
    }
    if file.ask.line {
        let all = q.operands().iter();
        file.width = all.map(|n| text::width(&shown(n))).max().unwrap_or(0);
    }
    for n in q.operands() {
        file.one(n, rows)?;
    }
    Ok(0)
}

fn shown(name: &OsStr) -> String {
    if is_stdin(name) {
        return "/dev/stdin".into();
    }
    text::printable(name.as_encoded_bytes())
}

struct File<'a> {
    ask: Ask,
    rules: Option<Rules>,
    width: usize,
    input: &'a mut Input,
    input_used: bool,
}

impl File<'_> {
    /// The names in the file `from`, as they come: nothing waits for the last one.
    fn list<W: Write>(&mut self, from: &OsStr, rows: &mut Rows<W>) -> io::Result<()> {
        let mut other;
        if is_stdin(from) {
            loop {
                // somebody may look at the rows while the next name is made
                if self.input.buffer().is_empty() {
                    rows.flush()?;
                }
                match next_name(self.input, NAME_MAX)? {
                    Some(n) => self.named(&n, rows)?,
                    None => return Ok(()),
                }
            }
        }
        let told = |e: io::Error| {
            let e = inode::error_text(&e);
            io::Error::other(format!("{}: {e}", text::printable(from.as_encoded_bytes())))
        };
        other = BufReader::new(std::fs::File::open(from).map_err(told)?);
        while let Some(n) = next_name(&mut other, NAME_MAX).map_err(told)? {
            self.named(&n, rows)?;
        }
        Ok(())
    }

    /// A name from a list: `-` is a file of that name there.
    fn named<W: Write>(&mut self, n: &OsStr, rows: &mut Rows<W>) -> io::Result<()> {
        if is_stdin(n) {
            return self.row(
                n,
                "-",
                inode::look(OsStr::new("./-"), self.ask.follow),
                rows,
            );
        }
        self.one(n, rows)
    }

    fn one<W: Write>(&mut self, n: &OsStr, rows: &mut Rows<W>) -> io::Result<()> {
        if !is_stdin(n) {
            return self.row(n, &shown(n), inode::look(n, self.ask.follow), rows);
        }
        let mut b = Vec::new();
        // a second `-` has nothing any more
        if !std::mem::replace(&mut self.input_used, true) {
            self.input.by_ref().take(STDIN_MAX).read_to_end(&mut b)?;
        }
        self.row(n, &shown(n), What::Bytes(b), rows)
    }

    fn row<W: Write>(
        &mut self,
        n: &OsStr,
        shown: &str,
        what: What,
        rows: &mut Rows<W>,
    ) -> io::Result<()> {
        let size = what.size();
        let kind = match &self.rules {
            Some(r) => r.kind(what),
            None => Kind::default(),
        };
        let mut row = rows.row().text("file", n.as_encoded_bytes());
        if self.rules.is_some() {
            if let Some(e) = &kind.error {
                row = row.text("error", e);
            }
            if !kind.mime.is_empty() {
                row = row
                    .text("mime", &kind.mime)
                    .text("encoding", kind.encoding)
                    .text("description", &kind.description)
                    .list("extensions", &kind.extensions);
            }
        }
        if let (true, Some(n)) = (self.ask.size, size) {
            row = row.int("size", i64::try_from(n).unwrap_or(i64::MAX));
        }
        if self.ask.line {
            row = row.text("line", self.text(shown, &kind));
        }
        row.end()
    }

    /// The line that `file` prints.
    fn text(&self, name: &str, k: &Kind) -> String {
        let of = |s: &str| s.to_string();
        let what = match (&k.mime, self.ask.form) {
            // nothing is known but what went wrong
            (m, _) if m.is_empty() => of(&k.description),
            (_, Form::Description) => of(&k.description),
            (m, Form::Mime) => format!("{m}; charset={}", k.encoding),
            (m, Form::MimeType) => of(m),
            (_, Form::Encoding) => of(k.encoding),
        };
        if self.ask.brief {
            return what;
        }
        // a name longer than any path that can be opened does not move the others
        let pad = self.width.min(4096).saturating_sub(text::width(name));
        format!("{name}:{} {what}", " ".repeat(pad))
    }
}
