//! The numbers: GNU's size scaling, its `Use%`/`IUse%`, and the unit in the header.
//!
//! Fresh code (UPSTREAM.md records why): the shapes here are gnulib's `human_readable`
//! (`lib/human.c:155-370`) and `df.c`'s use of it (`df.c:577-614`, `df.c:865-896`,
//! `df.c:941-976`, `df.c:1186-1215`). uutils' `df` has its own versions of both
//! (`src/uu/df/src/blocks.rs`, `table.rs`), and they differ: see UPSTREAM.md.
//!
//! The values are computed from **bytes**, which is what `coreutils.df@1` carries: the row
//! already holds `blocks * block_size`, so `human_readable (n, opts, input_units,
//! output_units)` becomes `human_readable (bytes, opts, 1, output_units)` — the same number
//! whenever the multiplication does not overflow `u64`, which is also where C's `uintmax_t`
//! would wrap (the row's bytes are the wrapping product, as GNU's is).

use crate::args::BlockSize;
use gvnix_applet_api::prelude::*;

/// `known_value` (`df.c:865-873`): what the file system does not report.
pub const UNKNOWN: u64 = u64::MAX;

/// `known_value (n)` (`df.c:865-873`): `UINTMAX_MAX` and `UINTMAX_MAX - 1` mean unknown.
pub fn known(n: u64) -> bool {
    n < UNKNOWN - 1
}

/// `df -h`/`-H`: `human_size` is the core's port of gnulib's autoscale path (04 §helpers).
///
/// With `-h`, `base_1024` is set (`df.c:1606-1609`); `-H` leaves the base at 1000.
pub fn human(bytes: u64, base_1024: bool) -> String {
    human_size(bytes, !base_1024)
}

/// A size in bytes scaled to the output block size and printed: `human_readable` with no
/// `human_autoscale` (gnulib `human.c:196-232, 327-335`).
///
/// Every path of that function is a rounding-up division by the output block size, which is
/// what `df` asks for (`human_ceiling`, `human.h:47`): the exact path multiplies by an
/// integer, the divisible path rounds the remainder up, and the floating-point fallback is
/// `ceil` too. So one expression covers them; where GNU falls back on `long double`
/// (`human.c:236-245`) an over-large product is a hair off, as GNU's own comment says.
pub fn scaled(bytes: u64, b: &BlockSize) -> String {
    let n = if b.bytes == 0 {
        0u128
    } else {
        (bytes as u128).div_ceil(b.bytes as u128)
    };
    if !b.si {
        return n.to_string();
    }
    // `human.c:345-367` with `human_SI` and no `human_autoscale`: the unit of the printed
    // number is the block size itself, spelled out — `df -B KiB /dev` gives `65536KiB`.
    // `human.c:349-352` counts how often the base fits into `to_block_size`.
    const LETTERS: &[u8] = b"KMGTPEZY";
    let base: u64 = if b.base_1024 { 1024 } else { 1000 };
    let mut exponent = 0usize;
    let mut power: u64 = 1;
    while power < b.bytes {
        exponent += 1;
        if exponent == LETTERS.len() {
            break;
        }
        power = power.saturating_mul(base);
    }
    with_suffix(n.to_string(), exponent, b.base_1024, b.want_b, LETTERS)
}

/// The unit label in the `size` column's header, for `header_mode` `DEFAULT`/`OUTPUT`
/// (`df.c:575-604`): `human_readable (output_block_size, human_suppress_point_zero |
/// human_autoscale | human_SI | (human_output_opts & (human_group_digits | human_base_1024
/// | human_B)), 1, 1)`.
pub fn header_unit(b: &BlockSize) -> String {
    // df.c:585-600: prefer the base that makes the value more exact. Both flags are true
    // only for a size divisible by 1000 and 1024 over and over, and then the bits the
    // `-B` specification set decide, as in GNU.
    let mut d1000;
    let mut d1024;
    let (mut q1000, mut q1024) = (b.bytes, b.bytes);
    loop {
        d1000 = q1000 % 1000 == 0;
        q1000 /= 1000;
        d1024 = q1024 % 1024 == 0;
        q1024 /= 1024;
        if !(d1000 && d1024) {
            break;
        }
    }
    let mut base_1024 = b.base_1024;
    let mut want_b = b.want_b;
    if !d1000 && d1024 {
        base_1024 = true;
    }
    if !d1024 && d1000 {
        base_1024 = false;
    }
    if !base_1024 {
        want_b = true;
    }
    autoscale(b.bytes, base_1024, want_b, true)
}

/// `human_readable` with `human_autoscale | human_SI` (`human.c:280-370`), written out for
/// the header only — `-h`/`-H` values go through the core's `human_size`.
///
/// `suppress_point_zero` is `human_suppress_point_zero` (`human.c:318`): `1kB`, not
/// `1.0kB`; `want_b` is `human_B`: the suffix ends in `B` (`kB`) or `iB` (`KiB`).
fn autoscale(n: u64, base_1024: bool, want_b: bool, suppress_point_zero: bool) -> String {
    let base: u64 = if base_1024 { 1024 } else { 1000 };
    const LETTERS: &[u8] = b"KMGTPEZY";
    let mut amt = n;
    let mut tenths: u64 = 0;
    let mut rounding: u64 = 0;
    let mut exponent = 0usize;
    if base <= amt {
        loop {
            let r10 = (amt % base) * 10 + tenths;
            let r2 = (r10 % base) * 2 + (rounding >> 1);
            amt /= base;
            tenths = r10 / base;
            rounding = if r2 < base {
                u64::from(r2 + rounding != 0)
            } else {
                2 + u64::from(base < r2 + rounding)
            };
            exponent += 1;
            if base > amt || exponent >= LETTERS.len() {
                break;
            }
        }
        if amt < 10 && rounding > 0 {
            // `human_ceiling` (`human.c:300-306`)
            tenths += 1;
            rounding = 0;
            if tenths == 10 {
                amt += 1;
                tenths = 0;
            }
        }
        let show_decimal = amt < 10 && (tenths != 0 || !suppress_point_zero);
        if show_decimal {
            let mut s = amt.to_string();
            s.push('.');
            s.push(char::from(b'0' + tenths as u8));
            return with_suffix(s, exponent, base_1024, want_b, LETTERS);
        }
    }
    if rounding + tenths > 0 {
        // `human.c:327-335`: the last tenth rounds the whole value up.
        amt += 1;
        if amt == base && exponent < LETTERS.len() {
            exponent += 1;
            let mut s = "1".to_string();
            if !suppress_point_zero {
                s.push_str(".0");
            }
            return with_suffix(s, exponent, base_1024, want_b, LETTERS);
        }
    }
    with_suffix(amt.to_string(), exponent, base_1024, want_b, LETTERS)
}

/// The `human_SI` suffix (`human.c:344-367`).
fn with_suffix(
    mut s: String,
    exponent: usize,
    base_1024: bool,
    want_b: bool,
    letters: &[u8],
) -> String {
    if exponent > 0 {
        // `k` only for SI at exponent 1; `K` for the 1024 base.
        s.push(if !base_1024 && exponent == 1 {
            'k'
        } else {
            char::from(letters[exponent - 1])
        });
    }
    if want_b {
        if base_1024 && exponent > 0 {
            s.push('i');
        }
        s.push('B');
    }
    s
}

/// `get_field_values`' and the table printer's percentage (`df.c:1186-1215`): the ratio of
/// `used` to `used + available`, rounded **up** (pitfall 2), from the values in the file
/// system's own units — never from the printed, rounded ones.
///
/// `None` is GNU's `-`: an unknown value, or a total of zero to divide by.
pub fn percentage(used: u64, available: u64) -> Option<u64> {
    if !known(used) || !known(available) {
        return None;
    }
    let total = (used as u128) + (available as u128);
    if total == 0 {
        return None;
    }
    let u100 = (used as u128) * 100;
    // `u100 / total + (u100 % total != 0)`, the integer ceiling of df.c:1200-1203.
    Some((u100.div_ceil(total)) as u64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::BlockSize;

    /// The unit a command line asks for, exactly as `args` computes it.
    fn bs(argv: &[&str]) -> BlockSize {
        crate::args::parsed(argv, &[]).expect("parses").block
    }

    #[test]
    fn what_the_file_system_does_not_report() {
        // `known_value` (df.c:865-873): UINTMAX_MAX and UINTMAX_MAX - 1 are "unknown".
        assert!(!known(u64::MAX));
        assert!(!known(u64::MAX - 1));
        assert!(known(u64::MAX - 2));
        assert!(known(0));
    }

    #[test]
    fn the_header_unit_of_every_block_size_the_reference_prints() {
        // Each row here was read off `cargo xtask gnu-run df -- -B<SIZE> --output=size`,
        // which prints `<unit>-blocks`; `header_unit` is the `<unit>` part.
        for (spec, unit) in [
            ("1", "1B"),
            ("512", "512B"),
            ("1000", "1kB"),
            ("1024", "1K"),
            ("1023", "1.1kB"),
            ("128000", "128kB"),
            ("1048576", "1M"),
            ("1099511627776", "1T"),
            ("1000000000000", "1TB"),
            ("1152921504606846976", "1E"),
            ("12297829382473034410", "13EB"),
            ("4096", "4K"),
            ("0x1000", "4K"),
            ("2048", "2K"),
            // A bare unit: the default size with the unit's own spelling (human.c:437-446).
            ("K", "1K"),
            ("KiB", "1KiB"),
            ("KB", "1kB"),
            ("M", "1M"),
        ] {
            assert_eq!(header_unit(&bs(&["-B", spec])), unit, "-B{spec}");
        }
        // The default. (`-P`'s `1024-blocks` header is built by the POSIX header mode in
        // `text.rs`, not here: `header_unit` is the `DEFAULT`/`OUTPUT` path of df.c:575-604.)
        assert_eq!(header_unit(&bs(&[])), "1K");
    }

    #[test]
    fn sizes_round_up_to_the_whole_block() {
        // `human_ceiling` (`df.c:869-871`, human.h): every path of `human_readable` with
        // no autoscale divides up.
        assert_eq!(scaled(4096, &bs(&["-B", "1024"])), "4");
        assert_eq!(scaled(1024, &bs(&["-B", "1024"])), "1");
        assert_eq!(scaled(1, &bs(&["-B", "1024"])), "1");
        assert_eq!(scaled(0, &bs(&["-B", "1024"])), "0");
        assert_eq!(scaled(1023, &bs(&["-B", "512"])), "2");
        assert_eq!(scaled(67108864, &bs(&["-B", "1024"])), "65536");
        // A specification whose unit is spelled out spells it out in the value too; the
        // matrix in tests/gnu-diff.yaml compares these forms with GNU row by row.
        assert_eq!(scaled(67108864, &bs(&["-B", "KiB"])), "65536KiB");
        // …and not at all once a digit is in the specification (`human.c:437-446` sets the
        // SI bits only for a bare unit); `df -B 1KB` prints the plain number, which the
        // `tests/gnu-diff.yaml` row `["-B", "1KB", "/dev"]` compares with GNU.
        assert_eq!(scaled(67108864, &bs(&["-B", "1KB"])), "67109");
    }

    #[test]
    fn human_sizes_are_gnulib_s() {
        // `-h`: `human_readable (n, human_autoscale | human_SI | human_base_1024)`, which
        // is what `numfmt --to=iec` of GNU coreutils 9.4 computes. Every expected string
        // below was read from `numfmt --to=iec N` on the same version.
        for (n, want) in [
            (0, "0"),
            (1, "1"),
            (1023, "1023"),
            (1024, "1.0K"),
            (1535, "1.5K"),
            (1536, "1.5K"),
            (10485759, "10M"),
            (10485760, "10M"),
            (1073741823, "1.0G"),
            (1099511627775, "1.0T"),
            (12204687746391550, "11P"),
        ] {
            assert_eq!(human(n, true), want, "-h {n}");
        }
        // `-H` is the same with base 1000, and human.c:376 spells the first power `k`.
        assert_eq!(human(1000, false), "1.0k");
        assert_eq!(human(1023, false), "1.1k");
        assert_eq!(human(1000000, false), "1.0M");
        assert_eq!(human(1100000, false), "1.1M");
    }

    #[test]
    fn the_percentage_is_the_ceiling_of_used_over_the_total() {
        // Spec card §7 pitfall 2: `df` rounds the percentage *up*, and never from the
        // rounded numbers that are printed.
        assert_eq!(percentage(0, 100), Some(0));
        assert_eq!(percentage(50, 50), Some(50));
        assert_eq!(percentage(1, 99), Some(1));
        assert_eq!(percentage(2, 97), Some(3)); // 2.02 % → 3 %
        assert_eq!(percentage(99, 1), Some(99));
        assert_eq!(percentage(100, 0), Some(100));
        // `-` where there is nothing to divide by or the file system does not say.
        assert_eq!(percentage(0, 0), None);
        assert_eq!(percentage(u64::MAX, 10), None);
        assert_eq!(percentage(10, u64::MAX - 1), None);
    }
}
