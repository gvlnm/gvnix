//! Size and duration literals (02 §5): `1K`/`1M`/`1G`/`1T` are powers of 1024 (the GNU
//! convention), `1KB`/`1MB`/`1GB` powers of 1000; `500ms`, `30s`, `15m`, `12h`, `7d`, `2w`.
//! Written as a number followed directly by the unit. `M` is mebibytes and `m` minutes.

const NS: i64 = 1;
const US: i64 = 1_000;
const MS: i64 = 1_000_000;
const S: i64 = 1_000_000_000;
const MIN: i64 = 60 * S;
const H: i64 = 60 * MIN;
const D: i64 = 24 * H;
const W: i64 = 7 * D;

/// Bytes per unit of a size suffix.
pub fn size_unit(suffix: &str) -> Option<u64> {
    let k: u64 = 1024;
    Some(match suffix {
        "K" | "k" | "KiB" => k,
        "M" | "MiB" => k.pow(2),
        "G" | "GiB" => k.pow(3),
        "T" | "TiB" => k.pow(4),
        "P" | "PiB" => k.pow(5),
        "E" | "EiB" => k.pow(6),
        "KB" | "kB" => 1000,
        "MB" => 1000u64.pow(2),
        "GB" => 1000u64.pow(3),
        "TB" => 1000u64.pow(4),
        "PB" => 1000u64.pow(5),
        "EB" => 1000u64.pow(6),
        _ => return None,
    })
}

/// Nanoseconds per unit of a duration suffix.
pub fn dur_unit(suffix: &str) -> Option<i64> {
    Some(match suffix {
        "ns" => NS,
        "us" => US,
        "ms" => MS,
        "s" => S,
        "m" => MIN,
        "h" => H,
        "d" => D,
        "w" => W,
        _ => return None,
    })
}

/// A size literal: `number × unit` bytes. The result must be a whole number of bytes that
/// fits in 64 bits.
pub fn size(number: &str, suffix: &str) -> Result<u64, String> {
    let unit = size_unit(suffix).ok_or_else(|| format!("unknown size unit '{suffix}'"))?;
    let bad = || format!("size {number}{suffix} is out of range");
    if let Ok(n) = number.parse::<u64>() {
        return n.checked_mul(unit).ok_or_else(bad);
    }
    let x: f64 = number
        .parse()
        .map_err(|_| format!("invalid number '{number}'"))?;
    let v = x * unit as f64;
    if !(0.0..1.8446744073709552e19).contains(&v) {
        return Err(bad());
    }
    if v.fract() != 0.0 {
        return Err(format!(
            "size {number}{suffix} is not a whole number of bytes"
        ));
    }
    Ok(v as u64)
}

/// A duration literal in nanoseconds.
pub fn dur(number: &str, suffix: &str) -> Result<i64, String> {
    let unit = dur_unit(suffix).ok_or_else(|| format!("unknown duration unit '{suffix}'"))?;
    let bad = || format!("duration {number}{suffix} is out of range");
    if let Ok(n) = number.parse::<i64>() {
        return n.checked_mul(unit).ok_or_else(bad);
    }
    let x: f64 = number
        .parse()
        .map_err(|_| format!("invalid number '{number}'"))?;
    let v = x * unit as f64;
    if !(-9.2e18..9.2e18).contains(&v) {
        return Err(bad());
    }
    Ok(v as i64)
}

/// The shortest literal for `ns` nanoseconds, e.g. `7d`, `90m`, `1500ms`.
pub fn dur_sql(ns: i64) -> String {
    for (unit, name) in [
        (W, "w"),
        (D, "d"),
        (H, "h"),
        (MIN, "m"),
        (S, "s"),
        (MS, "ms"),
        (US, "us"),
    ] {
        if ns != 0 && ns % unit == 0 {
            return format!("{}{name}", ns / unit);
        }
    }
    format!("{ns}ns")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binary_and_decimal_sizes() {
        assert_eq!(size("1", "K"), Ok(1024));
        assert_eq!(size("1", "k"), Ok(1024));
        assert_eq!(size("1", "M"), Ok(1 << 20));
        assert_eq!(size("2", "G"), Ok(2 << 30));
        assert_eq!(size("1", "T"), Ok(1 << 40));
        assert_eq!(size("1", "KB"), Ok(1000));
        assert_eq!(size("3", "MB"), Ok(3_000_000));
        assert_eq!(size("1", "GB"), Ok(1_000_000_000));
        assert_eq!(size("1", "MiB"), Ok(1 << 20));
        assert_eq!(size("1.5", "K"), Ok(1536));
        assert_eq!(size("0.5", "M"), Ok(512 * 1024));
    }

    #[test]
    fn size_errors() {
        assert!(size("1", "X").unwrap_err().contains("unknown size unit"));
        assert!(size("16", "E").unwrap_err().contains("out of range"));
        assert!(size("1.0001", "K").unwrap_err().contains("whole number"));
        assert!(size("1", "m").is_err(), "m is minutes, not a size");
    }

    #[test]
    fn durations() {
        assert_eq!(dur("500", "ms"), Ok(500 * MS));
        assert_eq!(dur("30", "s"), Ok(30 * S));
        assert_eq!(dur("15", "m"), Ok(15 * MIN));
        assert_eq!(dur("12", "h"), Ok(12 * H));
        assert_eq!(dur("7", "d"), Ok(7 * D));
        assert_eq!(dur("2", "w"), Ok(14 * D));
        assert_eq!(dur("1.5", "h"), Ok(90 * MIN));
        assert_eq!(dur("3", "us"), Ok(3000));
        assert_eq!(dur("3", "ns"), Ok(3));
        assert!(dur("1", "M").is_err(), "M is a size, not a duration");
        assert!(dur("99999999999", "w").unwrap_err().contains("range"));
    }

    #[test]
    fn duration_text() {
        assert_eq!(dur_sql(7 * D), "1w");
        assert_eq!(dur_sql(3 * D), "3d");
        assert_eq!(dur_sql(90 * MIN), "90m");
        assert_eq!(dur_sql(1500 * MS), "1500ms");
        assert_eq!(dur_sql(0), "0ns");
        assert_eq!(dur_sql(-2 * H), "-2h");
    }
}
