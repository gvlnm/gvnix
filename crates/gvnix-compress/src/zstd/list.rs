//! `-l`: one row for each file, and zstd's table of them (`displayInfo`).

use super::args::Mode;
use super::{ZstdArgs, human};
use crate::packed::{PACKED, number, present};
use gvnix_applet_api::prelude::*;

/// What a `.zst` file does not have.
const NOT_HERE: [&str; 4] = ["crc", "last_size", "overhead", "blocks"];

/// The output: rows with `-l`, bytes otherwise.
pub fn describe(a: &ZstdArgs, r: &Requirements) -> Result<Described, PlanError> {
    if a.mode != Mode::List || a.show.is_some() {
        return Ok(crate::program::bytes());
    }
    present(r, &NOT_HERE, &[])
}

/// zstd's table.
pub fn formatter(a: &ZstdArgs) -> Option<Box<dyn TextFormatter>> {
    (a.mode == Mode::List && a.show.is_none()).then(|| {
        Box::new(Table {
            several: a.operands.len() > 1,
            check: true,
            size: Some(0),
            ..Table::default()
        }) as Box<dyn TextFormatter>
    })
}

#[derive(Default)]
struct Table {
    several: bool,
    files: u64,
    frames: u64,
    skips: u64,
    packed: u64,
    size: Option<u64>,
    /// Every file has one.
    check: bool,
}

fn line(frames: u64, skips: u64, packed: u64, size: Option<u64>, check: &str) -> String {
    let (n, unit) = human(packed, false);
    let mut t = format!("{:>6}  {skips:>5}  {n:>6}{unit:>4}", frames + skips);
    t.push_str(&match size {
        None => format!("{:23}", ""),
        Some(s) => {
            let (n, unit) = human(s, false);
            let ratio = match packed {
                0 => 0.0,
                p => s as f64 / p as f64,
            };
            format!("  {n:>8}{unit:>4}  {ratio:5.3}  ")
        }
    });
    format!("{t}{check:>5}  ")
}

impl TextFormatter for Table {
    fn header(&mut self, w: &mut TextWriter<'_>) -> std::io::Result<()> {
        writeln!(
            w,
            "Frames  Skips  Compressed  Uncompressed  Ratio  Check  Filename"
        )
    }

    fn row(&mut self, r: &RowRef<'_>, w: &mut TextWriter<'_>) -> std::io::Result<()> {
        let [frames, skips, packed] =
            [PACKED::MEMBERS, PACKED::SKIPS, PACKED::PACKED_SIZE].map(|f| number(r, f));
        let size = match r.get(PACKED::SIZE) {
            Value::U64(n) => Some(*n),
            _ => None,
        };
        let mut check = Vec::new();
        gvnix_applet_api::render_value(r.get(PACKED::CHECK), &mut check);
        let check = String::from_utf8_lossy(&check);
        self.files += 1;
        self.frames += frames;
        self.skips += skips;
        self.packed += packed;
        self.size = self.size.zip(size).and_then(|(a, b)| a.checked_add(b));
        self.check &= check != "None";
        w.write_all(line(frames, skips, packed, size, &check).as_bytes())?;
        let mut name = Vec::new();
        gvnix_applet_api::render_value(r.get(PACKED::ARCHIVE), &mut name);
        name.push(b'\n');
        w.write_all(&name)
    }

    fn footer(&mut self, w: &mut TextWriter<'_>) -> std::io::Result<()> {
        if !self.several {
            return Ok(());
        }
        let check = if self.check { "XXH64" } else { "" };
        writeln!(
            w,
            "{:-<65} \n{}{} files",
            "",
            line(self.frames, self.skips, self.packed, self.size, check),
            self.files
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines() {
        assert_eq!(
            line(1, 0, 19, Some(6), "XXH64"),
            "     1      0      19   B         6   B  0.316  XXH64  "
        );
        assert_eq!(
            line(1, 1, 2048, None, "None"),
            "     2      1    2.00 KiB                        None  "
        );
    }
}
