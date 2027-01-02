//! `-l`: one row for each file, and gzip's table of them (`gzip.c`, `do_list`).

use super::GzipArgs;
use crate::packed::{PACKED, number, present, saved};
use gvnix_applet_api::prelude::*;

/// Fields of other formats.
const NEVER: [&str; 3] = ["blocks", "skips", "check"];

/// Fields that only gzip's own table needs.
const TEXT_ONLY: [&str; 2] = ["last_size", "overhead"];

/// The output: rows with `-l`, bytes otherwise.
pub fn describe(a: &GzipArgs, r: &Requirements) -> Result<Described, PlanError> {
    if !a.list || a.show.is_some() {
        return Ok(crate::program::bytes());
    }
    present(r, &NEVER, &TEXT_ONLY)
}

/// gzip's table.
pub fn formatter(a: &GzipArgs) -> Option<Box<dyn TextFormatter>> {
    (a.list && a.show.is_none()).then(|| {
        Box::new(Table {
            quiet: a.quiet,
            verbose: a.verbose > 0,
            totals: !a.quiet && a.operands.len() > 1,
            tz: a.tz,
            packed: 0,
            size: 0,
            overhead: 0,
        }) as Box<dyn TextFormatter>
    })
}

struct Table {
    quiet: bool,
    verbose: bool,
    totals: bool,
    tz: Tz,
    packed: u64,
    size: u64,
    overhead: u64,
}

impl TextFormatter for Table {
    fn header(&mut self, w: &mut TextWriter<'_>) -> std::io::Result<()> {
        if self.verbose {
            write!(w, "method  crc     date  time  ")?;
        }
        if !self.quiet {
            writeln!(
                w,
                "{:>19} {:>19}  ratio uncompressed_name",
                "compressed", "uncompressed"
            )?;
        }
        Ok(())
    }

    fn row(&mut self, r: &RowRef<'_>, w: &mut TextWriter<'_>) -> std::io::Result<()> {
        let packed = number(r, PACKED::PACKED_SIZE);
        // gzip's own number is there when the text is all that was asked for; a routed row has
        // the size of the whole file
        let size = match r.get(PACKED::LAST_SIZE) {
            Value::U64(n) => *n,
            _ => number(r, PACKED::SIZE),
        };
        self.overhead = number(r, PACKED::OVERHEAD);
        self.packed += packed;
        self.size += size;
        if self.verbose {
            let mut crc = Vec::new();
            gvnix_applet_api::render_value(r.get(PACKED::CRC), &mut crc);
            let t = match r.get(PACKED::MTIME) {
                Value::Time(t) => *t,
                _ => 0,
            };
            w.write_all(b"defla ")?;
            w.write_all(&crc)?;
            write!(w, " {} ", format_gnu_time("%b %e %H:%M", t, self.tz))?;
        }
        let saved = saved(size, packed, self.overhead);
        write!(w, "{packed:>19} {size:>19} {saved:>5.1}% ")?;
        let mut name = Vec::new();
        gvnix_applet_api::render_value(r.get(PACKED::NAME), &mut name);
        name.push(b'\n');
        w.write_all(&name)
    }

    fn footer(&mut self, w: &mut TextWriter<'_>) -> std::io::Result<()> {
        if !self.totals || self.packed == 0 || self.size == 0 {
            return Ok(());
        }
        if self.verbose {
            write!(w, "{:28}", "")?;
        }
        let (packed, size) = (self.packed, self.size);
        let saved = saved(size, packed, self.overhead);
        writeln!(w, "{packed:>19} {size:>19} {saved:>5.1}% (totals)")
    }
}
