//! The algorithms of GNU's checksum family (coreutils 9.4 `src/digest.c`, `src/sum.c`,
//! `src/cksum.c`) and their streaming digests.
//!
//! The digests are RustCrypto's (`md-5`, `sha1`, `sha2`, `blake2`, `sm3`), the crates
//! upstream uses for the same algorithms; the POSIX CRC is [`Crc32Cksum`] — GNU's
//! `cksum_pclmul.c` fold when the CPU has PCLMULQDQ, `cksum.c`'s `cksum_slice8` table
//! otherwise — over `cksum.c`'s parameters fed the length bytes as `cksum.c` does; `sysv` and `bsd` are `sum.c`'s two loops, a few lines
//! each.

use std::fmt;

/// One algorithm. `Blake2b` carries its digest length in bits (a multiple of 8, 8..=512).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Algo {
    Sysv,
    Bsd,
    Crc,
    Md5,
    Sha1,
    Sha224,
    Sha256,
    Sha384,
    Sha512,
    Blake2b { bits: u16 },
    Sm3,
}

/// `cksum -a`'s names, in GNU's order (`algorithm_args`, cksum `--help`'s list).
pub const CKSUM_NAMES: [&str; 11] = [
    "bsd", "sysv", "crc", "md5", "sha1", "sha224", "sha256", "sha384", "sha512", "blake2b", "sm3",
];

impl Algo {
    /// The longest BLAKE2b digest, in bits (`BLAKE2B_MAX_LEN * 8`).
    pub const BLAKE2B_MAX_BITS: u16 = 512;

    /// `cksum -a NAME`.
    pub fn from_cksum_name(name: &str) -> Option<Algo> {
        Some(match name {
            "bsd" => Algo::Bsd,
            "sysv" => Algo::Sysv,
            "crc" => Algo::Crc,
            "md5" => Algo::Md5,
            "sha1" => Algo::Sha1,
            "sha224" => Algo::Sha224,
            "sha256" => Algo::Sha256,
            "sha384" => Algo::Sha384,
            "sha512" => Algo::Sha512,
            "blake2b" => Algo::Blake2b {
                bits: Self::BLAKE2B_MAX_BITS,
            },
            "sm3" => Algo::Sm3,
            _ => return None,
        })
    }

    /// The tag a BSD-style line starts with, without a length (`algorithm_tags`,
    /// `DIGEST_TYPE_STRING`): `MD5`, `SHA256`, `BLAKE2b`, `SM3`, and `CRC`/`SYSV`/`BSD` for
    /// the three `cksum` checksums, which only its messages use.
    pub fn type_string(self) -> &'static str {
        match self {
            Algo::Sysv => "SYSV",
            Algo::Bsd => "BSD",
            Algo::Crc => "CRC",
            Algo::Md5 => "MD5",
            Algo::Sha1 => "SHA1",
            Algo::Sha224 => "SHA224",
            Algo::Sha256 => "SHA256",
            Algo::Sha384 => "SHA384",
            Algo::Sha512 => "SHA512",
            Algo::Blake2b { .. } => "BLAKE2b",
            Algo::Sm3 => "SM3",
        }
    }

    /// The tag `--tag` prints: `type_string`, with `-BITS` for a BLAKE2b shorter than 512
    /// (`BLAKE2b-128 (f) = …`).
    pub fn tag(self) -> String {
        match self {
            Algo::Blake2b { bits } if bits != Self::BLAKE2B_MAX_BITS => format!("BLAKE2b-{bits}"),
            a => a.type_string().to_string(),
        }
    }

    /// The `algo` field's value: lowercase, `blake2b-256` for a shorter BLAKE2b.
    pub fn name(self) -> String {
        match self {
            Algo::Blake2b { bits } if bits != Self::BLAKE2B_MAX_BITS => format!("blake2b-{bits}"),
            Algo::Blake2b { .. } => "blake2b".into(),
            a => a.type_string().to_ascii_lowercase(),
        }
    }

    /// The digest length in bits (`DIGEST_BITS`); 0 for the three checksums.
    pub fn bits(self) -> usize {
        match self {
            Algo::Sysv | Algo::Bsd | Algo::Crc => 0,
            Algo::Md5 => 128,
            Algo::Sha1 => 160,
            Algo::Sha224 => 224,
            Algo::Sha256 | Algo::Sm3 => 256,
            Algo::Sha384 => 384,
            Algo::Sha512 => 512,
            Algo::Blake2b { bits } => usize::from(bits),
        }
    }

    /// `DIGEST_HEX_BYTES`.
    pub fn hex_len(self) -> usize {
        self.bits() / 4
    }

    /// `sysv`, `bsd` and `crc`: a number and a size, not a digest (`--check` refuses them).
    pub fn is_checksum(self) -> bool {
        matches!(self, Algo::Sysv | Algo::Bsd | Algo::Crc)
    }

    pub fn hasher(self) -> Hasher {
        use blake2::digest::{Digest as _, VariableOutput as _};
        Hasher {
            inner: match self {
                Algo::Sysv => Inner::Sysv(0),
                Algo::Bsd => Inner::Bsd(0),
                Algo::Crc => Inner::Crc(Crc32Cksum::new()),
                Algo::Md5 => Inner::Md5(md5::Md5::new()),
                Algo::Sha1 => Inner::Sha1(sha1::Sha1::new()),
                Algo::Sha224 => Inner::Sha224(sha2::Sha224::new()),
                Algo::Sha256 => Inner::Sha256(sha2::Sha256::new()),
                Algo::Sha384 => Inner::Sha384(sha2::Sha384::new()),
                Algo::Sha512 => Inner::Sha512(sha2::Sha512::new()),
                Algo::Blake2b { bits } => Inner::Blake2b(
                    blake2::Blake2bVar::new(usize::from(bits) / 8)
                        .expect("a length checked by the caller: 1..=64 bytes"),
                ),
                Algo::Sm3 => Inner::Sm3(sm3::Sm3::new()),
            },
            size: 0,
        }
    }
}

impl fmt::Display for Algo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name())
    }
}

/// The POSIX cksum CRC (`CRC_32_CKSUM` in `crc-catalog`, the table `cksum.c` builds):
/// polynomial 0x04C11DB7, not reflected, initial 0, final XOR all ones.
///
/// Eight tables of 256 entries each, as GNU's `cksum_slice8` (`cksum.c`): `T0[i]` is the
/// byte-at-a-time table, and `T_{k+1}[i] = (T_k[i] << 8) ^ T0[T_k[i] >> 24]`, so `T_k[i]`
/// is `i·x^(32+8k) mod P` and one table lookup replaces eight byte steps. Unrolled eight
/// bytes at a time it runs at several times GNU's `cksum_slice8`; the `crc` crate's
/// one-byte-per-iteration table loop was an order of magnitude off (G10, job 173: 1 GiB in
/// 1696 ms against GNU's 177 ms), which is why this is written here rather than taken from
/// a crate.
const fn crc_tables() -> [[u32; 256]; 8] {
    let mut t = [[0u32; 256]; 8];
    let mut i = 0;
    while i < 256 {
        // The byte sits in the top of the register, so `T0[i]` is `i·x^32 mod P`, not
        // `i·x^8 mod P` (`crc32`'s `value <<= 24` before its eight rounds).
        let mut c = (i as u32) << 24;
        let mut k = 0;
        while k < 8 {
            c = if c & 0x8000_0000 != 0 {
                (c << 1) ^ 0x04c1_1db7
            } else {
                c << 1
            };
            k += 1;
        }
        t[0][i] = c;
        i += 1;
    }
    let mut k = 1;
    while k < 8 {
        let mut i = 0;
        while i < 256 {
            let p = t[k - 1][i];
            t[k][i] = (p << 8) ^ t[0][(p >> 24) as usize];
            i += 1;
        }
        k += 1;
    }
    t
}

static CRC_TABLES: [[u32; 256]; 8] = crc_tables();

/// The CRC itself: a register, fed in slices of eight.
///
/// On x86-64 with PCLMULQDQ the update goes down GNU's own fast path, [`pclmul_fold`]
/// (coreutils' `cksum_pclmul.c`); elsewhere and for short updates the table paths below
/// take over. One slice chain is a serial dependency (each step's loads wait on the
/// previous step's register), worth about 2.5 GB/s. [`LANES`] chains run side by side
/// over [`LANES`] contiguous pieces of each update, one 8-byte step of each per round of
/// the fused loop, so the loads of one chain overlap the waits of the others. The pieces
/// stay contiguous because a chain's register is a polynomial whose bytes are weighted by
/// the distance to the chain's own last byte; folding a piece back into the running
/// register is then a polynomial multiply by `x^(8·bytes after the piece)` (see [`xpow`]
/// and [`wmul`]).
const LANES: usize = 8;
/// Updates shorter than this go down the one-chain path: splitting costs more than it
/// saves below it.
const LANES_MIN: usize = 4096;

struct Crc32Cksum {
    value: u32,
    /// One register per lane; all zero except while an update is being folded.
    lanes: [u32; LANES],
}

/// `v·x mod P`: one byte step of the register with no data.
#[inline]
fn xtime(v: u32) -> u32 {
    if v & 0x8000_0000 != 0 {
        (v << 1) ^ 0x04c1_1db7
    } else {
        v << 1
    }
}

/// The product of two registers mod P, schoolbook over the bits of `a`: `Σ aᵢ·(b·x^i)`.
fn wmul(a: u32, b: u32) -> u32 {
    let mut r = 0;
    let mut t = b;
    let mut i = 0;
    while i < 32 {
        if (a >> i) & 1 != 0 {
            r ^= t;
        }
        t = xtime(t);
        i += 1;
    }
    r
}

/// `x^e mod P` by square-and-multiply. `x` itself is the register `0b10`: bit `k` of a
/// register is the coefficient of `x^k` (`xtime` shifts left), and `1` is the empty product.
fn xpow(e: u64) -> u32 {
    let mut r = 1;
    let mut b = 0b10;
    let mut e = e;
    while e != 0 {
        if e & 1 != 0 {
            r = wmul(r, b);
        }
        b = wmul(b, b);
        e >>= 1;
    }
    r
}

/// Whether the CPU can run the PCLMULQDQ fold (GNU's `cksum.c` checks `pclmul` and
/// `avx`; SSSE3 comes with the byte shuffles the fold needs).
#[cfg(target_arch = "x86_64")]
fn pclmul_usable() -> bool {
    use std::sync::OnceLock;
    static OK: OnceLock<bool> = OnceLock::new();
    *OK.get_or_init(|| {
        std::is_x86_feature_detected!("pclmulqdq") && std::is_x86_feature_detected!("ssse3")
    })
}

/// The CRC over the PCLMULQDQ fold, as GNU runs it when the CPU has the instruction:
/// coreutils 9.4 `src/cksum_pclmul.c`, the Intel whitepaper "Fast CRC Computation for
/// Generic Polynomials Using PCLMULQDQ Instruction" algorithm. `crc` is the register fed
/// in so far (`cksum_pclmul`'s carry between its `fread` buffers); the whole of `b` is
/// folded in one pass, which is the same computation over one longer buffer.
///
/// Three stages, as in the C: while at least 128 bytes remain, eight 16-byte blocks fold
/// into four registers (`x^512` weights, 64 bytes consumed per round); then the queued
/// registers and the raw blocks fold into one register (`x^128` weights); then the byte
/// table finishes the folded register's stored bytes and any raw tail, with the register
/// zeroed — the fold's final reduction. The carry enters the first block's top dword
/// (`_mm_set_epi32(crc, 0, 0, 0)`, as the C does).
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "pclmulqdq,ssse3")]
unsafe fn pclmul_fold(crc: u32, b: &[u8]) -> u32 {
    use std::arch::x86_64::{
        __m128i, _mm_clmulepi64_si128, _mm_loadu_si128, _mm_set_epi8, _mm_set_epi32,
        _mm_set_epi64x, _mm_shuffle_epi8, _mm_storeu_si128, _mm_xor_si128,
    };

    // `cksum_pclmul.c`'s constants: x^128 and x^512 mod P, each as two 64-bit halves.
    let single = _mm_set_epi64x(0xC5B9_CD4C, 0xE8A4_5605);
    let four = _mm_set_epi64x(0x8833_794C, 0xE622_8B11);
    // Byte-reverse a whole register, the C's `shuffle_constant`.
    let rev = _mm_set_epi8(0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15);
    let load = |off: usize| {
        // SAFETY: `off` always points at a 16-byte block of `b` (callers bound it).
        unsafe { _mm_shuffle_epi8(_mm_loadu_si128(b.as_ptr().add(off).cast()), rev) }
    };
    // `d·x^128 mod P` and `d·x^512 mod P`: the two halves of the carry-less product,
    // XORed, as the C's two `clmulepi64` plus XOR.
    let fold128 = |d: __m128i| {
        _mm_xor_si128(
            _mm_clmulepi64_si128(d, single, 0x00),
            _mm_clmulepi64_si128(d, single, 0x11),
        )
    };
    let fold512 = |d: __m128i| {
        _mm_xor_si128(
            _mm_clmulepi64_si128(d, four, 0x00),
            _mm_clmulepi64_si128(d, four, 0x11),
        )
    };

    let n = b.len();
    if n < 32 {
        // Too short to fold: the byte table alone, carry and all.
        let mut t = crc;
        for &x in b {
            t = (t << 8) ^ CRC_TABLES[0][((t >> 24) ^ u32::from(x)) as usize];
        }
        return t;
    }
    // The first fold stage takes the carry into the first block; the register zeroes
    // with it, so the byte-table finish below runs from zero.
    let mut data;
    let mut raw;
    if n >= 128 {
        // Eight blocks into four registers, 64 bytes per round. The last round's loads
        // are the three queued registers; the raw bytes it did not fold start at
        // `off + 64`.
        let mut off = 0usize;
        data = _mm_xor_si128(load(0), _mm_set_epi32(crc as i32, 0, 0, 0));
        let mut d1 = load(16);
        let mut d2 = load(32);
        let mut d3 = load(48);
        while n - off >= 128 {
            off += 64;
            data = _mm_xor_si128(fold512(data), load(off));
            d1 = _mm_xor_si128(fold512(d1), load(off + 16));
            d2 = _mm_xor_si128(fold512(d2), load(off + 32));
            d3 = _mm_xor_si128(fold512(d3), load(off + 48));
        }
        // The queued registers fold in next, then the raw blocks from `off + 64`. The
        // C folds while at least 32 bytes remain unf folded, which stops exactly one
        // block short of the end; the stored register and any final partial block go
        // through the byte table below.
        for d in [d1, d2, d3] {
            data = _mm_xor_si128(fold128(data), d);
        }
        raw = off + 64;
    } else {
        data = _mm_xor_si128(load(0), _mm_set_epi32(crc as i32, 0, 0, 0));
        raw = 16;
    }
    while raw + 16 <= n {
        data = _mm_xor_si128(fold128(data), load(raw));
        raw += 16;
    }
    // The byte-table finish: the C stores the folded register's byte-reversed form at
    // the stop point and runs the byte loop over the next bytes — the stored register's
    // 16 bytes, then any raw tail. The register is zero here (the carry went into the
    // first block), so this is the fold's final reduction.
    let mut stored = [0u8; 16];
    // SAFETY: `stored` has room for the register.
    unsafe {
        _mm_storeu_si128(stored.as_mut_ptr().cast(), data);
    }
    let mut t = 0u32;
    for i in (0..16).rev() {
        t = (t << 8) ^ CRC_TABLES[0][((t >> 24) ^ u32::from(stored[i])) as usize];
    }
    for &x in &b[raw..] {
        t = (t << 8) ^ CRC_TABLES[0][((t >> 24) ^ u32::from(x)) as usize];
    }
    t
}

impl Crc32Cksum {
    /// `cksum.c`'s starting register: 0 (`CRC_32_CKSUM`'s `init`).
    const fn new() -> Self {
        Self {
            value: 0,
            lanes: [0; LANES],
        }
    }

    /// One slice-by-eight step: the byte eight from the end is shifted past `T7` against
    /// the register's top byte, and so on down to `T0`, which takes the last byte alone.
    fn step(s: u32, c: &[u8]) -> u32 {
        let t = &CRC_TABLES;
        t[7][(s >> 24) as usize ^ usize::from(c[0])]
            ^ t[6][(s >> 16 & 0xff) as usize ^ usize::from(c[1])]
            ^ t[5][(s >> 8 & 0xff) as usize ^ usize::from(c[2])]
            ^ t[4][(s & 0xff) as usize ^ usize::from(c[3])]
            ^ t[3][usize::from(c[4])]
            ^ t[2][usize::from(c[5])]
            ^ t[1][usize::from(c[6])]
            ^ t[0][usize::from(c[7])]
    }

    /// The one-chain path: `b` alone, eight bytes per step, the remainder byte by byte.
    fn update_single(&mut self, b: &[u8]) {
        let mut s = self.value;
        let mut chunks = b.chunks_exact(8);
        for c in &mut chunks {
            s = Self::step(s, c);
        }
        for &x in chunks.remainder() {
            s = (s << 8) ^ CRC_TABLES[0][((s >> 24) ^ u32::from(x)) as usize];
        }
        self.value = s;
    }

    fn update(&mut self, b: &[u8]) {
        #[cfg(target_arch = "x86_64")]
        if b.len() >= 32 && pclmul_usable() {
            // SAFETY: `pclmul_usable` checked the CPU has PCLMULQDQ and SSSE3.
            unsafe {
                self.value = pclmul_fold(self.value, b);
            }
            return;
        }
        if b.len() < LANES_MIN {
            self.update_single(b);
            return;
        }
        // Split `b` into `LANES` contiguous pieces, each a whole number of 8-byte steps
        // except the last, which also takes `len % 8`. All chains run in lockstep over the
        // common part, one 8-byte step each per round, so their serial chains overlap.
        let len = b.len();
        let per = len / 8 / LANES; // 8-byte steps every piece runs
        let extra = len / 8 % LANES; // pieces with one step more
        let mut starts = [0usize; LANES];
        let mut s = 0;
        for (j, st) in starts.iter_mut().enumerate() {
            *st = s;
            s += if j < extra { (per + 1) * 8 } else { per * 8 };
        }
        let last = LANES - 1;
        // Keep the eight registers in locals through the whole chunk: writing them back
        // to `self` every round would put a store/load round trip between the chains.
        let mut lanes = self.lanes;
        let mut off = 0;
        while off < per * 8 {
            for (j, &st) in starts.iter().enumerate() {
                let p = st + off;
                lanes[j] = Self::step(lanes[j], &b[p..p + 8]);
            }
            off += 8;
        }
        for (&st, lane) in starts.iter().take(extra).zip(lanes.iter_mut()) {
            let p = st + off;
            *lane = Self::step(*lane, &b[p..p + 8]);
        }
        // The last piece's leftover bytes (< 8), byte by byte down its own chain.
        let mut t = lanes[last];
        for &x in &b[starts[last] + off..] {
            t = (t << 8) ^ CRC_TABLES[0][((t >> 24) ^ u32::from(x)) as usize];
        }
        lanes[last] = t;
        // Fold the pieces back: a chain's register weights its bytes by the distance to
        // the chain's own last byte, so piece `j` enters the running register times
        // x^(8 · bytes after piece j), and the running register advances by x^(8 · len).
        let step8 = xpow(64 * per as u64); // x^(8 · per·8 bytes)
        let one_step = wmul(step8, xpow(64)); // x^(8 · (per+1)·8 bytes)
        let mut adv = 1u32; // x^(8 · bytes of pieces j..LANES)
        let mut w = 1u32; // x^(8 · bytes after piece j)
        let mut folded = 0u32;
        for (j, lane) in lanes.iter().enumerate().rev() {
            let l8 = if j == last {
                xpow((len - starts[last]) as u64 * 8)
            } else if j < extra {
                one_step
            } else {
                step8
            };
            adv = wmul(adv, l8);
            folded ^= wmul(*lane, w);
            w = wmul(w, l8);
        }
        self.value = wmul(self.value, adv) ^ folded;
        self.lanes = [0; LANES];
    }

    /// `finalize`: the final complement (`CRC_32_CKSUM`'s `xorout`).
    fn finalize(self) -> u32 {
        self.value ^ 0xffff_ffff
    }
}

enum Inner {
    Sysv(u64),
    Bsd(u16),
    Crc(Crc32Cksum),
    Md5(md5::Md5),
    Sha1(sha1::Sha1),
    Sha224(sha2::Sha224),
    Sha256(sha2::Sha256),
    Sha384(sha2::Sha384),
    Sha512(sha2::Sha512),
    Blake2b(blake2::Blake2bVar),
    Sm3(sm3::Sm3),
}

/// A digest being computed, fed in chunks.
pub struct Hasher {
    inner: Inner,
    /// Bytes fed so far: `crc` appends it, `sysv`/`bsd` print it in blocks.
    size: u64,
}

/// What a finished digest is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Digest {
    /// A message digest's bytes.
    Bytes(Vec<u8>),
    /// A checksum: the number GNU prints, and the input's size in bytes.
    Sum { sum: u32, size: u64 },
}

impl Hasher {
    pub fn update(&mut self, b: &[u8]) {
        use blake2::digest::Update;
        self.size += b.len() as u64;
        match &mut self.inner {
            Inner::Sysv(s) => {
                // `sysv_sum_stream`: the plain byte sum, folded at the end. One add per
                // byte on a single register serialises on that register (6.9 GB/s on G10's
                // box); four accumulators over each 32-byte group double it, and the sum
                // does not care about order.
                let mut sums = [0u64; 4];
                let mut chunks = b.chunks_exact(32);
                for c in &mut chunks {
                    sums[0] = sums[0]
                        .wrapping_add(u64::from(c[0]))
                        .wrapping_add(u64::from(c[4]))
                        .wrapping_add(u64::from(c[8]))
                        .wrapping_add(u64::from(c[12]))
                        .wrapping_add(u64::from(c[16]))
                        .wrapping_add(u64::from(c[20]))
                        .wrapping_add(u64::from(c[24]))
                        .wrapping_add(u64::from(c[28]));
                    sums[1] = sums[1]
                        .wrapping_add(u64::from(c[1]))
                        .wrapping_add(u64::from(c[5]))
                        .wrapping_add(u64::from(c[9]))
                        .wrapping_add(u64::from(c[13]))
                        .wrapping_add(u64::from(c[17]))
                        .wrapping_add(u64::from(c[21]))
                        .wrapping_add(u64::from(c[25]))
                        .wrapping_add(u64::from(c[29]));
                    sums[2] = sums[2]
                        .wrapping_add(u64::from(c[2]))
                        .wrapping_add(u64::from(c[6]))
                        .wrapping_add(u64::from(c[10]))
                        .wrapping_add(u64::from(c[14]))
                        .wrapping_add(u64::from(c[18]))
                        .wrapping_add(u64::from(c[22]))
                        .wrapping_add(u64::from(c[26]))
                        .wrapping_add(u64::from(c[30]));
                    sums[3] = sums[3]
                        .wrapping_add(u64::from(c[3]))
                        .wrapping_add(u64::from(c[7]))
                        .wrapping_add(u64::from(c[11]))
                        .wrapping_add(u64::from(c[15]))
                        .wrapping_add(u64::from(c[19]))
                        .wrapping_add(u64::from(c[23]))
                        .wrapping_add(u64::from(c[27]))
                        .wrapping_add(u64::from(c[31]));
                }
                let mut total = s
                    .wrapping_add(sums[0])
                    .wrapping_add(sums[1])
                    .wrapping_add(sums[2])
                    .wrapping_add(sums[3]);
                for &c in chunks.remainder() {
                    total = total.wrapping_add(u64::from(c));
                }
                *s = total;
            }
            Inner::Bsd(s) => {
                // `bsd_sum_stream`: rotate right one bit, add the byte, keep 16 bits
                for &c in b {
                    *s = (*s >> 1) | ((*s & 1) << 15);
                    *s = s.wrapping_add(u16::from(c));
                }
            }
            Inner::Crc(d) => d.update(b),
            Inner::Md5(d) => Update::update(d, b),
            Inner::Sha1(d) => Update::update(d, b),
            Inner::Sha224(d) => Update::update(d, b),
            Inner::Sha256(d) => Update::update(d, b),
            Inner::Sha384(d) => Update::update(d, b),
            Inner::Sha512(d) => Update::update(d, b),
            Inner::Blake2b(d) => Update::update(d, b),
            Inner::Sm3(d) => Update::update(d, b),
        }
    }

    pub fn finish(self) -> Digest {
        use blake2::digest::{Digest as _, VariableOutput as _};
        let size = self.size;
        match self.inner {
            Inner::Sysv(s) => {
                // `r = (s & 0xffff) + ((s & 0xffffffff) >> 16); checksum = (r & 0xffff) + (r >> 16)`
                let s = s & 0xffff_ffff;
                let r = (s & 0xffff) + (s >> 16);
                Digest::Sum {
                    sum: ((r & 0xffff) + (r >> 16)) as u32,
                    size,
                }
            }
            Inner::Bsd(s) => Digest::Sum {
                sum: u32::from(s),
                size,
            },
            Inner::Crc(mut d) => {
                // `cksum.c`: the length, least significant byte first, only its significant
                // bytes, then the final complement (which `finalize` applies)
                let mut n = size;
                while n != 0 {
                    d.update(&[(n & 0xff) as u8]);
                    n >>= 8;
                }
                Digest::Sum {
                    sum: d.finalize(),
                    size,
                }
            }
            Inner::Md5(d) => Digest::Bytes(d.finalize().to_vec()),
            Inner::Sha1(d) => Digest::Bytes(d.finalize().to_vec()),
            Inner::Sha224(d) => Digest::Bytes(d.finalize().to_vec()),
            Inner::Sha256(d) => Digest::Bytes(d.finalize().to_vec()),
            Inner::Sha384(d) => Digest::Bytes(d.finalize().to_vec()),
            Inner::Sha512(d) => Digest::Bytes(d.finalize().to_vec()),
            Inner::Blake2b(d) => {
                let mut out = vec![0u8; d.output_size()];
                d.finalize_variable(&mut out)
                    .expect("the buffer is the output size");
                Digest::Bytes(out)
            }
            Inner::Sm3(d) => Digest::Bytes(d.finalize().to_vec()),
        }
    }
}

const HEX_DIGITS: &[u8; 16] = b"0123456789abcdef";

/// Lowercase hex, as `output_file` prints a digest.
pub fn to_hex(d: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(d.len() * 2);
    for b in d {
        out.push(HEX_DIGITS[usize::from(b >> 4)]);
        out.push(HEX_DIGITS[usize::from(b & 0x0f)]);
    }
    out
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Standard base64 with padding (`cksum --base64`, gnulib's `base64_encode`).
pub fn to_base64(d: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(d.len().div_ceil(3) * 4);
    for c in d.chunks(3) {
        let n = (u32::from(c[0]) << 16)
            | (u32::from(*c.get(1).unwrap_or(&0)) << 8)
            | u32::from(*c.get(2).unwrap_or(&0));
        out.push(B64[(n >> 18) as usize & 63]);
        out.push(B64[(n >> 12) as usize & 63]);
        out.push(if c.len() > 1 {
            B64[(n >> 6) as usize & 63]
        } else {
            b'='
        });
        out.push(if c.len() > 2 {
            B64[n as usize & 63]
        } else {
            b'='
        });
    }
    out
}

/// Strict standard base64 decoding (`cksum -c`'s `valid_digits` for a base64 field):
/// `None` unless `s` is whole groups of the alphabet with correct padding.
pub fn from_base64(s: &[u8]) -> Option<Vec<u8>> {
    if s.is_empty() || s.len() % 4 != 0 {
        return None;
    }
    let val = |c: u8| B64.iter().position(|&x| x == c).map(|v| v as u32);
    let mut out = Vec::with_capacity(s.len() / 4 * 3);
    for (k, g) in s.chunks(4).enumerate() {
        let last = k + 1 == s.len() / 4;
        let pad = g.iter().rev().take_while(|&&c| c == b'=').count();
        if pad > 2 || (pad > 0 && !last) {
            return None;
        }
        let mut n = 0u32;
        for &c in &g[..4 - pad] {
            n = (n << 6) | val(c)?;
        }
        n <<= 6 * pad as u32;
        out.push((n >> 16) as u8);
        if pad < 2 {
            out.push((n >> 8) as u8);
        }
        if pad < 1 {
            out.push(n as u8);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn digest(a: Algo, data: &[u8]) -> Digest {
        let mut h = a.hasher();
        // fed in pieces: streaming must not change the result
        for c in data.chunks(2) {
            h.update(c);
        }
        h.finish()
    }

    fn hex(a: Algo, data: &[u8]) -> String {
        match digest(a, data) {
            Digest::Bytes(b) => String::from_utf8(to_hex(&b)).unwrap(),
            Digest::Sum { .. } => panic!("a checksum"),
        }
    }

    /// The values GNU 9.4 printed for `printf abc` in the reference image (2026-12-01,
    /// docs/applets/{md5sum,sha1sum,b2sum,cksum}.md §7).
    #[test]
    fn digests_of_abc_are_gnus() {
        assert_eq!(hex(Algo::Md5, b"abc"), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(
            hex(Algo::Sha1, b"abc"),
            "a9993e364706816aba3e25717850c26c9cd0d89d"
        );
        assert_eq!(
            hex(Algo::Sha256, b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert!(hex(Algo::Sha512, b"abc").starts_with("ddaf35a193617abacc417349ae20413112e6fa4e"));
        assert!(
            hex(Algo::Blake2b { bits: 512 }, b"abc")
                .starts_with("ba80a53f981c4d0d6a2797b69f12f6e94c212f14")
        );
        assert_eq!(
            hex(Algo::Blake2b { bits: 256 }, b"abc"),
            "bddd813c634239723171ef3fee98579b94964e3bb1cb3e427262c8c068d52319"
        );
        assert_eq!(
            hex(Algo::Blake2b { bits: 128 }, b"abc"),
            "cf4ab791c62b8d2b2109c90275287816"
        );
        assert_eq!(hex(Algo::Blake2b { bits: 8 }, b"abc"), "6b");
        assert!(hex(Algo::Sm3, b"abc").starts_with("66c7f0f462eeedd9d1f2d46bdc10e4"));
        assert_eq!(
            digest(Algo::Crc, b"abc"),
            Digest::Sum {
                sum: 1219131554,
                size: 3
            }
        );
        assert_eq!(
            digest(Algo::Crc, b""),
            Digest::Sum {
                sum: 4294967295,
                size: 0
            }
        );
        assert_eq!(
            digest(Algo::Sysv, b"abc"),
            Digest::Sum { sum: 294, size: 3 }
        );
        assert_eq!(
            digest(Algo::Bsd, b"abc"),
            Digest::Sum {
                sum: 16556,
                size: 3
            }
        );
    }

    /// The slice-by-8 CRC is the byte-at-a-time CRC for every alignment, at every length
    /// around a slice: the regression case for the G10 rewrite (job 173, where the `crc`
    /// crate's byte loop lost the 1 GiB wall clock and this replaced it).
    #[test]
    fn crc_is_the_same_at_every_alignment() {
        // The catalog's check value for CRC_32_CKSUM (crc-catalog 2.5.0: `check:`), over
        // the raw register — `Hasher` would append the length bytes `cksum.c` adds, which
        // is why the value below is not what `digest` returns for the same input.
        let mut raw = Crc32Cksum::new();
        raw.update(b"123456789");
        let want = raw.finalize();
        assert_eq!(want, 0x765e_7680);
        // …and the same input fed in two updates, the first ending inside a slice, gives
        // the same value.
        let mut sliced = Crc32Cksum::new();
        sliced.update(b"123456");
        sliced.update(b"789");
        assert_eq!(sliced.finalize(), want);
        // 300 bytes of a pattern, fed whole and in chunks that straddle every slice edge:
        // chunking must not change a byte of the result.
        let data: Vec<u8> = (0u32..300)
            .map(|i| (i.wrapping_mul(37) & 0xff) as u8)
            .collect();
        let whole = match digest(Algo::Crc, &data) {
            Digest::Sum { sum, size } => (sum, size),
            Digest::Bytes(_) => unreachable!(),
        };
        for chunk in [1usize, 2, 7, 8, 9, 15, 16, 64] {
            let mut h = Algo::Crc.hasher();
            for c in data.chunks(chunk) {
                h.update(c);
            }
            assert_eq!(
                h.finish(),
                Digest::Sum {
                    sum: whole.0,
                    size: whole.1
                },
                "chunk size {chunk}"
            );
        }
    }

    /// The lane-split path (`LANES_MIN` and up) is the byte-at-a-time CRC for lengths
    /// around every boundary it works with, fed whole and in chunks that cross piece
    /// edges: the regression case for the multi-chain rewrite of the same gate failure
    /// (job 173, G10: one slice chain is latency-bound, so each update splits into
    /// `LANES` contiguous pieces folded back with x^k weights).
    #[test]
    fn crc_lanes_match_the_byte_loop_at_every_length() {
        // The reference: `cksum.c`'s byte-at-a-time loop, nothing else.
        fn byte_at_a_time(b: &[u8]) -> u32 {
            let mut s = 0;
            for &x in b {
                s = (s << 8) ^ CRC_TABLES[0][((s >> 24) ^ u32::from(x)) as usize];
            }
            s
        }
        let data: Vec<u8> = (0u32..140_000)
            .map(|i| (i.wrapping_mul(2_654_435_761) >> 24) as u8)
            .collect();
        // Lengths around the split threshold, the piece size, and the chunk sizes below.
        for len in [
            0, 1, 7, 8, 15, 16, 17, 31, 32, 33, 63, 64, 127, 128, 129, 4095, 4096, 4097, 8191,
            8192, 8200, 16_391, 16_392, 65_536, 65_544, 131_079, 140_000,
        ] {
            let d = &data[..len];
            let want = byte_at_a_time(d);
            let mut whole = Crc32Cksum::new();
            whole.update(d);
            assert_eq!(whole.value, want, "whole, len {len}");
            for chunk in [1usize, 3, 8, 100, 4096, 65_536] {
                let mut h = Crc32Cksum::new();
                for c in d.chunks(chunk) {
                    h.update(c);
                }
                assert_eq!(h.value, want, "chunk {chunk}, len {len}");
            }
        }
    }

    #[test]
    fn tags_and_names() {
        assert_eq!(Algo::Sha256.tag(), "SHA256");
        assert_eq!(Algo::Blake2b { bits: 512 }.tag(), "BLAKE2b");
        assert_eq!(Algo::Blake2b { bits: 128 }.tag(), "BLAKE2b-128");
        assert_eq!(Algo::Blake2b { bits: 128 }.name(), "blake2b-128");
        assert_eq!(Algo::Sha256.name(), "sha256");
        assert_eq!(Algo::Sha256.hex_len(), 64);
        assert_eq!(Algo::Md5.hex_len(), 32);
        for n in CKSUM_NAMES {
            assert_eq!(
                Algo::from_cksum_name(n)
                    .unwrap()
                    .type_string()
                    .to_ascii_lowercase(),
                n
            );
        }
        assert_eq!(Algo::from_cksum_name("crc32b"), None);
    }

    #[test]
    fn base64_is_the_standard_alphabet() {
        // `cksum -a sha256 --base64` of `abc`, measured
        let d = match digest(Algo::Sha256, b"abc") {
            Digest::Bytes(b) => b,
            _ => unreachable!(),
        };
        assert_eq!(
            to_base64(&d),
            b"ungWv48Bz+pBQUDeXa4iI7ADYaOWF3qctBD/YfIAFa0="
        );
        assert_eq!(from_base64(&to_base64(&d)), Some(d));
        // `cksum -a md5 --base64`, measured: two pad bytes
        let m = match digest(Algo::Md5, b"abc") {
            Digest::Bytes(b) => b,
            _ => unreachable!(),
        };
        assert_eq!(to_base64(&m), b"kAFQmDzST7DWlj99KOF/cg==");
        assert_eq!(from_base64(b"kAFQmDzST7DWlj99KOF/cg=="), Some(m));
        assert_eq!(from_base64(b"kAF"), None);
        assert_eq!(from_base64(b"k=AA"), None);
        assert_eq!(from_base64(b"!!!!"), None);
    }
}
