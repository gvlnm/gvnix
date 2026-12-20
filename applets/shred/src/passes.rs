// Fresh port of the GNU coreutils 9.4 pass engine — the card's `gnu_ref` (approach 4 of
// playbook §1.1: upstream uutils schedules passes and consumes the random source
// differently, proven with `cargo xtask gnu-run`; see UPSTREAM.md for the evidence).
// Everything here follows coreutils-9.4 `src/shred.c` and the gnulib modules it uses
// (`lib/randint.c`, `lib/randread.c`) as closely as Rust allows; deviations are marked
// `// gvnix:`.

use std::io;
use std::io::Read as _;

use gvnix_applet_api::fs::ReadHandle;
use gvnix_applet_api::prelude::*;

// gnu: coreutils-9.4 src/shred.c:677-690 (`patterns[]`)
/// GNU's `patterns[]` table, as groups. A negative `k` in C means *k* random passes; a
/// positive `k` is followed by *k* pattern values. The C table ends with a `0` that
/// restarts the walk; [`Group`]s express that with the cycle in [`genpattern`].
pub enum Group {
    /// `-k` in C: *k* random passes.
    Rand(usize),
    /// `k, v1...vk` in C: a block of *k* pattern values.
    Block(&'static [i32]),
}

// gnu: coreutils-9.4 src/shred.c:677-690
/// The pattern table, verbatim (the 5-bit and 6-bit blocks carry GNU's `0x1000` flag,
/// which inverts the first bit of every sector — [`fillpattern`] applies it).
pub const PATTERNS: &[Group] = &[
    Group::Rand(2),
    Group::Block(&[0x000, 0xFFF]),
    Group::Block(&[0x555, 0xAAA]),
    Group::Rand(1),
    Group::Block(&[0x249, 0x492, 0x6DB, 0x924, 0xB6D, 0xDB6]),
    Group::Block(&[
        0x111, 0x222, 0x333, 0x444, 0x666, 0x777, 0x888, 0x999, 0xBBB, 0xCCC, 0xDDD, 0xEEE,
    ]),
    Group::Rand(1),
    Group::Block(&[
        0x1000, 0x1249, 0x1492, 0x16DB, 0x1924, 0x1B6D, 0x1DB6, 0x1FFF,
    ]),
    Group::Block(&[
        0x1111, 0x1222, 0x1333, 0x1444, 0x1555, 0x1666, 0x1777, 0x1888, 0x1999, 0x1AAA, 0x1BBB,
        0x1CCC, 0x1DDD, 0x1EEE,
    ]),
    Group::Rand(1),
];

// gnu: coreutils-9.4 src/shred.c:107-108 (`SECTOR_SIZE`, `SECTOR_MASK`)
pub const SECTOR_SIZE: usize = 512;

// gnu: coreutils-9.4 src/shred.c:411-412 (`PERIODIC_OUTPUT_SIZE`,
// `NONPERIODIC_OUTPUT_SIZE`)
pub const PERIODIC_OUTPUT_SIZE: usize = 60 * 1024;
pub const NONPERIODIC_OUTPUT_SIZE: usize = 64 * 1024;

/// GNU's `output_size`: the periodic patterns (whose 3-byte cell repeats with period
/// dividing 512) get 60 KiB, the rest 64 KiB. Both are multiples of 3 and of
/// [`SECTOR_SIZE`], as GNU's `static_assert`s require.
pub fn output_size(kind: i32) -> usize {
    if periodic_pattern(kind) {
        PERIODIC_OUTPUT_SIZE
    } else {
        NONPERIODIC_OUTPUT_SIZE
    }
}

/// GNU's `FILLPATTERN_SIZE`: `((output_size + 2) / 3) * 3`, a multiple of 3.
pub fn fillpattern_len(kind: i32) -> usize {
    let out = output_size(kind);
    out.div_ceil(3) * 3
}

// gnu: coreutils-9.4 src/shred.c:224-238 (`periodic_pattern`)
/// Whether a pattern's 3-byte cell differs byte to byte (so the buffer is not a plain
/// repetition of one byte).
pub fn periodic_pattern(kind: i32) -> bool {
    if kind <= 0 {
        return false;
    }
    let mut bits = (kind & 0xfff) as u32;
    bits |= bits << 12;
    let r0 = ((bits >> 4) & 255) as u8;
    let r1 = ((bits >> 8) & 255) as u8;
    let r2 = (bits & 255) as u8;
    (r0 != r1) || (r0 != r2)
}

// gnu: coreutils-9.4 src/shred.c:247-268 (`fillpattern`)
/// Fill `buf` (at least 3 bytes, any length) with the pattern: the 3-byte cell, doubled
/// until it covers `buf`, and — for the `0x1000`-flagged 5-bit patterns — the first bit
/// of every 512-byte sector inverted.
pub fn fillpattern(kind: i32, buf: &mut [u8]) {
    debug_assert!(buf.len() >= 3);
    let mut bits = (kind & 0xfff) as u32;
    bits |= bits << 12;
    buf[0] = ((bits >> 4) & 255) as u8;
    buf[1] = ((bits >> 8) & 255) as u8;
    buf[2] = (bits & 255) as u8;
    let mut i = 3;
    while i <= buf.len() / 2 {
        let (done, rest) = buf.split_at_mut(i);
        rest[..i].copy_from_slice(&done[..i]);
        i *= 2;
    }
    if i < buf.len() {
        // GNU copies `size - i` bytes from r[0]; after the loop i > size/2, so that many
        // bytes of the doubled prefix exist.
        let (done, rest) = buf.split_at_mut(i);
        rest.copy_from_slice(&done[..rest.len()]);
    }
    if kind & 0x1000 != 0 {
        let mut j = 0;
        while j < buf.len() {
            buf[j] ^= 0x80;
            j += SECTOR_SIZE;
        }
    }
}

// gnu: coreutils-9.4 src/shred.c:273-277 (`passname`, `PASS_NAME_SIZE`)
/// The `-v` name of a pass: the pattern's first three bytes as hex, or `random`.
pub fn passname(data: Option<&[u8]>) -> String {
    match data {
        Some(d) => format!("{:02x}{:02x}{:02x}", d[0], d[1], d[2]),
        None => String::from("random"),
    }
}

// gnu: coreutils-9.4 src/shred.c:979-981 (`nameset[]`)
/// The characters obfuscated file names are built from — a safe universal set.
pub const NAMESET: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ_.";

// gnu: coreutils-9.4 src/shred.c:987-1008 (`incname`)
/// Increment `name` as a big-endian base-64 number over [`NAMESET`]. Returns `false`
/// when the whole name is already at its greatest value and wraps.
pub fn incname(name: &mut [u8]) -> bool {
    let mut len = name.len();
    while len > 0 {
        len -= 1;
        let c = name[len];
        // gnu: `incname` guards `index (nameset, c)` with `if (pos)` (coreutils-9.4
        // `shred.c:992-1003`): a byte outside NAMESET is skipped as-is, so no byte can
        // make this loop fail. `wipename` only ever hands us pure-NAMESET bytes anyway
        // (memset to `nameset[0]` before the first increment).
        let Some(pos) = NAMESET.iter().position(|&x| x == c) else {
            continue;
        };
        if pos + 1 < NAMESET.len() {
            name[len] = NAMESET[pos + 1];
            return true;
        }
        name[len] = NAMESET[0];
    }
    false
}

// gnu: coreutils-9.4 src/shred.c:700-830 (`genpattern`)
/// Schedule `num` passes: [`PATTERNS`] walked from the top, random-pass blocks and
/// pattern groups interleaved, then the random passes scattered evenly (one at the
/// beginning, one at the end) by a Bresenham/DDA line of slope `(randpasses-1)/(num-1)`,
/// shuffling the pattern passes with [`RandInt::choose`]. `-1` marks a random pass.
pub fn genpattern(num: usize, rand: &mut RandInt<'_>) -> io::Result<Vec<i32>> {
    let mut dest = vec![0i32; num];
    if num == 0 {
        return Ok(dest);
    }

    // Stage 1: choose the passes to use.
    let mut randpasses = 0usize;
    let mut d = 0usize; // destination for generated pass list
    let mut n = num; // passes remaining to fill
    let mut p = 0usize; // group index (the C table's terminating 0 restarts the walk)
    loop {
        let g = &PATTERNS[p % PATTERNS.len()];
        p += 1;
        match g {
            Group::Rand(k) => {
                if *k >= n {
                    randpasses += n;
                    break;
                }
                randpasses += *k;
                n -= *k;
            }
            Group::Block(vals) => {
                let k = vals.len();
                if k <= n {
                    // Full block of patterns.
                    dest[d..d + k].copy_from_slice(vals);
                    d += k;
                    n -= k;
                } else if n < 2 || 3 * n < k {
                    // Finish with random.
                    randpasses += n;
                    break;
                } else {
                    // Pad out with n of the k available.
                    let mut k = k;
                    let mut pi = 0;
                    loop {
                        if n == k || rand.choose(k as u64)? < n as u64 {
                            dest[d] = vals[pi];
                            d += 1;
                            n -= 1;
                        }
                        pi += 1;
                        k -= 1;
                        if n == 0 {
                            break;
                        }
                    }
                    break;
                }
            }
        }
    }
    let mut top = num - randpasses; // top of initialized data

    // Stage 2: scatter the random passes. `randpasses--` to speed up later math; the
    // accumulator counts down with a positive slope.
    let slope = randpasses - 1; // gnu: randpasses >= 1 (the table starts with Rand(2))
    let mut accum = slope;
    for n in 0..num {
        if accum <= slope {
            accum += num - 1;
            dest[top] = dest[n];
            dest[n] = -1;
            top += 1;
        } else {
            let swap = n + rand.choose((top - n) as u64)? as usize;
            dest.swap(n, swap);
        }
        accum -= slope;
    }
    debug_assert_eq!(top, num);
    Ok(dest)
}

// gnu: gnulib lib/randint.h:50 (`randint_choose`) + lib/randint.c (`randint_genmax`,
// `shift_left`, `randint_source`)
/// One bounded random generator over a shared [`RandRead`] source, buffering undelivered
/// randomness exactly as gnulib's `randint_source` does (`randnum`/`randmax` invariant:
/// `randnum <= randmax`).
pub struct RandInt<'a> {
    source: &'a mut RandRead,
    randnum: u64,
    randmax: u64,
}

impl<'a> RandInt<'a> {
    /// gnulib: `randint_new` — no buffered randomness to start.
    pub fn new(source: &'a mut RandRead) -> Self {
        RandInt {
            source,
            randnum: 0,
            randmax: 0,
        }
    }

    /// gnulib: `randint_choose (s, choices)` = `randint_genmax (s, choices - 1)`.
    pub fn choose(&mut self, choices: u64) -> io::Result<u64> {
        self.genmax(choices - 1)
    }

    // gnu: gnulib lib/randint.c (`randint_genmax`)
    /// A uniform value in `0..=genmax`, pulling bytes from the source as needed and
    /// discarding out-of-range draws (the rejection loop may lose up to `CHAR_BIT` bits,
    /// as gnulib's comment says — not worth the hassle, since `genmax` is small here).
    fn genmax(&mut self, genmax: u64) -> io::Result<u64> {
        let choices = genmax + 1;
        loop {
            if self.randmax < genmax {
                // How many input bytes will be needed, and read the bytes.
                let mut i = 0usize;
                let mut rmax = self.randmax;
                let mut buf = [0u8; 8];
                loop {
                    rmax = rmax.wrapping_shl(8) + 255;
                    i += 1;
                    if rmax >= genmax {
                        break;
                    }
                }
                self.source.read(&mut buf[..i])?;

                // Append random bytes to randnum and 255 to randmax until randmax is no
                // less than genmax.
                let mut j = 0usize;
                loop {
                    self.randnum = self.randnum.wrapping_shl(8) + u64::from(buf[j]);
                    self.randmax = self.randmax.wrapping_shl(8) + 255;
                    j += 1;
                    if self.randmax >= genmax {
                        break;
                    }
                }
            }

            if self.randmax == genmax {
                // Consume all the randomness.
                let r = self.randnum;
                self.randnum = 0;
                self.randmax = 0;
                return Ok(r);
            } else {
                // Take randnum modulo choices; discard out-of-range draws, retaining the
                // randomness of the discarded range for the next attempt.
                let excess_choices = self.randmax - genmax;
                let unusable_choices = excess_choices % choices;
                let last_usable_choice = self.randmax - unusable_choices;
                let reduced_randnum = self.randnum % choices;

                if self.randnum <= last_usable_choice {
                    self.randnum /= choices;
                    self.randmax = excess_choices / choices;
                    return Ok(reduced_randnum);
                }

                self.randnum = reduced_randnum;
                // gvnix: gnulib computes `unusable_choices - 1`, which wraps to
                // UINTMAX_MAX when unusable_choices is 0; the loop still terminates
                // (randnum divides by choices each round). wrapping_sub keeps that.
                self.randmax = unusable_choices.wrapping_sub(1);
            }
        }
    }
}

// gnu: gnulib lib/randread.c (`randread_source`, `randread`)
/// The random byte source: `--random-source=FILE` opens it once and reads it
/// sequentially (GNU keeps one `FILE*` and the position carries across all operands and
/// passes), or the built-in source. GNU seeds its built-in ISAAC from `getrandom`;
// gvnix: the built-in source is gvnix's `Rng` (os-seeded). The byte stream differs from
/// GNU's ISAAC output, but neither is reproducible run to run, so no observable
/// behaviour depends on it (the `-v` pass sequence with the built-in source is
/// nondeterministic under GNU too).
pub enum RandRead {
    /// `--random-source=FILE`: one handle, read sequentially. A short read at the end is
    /// `UnexpectedEof` (GNU: `end of file`); a read error keeps its `io::Error` (GNU:
    /// `read error: <strerror>`).
    File(ReadHandle),
    /// No `--random-source`: gvnix's os-seeded `Rng` in place of GNU's ISAAC.
    Builtin(Rng),
}

impl RandRead {
    // gnu: gnulib lib/randread.c (`readsource`): fill `buf` completely or fail.
    /// Read exactly `buf.len()` bytes, or fail: `UnexpectedEof` on a short read (GNU:
    /// `errno == 0` → `end of file`), the `io::Error` itself otherwise (GNU:
    /// `read error`).
    pub fn read(&mut self, buf: &mut [u8]) -> io::Result<()> {
        match self {
            RandRead::File(h) => {
                let mut filled = 0;
                while filled < buf.len() {
                    match h.read(&mut buf[filled..]) {
                        Ok(0) => {
                            return Err(io::Error::new(
                                io::ErrorKind::UnexpectedEof,
                                "end of file",
                            ));
                        }
                        Ok(n) => filled += n,
                        Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                        Err(e) => return Err(e),
                    }
                }
                Ok(())
            }
            RandRead::Builtin(rng) => {
                let mut off = 0;
                while off < buf.len() {
                    let w = (buf.len() - off).min(8);
                    let mut chunk = [0u8; 8];
                    chunk[..w].copy_from_slice(&rng.next_u64().to_le_bytes()[..w]);
                    buf[off..off + w].copy_from_slice(&chunk[..w]);
                    off += w;
                }
                Ok(())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The pass shapes GNU prints for `-n 7` and `-n 20` with a fixed source (measured):
    /// random first and last, patterns from the table in between. With a source of all
    /// 0x55 bytes, `choose` always yields 0x55... values; the exact sequence depends on
    /// the rejection loop, so here we only assert the invariants GNU's design comment
    /// states: one random pass at each end, and every pattern pass a table value.
    #[test]
    fn genpattern_invariants() {
        // A builtin source works for any num; check the structural invariants.
        for &num in &[1usize, 2, 3, 4, 7, 20, 25, 100] {
            let mut src = RandRead::Builtin(Rng::new(12345));
            let mut rand = RandInt::new(&mut src);
            let passes = genpattern(num, &mut rand).unwrap();
            assert_eq!(passes.len(), num);
            assert_eq!(passes[0], -1, "num={num}: first pass random");
            assert_eq!(passes[num - 1], -1, "num={num}: last pass random");
            let randoms = passes.iter().filter(|&&p| p == -1).count();
            // num=1: the single pass is both first and last (one random); num>=2: GNU's
            // design puts one random at each end.
            assert!(randoms >= if num == 1 { 1 } else { 2 }, "num={num}");
            // Every pattern pass must be a value from the table (or, for large num, a
            // value GNU can synthesize: only table values appear).
            let table: Vec<i32> = PATTERNS
                .iter()
                .filter_map(|g| match g {
                    Group::Block(v) => Some(*v),
                    Group::Rand(_) => None,
                })
                .flatten()
                .copied()
                .collect();
            for &p in passes.iter().filter(|&&p| p != -1) {
                assert!(table.contains(&p), "num={num}: unknown pattern {p:#x}");
            }
        }
    }

    /// `genpattern(0)` is empty (GNU returns immediately).
    #[test]
    fn genpattern_zero() {
        let mut src = RandRead::Builtin(Rng::new(1));
        let mut rand = RandInt::new(&mut src);
        assert!(genpattern(0, &mut rand).unwrap().is_empty());
    }

    /// `fillpattern`: the 3-byte cell, the doubling, and the sector inversion.
    #[test]
    fn fillpattern_bytes() {
        let mut buf = [0u8; 10];
        fillpattern(0x000, &mut buf);
        assert_eq!(buf, [0; 10]);
        fillpattern(0xFFF, &mut buf);
        assert_eq!(buf, [0xFF; 10]);
        // 0x249 -> cell 24 92 49, doubled: 24 92 49 24 92 49 24 92 49 24
        fillpattern(0x249, &mut buf);
        assert_eq!(
            buf,
            [0x24, 0x92, 0x49, 0x24, 0x92, 0x49, 0x24, 0x92, 0x49, 0x24]
        );
        // The 0x1000 flag inverts the first bit of every sector (here: byte 0 and byte 8
        // of a 10-byte buffer... GNU inverts r[0], r[512], ... — with size < 512 only r[0]).
        let mut buf512 = [0u8; 512];
        fillpattern(0x1000, &mut buf512);
        assert_eq!(buf512[0], 0x80);
        assert_eq!(buf512[1], 0x00);
        assert_eq!(buf512[511], 0x00);
    }

    /// `periodic_pattern` and the output sizes.
    #[test]
    fn periodicity() {
        assert!(!periodic_pattern(0)); // type <= 0: not periodic
        assert!(!periodic_pattern(-1)); // random pass
        assert!(periodic_pattern(0x249)); // 24 92 49: all differ
        assert!(!periodic_pattern(0x000)); // 00 00 00
        assert!(!periodic_pattern(0xFFF)); // ff ff ff
        assert_eq!(output_size(0x249), PERIODIC_OUTPUT_SIZE);
        assert_eq!(output_size(0x000), NONPERIODIC_OUTPUT_SIZE);
        assert_eq!(fillpattern_len(0x000), 65538); // ((64*1024+2)/3)*3: 65536 is not a multiple of 3
        assert_eq!(fillpattern_len(0x249), 60 * 1024); // 61440 is (GNU's static_assert)
    }

    /// `incname`: big-endian base-64 increment, wrap detection.
    #[test]
    fn incname_orders() {
        let mut n = b"0".to_vec();
        assert!(incname(&mut n));
        assert_eq!(&n, b"1");
        // "9" -> ":" (wrap of the digit to '0' is wrong: 9's successor is 'a')
        let mut n = b"9".to_vec();
        assert!(incname(&mut n));
        assert_eq!(&n, b"a");
        // ".": the last character, wraps
        let mut n = b".".to_vec();
        assert!(!incname(&mut n));
        assert_eq!(&n, b"0");
        // "09" -> "0a" (increment the last digit)
        let mut n = b"09".to_vec();
        assert!(incname(&mut n));
        assert_eq!(&n, b"0a");
        // 'z' is NAMESET position 35; its successor is 'A' (position 36)
        let mut n = b"9z".to_vec();
        assert!(incname(&mut n));
        assert_eq!(&n, b"9A");
        // "z" (single) -> "A"
        let mut n = b"z".to_vec();
        assert!(incname(&mut n));
        assert_eq!(&n, b"A");
        // "z9": only the last digit increments ('9' -> 'a'); no carry unless it wraps
        let mut n = b"z9".to_vec();
        assert!(incname(&mut n));
        assert_eq!(&n, b"za");
        // gnu: a byte outside NAMESET is skipped as-is (`if (pos)`), never a failure.
        // "." wraps to "0"; the leading NUL is not in NAMESET and stays untouched.
        let mut n = vec![0x00, b'.'];
        assert!(!incname(&mut n));
        assert_eq!(&n, &[0x00, b'0']);
        // A lone out-of-set byte never increments.
        let mut n = vec![0xff];
        assert!(!incname(&mut n));
        assert_eq!(&n, &[0xff]);
    }

    /// `RandInt::choose` stays in range and consumes the source.
    #[test]
    fn choose_in_range() {
        let mut src = RandRead::Builtin(Rng::new(777));
        let mut rand = RandInt::new(&mut src);
        for _ in 0..1000 {
            let v = rand.choose(10).unwrap();
            assert!(v < 10);
        }
        // choices = 1 always yields 0.
        let mut src = RandRead::Builtin(Rng::new(777));
        let mut rand = RandInt::new(&mut src);
        for _ in 0..10 {
            assert_eq!(rand.choose(1).unwrap(), 0);
        }
    }

    /// The pass-name formatting.
    #[test]
    fn pass_name_format() {
        assert_eq!(passname(None), "random");
        assert_eq!(passname(Some(&[0x24, 0x92, 0x49])), "249249");
        assert_eq!(passname(Some(&[0xff, 0xff, 0xff])), "ffffff");
    }
}
