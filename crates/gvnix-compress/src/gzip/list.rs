//! `-l`: one row for each file, and gzip's table of them (`gzip.c`, `do_list`).

use super::GzipArgs;
use gvnix_applet_api::prelude::*;

define_schema! {
    pub PACKED = "gvnix.packed" @ 1 {
        archive     : Path [Free] "the packed file as given (`-` for the stage input)",
        name        : Path [Free] "the name of the unpacked file; with -N the stored one",
        packed_size : U64  [Free] "bytes of the packed file",
        size        : U64  [Free] "bytes when unpacked, all members together",
        ratio       : F64  [Free] "percent saved; negative when packing made it larger",
        mtime       : Time [Free] "the time of the packed file; with -N the stored one; null when there is none",
        method      : Str  [Free] "deflate",
        members     : U64  [Free] "how many packed pieces follow each other in the file",
        crc         : Str  [Free] "the CRC-32 of the last member, in hex",
        last_size   : U64  [Free] "bytes of the last member when unpacked: what gzip prints",
        overhead    : U64  [Free] "bytes of the header and trailer of a file with one member, else 0, as gzip counts them",
    }
}

/// Fields that only gzip's own table needs.
const TEXT_ONLY: [&str; 2] = ["last_size", "overhead"];

/// The output: rows with `-l`, bytes otherwise.
pub fn describe(a: &GzipArgs, r: &Requirements) -> Result<Described, PlanError> {
    if !a.list || a.show.is_some() {
        return Ok(Described {
            schema: Schema::text(),
            lowering: PlanFragment::opaque(),
            supports: Supports::default(),
            output: OutputKind::Bytes,
        });
    }
    let names: Vec<&str> = PACKED
        .fields
        .iter()
        .map(|f| &*f.path)
        .filter(|n| match &r.fields {
            Some(l) => l.iter().any(|f| f == n),
            None => r.text || !TEXT_ONLY.contains(n),
        })
        .collect();
    Ok(Described::rows(Arc::new(
        PACKED.with_present(&names).map_err(PlanError::new)?,
    ))
    .lowering(PlanFragment::opaque())
    .build())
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

/// `display_ratio`: what was saved of `size`, in percent.
pub fn ratio(size: u64, packed: u64, overhead: u64) -> f64 {
    if size == 0 {
        return 0.0;
    }
    let saved = i128::from(size) - (i128::from(packed) - i128::from(overhead));
    100.0 * saved as f64 / size as f64
}

fn number(r: &RowRef<'_>, id: FieldId) -> u64 {
    match r.get(id) {
        Value::U64(n) => *n,
        _ => 0,
    }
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
        let saved = ratio(size, packed, self.overhead);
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
        let saved = ratio(size, packed, self.overhead);
        writeln!(w, "{packed:>19} {size:>19} {saved:>5.1}% (totals)")
    }
}
