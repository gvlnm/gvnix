//! GNU `ls` text from rows (ls.c 9.4 `print_dir`, `print_current_files`,
//! `print_long_format`, `print_many_per_line`, `calculate_columns`, `indent`).
//!
//! Groups come from the side rows (`schema::GROUP`): a group's header (and the blank line
//! before it) is written when it starts, as GNU writes it before reading the directory, so
//! a message about one of its entries follows it; the entries are written when it ends,
//! because the column widths, the `total` line and the `-C` layout need all of them.

use crate::args::{Format, Indicator, LsArgs, Quoting, TimeStyle};
use crate::quote::{Options, Quoted, quote_name};
use crate::schema::{GROUP, LS};
use gvnix_applet_api::gnu::mbswidth;
use gvnix_applet_api::prelude::*;
use std::io::{self, Write};

/// 365.2425 days / 2, in seconds (GNU's "six months").
const SIX_MONTHS: i64 = 31_556_952 / 2;

/// One entry, as the formatter needs it.
struct Item {
    name: Quoted,
    indicator: &'static str,
    inode: String,
    blocks: String,
    /// `None` when the file could not be stat'ed (`?` columns).
    long: Option<Long>,
    unknown_letter: char,
    target: Option<Quoted>,
    target_indicator: &'static str,
    /// For `total`: 1K blocks.
    blocks_1k: u64,
}

struct Long {
    mode: String,
    nlink: String,
    /// `(text, numeric)`: a number is right-aligned, a name left-aligned.
    owner: (String, bool),
    group: (String, bool),
    size: Size,
    time: String,
}

enum Size {
    Bytes(String),
    Device(String, String),
}

/// The width of each column `print_long_format` and the `-i`/`-s` prefixes pad, as one
/// operand that is *not* printed in this group contributes it (see `LsArgs.gobbled`).
struct Widened {
    inode: usize,
    blocks: usize,
    nlink: usize,
    owner: usize,
    group: usize,
    size: usize,
}

impl Widened {
    const ZERO: Widened = Widened {
        inode: 0,
        blocks: 0,
        nlink: 0,
        owner: 0,
        group: 0,
        size: 0,
    };

    /// Widens `w` with one counted operand (`gobble_file`'s update of each column).
    fn max(&mut self, x: Widened) {
        self.inode = self.inode.max(x.inode);
        self.blocks = self.blocks.max(x.blocks);
        self.nlink = self.nlink.max(x.nlink);
        self.owner = self.owner.max(x.owner);
        self.group = self.group.max(x.group);
        self.size = self.size.max(x.size);
    }
}

/// The text of an owner or group column: the name, or the id with `-n` or when the name
/// cannot be looked up (`update_ownership`, ls.c). The width of the column is the width of
/// this text, which is why the listing and the counted operands must share the rule.
fn who_text(a: &LsArgs, name: Option<&str>, id: Option<u64>) -> (String, bool) {
    match (name, a.numeric) {
        (Some(n), false) => (n.to_string(), false),
        _ => (id.map_or("?".into(), |n| n.to_string()), true),
    }
}

/// The width of a number in a padded column: its digits (`how_many_digits`).
fn digits_w(n: Option<u64>) -> usize {
    n.map_or(1, |x| x.to_string().len())
}

pub struct LsText {
    a: LsArgs,
    tz: Tz,
    names: Options,
    dirs: Options,
    now: i64,
    /// No directory header written yet (GNU's `first`).
    first: bool,
    /// The group being collected: `Some(true)` a directory, `Some(false)` the operands.
    group: Option<bool>,
    /// The directory of the group being collected (`-R`, several operands).
    cur_dir: Option<Vec<u8>>,
    /// A query reordered the rows across directories (`ls -R --sql "ORDER BY size"`): a row
    /// of another directory than its group's is shown by its path, and the later groups,
    /// left empty, get no header.
    reordered: bool,
    rows: Vec<Vec<Value>>,
    /// `row_mem_size` of `rows`: a reordered listing is rendered in chunks of at most
    /// [`REORDERED_CHUNK`] bytes (api-0.72).
    rows_bytes: usize,
    /// A reordered listing was rendered in chunks: no `total` line for the last one either.
    chunked: bool,
    align_quotes: bool,
}

/// The rows a reordered listing (`ls -lR --sql "SELECT * ORDER BY size"`) holds before it
/// renders them. Without a reorder a group is one directory, held whole as GNU holds it
/// (its widths, its `total`); after one, every remaining row of the tree arrives in one
/// group, so the columns are aligned per chunk of this size instead of the whole tree being
/// held (507 MiB for /usr, 253 k entries, before api-0.72).
const REORDERED_CHUNK: usize = 8 << 20;

/// `n` spaces, from a static run (no allocation).
fn spaces(w: &mut TextWriter<'_>, mut n: usize) -> io::Result<()> {
    const RUN: &[u8; 64] = b"                                                                ";
    while n > 0 {
        let k = n.min(RUN.len());
        w.write_all(&RUN[..k])?;
        n -= k;
    }
    Ok(())
}

/// `s` right-aligned in `width` columns, `len` being its width (`{:>width$}`).
fn right(w: &mut TextWriter<'_>, s: &str, len: usize, width: usize) -> io::Result<()> {
    spaces(w, width.saturating_sub(len))?;
    w.write_all(s.as_bytes())
}

fn gvnix_core_row_size(v: &[Value]) -> usize {
    24 + v.iter().map(Value::mem_size).sum::<usize>()
}

fn s(v: &Value) -> Option<&str> {
    v.as_str()
}

fn quote_these_too(a: &LsArgs) -> Vec<u8> {
    let mut v = Vec::new();
    if a.quoting == Quoting::Escape {
        v.push(b' ');
    }
    match a.indicator {
        Indicator::FileType => v.extend_from_slice(b"*=>@|"),
        Indicator::Classify => v.extend_from_slice(b"=>@|"),
        _ => {}
    }
    v
}

impl LsText {
    pub fn new(a: &LsArgs) -> LsText {
        let align_quotes = (a.format == Format::Long
            || (a.format == Format::Columns && a.width != 0))
            && matches!(
                a.quoting,
                Quoting::Shell | Quoting::ShellEscape | Quoting::CMaybe
            );
        // `dirname_quoting_options`: the defaults plus ':' (the escape style's space and
        // the indicator characters belong to file names only)
        let dirs_too = vec![b':'];
        LsText {
            tz: a.tz,
            names: Options {
                style: a.quoting,
                too: quote_these_too(a),
                codeset: a.codeset,
            },
            dirs: Options {
                style: a.quoting,
                too: dirs_too,
                codeset: a.codeset,
            },
            now: 0,
            first: true,
            group: None,
            cur_dir: None,
            reordered: false,
            rows: Vec::new(),
            rows_bytes: 0,
            chunked: false,
            align_quotes,
            a: a.clone(),
        }
    }

    fn quote(&self, b: &[u8]) -> Quoted {
        quote_name(b, &self.names, self.a.hide_control)
    }

    fn human_or(&self, n: u64) -> String {
        match self.a.human {
            Some(si) => human_size(n, si),
            None => n.to_string(),
        }
    }

    /// GNU `-s`: 1K blocks, rounded up (`human_readable (st_blocks, 512, 1024)`). `run.rs`
    /// puts the same number in the `blocks` field of a row.
    fn blocks_text(&self, n_1k: u64) -> String {
        match self.a.human {
            Some(si) => human_size(n_1k.saturating_mul(1024), si),
            None => n_1k.to_string(),
        }
    }

    /// What the group being rendered must be wide for, although its entries are not printed
    /// here: the command-line operands that are directories (`args::Gobbled`). Only the
    /// file-operand group has those — a directory's own listing starts from cleared widths
    /// (ls.c:3026 `clear_files`), and a listing of directory operands only is unaffected.
    fn gobbling(&self) -> Widened {
        if self.group != Some(false) {
            return Widened::ZERO;
        }
        let mut w = Widened::ZERO;
        for c in self.a.gobbled.deferred() {
            let m = &c.meta;
            // measured exactly as for a printed entry: the same texts, so the same widths.
            // A directory is never a device, so only the size column of `size` matters.
            let who = |name: Option<&str>, id: Option<u32>| -> usize {
                mbswidth(who_text(&self.a, name, id.map(|x| x as u64)).0.as_bytes())
            };
            w.max(Widened {
                inode: digits_w(m.inode),
                blocks: mbswidth(
                    self.blocks_text(m.blocks.map(|x| x.div_ceil(2)).unwrap_or(0))
                        .as_bytes(),
                ),
                nlink: digits_w(m.nlink),
                owner: who(c.owner.as_deref(), m.uid),
                group: who(c.group.as_deref(), m.gid),
                size: mbswidth(self.human_or(m.size).as_bytes()),
            });
        }
        w
    }

    fn time_text(&self, t: Option<i64>) -> Option<String> {
        let t = t?;
        let TimeStyle::Format(old, recent) = &self.a.time_style;
        let six = self.now - SIX_MONTHS * 1_000_000_000;
        let is_recent = six < t && t < self.now;
        let fmt = if is_recent { recent } else { old };
        Some(format_gnu_time(fmt, t, self.tz))
    }

    /// GNU `long_time_expected_width`: the width of the epoch in the old format.
    fn time_width(&self) -> usize {
        let TimeStyle::Format(old, _) = &self.a.time_style;
        mbswidth(format_gnu_time(old, 0, self.tz).as_bytes())
    }

    /// The name to show: the entry's name, or its path when it belongs to another directory
    /// than the group it arrived in (see `reordered`).
    fn shown<'r>(&self, r: &'r [Value]) -> (&'r [u8], bool) {
        let g = |f: FieldId| {
            r.get(f as usize)
                .and_then(Value::as_bytes)
                .unwrap_or_default()
        };
        match (&self.cur_dir, self.group) {
            (Some(d), Some(true)) if g(LS::DIR) != d.as_slice() => (g(LS::PATH), true),
            _ => (g(LS::NAME), false),
        }
    }

    fn item(&self, r: &[Value]) -> Item {
        let g = |f: FieldId| r.get(f as usize).unwrap_or(&Value::Absent);
        let name = self.quote(self.shown(r).0);
        let indicator = match s(g(LS::INDICATOR)) {
            Some("/") => "/",
            Some("*") => "*",
            Some("@") => "@",
            Some("|") => "|",
            Some("=") => "=",
            _ => "",
        };
        let blocks_1k = g(LS::BLOCKS).as_u64().unwrap_or(0);
        let stat_ok = !matches!(g(LS::MODE_STR), Value::Null);
        let blocks = if !stat_ok {
            "?".to_string()
        } else {
            self.blocks_text(blocks_1k)
        };
        let inode = g(LS::INODE)
            .as_u64()
            .map_or("?".to_string(), |n| n.to_string());
        let kind = s(g(LS::KIND)).unwrap_or("");
        let unknown_letter = match kind {
            "dir" => 'd',
            "symlink" => 'l',
            "fifo" => 'p',
            "socket" => 's',
            "block" => 'b',
            "char" => 'c',
            "file" => '-',
            _ => '?',
        };
        let long = if self.a.format == Format::Long && stat_ok {
            let who = |name: &Value, id: &Value| -> (String, bool) {
                who_text(&self.a, name.as_str(), id.as_u64())
            };
            let size = match (g(LS::MAJOR).as_u64(), g(LS::MINOR).as_u64()) {
                (Some(ma), Some(mi)) => Size::Device(ma.to_string(), mi.to_string()),
                _ => Size::Bytes(self.human_or(g(LS::SIZE).as_u64().unwrap_or(0))),
            };
            let t = match crate::plan::time_field(&self.a) {
                "atime" => g(LS::ATIME),
                "ctime" => g(LS::CTIME),
                "btime" => g(LS::BTIME),
                _ => g(LS::MTIME),
            };
            let t = match t {
                Value::Time(n) => Some(*n),
                _ => None,
            };
            Some(Long {
                mode: s(g(LS::MODE_STR)).unwrap_or("").to_string(),
                nlink: g(LS::NLINK).as_u64().map_or("?".into(), |n| n.to_string()),
                owner: who(g(LS::OWNER), g(LS::UID)),
                group: who(g(LS::GROUP), g(LS::GID)),
                size,
                time: self.time_text(t).unwrap_or_default(),
            })
        } else {
            None
        };
        let target = g(LS::TARGET).as_bytes().map(|t| self.quote(t));
        let target_indicator = match s(g(LS::TARGET_INDICATOR)) {
            Some("/") => "/",
            Some("*") => "*",
            Some("@") => "@",
            Some("|") => "|",
            Some("=") => "=",
            _ => "",
        };
        Item {
            name,
            indicator,
            inode,
            blocks,
            long,
            unknown_letter,
            target,
            target_indicator,
            blocks_1k,
        }
    }

    /// Whether a row can be written as it comes: one per line, with no column whose width
    /// depends on the others (`-i`, `-s`), no alignment of quoted names, and no `total`.
    fn streams(&self) -> bool {
        self.a.format == Format::OnePerLine && !self.a.inode && !self.a.size && !self.align_quotes
    }

    fn eol(&self) -> &'static [u8] {
        b"\n"
    }

    /// The `dir:` header (with GNU's blank line before every header but the first).
    fn header(&mut self, w: &mut TextWriter<'_>, dir: &[u8]) -> io::Result<()> {
        if !self.first {
            w.write_all(b"\n")?;
        }
        self.first = false;
        let q = quote_name(dir, &self.dirs, self.a.hide_control);
        w.write_all(&q.bytes)?;
        w.write_all(b":\n")
    }

    fn flush_group(&mut self, w: &mut TextWriter<'_>) -> io::Result<()> {
        if self.rows.iter().any(|r| self.shown(r).1) {
            self.reordered = true;
        }
        let r = self.flush_group_inner(w);
        self.group = None;
        r
    }

    fn flush_group_inner(&mut self, w: &mut TextWriter<'_>) -> io::Result<()> {
        if self.reordered && self.rows.is_empty() {
            // a group the reordering left empty: no header was written, no `total` either
            return Ok(());
        }
        let Some(is_dir) = self.group else {
            if self.rows.is_empty() {
                return Ok(());
            }
            // rows outside any group (a query reordered them): one plain group
            return self.render(w, false);
        };
        self.render(w, is_dir)
    }

    fn render(&mut self, w: &mut TextWriter<'_>, is_dir: bool) -> io::Result<()> {
        let is_dir = is_dir && !self.chunked;
        self.rows_bytes = 0;
        let rows = std::mem::take(&mut self.rows);
        let items: Vec<Item> = rows.iter().map(|r| self.item(r)).collect();
        let some_quoted = self.align_quotes && items.iter().any(|i| i.name.quoted);
        let pad = |i: &Item| usize::from(some_quoted && !i.name.quoted);
        if is_dir && (self.a.format == Format::Long || self.a.size) {
            let total: u64 = items.iter().map(|i| i.blocks_1k).sum();
            let t = match self.a.human {
                Some(si) => human_size(total.saturating_mul(1024), si),
                None => total.to_string(),
            };
            write!(w, "total {t}")?;
            w.write_all(self.eol())?;
        }
        // GNU's `gobble_file` widened every column for each command-line operand, including
        // the ones that are listed as their own groups: the file group is wide for those too
        // (`LsArgs.gobbled`, filled by `run`). No other group is.
        let gob = self.gobbling();
        let inode_w = items
            .iter()
            .map(|i| i.inode.len())
            .max()
            .unwrap_or(0)
            .max(gob.inode);
        let block_w = items
            .iter()
            .map(|i| mbswidth(i.blocks.as_bytes()))
            .max()
            .unwrap_or(0)
            .max(gob.blocks);
        match self.a.format {
            Format::Long => self.long(w, &items, inode_w, block_w, &pad, gob),
            Format::OnePerLine => {
                for i in &items {
                    self.frills(w, i, inode_w, block_w)?;
                    self.name(w, i, pad(i))?;
                    w.write_all(i.indicator.as_bytes())?;
                    w.write_all(self.eol())?;
                }
                Ok(())
            }
            Format::Columns => self.columns(w, &items, inode_w, block_w, &pad),
        }
    }

    fn frills(
        &self,
        w: &mut TextWriter<'_>,
        i: &Item,
        inode_w: usize,
        block_w: usize,
    ) -> io::Result<()> {
        if self.a.inode {
            write!(w, "{:>inode_w$} ", i.inode)?;
        }
        if self.a.size {
            let pad = block_w.saturating_sub(mbswidth(i.blocks.as_bytes()));
            write!(w, "{}{} ", " ".repeat(pad), i.blocks)?;
        }
        Ok(())
    }

    fn name(&self, w: &mut TextWriter<'_>, i: &Item, pad: usize) -> io::Result<()> {
        if pad > 0 {
            w.write_all(b" ")?;
        }
        w.write_all(&i.name.bytes)
    }

    /// `length_of_file_name_and_frills`.
    fn width_of(&self, i: &Item, inode_w: usize, block_w: usize, pad: usize) -> usize {
        let mut n = 0;
        if self.a.inode {
            n += 1 + inode_w;
        }
        if self.a.size {
            n += 1 + block_w;
        }
        n + i.name.width + pad + i.indicator.len()
    }

    fn long(
        &self,
        w: &mut TextWriter<'_>,
        items: &[Item],
        inode_w: usize,
        block_w: usize,
        pad: &dyn Fn(&Item) -> usize,
        gob: Widened,
    ) -> io::Result<()> {
        let longs = items.iter().filter_map(|i| i.long.as_ref());
        let mut nlink_w = gob.nlink;
        let (mut owner_w, mut group_w) = (gob.owner, gob.group);
        let (mut major_w, mut minor_w, mut size_w) = (0usize, 0usize, gob.size);
        for l in longs {
            nlink_w = nlink_w.max(l.nlink.len());
            owner_w = owner_w.max(mbswidth(l.owner.0.as_bytes()));
            group_w = group_w.max(mbswidth(l.group.0.as_bytes()));
            match &l.size {
                Size::Bytes(s) => size_w = size_w.max(mbswidth(s.as_bytes())),
                Size::Device(ma, mi) => {
                    major_w = major_w.max(ma.len());
                    minor_w = minor_w.max(mi.len());
                    size_w = size_w.max(major_w + 2 + minor_w);
                }
            }
        }
        // the `?` of a file that could not be stat'ed counts too (gobble_file only counts
        // stat'ed files; a `?` is one column)
        if items.iter().any(|i| i.long.is_none()) {
            nlink_w = nlink_w.max(1);
            owner_w = owner_w.max(1);
            group_w = group_w.max(1);
            size_w = size_w.max(1);
        }
        let time_w = self.time_width();
        // 0.1.8: the columns are written directly, padded from a run of spaces: `write!`
        // with widths and `" ".repeat` were a tenth of `ls -lR`'s instructions. `{:>w$}`
        // pads by `char`s; every field here is ASCII but the names, which `mbswidth` pads.
        for i in items {
            if self.a.inode {
                right(w, &i.inode, i.inode.len(), inode_w)?;
                w.write_all(b" ")?;
            }
            if self.a.size {
                spaces(w, block_w.saturating_sub(mbswidth(i.blocks.as_bytes())))?;
                w.write_all(i.blocks.as_bytes())?;
                w.write_all(b" ")?;
            }
            match &i.long {
                Some(l) => {
                    w.write_all(l.mode.as_bytes())?;
                    w.write_all(b" ")?;
                    right(w, &l.nlink, l.nlink.chars().count(), nlink_w)?;
                    w.write_all(b" ")?;
                    let who = |w: &mut TextWriter<'_>,
                               (t, num): &(String, bool),
                               width: usize|
                     -> io::Result<()> {
                        if *num {
                            right(w, t, t.chars().count(), width)?;
                        } else {
                            w.write_all(t.as_bytes())?;
                            spaces(w, width.saturating_sub(mbswidth(t.as_bytes())))?;
                        }
                        w.write_all(b" ")
                    };
                    if self.a.owner {
                        who(w, &l.owner, owner_w)?;
                    }
                    if self.a.group {
                        who(w, &l.group, group_w)?;
                    }
                    match &l.size {
                        Size::Bytes(s) => {
                            spaces(w, size_w.saturating_sub(mbswidth(s.as_bytes())))?;
                            w.write_all(s.as_bytes())?;
                            w.write_all(b" ")?;
                        }
                        Size::Device(ma, mi) => {
                            let blanks = size_w as isize - (major_w + 2 + minor_w) as isize;
                            let mw = major_w + blanks.max(0) as usize;
                            right(w, ma, ma.chars().count(), mw)?;
                            w.write_all(b", ")?;
                            right(w, mi, mi.chars().count(), minor_w)?;
                            w.write_all(b" ")?;
                        }
                    }
                    if l.time.is_empty() {
                        right(w, "?", 1, time_w)?;
                        w.write_all(b" ")?;
                    } else {
                        w.write_all(l.time.as_bytes())?;
                        w.write_all(b" ")?;
                    }
                }
                None => {
                    let mode: String = std::iter::once(i.unknown_letter)
                        .chain(std::iter::repeat_n('?', 9))
                        .collect();
                    write!(w, "{mode} {:>nlink_w$} ", "?")?;
                    if self.a.owner {
                        write!(w, "?{} ", " ".repeat(owner_w.saturating_sub(1)))?;
                    }
                    if self.a.group {
                        write!(w, "?{} ", " ".repeat(group_w.saturating_sub(1)))?;
                    }
                    write!(w, "{:>size_w$} ", "?")?;
                    write!(w, "{:>time_w$} ", "?")?;
                }
            }
            self.name(w, i, pad(i))?;
            match &i.target {
                Some(t) => {
                    w.write_all(b" -> ")?;
                    w.write_all(&t.bytes)?;
                    if self.a.indicator != Indicator::None {
                        w.write_all(i.target_indicator.as_bytes())?;
                    }
                }
                None => w.write_all(i.indicator.as_bytes())?,
            }
            w.write_all(self.eol())?;
        }
        Ok(())
    }

    /// `print_many_per_line` with `calculate_columns (true)`.
    fn columns(
        &self,
        w: &mut TextWriter<'_>,
        items: &[Item],
        inode_w: usize,
        block_w: usize,
        pad: &dyn Fn(&Item) -> usize,
    ) -> io::Result<()> {
        const MIN_COLUMN_WIDTH: usize = 3;
        let n = items.len();
        if n == 0 {
            return Ok(());
        }
        if self.a.width == 0 {
            // `print_with_separator (' ')`: no limit, one line, two spaces between names
            for (k, i) in items.iter().enumerate() {
                if k > 0 {
                    w.write_all(b"  ")?;
                }
                self.frills(w, i, inode_w, block_w)?;
                self.name(w, i, pad(i))?;
                w.write_all(i.indicator.as_bytes())?;
            }
            return w.write_all(self.eol());
        }
        let line_length = self.a.width;
        let lens: Vec<usize> = items
            .iter()
            .map(|i| self.width_of(i, inode_w, block_w, pad(i)))
            .collect();
        // init_column_info
        let max_idx = if line_length == usize::MAX {
            n
        } else {
            (line_length / MIN_COLUMN_WIDTH + usize::from(line_length % MIN_COLUMN_WIDTH != 0))
                .min(n)
        };
        let mut valid = vec![true; max_idx];
        let mut line_len: Vec<usize> = (0..max_idx).map(|i| (i + 1) * MIN_COLUMN_WIDTH).collect();
        let mut col_arr: Vec<Vec<usize>> = (0..max_idx)
            .map(|i| vec![MIN_COLUMN_WIDTH; i + 1])
            .collect();
        for (filesno, &name_length) in lens.iter().enumerate() {
            for i in 0..max_idx {
                if !valid[i] {
                    continue;
                }
                let idx = filesno / n.div_ceil(i + 1);
                let real_length = name_length + if idx == i { 0 } else { 2 };
                if col_arr[i][idx] < real_length {
                    line_len[i] += real_length - col_arr[i][idx];
                    col_arr[i][idx] = real_length;
                    valid[i] = line_len[i] < line_length;
                }
            }
        }
        let mut cols = max_idx;
        while cols > 1 && !valid[cols - 1] {
            cols -= 1;
        }
        let widths = &col_arr[cols - 1];
        let rows = n.div_ceil(cols);
        for row in 0..rows {
            let mut col = 0;
            let mut filesno = row;
            let mut pos = 0usize;
            loop {
                let i = &items[filesno];
                self.frills(w, i, inode_w, block_w)?;
                self.name(w, i, pad(i))?;
                w.write_all(i.indicator.as_bytes())?;
                let name_length = lens[filesno];
                let max_name_length = widths[col];
                col += 1;
                filesno += rows;
                if filesno >= n {
                    break;
                }
                self.indent(w, pos + name_length, pos + max_name_length)?;
                pos += max_name_length;
            }
            w.write_all(self.eol())?;
        }
        Ok(())
    }

    /// GNU `indent`: tabs where they fit (`-T`, default 8), then spaces.
    fn indent(&self, w: &mut TextWriter<'_>, mut from: usize, to: usize) -> io::Result<()> {
        let tab = self.a.tabsize;
        while from < to {
            if tab != 0 && to / tab > (from + 1) / tab {
                w.write_all(b"\t")?;
                from += tab - from % tab;
            } else {
                w.write_all(b" ")?;
                from += 1;
            }
        }
        Ok(())
    }
}

impl TextFormatter for LsText {
    fn shown_fields(&self) -> Vec<&str> {
        let mut v = Vec::new();
        if self.a.long() {
            v.extend(self.a.owner.then_some("owner"));
            v.extend(self.a.group.then_some("group"));
        }
        v
    }

    fn row(&mut self, r: &RowRef<'_>, w: &mut TextWriter<'_>) -> io::Result<()> {
        if r.schema().id == GROUP.id {
            let v = r.values();
            if let Some(Value::Time(t)) = v.get(GROUP::NOW as usize) {
                self.now = *t;
            }
            let dir = v.get(GROUP::DIR as usize).and_then(Value::as_bytes);
            let flag = |f: FieldId| matches!(v.get(f as usize), Some(Value::Bool(true)));
            match v.get(GROUP::EVENT as usize).and_then(Value::as_str) {
                Some("start") => {
                    self.flush_group(w)?;
                    self.group = Some(dir.is_some());
                    self.cur_dir = dir.map(<[u8]>::to_vec);
                    if let Some(d) = dir
                        && flag(GROUP::HEADER)
                        && !self.reordered
                    {
                        self.header(w, d)?;
                    }
                }
                Some("end") => {
                    self.flush_group(w)?;
                    if dir.is_none() && flag(GROUP::MORE) {
                        w.write_all(b"\n")?;
                    }
                }
                _ => {}
            }
            return Ok(());
        }
        if self.streams() {
            // nothing in a one-per-line listing depends on the other rows: write it now
            let v = r.values();
            let (name, other) = self.shown(v);
            if other {
                self.reordered = true;
            }
            if self.a.quoting == Quoting::Literal && !self.a.hide_control {
                w.write_all(name)?;
            } else {
                w.write_all(&self.quote(name).bytes)?;
            }
            if let Some(Value::Str(i)) = v.get(LS::INDICATOR as usize) {
                w.write_all(i.as_bytes())?;
            }
            return w.write_all(self.eol());
        }
        let v = r.values();
        if !self.reordered && self.shown(v).1 {
            self.reordered = true;
        }
        self.rows_bytes += gvnix_core_row_size(v);
        self.rows.push(v.to_vec());
        if self.reordered && self.rows_bytes > REORDERED_CHUNK {
            self.chunked = true;
            self.render(w, false)?;
        }
        Ok(())
    }

    fn footer(&mut self, w: &mut TextWriter<'_>) -> io::Result<()> {
        self.flush_group(w)
    }
}
