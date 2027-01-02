//! For the program of a command package (contract A, 02 §13.3): gvnix writes one request to
//! its stdin, it writes a row for each answer to stdout. Only the standard library, so the
//! program stays small.
//!
//! ```no_run
//! fn main() -> std::process::ExitCode {
//!     gvnix_program::run("hosts", |req, _input, rows| {
//!         for name in req.operands() {
//!             rows.row().text("file", name.as_encoded_bytes()).end()?;
//!         }
//!         Ok(0)
//!     })
//! }
//! ```

mod pack;

pub use pack::Val;
use std::ffi::{OsStr, OsString};
use std::io::{self, BufRead, BufReader, IsTerminal as _, Read, Stdin, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

/// The form of the request that is understood here.
const REQUEST: i64 = 1;

/// What gvnix asks for. The options are checked already.
#[derive(Clone, Debug, Default)]
pub struct Request {
    options: Vec<(String, Val)>,
    operands: Vec<OsString>,
    fields: Vec<String>,
    filters: Vec<String>,
    folder: PathBuf,
    needs: Vec<(String, PathBuf)>,
}

fn bad(m: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("the request: {m}"))
}

fn os(v: Val) -> io::Result<OsString> {
    match v {
        #[cfg(unix)]
        Val::Text(b) => Ok(std::os::unix::ffi::OsStringExt::from_vec(b)),
        #[cfg(not(unix))]
        Val::Text(b) => String::from_utf8(b)
            .map(OsString::from)
            .map_err(|_| bad("a name that is not UTF-8")),
        _ => Err(bad("not a text")),
    }
}

fn text(v: Val) -> io::Result<String> {
    match v {
        Val::Text(b) => String::from_utf8(b).map_err(|_| bad("not UTF-8")),
        _ => Err(bad("not a text")),
    }
}

fn list(v: Val) -> io::Result<Vec<Val>> {
    match v {
        Val::List(l) => Ok(l),
        _ => Err(bad("not a list")),
    }
}

fn map(v: Val) -> io::Result<Vec<(String, Val)>> {
    match v {
        Val::Map(m) => m.into_iter().map(|(k, v)| Ok((text(k)?, v))).collect(),
        _ => Err(bad("not a map")),
    }
}

impl Request {
    /// Reads the request; what follows it in `r` is the command's input.
    pub fn read(r: &mut impl Read) -> io::Result<Request> {
        let mut q = Request::default();
        let mut form = None;
        for (k, v) in map(pack::read(r)?)? {
            match k.as_str() {
                "request" => form = Some(v),
                "options" => q.options = map(v)?,
                "operands" => {
                    q.operands = list(v)?.into_iter().map(os).collect::<Result<_, _>>()?
                }
                "fields" => q.fields = list(v)?.into_iter().map(text).collect::<Result<_, _>>()?,
                "filters" => {
                    q.filters = list(v)?.into_iter().map(text).collect::<Result<_, _>>()?
                }
                "folder" => q.folder = os(v)?.into(),
                "needs" => {
                    q.needs = map(v)?
                        .into_iter()
                        .map(|(k, v)| Ok((k, os(v)?.into())))
                        .collect::<io::Result<_>>()?;
                }
                // what a later gvnix adds
                _ => {}
            }
        }
        if form != Some(Val::Int(REQUEST)) {
            return Err(bad("of a form that this program does not know"));
        }
        Ok(q)
    }

    fn option(&self, name: &str) -> Option<&Val> {
        self.options.iter().find(|(n, _)| n == name).map(|(_, v)| v)
    }

    /// An option without a value was given.
    pub fn flag(&self, name: &str) -> bool {
        self.option(name) == Some(&Val::Bool(true))
    }

    /// The value of an option, as it was typed.
    pub fn text(&self, name: &str) -> Option<OsString> {
        self.option(name).cloned().and_then(|v| os(v).ok())
    }

    /// The value of an option with `number: true`.
    pub fn number(&self, name: &str) -> Option<i64> {
        match self.option(name) {
            Some(Val::Int(n)) => Some(*n),
            _ => None,
        }
    }

    /// The values of an option with `repeat: true`.
    pub fn all(&self, name: &str) -> &[Val] {
        match self.option(name) {
            Some(Val::List(l)) => l,
            _ => &[],
        }
    }

    pub fn operands(&self) -> &[OsString] {
        &self.operands
    }

    /// Whether this field will be read: others may be left out.
    pub fn wants(&self, field: &str) -> bool {
        self.fields.iter().any(|f| f == field)
    }

    /// `WHERE` terms, to save work only: gvnix applies them too.
    pub fn filters(&self) -> &[String] {
        &self.filters
    }

    /// The package's own folder.
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// The folder of a package that this one needs.
    pub fn need(&self, package: &str) -> Option<&Path> {
        self.needs
            .iter()
            .find(|(n, _)| n == package)
            .map(|(_, d)| d.as_path())
    }
}

/// Writes rows. They are kept until there are enough of them; [`Rows::flush`] before the
/// program waits for something.
#[derive(Debug)]
pub struct Rows<W: Write> {
    out: W,
    buf: Vec<u8>,
}

/// A row that is being made: a field that is not named is absent.
#[derive(Debug)]
pub struct Row<'a, W: Write> {
    rows: &'a mut Rows<W>,
    fields: Vec<u8>,
    n: usize,
}

const KEEP: usize = 32 * 1024;

impl<W: Write> Rows<W> {
    pub fn new(out: W) -> Rows<W> {
        Rows {
            out,
            buf: Vec::with_capacity(KEEP + 4096),
        }
    }

    pub fn row(&mut self) -> Row<'_, W> {
        Row {
            rows: self,
            fields: Vec::new(),
            n: 0,
        }
    }

    pub fn flush(&mut self) -> io::Result<()> {
        self.out.write_all(&self.buf)?;
        self.buf.clear();
        self.out.flush()
    }
}

impl<W: Write> Row<'_, W> {
    fn key(&mut self, name: &str) {
        self.n += 1;
        pack::text(name.as_bytes(), &mut self.fields);
    }

    /// A text, a path, or bytes.
    pub fn text(mut self, name: &str, v: impl AsRef<[u8]>) -> Self {
        self.key(name);
        pack::text(v.as_ref(), &mut self.fields);
        self
    }

    pub fn int(mut self, name: &str, v: i64) -> Self {
        self.key(name);
        pack::int(v, &mut self.fields);
        self
    }

    pub fn bool(mut self, name: &str, v: bool) -> Self {
        self.key(name);
        self.fields.push(if v { 0xc3 } else { 0xc2 });
        self
    }

    pub fn list<T: AsRef<[u8]>>(mut self, name: &str, v: &[T]) -> Self {
        self.key(name);
        pack::list_len(v.len(), &mut self.fields);
        for x in v {
            pack::text(x.as_ref(), &mut self.fields);
        }
        self
    }

    pub fn end(self) -> io::Result<()> {
        pack::map_len(self.n, &mut self.rows.buf);
        self.rows.buf.extend_from_slice(&self.fields);
        if self.rows.buf.len() >= KEEP {
            self.rows.flush()?;
        }
        Ok(())
    }
}

/// The input that follows the request (`input:` in `package.yml`).
pub type Input = BufReader<Stdin>;

/// `main` of a package's program: reads the request, calls `f` and gives its exit status. An
/// error is told on stderr, with status 1; that nobody reads the rows any more is none.
pub fn run(
    name: &str,
    f: impl FnOnce(&Request, &mut Input, &mut Rows<io::Stdout>) -> io::Result<u8>,
) -> ExitCode {
    if io::stdin().is_terminal() {
        eprintln!("{name}: this is the program of a package: run `gvnix {name}`");
        return ExitCode::from(2);
    }
    let mut input = BufReader::new(io::stdin());
    let mut rows = Rows::new(io::stdout());
    let r = Request::read(&mut input)
        .and_then(|q| f(&q, &mut input, &mut rows))
        .and_then(|s| rows.flush().map(|()| s));
    match r {
        Ok(s) => ExitCode::from(s),
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{name}: {e}");
            ExitCode::FAILURE
        }
    }
}

/// The next name of a list whose names end with a NUL (`--files0-from`). The last one may lack
/// it. `Err` for one that is longer than `most`.
pub fn next_name(r: &mut impl BufRead, most: usize) -> io::Result<Option<OsString>> {
    let mut b = Vec::new();
    r.take(most as u64 + 1).read_until(0, &mut b)?;
    if b.last() == Some(&0) {
        b.pop();
    } else if b.len() > most {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("a name longer than {most} bytes"),
        ));
    } else if b.is_empty() {
        return Ok(None);
    }
    os(Val::Text(b)).map(Some)
}

/// `name` as an operand is standard input.
pub fn is_stdin(name: &OsStr) -> bool {
    name == "-"
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(v: &Val) -> Vec<u8> {
        let mut b = Vec::new();
        pack::write(v, &mut b);
        b
    }

    fn t(s: &str) -> Val {
        Val::Text(s.into())
    }

    #[test]
    fn a_request() {
        let q = Val::Map(vec![
            (t("request"), Val::Int(1)),
            (t("later"), Val::Float(1.5)),
            (
                t("options"),
                Val::Map(vec![
                    (t("loud"), Val::Bool(true)),
                    (t("n"), Val::Int(-70_000)),
                    (t("tone"), Val::List(vec![t("a"), t("b")])),
                    (t("to"), t("x")),
                ]),
            ),
            (
                t("operands"),
                Val::List(vec![t("f"), Val::Text(vec![0xff])]),
            ),
            (t("fields"), Val::List(vec![t("size")])),
            (t("filters"), Val::List(vec![t("size > 1")])),
            (t("folder"), t("/p")),
            (t("needs"), Val::Map(vec![(t("words"), t("/w"))])),
        ]);
        let mut b = bytes(&q);
        b.extend_from_slice(b"the input");
        let mut r = b.as_slice();
        let q = Request::read(&mut r).unwrap();
        assert_eq!(r, b"the input");
        assert!(q.flag("loud") && !q.flag("to") && q.wants("size") && !q.wants("x"));
        assert_eq!(q.number("n"), Some(-70_000));
        assert_eq!(q.text("to").unwrap(), "x");
        assert_eq!(q.all("tone").len(), 2);
        assert_eq!(q.operands()[1].as_encoded_bytes(), [0xff]);
        assert_eq!(q.filters(), ["size > 1"]);
        assert_eq!(q.folder(), Path::new("/p"));
        assert_eq!(q.need("words"), Some(Path::new("/w")));
        for n in 0..b.len() - 9 {
            assert!(Request::read(&mut &b[..n]).is_err(), "{n}");
        }
        let other = bytes(&Val::Map(vec![(t("request"), Val::Int(2))]));
        assert!(Request::read(&mut other.as_slice()).is_err());
    }

    #[test]
    fn rows() {
        let mut r = Rows::new(Vec::new());
        r.row()
            .text("a", "x".repeat(300))
            .int("n", 1 << 40)
            .bool("b", false)
            .list("l", &["p", "q"])
            .end()
            .unwrap();
        r.row().end().unwrap();
        r.flush().unwrap();
        let mut b = r.out.as_slice();
        let Val::Map(m) = pack::read(&mut b).unwrap() else {
            panic!()
        };
        assert_eq!(m[0].1, Val::Text(vec![b'x'; 300]));
        assert_eq!(m[1].1, Val::Int(1 << 40));
        assert_eq!(m[3].1, Val::List(vec![t("p"), t("q")]));
        assert_eq!(pack::read(&mut b).unwrap(), Val::Map(vec![]));
        assert!(b.is_empty());
    }

    #[test]
    fn names() {
        let mut r = &b"a\0\0b c"[..];
        let mut next = || next_name(&mut r, 4).unwrap();
        assert_eq!(next().unwrap(), "a");
        assert_eq!(next().unwrap(), "");
        assert_eq!(next().unwrap(), "b c");
        assert_eq!(next(), None);
        assert!(next_name(&mut &b"12345\0"[..], 4).is_err());
    }
}
