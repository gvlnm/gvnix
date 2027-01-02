//! What a file holds: libmagic's rules, read and run by `pure-magic` within limits.
//!
//! `pure-magic` runs the rules over what a [`DataRead`] gives it. Rules can call rules and start
//! all over inside a file, so a file can be made for which they take very long, and an error
//! would not end them. So the reader here counts what it gives, and ends the run with a panic
//! of its own that is caught; a panic of the rules is caught at the same place.

use super::encoding::{self, Encoding};
use super::inode::{self, What};
use super::{elf, text, zip};
use pure_magic::MagicDb;
use pure_magic::readers::{DataRead, DataReader};
use serde::de::IgnoredAny;
use std::cell::Cell;
use std::collections::HashMap;
use std::io::{self, SeekFrom};
use std::ops::Range;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::path::Path;
use std::time::{Duration, Instant};

/// The most that one rule looks at.
const WINDOW: u64 = 1024 * 1024;
/// A JSON text is checked to its end up to this size, as `file` does.
const JSON_MAX: u64 = 7 * 1024 * 1024;
/// All that the rules may look at in one file, each look counted as at least [`LOOK_MIN`].
const WORK: u64 = 2 * 1024 * 1024 * 1024;
const LOOK_MIN: u64 = 4096;
/// And how long they may take.
const TIME: Duration = Duration::from_secs(10);
/// The rules call each other up to 50 deep.
const STACK: usize = 64 * 1024 * 1024;
/// Of a description; the longest real ones have a few hundred.
const WORDS_MAX: usize = 4096;

/// What a file holds.
#[derive(Debug, Default)]
pub struct Kind {
    /// Empty when nothing is known.
    pub mime: String,
    pub encoding: &'static str,
    pub description: String,
    pub extensions: Vec<String>,
    pub error: Option<String>,
}

impl Kind {
    fn binary(mime: &str, description: impl Into<String>) -> Kind {
        Kind {
            mime: mime.into(),
            encoding: "binary",
            description: description.into(),
            ..Kind::default()
        }
    }
}

pub struct Rules {
    db: MagicDb,
    /// Whether all rules from one source are for texts.
    texts: HashMap<String, bool>,
}

/// What the rules found.
struct Hit {
    mime: String,
    message: String,
    extensions: Vec<String>,
    /// What the rules say is a text, so its encoding belongs to it.
    text: bool,
    /// No rule matched.
    none: bool,
}

thread_local! {
    /// A panic is expected to be caught here, so it is not told.
    static QUIET: Cell<bool> = const { Cell::new(false) };
}

impl Rules {
    pub fn load(p: &Path) -> io::Result<Rules> {
        let told = |m: String| io::Error::other(format!("{}: {m}", p.display()));
        let f = std::fs::File::open(p).map_err(|e| told(inode::error_text(&e)))?;
        let db =
            MagicDb::deserialize(&mut io::BufReader::new(f)).map_err(|e| told(e.to_string()))?;
        let usual = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |i| {
            if !QUIET.get() {
                usual(i);
            }
        }));
        Ok(Rules::new(db))
    }

    pub fn new(db: MagicDb) -> Rules {
        let mut texts = HashMap::new();
        for r in db.rules() {
            if let Some(s) = r.source() {
                *texts.entry(s.to_string()).or_insert(true) &= r.is_text();
            }
        }
        Rules { db, texts }
    }

    /// What `w` holds. Never an error: what went wrong is in [`Kind::error`].
    pub fn kind(&self, w: What) -> Kind {
        match w {
            What::Other {
                mime, description, ..
            } => Kind::binary(mime, description),
            What::Bad { text, why, .. } => Kind {
                description: text,
                error: Some(why),
                ..Kind::default()
            },
            What::Bytes(b) => self.content(DataReader::from_vec(b)),
            What::File(f, m) => {
                let mut k = match DataReader::from_file(f) {
                    Ok(r) => self.content(r),
                    Err(e) => return unreadable(&e),
                };
                if !k.mime.is_empty() {
                    k.description.insert_str(0, &inode::bits(&m));
                }
                k
            }
        }
    }

    fn content(&self, mut r: DataReader<'_>) -> Kind {
        let size = r.data_size();
        if size < 2 {
            return match size {
                0 => Kind::binary("inode/x-empty", "empty"),
                _ => Kind::binary("application/octet-stream", "very short file (no magic)"),
            };
        }
        let head = match r.read_range(0..size.min(encoding::LOOK as u64)) {
            Ok(b) => b.to_vec(),
            Err(e) => return unreadable(&e),
        };
        let t = encoding::of(&head);
        let is_text = t.encoding != Encoding::Binary;
        if is_text && let Some(j) = json(&mut r, size) {
            return Kind {
                encoding: t.encoding.mime(),
                ..j
            };
        }
        let r = &mut r;
        let mut hit = match self.run(r, is_text) {
            // said better below
            Ok(h) if is_text && h.message.starts_with("Unicode text, UTF-32") => Hit {
                message: String::new(),
                text: true,
                none: true,
                ..h
            },
            Ok(h) => h,
            Err(e) => {
                let (mime, what) = if is_text {
                    ("text/plain", text::describe("", &t, size > LOOKED))
                } else {
                    ("application/octet-stream", "data".into())
                };
                return Kind {
                    encoding: t.encoding.mime(),
                    error: Some(e),
                    ..Kind::binary(mime, what)
                };
            }
        };
        // the rules for texts are written for UTF-8 without a mark
        let other = [
            Encoding::Utf8Bom,
            Encoding::Utf16Le,
            Encoding::Utf16Be,
            Encoding::Utf32Le,
            Encoding::Utf32Be,
        ];
        if hit.none && other.contains(&t.encoding) {
            let s: String = t.chars.iter().filter_map(|&c| char::from_u32(c)).collect();
            if let Ok(h) = self.run(&mut DataReader::from_vec(s.into_bytes()), true)
                && !h.none
            {
                hit = h;
            }
        }
        if !is_text && head.starts_with(b"\x7fELF") {
            elf::improve(r, &mut hit.message, &mut hit.mime);
        } else if head.starts_with(b"PK\x03\x04")
            && let Some(u) = zip::used_as(r, hit.message.starts_with("Microsoft "))
        {
            hit.mime = u.mime.into();
            hit.message = u.text.into();
            hit.extensions = vec![u.extension.into()];
        }
        let mut description = hit.message;
        let mut mime = hit.mime;
        if is_text && hit.text {
            description = text::describe(&description, &t, size > LOOKED);
        } else if hit.none {
            // a text with NULs after it
            let n = head.iter().rposition(|&c| c != 0).map_or(0, |i| i + 1);
            let t = encoding::of(head.get(..n).unwrap_or_default());
            if n > 0 && size <= LOOKED && t.encoding != Encoding::Binary {
                description = text::describe("", &t, false);
                mime = "text/plain".into();
            }
        }
        if is_text && (hit.none || hit.text && mime == "application/octet-stream") {
            mime = "text/plain".into();
        }
        Kind {
            mime,
            encoding: t.encoding.mime(),
            description,
            extensions: hit.extensions,
            error: None,
        }
    }

    fn run(&self, r: &mut DataReader<'_>, is_text: bool) -> Result<Hit, String> {
        let mut r = Bounded::new(r);
        let was = QUIET.replace(true);
        let found = catch_unwind(AssertUnwindSafe(|| {
            self.db.first_magic(&mut r, None).map(|m| {
                let mut message = m.message();
                message.truncate(WORDS_MAX); // ASCII
                let mut extensions: Vec<String> =
                    m.extensions().iter().map(|e| e.to_string()).collect();
                extensions.sort();
                let none = m.is_default();
                let mime = mended(m.mime_type(), &message);
                let of_texts = m.source().and_then(|s| self.texts.get(s).copied());
                let text = none
                    || !message.starts_with("CSV ")
                        && (of_texts == Some(true)
                            || mime.starts_with("text/")
                            || message.ends_with(" text")
                            || message.ends_with(" text executable"));
                Hit {
                    mime,
                    message: if none && is_text {
                        String::new()
                    } else {
                        message
                    },
                    extensions,
                    text,
                    none,
                }
            })
        }));
        QUIET.set(was);
        match found {
            Ok(Ok(h)) => Ok(h),
            Ok(Err(e)) => Err(format!("the rules failed: {e}")),
            Err(p) if p.is::<TooMuch>() => Err("the rules took too long".into()),
            Err(_) => Err("the rules failed".into()),
        }
    }
}

/// The MIME type, where the rules describe well and give none.
fn mended(mime: &str, message: &str) -> String {
    if mime == "application/octet-stream" && message.starts_with("OpenPGP Public Key") {
        return "application/pgp-keys".into();
    }
    mime.to_string()
}

/// On a thread whose stack holds the deepest rules.
pub fn on_a_large_stack<T: Send>(f: impl FnOnce() -> io::Result<T> + Send) -> io::Result<T> {
    std::thread::scope(|s| {
        std::thread::Builder::new()
            .stack_size(STACK)
            .spawn_scoped(s, f)?
            .join()
            .unwrap_or_else(|p| resume_unwind(p))
    })
}

const LOOKED: u64 = encoding::LOOK as u64;

fn unreadable(e: &io::Error) -> Kind {
    let why = inode::error_text(e);
    Kind {
        description: format!("cannot read ({why})"),
        error: Some(why),
        ..Kind::default()
    }
}

/// JSON, and JSON texts one after the other. Checked without keeping it: `pure-magic` would make
/// a tree of it.
fn json(r: &mut DataReader<'_>, size: u64) -> Option<Kind> {
    let b = r.read_range(0..size.min(JSON_MAX)).ok()?;
    if !matches!(b.trim_ascii_start().first(), Some(b'{' | b'[')) {
        return None;
    }
    let mut all = serde_json::Deserializer::from_slice(b).into_iter::<IgnoredAny>();
    all.next()?.ok()?;
    let rest = b.get(all.byte_offset()..)?;
    let gap = rest.strip_suffix(rest.trim_ascii_start())?;
    let second = all.next();
    let (mime, text, ext): (_, _, &[&str]) = match second {
        None => ("application/json", "JSON text data", &["json"]),
        Some(Ok(_)) if gap.contains(&b'\n') => (
            "application/x-ndjson",
            "New Line Delimited JSON text data",
            &["jsonl", "ndjson"],
        ),
        Some(_) => return None,
    };
    Some(Kind {
        extensions: ext.iter().map(|e| e.to_string()).collect(),
        ..Kind::binary(mime, text)
    })
}

/// The panic that ends a run.
struct TooMuch;

/// A reader that gives at most [`WINDOW`] bytes at once and [`WORK`] in all.
struct Bounded<'a, 'b> {
    r: &'a mut DataReader<'b>,
    left: u64,
    looks: u32,
    until: Instant,
}

impl<'a, 'b> Bounded<'a, 'b> {
    fn new(r: &'a mut DataReader<'b>) -> Self {
        Bounded {
            r,
            left: WORK,
            looks: 0,
            until: Instant::now() + TIME,
        }
    }

    fn count(&mut self, n: u64) -> u64 {
        let n = n.min(WINDOW);
        self.looks = self.looks.wrapping_add(1);
        let late = self.looks.is_multiple_of(256) && Instant::now() > self.until;
        match self.left.checked_sub(n.max(LOOK_MIN)) {
            Some(l) if !late => self.left = l,
            _ => resume_unwind(Box::new(TooMuch)),
        }
        n
    }
}

/// Without a character that is cut off at the end: a text would no longer be one.
fn whole(b: &[u8]) -> &[u8] {
    match std::str::from_utf8(b) {
        Err(e) if e.error_len().is_none() => b.get(..e.valid_up_to()).unwrap_or(b),
        _ => b,
    }
}

impl DataRead for Bounded<'_, '_> {
    fn stream_position(&self) -> u64 {
        self.r.stream_position()
    }

    fn read_range(&mut self, range: Range<u64>) -> io::Result<&[u8]> {
        let size = self.r.data_size();
        let end = range.end.min(size).max(range.start);
        let n = self.count(end - range.start);
        let cut = n < end - range.start;
        let b = self.r.read_range(range.start..range.start + n)?;
        Ok(if cut { whole(b) } else { b })
    }

    fn read_until_any_delim_or_limit(&mut self, delims: &[u8], limit: u64) -> io::Result<&[u8]> {
        let n = self.count(limit);
        self.r.read_until_any_delim_or_limit(delims, n)
    }

    fn read_until_or_limit(&mut self, byte: u8, limit: u64) -> io::Result<&[u8]> {
        let n = self.count(limit);
        self.r.read_until_or_limit(byte, n)
    }

    fn read_while_or_limit<F: Fn(u8) -> bool>(&mut self, f: F, limit: u64) -> io::Result<&[u8]> {
        let n = self.count(limit);
        self.r.read_while_or_limit(f, n)
    }

    fn read_until_utf16_or_limit(&mut self, c: &[u8; 2], limit: u64) -> io::Result<&[u8]> {
        let n = self.count(limit);
        self.r.read_until_utf16_or_limit(c, n)
    }

    fn data_size(&self) -> u64 {
        self.r.data_size()
    }

    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.r.seek(pos)
    }
}
