//! GNU `du` text from rows (`du.c:417-450`, `print_only_size`/`print_size`), plus the one
//! size formatter `run()` uses for its `blocks` column.
//!
//! The line is `<size>\t<path>` (`<size>\t<time>\t<path>` with `--time`), terminated by a
//! newline or, with `-0`, a NUL. The path is printed raw — `du` never quotes it (compare
//! `ls`, which does). The `-c` row is a row like any other, whose `path` is `total`
//! (`du.c:449`, `_("total")` in the C locale).

use crate::args::{BlockFormat, DuArgs};
use crate::schema::DU;
use gvnix_applet_api::prelude::*;
use std::io;

/// `power_letter` (human.c:36-48): the suffix for an exponent.
const POWER_LETTER: &[u8] = b"KMGTPEZYRQ";

/// `ceil(n / block_size)`: `human_readable` with `human_ceiling`, whose enum value is 0
/// (`human.h:48`), so it is `du`'s rounding for every plain block size (pitfall 3).
pub fn scaled(f: &BlockFormat, n: u64) -> u64 {
    let b = if f.block_size == 0 {
        1024
    } else {
        f.block_size
    };
    n.div_ceil(b)
}

/// The first column: `human_readable (n, buf, human_output_opts, 1, output_block_size)`
/// (`du.c:419-425`, human.c:155-385).
///
/// * `human_autoscale` (`-h`, `--si`, `-B human-readable`) leaves `output_block_size` at
///   1, so the core's `human_size` — the same function `ls -lh` and `du -h` use — formats
///   the byte count.
/// * A plain block size is the scaled integer.
/// * A `-B` spec with no digits (`-B K`, `-B KB`, `-B KiB`) scales *and* appends the
///   suffix the block size stands for (human.c:362-380).
pub fn format_size(f: &BlockFormat, n: u64) -> String {
    if f.human.autoscale {
        return human_size(n, !f.human.base1024);
    }
    let text = scaled(f, n).to_string();
    if !f.human.si {
        return text;
    }
    let base: u64 = if f.human.base1024 { 1024 } else { 1000 };
    // human.c:365-369: the exponent the block size itself implies
    let mut exp = 0usize;
    let mut power: u64 = 1;
    while power < f.block_size {
        exp += 1;
        if exp >= POWER_LETTER.len() {
            break;
        }
        power = match power.checked_mul(base) {
            Some(p) => p,
            None => u64::MAX,
        };
    }
    let mut out = text.into_bytes();
    if exp > 0 {
        // `k` for a power of 1000, the letter otherwise (`power_letter` is the table above
        // indexed by exponent minus one: exponent 1 is the first letter)
        let c = if !f.human.base1024 && exp == 1 {
            b'k'
        } else {
            POWER_LETTER[exp - 1]
        };
        out.push(c);
    }
    if f.human.b_suffix {
        if f.human.base1024 && exp > 0 {
            out.push(b'i');
        }
        out.push(b'B');
    }
    String::from_utf8(out).unwrap_or_default() // a suffix is ASCII, the number is too
}

pub struct DuText {
    fmt: BlockFormat,
    inodes: bool,
    null: bool,
    time: Option<String>,
    tz: Tz,
}

impl DuText {
    pub fn new(a: &DuArgs) -> DuText {
        DuText {
            fmt: a.fmt,
            inodes: a.inodes,
            null: a.null,
            time: a.time.map(|_| a.time_format.clone()),
            tz: a.tz,
        }
    }
}

impl TextFormatter for DuText {
    fn row(&mut self, r: &RowRef<'_>, w: &mut TextWriter<'_>) -> io::Result<()> {
        // the value GNU prints: the inode count with `--inodes`, the byte count otherwise
        let n = if self.inodes {
            r.get(DU::INODES).as_u64().unwrap_or(0)
        } else {
            r.get(DU::SIZE).as_u64().unwrap_or(0)
        };
        // `UINTMAX_MAX` is du's own "this overflowed" marker (`du.c:420`)
        if n == u64::MAX {
            w.write_all(b"Infinity")?;
        } else {
            w.write_all(format_size(&self.fmt, n).as_bytes())?;
        }
        if let Some(fmt) = &self.time {
            // `mtime` is a `Time` value (ns since the epoch); `as_i64()` does not read one.
            // A row whose platform reported no time prints the epoch, as `du.c:429` prints
            // whatever the stat buffer left.
            let t = match r.get(DU::MTIME) {
                Value::Time(n) => *n,
                _ => 0,
            };
            w.write_all(b"\t")?;
            w.write_all(format_gnu_time(fmt, t, self.tz).as_bytes())?;
        }
        w.write_all(b"\t")?;
        match r.get(DU::PATH) {
            Value::Str(s) => w.write_all(s.as_bytes())?,
            Value::Bytes(b) => w.write_all(b)?,
            // a projected-away path is the core's rendering, not ours; nothing to print
            _ => {}
        }
        w.write_all(if self.null { b"\0" } else { b"\n" })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::Human;

    fn plain(block: u64) -> BlockFormat {
        BlockFormat {
            block_size: block,
            human: Human::default(),
        }
    }

    /// `-h`/`--si` go through the core's `human_size` (ceiling, one decimal below 10).
    #[test]
    fn human_sizes() {
        // `-h` scales by 1024 (`K`, `M`), `--si` by 1000 (`k`, `M`)
        let h = |base1024: bool| BlockFormat {
            block_size: 1,
            human: Human {
                autoscale: true,
                si: true,
                base1024,
                ..Human::default()
            },
        };
        assert_eq!(format_size(&h(true), 49152), "48K");
        assert_eq!(format_size(&h(true), 8192), "8.0K");
        assert_eq!(format_size(&h(false), 49152), "50k");
        assert_eq!(format_size(&h(false), 49152), "50k");
    }

    /// A plain block size is the ceiling of the division (pitfall 3).
    #[test]
    fn plain_block_sizes() {
        assert_eq!(format_size(&plain(1024), 49152), "48");
        assert_eq!(format_size(&plain(1024), 49153), "49");
        assert_eq!(format_size(&plain(1), 2076), "2076");
        assert_eq!(format_size(&plain(1024 * 1024), 49152), "1");
        assert_eq!(format_size(&plain(100), 2076), "21");
        assert_eq!(scaled(&plain(3000), 4096), 2);
    }

    /// `-B <suffix with no digits>` scales and prints the suffix: measured against GNU
    /// (`du -B K`, `-B KB`, `-B KiB`, `-B M`).
    #[test]
    fn block_size_named_by_a_suffix() {
        let si = |block: u64, base1024: bool, b_suffix: bool| BlockFormat {
            block_size: block,
            human: Human {
                si: true,
                base1024,
                b_suffix,
                ..Human::default()
            },
        };
        assert_eq!(format_size(&si(1024, true, false), 49152), "48K");
        assert_eq!(format_size(&si(1048576, true, false), 49152), "1M");
        assert_eq!(format_size(&si(1000, false, true), 49152), "50kB");
        assert_eq!(format_size(&si(1024, true, true), 49152), "48KiB");
        // `--inodes` resets the block size to 1 without touching the option bits, so no
        // suffix is implied (`du -B K --inodes`)
        assert_eq!(format_size(&si(1, true, false), 21), "21");
    }
}
