//! The text rendering (spec card §7): GNU's `pmap` tables, byte-identical.
//!
//! The default and `-x` formats render their data rows from the row's fields
//! ([`PmapFormatter::row`]); `-d` and `-X`/`-XX` carry fields the card's schema does not
//! (offset, device, the smaps columns), so [`crate::run`] pre-renders their lines and
//! this formatter writes them as they come, as side rows. The header line
//! (`{pid}:   {cmdline}`), the column headers and the trailers are side rows in every
//! format: with several pids the column header repeats per pid, which the formatter's
//! once-per-output [`TextFormatter::header`] hook cannot do.
//!
//! The line functions below take plain values, not a `RowRef` (as `ping` does): the unit
//! tests pin procps's exact bytes without a run.

use std::io::{self, Write};

use gvnix_applet_api::prelude::*;

use crate::args::{Format, PmapArgs};

pub struct PmapFormatter {
    format: Format,
    /// `-x`: the data rows carry `rss` and `dirty` (card §4.1), so the formatter
    /// renders them; the other formats' lines come as side rows.
    from_rows: bool,
}

impl PmapFormatter {
    pub fn new(a: &PmapArgs) -> Self {
        PmapFormatter {
            format: a.format,
            from_rows: matches!(a.format, Format::Default | Format::Extended),
        }
    }
}

/// One default-format line: `{} {:>6}K {} {}` (uu/pmap/src/pmap.rs
/// `output_default_format`), the address zero-padded to 16 hex digits.
pub fn default_line(address: u64, kbytes: u64, mode: &str, mapping: &str) -> String {
    format!(
        "{address:0>16x} {kbytes:>6}K {mode} {}",
        display_mapping(mapping)
    )
}

/// The reference's display padding for a bracketed mapping (`parse_mapping`: `"  [ stack
/// ]"`, `"  [ anon ]"`): the row's `mapping` value is the mapping without that padding
/// (job 293 nit), so the text formatter puts it back. Paths and basenames never carry
/// it, and `-X`/`-XX` data lines are side rows, never rendered here.
fn display_mapping(mapping: &str) -> String {
    if mapping.starts_with('[') {
        format!("  {mapping}")
    } else {
        mapping.to_string()
    }
}

/// One `-x` line: `{} {:>7} {:>7} {:>7} {} {}` (`output_extended_format`), the dirty
/// column the row's `Shared_Dirty + Private_Dirty`.
pub fn extended_line(
    address: u64,
    kbytes: u64,
    rss: u64,
    dirty: u64,
    mode: &str,
    mapping: &str,
) -> String {
    format!(
        "{address:0>16x} {kbytes:>7} {rss:>7} {dirty:>7} {mode} {}",
        display_mapping(mapping)
    )
}

impl TextFormatter for PmapFormatter {
    fn row(&mut self, r: &RowRef<'_>, w: &mut TextWriter<'_>) -> io::Result<()> {
        // A side row: a pre-rendered line (the header line, a column header, a trailer,
        // or the data lines of `-d`/`-X`/`-XX`).
        if r.schema().id.applet != "gvnix.pmap" {
            if let Some(Value::Str(text)) = r.get_named("text") {
                w.write_all(text.as_bytes())?;
                w.write_all(b"\n")?;
            }
            return Ok(());
        }
        if !self.from_rows {
            // `-d`/`-X`/`-XX` data rows: their lines already went out as side rows.
            return Ok(());
        }
        let u = |name: &str| r.get_named(name).and_then(Value::as_u64).unwrap_or(0);
        let s = |name: &str| {
            r.get_named(name)
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string()
        };
        let line = match self.format {
            Format::Default => default_line(u("address"), u("kbytes"), &s("mode"), &s("mapping")),
            Format::Extended => extended_line(
                u("address"),
                u("kbytes"),
                u("rss"),
                u("dirty"),
                &s("mode"),
                &s("mapping"),
            ),
            _ => return Ok(()),
        };
        w.write_all(line.as_bytes())?;
        w.write_all(b"\n")?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Card §7.1's default line, byte for byte (measured against the reference:
    /// `00005a1b86662000     20K r-x-- timeout`).
    #[test]
    fn the_default_line() {
        assert_eq!(
            default_line(0x5a1b86662000, 20, "r-x--", "timeout"),
            "00005a1b86662000     20K r-x-- timeout"
        );
        // the `[ anon ]` mapping: the row's value carries no padding, the line does.
        assert_eq!(
            default_line(0x7f7bf000, 132, "rw---", "[ anon ]"),
            "000000007f7bf000    132K rw---   [ anon ]"
        );
    }

    /// The `-x` line (card §7.5's columns), byte for byte.
    #[test]
    fn the_extended_line() {
        assert_eq!(
            extended_line(0x5a1b86662000, 20, 20, 0, "r-x--", "timeout"),
            "00005a1b86662000      20      20       0 r-x-- timeout"
        );
    }

    /// The formatter's shape: `-x` renders data rows, `-d`/`-X` leave them to side rows.
    #[test]
    fn the_formats_render_what_they_own() {
        let mk = |format: Format| PmapArgs {
            pids: vec![7],
            format,
            quiet: false,
            show_path: false,
            range_low: 0,
            range_high: u64::MAX,
            ignored_r: false,
            display: None,
        };
        assert!(matches!(
            PmapFormatter::new(&mk(Format::Default)).format,
            Format::Default
        ));
        assert!(PmapFormatter::new(&mk(Format::Extended)).from_rows);
        assert!(PmapFormatter::new(&mk(Format::Default)).from_rows);
        assert!(!PmapFormatter::new(&mk(Format::Device)).from_rows);
        assert!(!PmapFormatter::new(&mk(Format::More)).from_rows);
        assert!(!PmapFormatter::new(&mk(Format::Most)).from_rows);
    }
}
