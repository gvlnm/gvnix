//! `unzip -l`, `-v` and `-Z`: a row for each member, and Info-ZIP's tables of them.

use super::format::{Entry, Index};
use super::text::{coded, method_name, saved, short_coded, shown, shown_lines, string};
use super::unpack_args::{Action, Opened, UnzipArgs};
use super::work::{Halt, Run};
use crate::tar::header::Stamp;
use gvnix_applet_api::gnu::{Timestamp, format_gnu_time_ts};
use gvnix_applet_api::prelude::*;
use std::sync::OnceLock;

define_schema! {
    pub ZIP = "gvnix.zip" @ 1 {
        archive   : Path [Free] "the archive as given (`-` for the stage input)",
        path      : Path [Free] "the member's name, with a slash at the end of a folder's",
        kind      : Str  [Free] "file, dir, symlink",
        size      : U64  [Free] "bytes of the file",
        packed    : U64  [Free] "bytes of its data in the archive",
        method    : Str  [Free] "stored, deflate, bzip2, lzma, zstd, xz, …; else its number",
        coded     : Str  [Free] "the method as `unzip -v` prints it, with the level: Defl:N",
        mode      : Mode [Free] "permission bits; made up for archives from Windows",
        uid       : U64  [Free] "owner id; null when none is stored",
        gid       : U64  [Free] "group id; null when none is stored",
        mtime     : Time [Free] "modification time; null when it is no date",
        crc       : Str  [Free] "CRC-32 of the contents, in hexadecimal",
        encrypted : Bool [Free] "its data is encrypted, and is not unpacked by gvnix",
        comment   : Str  [Free] "the comment of the member; null when there is none",
        made      : Str  [Free] "what made the member: version of the format and system",
        marks     : Str  [Free] "zipinfo's two letters: text or binary (large: encrypted), and the additional fields",
        offset    : U64  [Free] "where the member starts in the file, in bytes",
        bits      : U64  [Free] "the stored mode with the type of file; only for the text of -Z or when asked for",
    }
}

/// The plan of a list.
pub fn describe(r: &Requirements) -> Result<Described, PlanError> {
    let names: Vec<&str> = ZIP
        .fields
        .iter()
        .map(|f| &*f.path)
        .filter(|n| match &r.fields {
            Some(l) => l.iter().any(|f| f == n),
            None => r.text || *n != "bits",
        })
        .collect();
    let schema = ZIP.with_present(&names).map_err(PlanError::new)?;
    Ok(Described::rows(Arc::new(schema))
        .lowering(PlanFragment::opaque())
        .build())
}

/// The system in the upper byte of `made`, as zipinfo calls it.
fn system(n: u16) -> &'static str {
    const NAMES: [&str; 20] = [
        "fat", "ami", "vms", "unx", "cms", "atr", "hpf", "mac", "zzz", "cpm", "t20", "ntf", "qds",
        "aco", "vft", "mvs", "be ", "nsk", "ths", "osx",
    ];
    NAMES.get(usize::from(n)).copied().unwrap_or("???")
}

fn values(a: &UnzipArgs, name: &OsStr, e: &Entry<'_>) -> Vec<(FieldId, Value)> {
    let about = e.about();
    let id = |n: Option<u32>| n.map_or(Value::Null, |n| Value::from(u64::from(n)));
    let first = match (e.encrypted(), e.inner & 1 != 0) {
        (false, true) => 't',
        (false, false) => 'b',
        (true, true) => 'T',
        (true, false) => 'B',
    };
    let second = match (e.flags & super::format::STREAMED != 0, !e.extra.is_empty()) {
        (true, true) => 'X',
        (true, false) => 'l',
        (false, true) => 'x',
        (false, false) => '-',
    };
    vec![
        (ZIP::ARCHIVE, Value::from(name)),
        (ZIP::PATH, Value::from(&*e.path())),
        (ZIP::KIND, Value::from(e.kind().name())),
        (ZIP::SIZE, Value::from(e.size)),
        (ZIP::PACKED, Value::from(e.packed)),
        (ZIP::METHOD, Value::from(method_name(e.method))),
        (ZIP::CODED, Value::from(coded(e.method, e.flags))),
        (ZIP::MODE, Value::from(e.mode(false))),
        (ZIP::UID, id(about.owner.map(|o| o.0))),
        (ZIP::GID, id(about.owner.map(|o| o.1))),
        (
            ZIP::MTIME,
            e.mtime(a.tz)
                .and_then(Stamp::nanos)
                .map_or(Value::Null, Value::Time),
        ),
        (ZIP::CRC, Value::from(format!("{:08x}", e.crc))),
        (ZIP::ENCRYPTED, Value::Bool(e.encrypted())),
        (
            ZIP::COMMENT,
            match e.comment {
                b"" => Value::Null,
                c => Value::from(c),
            },
        ),
        (
            ZIP::MADE,
            Value::from(format!(
                "{}.{} {}",
                (e.made & 0xff) / 10,
                (e.made & 0xff) % 10,
                system(e.made >> 8)
            )),
        ),
        (ZIP::MARKS, Value::from(format!("{first}{second}"))),
        (ZIP::OFFSET, Value::from(e.offset)),
        (ZIP::BITS, Value::from(u64::from(e.mode(true)))),
    ]
}

/// Writes the rows of the members that `takes` lets through.
pub(super) fn rows(
    run: &mut Run<'_>,
    a: &UnzipArgs,
    name: &OsStr,
    x: &Index,
    mut takes: impl FnMut(&Entry<'_>) -> bool,
) -> Result<u64, Halt> {
    let schema = run.io.out().schema().clone();
    let mut n = 0;
    for e in x.iter() {
        run.alive()?;
        if !takes(&e) {
            continue;
        }
        n += 1;
        let mut row = run.io.out().row();
        for (id, v) in values(a, name, &e) {
            if schema.is_present(id) {
                row = row.set(id, v);
            }
        }
        if row.emit() == Flow::Stop {
            return Err(Halt::Closed);
        }
    }
    Ok(n)
}

/// The text of a list.
pub fn formatter(a: &UnzipArgs) -> Option<Box<dyn TextFormatter>> {
    a.lists().then(|| {
        Box::new(Table {
            action: a.action,
            quiet: a.quiet,
            tz: a.tz,
            opened: a.opened.clone(),
            files: 0,
            size: 0,
            packed: 0,
        }) as Box<dyn TextFormatter>
    })
}

struct Table {
    action: Action,
    quiet: u8,
    tz: Tz,
    opened: Arc<OnceLock<Opened>>,
    files: u64,
    size: u64,
    packed: u64,
}

fn bytes<'a>(r: &RowRef<'a>, id: FieldId) -> &'a [u8] {
    match r.get(id) {
        Value::Str(s) => s.as_bytes(),
        Value::Bytes(b) => b,
        _ => b"",
    }
}

fn number(r: &RowRef<'_>, id: FieldId) -> u64 {
    match r.get(id) {
        Value::U64(n) => *n,
        _ => 0,
    }
}

fn percent(size: u64, packed: u64) -> String {
    let r = saved(size, packed);
    let sign = if r < 0 { "-" } else { "" };
    format!("{:>4}", format!("{sign}{}%", (r.unsigned_abs() + 5) / 10))
}

fn plural(n: u64) -> &'static str {
    if n == 1 { "" } else { "s" }
}

impl Table {
    fn time(&self, r: &RowRef<'_>, format: &str) -> String {
        match r.get(ZIP::MTIME) {
            Value::Time(t) => {
                let t = Stamp::of(*t);
                let t = Timestamp {
                    secs: t.secs,
                    nanos: t.nanos,
                };
                format_gnu_time_ts(format, t, self.tz)
            }
            _ => format
                .replace("%Y", "1980")
                .replace("%y", "80")
                .replace("%b", "000")
                .replace("%m", "00")
                .replace("%d", "00")
                .replace("%H:%M", "00:00"),
        }
    }
}

impl TextFormatter for Table {
    fn header(&mut self, w: &mut TextWriter<'_>) -> std::io::Result<()> {
        let Some(o) = self.opened.get() else {
            return Ok(());
        };
        let name = string(&shown(o.name.as_encoded_bytes()));
        if let Action::Info(i) = self.action {
            if i.header {
                writeln!(w, "Archive:  {name}")?;
                let (size, n) = (o.size, o.members);
                writeln!(w, "Zip file size: {size} bytes, number of entries: {n}")?;
            }
            if o.members == 0 {
                writeln!(w, "Empty zipfile.")?;
            }
            return Ok(());
        }
        if self.quiet == 0 {
            writeln!(w, "Archive:  {name}")?;
            if !o.comment.is_empty() {
                w.write_all(&shown_lines(&o.comment))?;
                w.write_all(b"\n")?;
            }
        }
        if self.quiet < 2 && o.members > 0 {
            w.write_all(if self.action == Action::Long {
                b" Length   Method    Size  Cmpr    Date    Time   CRC-32   Name\n\
                  --------  ------  ------- ---- ---------- ----- --------  ----\n"
            } else {
                b"  Length      Date    Time    Name\n\
                  ---------  ---------- -----   ----\n"
            })?;
        }
        Ok(())
    }

    /// Only for an archive that could be read.
    fn header_without_rows(&self) -> bool {
        self.opened.get().is_some()
    }

    fn row(&mut self, r: &RowRef<'_>, w: &mut TextWriter<'_>) -> std::io::Result<()> {
        let (size, mut packed) = (number(r, ZIP::SIZE), number(r, ZIP::PACKED));
        if matches!(r.get(ZIP::ENCRYPTED), Value::Bool(true)) {
            // what the encryption puts in front of the data does not count
            packed = packed.saturating_sub(12);
        }
        let coded = string(bytes(r, ZIP::CODED));
        self.files += 1;
        self.size = self.size.saturating_add(size);
        self.packed = self.packed.saturating_add(packed);
        let name = shown(bytes(r, ZIP::PATH));
        match self.action {
            Action::Long => write!(
                w,
                "{size:8}  {coded:<6}{packed:>9} {} {} {}  ",
                percent(size, packed),
                self.time(r, "%Y-%m-%d %H:%M"),
                string(bytes(r, ZIP::CRC)),
            )?,
            Action::Info(i) if !i.lines => return Ok(()),
            Action::Info(i) if i.names_only => {}
            Action::Info(_) => {
                let bits = number(r, ZIP::BITS) as u32;
                let kind = match bits >> 12 {
                    0o12 => 'l',
                    0o4 => 'd',
                    0o1 => 'p',
                    0o2 => 'c',
                    0o6 => 'b',
                    0o14 => 's',
                    0o10 => '-',
                    _ if name.ends_with(b"/") => 'd',
                    _ => '?',
                };
                write!(
                    w,
                    "{kind}{}  {} {size:8} {} {} {} ",
                    crate::tar::permissions(bits),
                    string(bytes(r, ZIP::MADE)),
                    string(bytes(r, ZIP::MARKS)),
                    short_coded(&coded),
                    self.time(r, "%y-%b-%d %H:%M"),
                )?;
            }
            _ => write!(w, "{size:9}  {}   ", self.time(r, "%Y-%m-%d %H:%M"))?,
        }
        w.write_all(&name)?;
        w.write_all(b"\n")?;
        let c = bytes(r, ZIP::COMMENT);
        if !c.is_empty() && self.quiet < 2 && !matches!(self.action, Action::Info(_)) {
            w.write_all(&shown_lines(c))?;
            w.write_all(b"\n")?;
        }
        Ok(())
    }

    fn footer(&mut self, w: &mut TextWriter<'_>) -> std::io::Result<()> {
        if self.opened.get().is_none_or(|o| o.members == 0) {
            return Ok(());
        }
        let (n, s, p) = (self.files, self.size, self.packed);
        match self.action {
            Action::Info(i) => {
                if i.totals {
                    let r = saved(s, p);
                    let sign = if r < 0 { "-" } else { "" };
                    writeln!(
                        w,
                        "{n} file{}, {s} bytes uncompressed, {p} bytes compressed:  {sign}{}.{}%",
                        plural(n),
                        r.unsigned_abs() / 10,
                        r.unsigned_abs() % 10
                    )?;
                }
                Ok(())
            }
            _ if self.quiet > 1 => Ok(()),
            Action::Long => write!(
                w,
                "--------          -------  ---                            -------\n\
                 {s:8}         {p:8} {}                            {n} file{}\n",
                percent(s, p),
                plural(n)
            ),
            _ => write!(
                w,
                "---------                     -------\n{s:9}                     {n} file{}\n",
                plural(n)
            ),
        }
    }
}
