//! `-l`: one row for each file, and xz's table of them (`list.c`).

use super::XzArgs;
use super::args::Mode;
use crate::packed::{PACKED, number, present};
use gvnix_applet_api::prelude::*;

/// What an `.xz` file does not have.
const NOT_HERE: [&str; 4] = ["crc", "last_size", "overhead", "skips"];

const CHECKS: [&str; 16] = [
    "None",
    "CRC32",
    "Unknown-2",
    "Unknown-3",
    "CRC64",
    "Unknown-5",
    "Unknown-6",
    "Unknown-7",
    "Unknown-8",
    "Unknown-9",
    "SHA-256",
    "Unknown-11",
    "Unknown-12",
    "Unknown-13",
    "Unknown-14",
    "Unknown-15",
];

/// The names of the checks in `bits`.
pub fn checks(bits: u16) -> String {
    let v: Vec<&str> = (0..16)
        .filter(|i| bits & (1 << i) != 0)
        .map(|i| CHECKS[i])
        .collect();
    v.join(",")
}

/// The output: rows with `-l`, bytes otherwise.
pub fn describe(a: &XzArgs, r: &Requirements) -> Result<Described, PlanError> {
    if a.mode != Mode::List || a.show.is_some() {
        return Ok(crate::program::bytes());
    }
    present(r, &NOT_HERE, &[])
}

/// xz's table.
pub fn formatter(a: &XzArgs) -> Option<Box<dyn TextFormatter>> {
    (a.mode == Mode::List && a.show.is_none())
        .then(|| Box::new(Table::default()) as Box<dyn TextFormatter>)
}

#[derive(Default)]
struct Table {
    files: u64,
    streams: u64,
    blocks: u64,
    packed: u64,
    size: u64,
    checks: u16,
}

/// A size in the unit that leaves at most four digits before the point.
pub fn nice(n: u64) -> String {
    if n < 10_000 {
        return format!("{n} B");
    }
    let mut d = n as f64;
    let mut unit = "";
    for u in ["KiB", "MiB", "GiB", "TiB"] {
        d /= 1024.0;
        unit = u;
        if d <= 9999.9 {
            break;
        }
    }
    format!("{d:.1} {unit}")
}

fn ratio(packed: u64, size: u64) -> String {
    let r = packed as f64 / size as f64;
    if size == 0 || r > 9.999 {
        return "---".into();
    }
    format!("{r:.3}")
}

fn line(streams: u64, blocks: u64, packed: u64, size: u64, checks: &str) -> String {
    format!(
        "{streams:>5} {blocks:>7}  {:>11}  {:>11}  {:>5}  {checks:<7} ",
        nice(packed),
        nice(size),
        ratio(packed, size)
    )
}

impl TextFormatter for Table {
    fn header(&mut self, _: &mut TextWriter<'_>) -> std::io::Result<()> {
        Ok(())
    }

    fn row(&mut self, r: &RowRef<'_>, w: &mut TextWriter<'_>) -> std::io::Result<()> {
        // no heading for no files
        if self.files == 0 {
            writeln!(
                w,
                "Strms  Blocks   Compressed Uncompressed  Ratio  Check   Filename"
            )?;
        }
        let [streams, blocks, packed, size] = [
            PACKED::MEMBERS,
            PACKED::BLOCKS,
            PACKED::PACKED_SIZE,
            PACKED::SIZE,
        ]
        .map(|f| number(r, f));
        let mut names = Vec::new();
        gvnix_applet_api::render_value(r.get(PACKED::CHECK), &mut names);
        let names = String::from_utf8_lossy(&names);
        self.files += 1;
        self.streams += streams;
        self.blocks += blocks;
        self.packed += packed;
        self.size += size;
        for n in names.split(',') {
            if let Some(i) = CHECKS.iter().position(|c| *c == n) {
                self.checks |= 1 << i;
            }
        }
        w.write_all(line(streams, blocks, packed, size, &names).as_bytes())?;
        let mut name = Vec::new();
        gvnix_applet_api::render_value(r.get(PACKED::ARCHIVE), &mut name);
        name.push(b'\n');
        w.write_all(&name)
    }

    fn footer(&mut self, w: &mut TextWriter<'_>) -> std::io::Result<()> {
        if self.files < 2 {
            return Ok(());
        }
        let l = line(
            self.streams,
            self.blocks,
            self.packed,
            self.size,
            &checks(self.checks),
        );
        writeln!(w, "{:-<79}\n{l}{} files", "", self.files)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_and_ratios() {
        for (n, want) in [
            (0, "0 B"),
            (9999, "9999 B"),
            (10_000, "9.8 KiB"),
            (1_288_895, "1258.7 KiB"),
            (10_239_999, "9.8 MiB"),
            (11_000_000, "10.5 MiB"),
            (200 << 30, "200.0 GiB"),
            (u64::MAX, "16777216.0 TiB"),
        ] {
            assert_eq!(nice(n), want);
        }
        assert_eq!(ratio(64, 6), "---");
        assert_eq!(ratio(32, 0), "---");
        assert_eq!(ratio(64, 64), "1.000");
        assert_eq!(checks(1 | 1 << 4), "None,CRC64");
    }
}
