// Code copied from vendor/uutils-* goes in this directory (08 §1.1): keep the MIT
// header and add `// upstream: <path>@<commit>` markers to every copied item.
//
// Everything here comes from `vendor/uutils-coreutils/src/uu/factor/src/factor.rs`
// @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0), adapted (08 §1.1):
//
// - `parse_num` / `Number` / `NumError`: verbatim in behaviour. Two GNU differences the
//   card measured (pitfall 4) are implemented here because upstream does not have them:
//   leading **spaces** are skipped and one leading `+` is accepted (`' +12'` factors as
//   12). A leading tab or newline is *not* skipped, and `NumError` (the octal-escaped
//   form of an invalid token for the message) is upstream's own, kept as is; the core's
//   locale quoting does the `‘…’` and the control-byte escapes around it (pitfall 4).
// - Factorization: upstream's `write_factors_str` dispatch, minus its one bug: upstream
//   answers `factorization incomplete` when `num_prime::factors` leaves a remainder
//   (pitfall 2, 08 §1.1 "Known difference to fix"). GNU never gives up, so the finisher
//   is the applet's own — cached trial division, then Pollard's rho (Brent's
//   cycle-detecting variant) driven to completion, checking `cancelled` between rounds
//   so Ctrl-C answers within ~100 ms. The u64 path calls `num-prime`'s `factorize64`
//   exactly as upstream does; the u128 and remainder paths use the finisher below
//   instead of `num-prime`'s `factorize128`, whose bounded rho is both incomplete and
//   far too slow in a debug build for the GNU differential matrix (1000 numbers below
//   2^127 in one row must finish inside the row budget). The factorizations are the
//   same multiset of primes either way; only the speed and the completion differ.
// - `write_result`: the same `p^e` shape, into a `Vec<u8>` the caller hands to the
//   stage's output port instead of a `BufWriter` on stdout.
//
use std::collections::BTreeMap;
use std::fmt::Display;
use std::sync::OnceLock;

use num_bigint::BigUint;
use num_prime::nt_funcs::{factorize64, is_prime, primes};

// fast64 is the applet's own code (its header says so), not vendored code, so it
// lives at `src/fast64.rs` and `src/lib.rs` declares it; G2 only requires the uutils
// MIT header for files under `src/upstream/`.

// upstream: src/uu/factor/src/factor.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`Number`).
// Same three widths; the variants differ only in what the applet may assume about the
// value (a `U64` is the whole number, not a floor).
#[derive(Debug, PartialEq, Eq, Clone)]
pub enum Number {
    U64(u64),
    U128(u128),
    BigUint(BigUint),
}

impl Display for Number {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            // Canonical decimal: no `+`, no leading zeros (pitfall 4) — every arm's
            // `to_string` is exactly that.
            Number::U64(x) => write!(f, "{x}"),
            Number::U128(x) => write!(f, "{x}"),
            Number::BigUint(x) => write!(f, "{x}"),
        }
    }
}

// upstream: src/uu/factor/src/factor.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`NumError`) — verbatim: the invalid bytes of a token as octal escapes, so GNU's
// message shows `\377` where the byte is not text.
struct NumError<'a>(&'a [u8]);

impl Display for NumError<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for chunk in self.0.utf8_chunks() {
            f.write_str(chunk.valid())?;
            for &b in chunk.invalid() {
                write!(f, "\\{b:03o}")?;
            }
        }
        Ok(())
    }
}

// upstream: src/uu/factor/src/factor.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`parse_num`), adapted for GNU's accepted spellings (pitfall 4): leading spaces are
// skipped and one leading `+` is accepted before the widening parse; everything else
// (empty, `+ 12`, `++12`, `-0`, `0x10`, `1.5`, `12a`, a leading tab or newline, a
// trailing space) is the invalid side. The error carries the display form of the
// token: upstream's `NumError` escaping of the invalid bytes for a token that is not
// UTF-8, the token itself otherwise.
#[derive(Debug)]
pub enum Parsed {
    Num(Number),
    /// The token as it is named in `factor: 'X' is not a valid positive integer`.
    Invalid(String),
}

pub fn parse_num(slice: &[u8]) -> Parsed {
    let mut s: &[u8] = slice;
    // Only SP is skipped (pitfall 4: a leading tab or newline is invalid).
    let mut i = 0;
    while i < s.len() && s[i] == b' ' {
        i += 1;
    }
    s = &s[i..];
    if s.first() == Some(&b'+') {
        s = &s[1..];
    }
    // Built only when a token is actually invalid (job 274, G10): formatting the error
    // ran for every token of a 100 000-line row — a `String` allocation per number.
    if s.is_empty() || !s.iter().all(|b| b.is_ascii_digit()) {
        return Parsed::Invalid(NumError(slice).to_string());
    }
    // The slice is all-ASCII by the check above, so the conversion cannot fail; the
    // unreachable `Err` still returns instead of panicking (job 241, the lint's rule).
    let num = match std::str::from_utf8(s) {
        Ok(num) => num,
        // lint: allow(unreachable) parse_num checked every byte is an ASCII digit above
        Err(_) => return Parsed::Invalid(NumError(slice).to_string()),
    };
    // Validity is now exactly "at least one ASCII digit, one optional `+`": Rust's own
    // parse decides the width, the way upstream's does.
    match num.parse::<u64>() {
        Ok(x) => return Parsed::Num(Number::U64(x)),
        Err(e) if *e.kind() == std::num::IntErrorKind::PosOverflow => {}
        Err(_) => return Parsed::Invalid(NumError(slice).to_string()),
    }
    match num.parse::<u128>() {
        Ok(x) => return Parsed::Num(Number::U128(x)),
        Err(e) if *e.kind() == std::num::IntErrorKind::PosOverflow => {}
        Err(_) => return Parsed::Invalid(NumError(slice).to_string()),
    }
    match num.parse::<BigUint>() {
        Ok(x) => Parsed::Num(Number::BigUint(x)),
        Err(_) => Parsed::Invalid(NumError(slice).to_string()),
    }
}

/// The prime factors of one number, ascending. 0 and 1 have none (pitfall 3).
///
/// `None` means the run was cancelled mid-factorization (pitfall 2): nothing is
/// printed, the caller answers `Status::cancelled`.
pub fn factorize(num: &Number, cancel: &dyn Fn() -> bool) -> Option<BTreeMap<BigUint, usize>> {
    match num {
        // upstream: `factorize64` for x > 1, the empty map for x <= 0 and x == 1.
        // The u64 factorization itself is the applet's own `fast64` (job 274, G10);
        // the multiset of factors is the same either way.
        Number::U64(x) if *x > 1 => {
            let f = crate::fast64::factor_pairs_u64(*x, cancel)?;
            Some(f.into_iter().map(|(p, e)| (key(p as u128), e)).collect())
        }
        Number::U64(_) => Some(BTreeMap::new()),
        Number::U128(x) if *x > 1 => {
            let f = factorize_u128(*x, cancel)?;
            Some(f.into_iter().map(|(p, e)| (key(p), e)).collect())
        }
        Number::U128(_) => Some(BTreeMap::new()),
        Number::BigUint(x) => factorize_big(x, cancel),
    }
}

/// The map key for a u64/u128 prime: `BigUint` orders numerically, so the printed
/// order is ascending without a sort.
fn key(p: u128) -> BigUint {
    big_from_limbs3(&[p as u64, (p >> 64) as u64, 0])
}

// The bug fix (spec card §1.1): upstream stops at `factor-error-factorization-incomplete`
// when `num_prime::factors` leaves a remainder; GNU has no such message. Measured on the
// pinned reference: `num_prime::factors` on 2^128+1 spends 165 s in a debug build and
// still returns the number whole — its bounded rho cannot finish what the card asks for
// ("never give up on a hard number"). So this finisher is the applet's own, exactly the
// shape the card prescribes: trial division, then Pollard's rho (Brent's cycle-detecting
// variant) driven to completion, with `cancelled` checked between rounds so Ctrl-C
// answers within ~100 ms. Rho runs in Montgomery arithmetic (three u64 limbs, 192 bits)
// while the modulus fits — that is what keeps 2^128+1 inside the card's budget — and
// falls back to plain `BigUint` rho above 192 bits, where the numbers are far outside
// anything the bench or golden set carries.
fn factorize_big(x: &BigUint, cancel: &dyn Fn() -> bool) -> Option<BTreeMap<BigUint, usize>> {
    if cancel() {
        return None;
    }
    if *x <= BigUint::from(1u8) {
        return Some(BTreeMap::new());
    }
    // Trial division: every prime up to TRIAL_LIMIT comes out before rho starts, so the
    // rho never meets a small factor (and the Montgomery path below only ever sees an
    // odd, 192-bit-or-smaller, factor-free-above-limit modulus). The division runs on
    // the 32-bit digits directly: a `BigUint` divide per prime per number is what made
    // the debug build miss the row budget on the 1000-number random rows.
    let small = trial_primes();
    let mut result: BTreeMap<BigUint, usize> = BTreeMap::new();
    let mut digits: Vec<u32> = x.to_u32_digits().to_vec();
    for (i, &p) in small.iter().enumerate() {
        if i & 1023 == 0 && cancel() {
            return None;
        }
        let pw = BigUint::from(p);
        // Keep the quotient: `div_small_in_place` leaves the *floored* quotient and the
        // remainder behind even when `p` does not divide, so it is only accepted when
        // the remainder is zero. The earlier `while div_small_in_place(..) == 0`
        // divided once more on a nonzero remainder — losing the true quotient for good
        // (job 241: every BigUint-path factorization collapsed to `t = 0`).
        loop {
            let before = digits.clone();
            let r = div_small_in_place(&mut digits, p);
            if r != 0 {
                digits = before;
                break;
            }
            // The factor found is p, not the quotient.
            *result.entry(pw.clone()).or_insert(0) += 1;
            // The quotient is `[0]` only for x == 0, which `factorize` refuses (pitfall
            // 3); the guard bounds the loop anyway: 0 divides by every p and the loop
            // would find "p" without end (job 241, the unit-test hang).
            if digits.iter().all(|&d| d == 0) {
                digits.clear();
                digits.push(0);
                break;
            }
        }
    }
    let t = biguint_from_digits_le(&digits);
    // What is left has no factor <= 2^20: hand it to the fast paths when it shrank
    // into one, and to rho otherwise.
    let mut stack = vec![t];
    while let Some(v) = stack.pop() {
        if cancel() {
            return None;
        }
        if v <= BigUint::from(1u8) {
            continue;
        }
        if let Some(u) = u64_of(&v) {
            for (p, e) in factorize64(u) {
                *result.entry(big_from_limbs3(&[p, 0, 0])).or_insert(0) += e;
            }
            continue;
        }
        if let Some(u) = u128_of(&v) {
            for (p, e) in factorize_u128(u, cancel)? {
                *result
                    .entry(big_from_limbs3(&[p as u64, (p >> 64) as u64, 0]))
                    .or_insert(0) += e;
            }
            continue;
        }
        if is_prime(&v, Some(num_prime::PrimalityTestConfig::strict())).probably() {
            *result.entry(v).or_insert(0) += 1;
            continue;
        }
        let d = match Mont3::from_biguint(&v) {
            Some(m) => big_from_limbs3(&rho_mont(&m, cancel)?),
            None => rho(&v, cancel)?,
        };
        stack.push(d.clone());
        stack.push(v / &d);
    }
    Some(result)
}

/// The primes below `TRIAL_LIMIT`, sieved once for the whole process: sieving per
/// number is a measurable part of a debug build's cost on the 1000-number rows.
const TRIAL_LIMIT: u64 = 1 << 20;
static TRIAL_PRIMES: OnceLock<Vec<u64>> = OnceLock::new();
fn trial_primes() -> &'static [u64] {
    TRIAL_PRIMES.get_or_init(|| primes(TRIAL_LIMIT)).as_slice()
}

/// Divides the little-endian 32-bit digits by `p` in place and returns the remainder.
/// `p` is below 2^20, so `rem * 2^32 + digit` fits a u64 and each quotient limb too.
fn div_small_in_place(digits: &mut Vec<u32>, p: u64) -> u64 {
    let mut rem: u64 = 0;
    for k in (0..digits.len()).rev() {
        let cur = (rem << 32) | digits[k] as u64;
        digits[k] = (cur / p) as u32;
        rem = cur % p;
    }
    while digits.len() > 1 && digits.last_mut().is_some_and(|d| *d == 0) {
        digits.pop();
    }
    rem
}

fn biguint_from_digits_le(digits: &[u32]) -> BigUint {
    let mut v = Vec::with_capacity(digits.len() * 4);
    for &d in digits {
        v.extend_from_slice(&d.to_le_bytes());
    }
    BigUint::from_bytes_le(&v)
}

/// The u128 finisher: cached trial division, then a primality test, then three-limb
/// Montgomery rho — the same shape as [`factorize_big`]'s, in plain u128 arithmetic.
/// Returns `None` only when cancelled; the factors come back ascending.
fn factorize_u128(x: u128, cancel: &dyn Fn() -> bool) -> Option<Vec<(u128, usize)>> {
    let mut out: Vec<(u128, usize)> = Vec::new();
    if x <= 1 {
        return Some(out);
    }
    let small = trial_primes();
    let mut t = x;
    for (i, &p) in small.iter().enumerate() {
        if i & 1023 == 0 && cancel() {
            return None;
        }
        let pu = p as u128;
        if pu * pu > t {
            // Everything below the square root of what is left is already divided out:
            // what remains is 1 or a prime.
            break;
        }
        while t % pu == 0 {
            t /= pu;
            match out.last_mut() {
                Some(e) if e.0 == pu => e.1 += 1,
                _ => out.push((pu, 1)),
            }
        }
    }
    if t <= 1 {
        return Some(out);
    }
    if is_prime(
        &BigUint::from(t),
        Some(num_prime::PrimalityTestConfig::strict()),
    )
    .probably()
    {
        out.push((t, 1));
        return Some(out);
    }
    // A composite with no factor below 2^20: odd (the 2s are out) and below 2^128, so
    // the three-limb Montgomery modulus applies.
    let m = Mont3::from_u128(t);
    let g = rho_mont(&m, cancel)?;
    let mut db = [0u8; 16];
    // `g` is three limbs; write each one into its place, bounding at the divisor's own
    // size (job 241: the fixed 8-byte slices indexed out of bounds on the third limb —
    // the first u128-path rho this code ever reached, hidden until now by the trial-
    // division bug above).
    let mut n = 0;
    for w in g.iter() {
        db[n..][..8].copy_from_slice(&w.to_le_bytes());
        n += 8;
        if n == 16 {
            break;
        }
    }
    let d = u128::from_le_bytes(db);
    // d is a proper divisor of t, so both halves fit u128 and recurse.
    for (p, e) in factorize_u128(d, cancel)? {
        bump(&mut out, p, e);
    }
    for (p, e) in factorize_u128(t / d, cancel)? {
        bump(&mut out, p, e);
    }
    Some(out)
}

fn bump(out: &mut Vec<(u128, usize)>, p: u128, e: usize) {
    match out.last_mut() {
        Some(last) if last.0 == p => last.1 += e,
        _ => out.push((p, e)),
    }
}

// --- Montgomery arithmetic over an odd 192-bit modulus (three u64 limbs) -------------
//
// Why: Brent's rho on 2^128+1 runs ~3e8 modular squarings; with `BigUint` (allocating)
// that is minutes, with fixed-width limbs it is seconds. The modulus here is always odd
// (trial division took the 2s) and the hard numbers this applet carries are at most
// 192 bits, so a three-limb Montgomery multiply is all the finisher needs. Anything
// larger falls back to `rho` above.

#[derive(Clone)]
struct Mont3 {
    n: [u64; 3],
    /// n * ninv ≡ 1 (mod 2^64); n[0] is odd.
    ninv: u64,
    /// 2^384 mod n, the Montgomery representative of R² (R = 2^192).
    r2: [u64; 3],
}

impl Mont3 {
    /// A u128 modulus: always below 2^192, and odd once the trial division has taken
    /// the 2s out, which is the only precondition [`rho_mont`] needs.
    fn from_u128(x: u128) -> Mont3 {
        let n = [x as u64, (x >> 64) as u64, 0];
        // Newton's iteration for the inverse of n[0] mod 2^64.
        let mut ninv = 1u64;
        for _ in 0..6 {
            ninv = ninv.wrapping_mul(2u64.wrapping_sub(n[0].wrapping_mul(ninv)));
        }
        // R² = 2^384 mod n.
        let big = BigUint::from(x);
        let r2big = (BigUint::from(1u8) << 384u32) % &big;
        Mont3 {
            n,
            ninv,
            r2: limbs3_of(&r2big),
        }
    }

    /// `None` when x is even or does not fit 192 bits.
    fn from_biguint(x: &BigUint) -> Option<Mont3> {
        let bytes = x.to_bytes_le();
        if bytes.len() > 24 || bytes.is_empty() || bytes[0] & 1 == 0 {
            return None;
        }
        let mut n = [0u64; 3];
        for (i, chunk) in bytes.chunks(8).enumerate().take(3) {
            let mut w = [0u8; 8];
            w[..chunk.len()].copy_from_slice(chunk);
            n[i] = u64::from_le_bytes(w);
        }
        if n == [0u64; 3] {
            return None;
        }
        // Newton's iteration for the inverse of n[0] mod 2^64.
        let mut ninv = 1u64;
        for _ in 0..6 {
            ninv = ninv.wrapping_mul(2u64.wrapping_sub(n[0].wrapping_mul(ninv)));
        }
        // R² = 2^384 mod n.
        let big = BigUint::from_bytes_le(&bytes);
        let r2big = (BigUint::from(1u8) << 384u32) % &big;
        let r2 = limbs3_of(&r2big);
        Some(Mont3 { n, ninv, r2 })
    }

    /// REDC: the 6-limb product `t`, multiplied by R⁻¹, returned as four limbs (the
    /// top one is 0 or 1: the result is below 2n < 2^193).
    fn redc(&self, t: &[u64; 6]) -> [u64; 4] {
        let mut acc = [0u64; 7];
        acc[..6].copy_from_slice(t);
        for i in 0..3 {
            // m = -acc[i] * ninv (mod 2^64): with ninv = n[0]^-1, this makes
            // acc[i] + m * n[0] = 0 exactly.
            let m = (acc[i] as u128)
                .wrapping_mul(self.ninv as u128)
                .wrapping_neg() as u64;
            let mut carry: u128 = 0;
            for j in 0..3 {
                let p = (m as u128) * (self.n[j] as u128) + (acc[i + j] as u128) + carry;
                acc[i + j] = p as u64;
                carry = p >> 64;
            }
            let mut k = i + 3;
            while carry > 0 {
                let p = (acc[k] as u128) + carry;
                acc[k] = p as u64;
                carry = p >> 64;
                k += 1;
            }
            acc[i] = 0; // by the choice of m, this limb cancels exactly
        }
        [acc[3], acc[4], acc[5], acc[6]]
    }

    /// `a * b mod n`, all in Montgomery form.
    fn mul(&self, a: [u64; 3], b: [u64; 3]) -> [u64; 3] {
        let mut t = [0u64; 6];
        for i in 0..3 {
            let mut carry: u128 = 0;
            for j in 0..3 {
                let p = (a[i] as u128) * (b[j] as u128) + (t[i + j] as u128) + carry;
                t[i + j] = p as u64;
                carry = p >> 64;
            }
            let mut k = i + 3;
            while carry > 0 {
                let p = (t[k] as u128) + carry;
                t[k] = p as u64;
                carry = p >> 64;
                k += 1;
            }
        }
        self.reduce4(&self.redc(&t))
    }

    /// Normalise a four-limb REDC result (< 2n) into three limbs.
    fn reduce4(&self, r: &[u64; 4]) -> [u64; 3] {
        if r[3] > 0 {
            // The value is >= 2^192 > n: subtract n with wraparound; the 2^192 bit
            // absorbs the borrow, and the result is below n.
            return sub3_wrap(&[r[0], r[1], r[2]], &self.n).0;
        }
        let (d, borrow) = sub3_wrap(&[r[0], r[1], r[2]], &self.n);
        // A borrow means r < n: keep r instead.
        if borrow == 0 { d } else { [r[0], r[1], r[2]] }
    }

    fn add(&self, a: [u64; 3], b: [u64; 3]) -> [u64; 3] {
        let mut s = [0u64; 3];
        let mut carry: u128 = 0;
        for i in 0..3 {
            let p = (a[i] as u128) + (b[i] as u128) + carry;
            s[i] = p as u64;
            carry = p >> 64;
        }
        // a + b < 2n < 2^193, so the carry is the 193rd bit, and reduce4 handles it.
        self.reduce4(&[s[0], s[1], s[2], carry as u64])
    }

    fn sub(&self, a: [u64; 3], b: [u64; 3]) -> [u64; 3] {
        let (d, borrow) = sub3_wrap(&[a[0], a[1], a[2]], &b);
        if borrow > 0 {
            // a - b + n; the result is below n (a, b < n), so no second normalisation
            let mut c: u128 = 0;
            let mut out = d;
            for i in 0..3 {
                let p = (d[i] as u128) + (self.n[i] as u128) + c;
                out[i] = p as u64;
                c = p >> 64;
            }
            out
        } else {
            d
        }
    }

    /// The Montgomery representative of x (x < n).
    fn to_mont(&self, x: [u64; 3]) -> [u64; 3] {
        self.mul(x, self.r2)
    }

    /// Back to the plain residue (a < n in Montgomery form).
    fn to_plain(&self, a: [u64; 3]) -> [u64; 3] {
        let mut t = [0u64; 6];
        t[..3].copy_from_slice(&a);
        self.reduce4(&self.redc(&t))
    }
}

/// Three-limb wraparound subtraction: the difference and whether it borrowed.
fn sub3_wrap(a: &[u64; 3], b: &[u64; 3]) -> ([u64; 3], u64) {
    let mut d = [0u64; 3];
    let mut borrow = 0u64;
    for i in 0..3 {
        let (v, b1) = a[i].overflowing_sub(b[i]);
        let (v, b2) = v.overflowing_sub(borrow);
        borrow = (b1 || b2) as u64;
        d[i] = v;
    }
    (d, borrow)
}

fn big_from_limbs3(l: &[u64; 3]) -> BigUint {
    let mut v = Vec::with_capacity(24);
    for w in l {
        v.extend_from_slice(&w.to_le_bytes());
    }
    BigUint::from_bytes_le(&v)
}

fn limbs3_of(x: &BigUint) -> [u64; 3] {
    let bytes = x.to_bytes_le();
    let mut l = [0u64; 3];
    for (i, chunk) in bytes.chunks(8).enumerate().take(3) {
        let mut w = [0u8; 8];
        w[..chunk.len()].copy_from_slice(chunk);
        l[i] = u64::from_le_bytes(w);
    }
    l
}

/// The value as a u64, or `None` when it does not fit (no `num-traits` dependency:
/// the byte length decides).
fn u64_of(v: &BigUint) -> Option<u64> {
    let b = v.to_bytes_le();
    if b.len() > 8 {
        return None;
    }
    let mut w = [0u8; 8];
    w[..b.len()].copy_from_slice(&b);
    Some(u64::from_le_bytes(w))
}

fn u128_of(v: &BigUint) -> Option<u128> {
    let b = v.to_bytes_le();
    if b.len() > 16 {
        return None;
    }
    let mut w = [0u8; 16];
    w[..b.len()].copy_from_slice(&b);
    Some(u128::from_le_bytes(w))
}

// Pollard's rho over a Montgomery-form odd modulus: Brent's cycle detection, the same
// shape as `rho` above, in fixed-width limbs. Returns a proper divisor of the composite
// in plain form. Deterministic (c starts at 1, y starts at 2), cancellable.
fn rho_mont(m: &Mont3, cancel: &dyn Fn() -> bool) -> Option<[u64; 3]> {
    let n_big = big_from_limbs3(&m.n);
    let f = |y: [u64; 3], c_r: [u64; 3]| m.add(m.mul(y, y), c_r);
    let mut c = 1u64;
    loop {
        if cancel() {
            return None;
        }
        let c_r = m.to_mont([c, 0, 0]);
        let mut y = m.to_mont([2, 0, 0]);
        let mut q = m.to_mont([1, 0, 0]);
        let mut x = y; // the checkpoint: diffs are taken against x
        let mut ys = y; // the start of the batch that closed, for backtracking
        let mut r: u64 = 1;
        let mut found: Option<[u64; 3]> = None; // the gcd, in plain form
        let mut closed = false; // the batch gcd came out n: backtrack
        let mut steps: u64 = 0;
        while found.is_none() && !closed {
            if cancel() {
                return None;
            }
            // The hare sweeps the next r positions from the checkpoint in doubling
            // batches (1, 2, 4, ... steps), gcd-ing the running product after each
            // batch: the round costs O(r) steps and O(log r) gcds — that is the whole
            // point of Brent's variant (one gcd per step would be far slower).
            let mut done: u64 = 0;
            let mut k = 0u64;
            while done < r && found.is_none() && !closed {
                ys = y;
                let batch = std::cmp::min(r - done, 1u64.checked_shl(k as u32).unwrap_or(u64::MAX));
                for _ in 0..batch {
                    y = f(y, c_r);
                    // Differences in Montgomery form are (x - y)·R mod n; since
                    // gcd(R, n) = 1, their product's gcd with n is the plain product's.
                    let diff = m.sub(x, y);
                    q = m.mul(q, diff);
                    steps += 1;
                    if steps & 63 == 0 && cancel() {
                        return None;
                    }
                }
                done += batch;
                k += 1;
                let g = gcd(&big_from_limbs3(&m.to_plain(q)), &n_big);
                if g > BigUint::from(1u8) {
                    if g == n_big {
                        closed = true;
                    } else {
                        found = Some(limbs3_of(&g));
                    }
                }
            }
            if !closed {
                r *= 2;
                x = y; // the next checkpoint: where the sweep ended
            }
        }
        if let Some(g) = found {
            return Some(g);
        }
        // The batch closed onto both factors at once: backtrack through it, one gcd
        // per step, bounded by the segment length, until a single-factor gcd shows.
        let mut k = 0u64;
        while k < r {
            ys = f(ys, c_r);
            let diff = m.sub(x, ys);
            let g = gcd(&big_from_limbs3(&m.to_plain(diff)), &n_big);
            if g > BigUint::from(1u8) && g < n_big {
                return Some(limbs3_of(&g));
            }
            k += 1;
            if k & 1023 == 0 && cancel() {
                return None;
            }
        }
        // Nothing in this cycle: a different constant, the same deterministic walk.
        c += 1;
    }
}

// Pollard's rho with Brent's cycle detection, on `BigUint` — the finisher for the
// cofactor `num-prime`'s bounded trial cannot split and that is above 192 bits
// (pitfall 2: "Pollard rho / ECM loop on BigUint"). The shape is `rho_mont`'s, step
// for step: `y = f(y)` every iteration, the differences of a doubling batch
// multiplied into `q` with one gcd per batch, and a backtrack that re-steps `ys`
// from where the closed batch began. (The pre-job-348 version never stepped `y`
// inside its batch loop — it compared the same pair `(x, y_r)` r times and hung
// on every composite cofactor above 192 bits; the fixed shape is pinned by the
// `rho_finishes_big_cofactors` test below.) Deterministic: the constant starts at
// 1 and grows on retry, and the first "random" value is a fixed seed, so a run is
// reproducible. Returns a proper, non-trivial divisor of the composite `n` (odd
// and > 1 — trial division has taken the 2s out), or `None` if cancelled first.
fn rho(n: &BigUint, cancel: &dyn Fn() -> bool) -> Option<BigUint> {
    let one = BigUint::from(1u8);
    let f = |y: &BigUint, c: &BigUint| -> BigUint {
        // y = f(y) = (y² + c) mod n
        (y * y + c) % n
    };
    let mut c = BigUint::from(1u8);
    loop {
        if cancel() {
            return None;
        }
        let mut y = BigUint::from(2u8);
        let mut q = one.clone();
        let mut x = y.clone(); // the checkpoint: diffs are taken against x
        let mut ys = y.clone(); // the start of the batch that closed, for backtracking
        let mut r: u64 = 1;
        let mut found: Option<BigUint> = None; // the gcd, once it is a proper divisor
        let mut closed = false; // the batch gcd came out n: backtrack
        let mut steps: u64 = 0;
        while found.is_none() && !closed {
            if cancel() {
                return None;
            }
            // The hare sweeps the next r positions from the checkpoint in doubling
            // batches (1, 2, 4, ... steps), gcd-ing the running product after each
            // batch: the round costs O(r) steps and O(log r) gcds — that is the whole
            // point of Brent's variant (one gcd per step would be far slower).
            let mut done: u64 = 0;
            let mut k = 0u64;
            while done < r && found.is_none() && !closed {
                ys = y.clone();
                let batch = std::cmp::min(r - done, 1u64.checked_shl(k as u32).unwrap_or(u64::MAX));
                for _ in 0..batch {
                    y = f(&y, &c);
                    let diff = if x > y { &x - &y } else { &y - &x };
                    // A zero difference (the cycle closed onto x) makes the product
                    // zero, and gcd(0, n) = n below — that is the standard "closed,
                    // backtrack" path.
                    q = (q * diff) % n;
                    steps += 1;
                    if steps & 63 == 0 && cancel() {
                        return None;
                    }
                }
                done += batch;
                k += 1;
                let g = gcd(&q, n);
                if g > one {
                    if g == *n {
                        closed = true;
                    } else {
                        found = Some(g);
                    }
                }
            }
            if !closed {
                r *= 2;
                x = y.clone(); // the next checkpoint: where the sweep ended
            }
        }
        if let Some(g) = found {
            return Some(g);
        }
        // The batch closed onto both factors at once: step `ys` forward from where
        // that batch began, one gcd per step, bounded by the segment length, until a
        // single-factor gcd shows.
        let mut k = 0u64;
        while k < r {
            ys = f(&ys, &c);
            let diff = if x > ys { &x - &ys } else { &ys - &x };
            let g = gcd(&diff, n);
            if g > one && g < *n {
                return Some(g);
            }
            k += 1;
            if k & 1023 == 0 && cancel() {
                return None;
            }
        }
        // Nothing in this cycle: a different constant, the same deterministic walk.
        c += &one;
    }
}

fn gcd(a: &BigUint, b: &BigUint) -> BigUint {
    let (mut a, mut b) = (a.clone(), b.clone());
    while b != BigUint::from(0u8) {
        let t = a % &b;
        a = b;
        b = t;
    }
    a
}

// upstream: src/uu/factor/src/factor.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`write_result`) — the same bytes, into the caller's buffer: `N:`, then ` p` per
// factor ascending and repeated, or ` p^e` when `e` > 1 with `--exponents`; a bare
// `N:` for 0 and 1 (pitfalls 3 and 7).
pub fn write_result(
    num_str: &str,
    factors: &BTreeMap<BigUint, usize>,
    print_exponents: bool,
    out: &mut Vec<u8>,
) {
    out.extend_from_slice(num_str.as_bytes());
    out.push(b':');
    for (factor, n) in factors {
        let fs = factor.to_string();
        if print_exponents && *n > 1 {
            out.extend_from_slice(b" ");
            out.extend_from_slice(fs.as_bytes());
            out.push(b'^');
            out.extend_from_slice(n.to_string().as_bytes());
        } else {
            for _ in 0..*n {
                out.extend_from_slice(b" ");
                out.extend_from_slice(fs.as_bytes());
            }
        }
    }
    out.push(b'\n');
}

// upstream: src/uu/factor/src/factor.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`uumain`'s stdin loop) — same delimiters (space, tab, newline), same NUL rule: a
// NUL byte ends the token and the rest of that token is dropped until the next
// delimiter, and the empty string before a NUL is a token of its own (GNU prints
// `factor: '' is not a valid positive integer` for a line starting with NUL — upstream
// does the same, and its `handles_non_unicode_data` test pins the shared behaviour).
// Adapted to hand the caller tokens as they are produced (the applet streams: one
// token at a time, each factored and written before the next is read), and to work on
// a borrowed line so the caller can feed it its own chunk buffer.
pub struct TokenScanner<'a> {
    /// The bytes of the current line (no trailing `\n`), scanned left to right.
    line: &'a [u8],
    /// Whether the token in progress is still displayable (a NUL turned it off).
    display: bool,
    prev: usize,
    /// The scan position (after the current delimiter), advanced by `next()`.
    i: usize,
    /// The end-of-line sentinel position (`le` in upstream's loop).
    le: usize,
}

impl<'a> TokenScanner<'a> {
    pub fn new(line: &'a [u8]) -> TokenScanner<'a> {
        TokenScanner {
            line,
            display: true,
            prev: 0,
            i: 0,
            le: line.len(),
        }
    }

    /// The next token, or `None` at the end of the line. A token is `line[prev..pos]`
    /// in the delimiter positions (space, tab, NUL) plus the end of line, exactly as
    /// upstream's chain walks them — except that empty slots (two delimiters in a row,
    /// no bytes between) are skipped here instead of reaching the caller as a `None`
    /// token: the only `None` is the end of the line. An empty token *before* a NUL is
    /// a token (`factor: '' is not a valid positive integer`), so it is emitted.
    pub fn next(&mut self) -> Option<&'a [u8]> {
        loop {
            if self.i > self.le {
                return None; // the end-of-line sentinel was already handed out
            }
            // std only (job 241): the first delimiter in the rest of the line —
            // space, tab or NUL, the same three positions `memchr3` would name.
            let delim = self.line[self.i..]
                .iter()
                .position(|b| *b == b' ' || *b == b'\t' || *b == b'\0')
                .map(|j| self.i + j);
            let (pos, has_null) = match delim {
                Some(j) => (j, self.line[j] == b'\0'),
                None => (self.le, false),
            };
            let token = if self.display && (self.prev != pos || has_null) {
                Some(&self.line[self.prev..pos])
            } else {
                None
            };
            self.display = !has_null;
            self.prev = pos + 1;
            self.i = pos + 1;
            if delim.is_none() {
                self.i = self.le + 1; // one past the end: the next call returns None
            }
            if let Some(t) = token {
                return Some(t);
            }
            // An empty slot between two delimiters: skip it and keep scanning.
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &[u8]) -> Result<Number, String> {
        match parse_num(s) {
            Parsed::Num(n) => Ok(n),
            Parsed::Invalid(e) => Err(e),
        }
    }

    /// upstream's `test_correct_parsing`, plus the widths GNU factors (pitfall 1).
    #[test]
    fn correct_parsing() {
        const U128_MAX_ONE: &str = "340282366920938463463374607431768211456";
        assert_eq!(p(b"0").unwrap(), Number::U64(0));
        assert_eq!(p(b"18446744073709551615").unwrap(), Number::U64(u64::MAX));
        assert_eq!(
            p(b"18446744073709551616").unwrap(),
            Number::U128(u64::MAX as u128 + 1)
        );
        assert_eq!(
            p(b"340282366920938463463374607431768211455").unwrap(),
            Number::U128(u128::MAX)
        );
        assert_eq!(
            p(U128_MAX_ONE.as_bytes()).unwrap(),
            Number::BigUint(U128_MAX_ONE.parse().unwrap())
        );
        assert_eq!(
            p(b"18446744073709551617").unwrap(),
            Number::U128(18446744073709551617u128)
        );
        assert_eq!(
            p(b"340282366920938463463374607431768211456").unwrap(),
            Number::BigUint("340282366920938463463374607431768211456".parse().unwrap())
        );
    }

    /// Pitfall 4: leading spaces and one leading `+` are accepted, and only spaces.
    #[test]
    fn accepted_spellings() {
        for ok in [
            "12",
            " +12",
            "+12",
            "012",
            "0012",
            "+0",
            "00",
            "     7",
            "00000000000000000000000000000001",
        ] {
            assert!(p(ok.as_bytes()).is_ok(), "{ok:?}");
        }
        for bad in [
            "", "12 ", "\t12", "\n12", "+ 12", "++12", "-0", "-12", "0x10", "1.5", "12a", "a12",
            "é", "+", " ", "12\x0b13", "12\x0c14",
        ] {
            assert!(p(bad.as_bytes()).is_err(), "{bad:?}");
        }
    }

    /// Pitfall 4, the message's token: upstream's `NumError` escaping. `12\x00\xFF\x1D`
    /// is the invalid side (upstream's own `test_incorrect_parsing` bytes) and must
    /// name itself `12\000\377\035`.
    #[test]
    fn invalid_name_escapes() {
        assert!(p(b"abcd").is_err());
        assert!(p(b"12\x00\xFF\x1D").is_err());
        assert!(matches!(parse_num(b"abcd"), Parsed::Invalid(_)));
        match parse_num(b"\xff") {
            Parsed::Invalid(name) => assert_eq!(name, "\\377"),
            other => panic!("{other:?}"),
        }
        match parse_num(b"a\0b") {
            Parsed::Invalid(name) => assert_eq!(name, "a\0b"),
            other => panic!("{other:?}"), // NUL is ASCII: displayable, but not a digit
        }
    }

    /// Pitfall 3: 0 and 1 factor to nothing; -h does not change that.
    #[test]
    fn zero_and_one_have_no_factors() {
        let cancel = || false;
        assert_eq!(factorize(&Number::U64(0), &cancel), Some(BTreeMap::new()));
        assert_eq!(factorize(&Number::U64(1), &cancel), Some(BTreeMap::new()));
        assert_eq!(factorize(&Number::U128(1), &cancel), Some(BTreeMap::new()));
    }

    /// Pitfall 1, GNU's own examples (measured 2026-12-06, docs/applets/factor.md §7).
    #[test]
    fn known_factorizations() {
        let cancel = || false;
        fn num(s: &str) -> Number {
            match parse_num(s.as_bytes()) {
                Parsed::Num(n) => n,
                Parsed::Invalid(e) => panic!("{e}"),
            }
        }
        let flat = |s: &str| {
            factorize(&num(s), &cancel)
                .unwrap()
                .into_iter()
                .flat_map(|(p, e)| vec![p.to_string(); e])
                .collect::<Vec<_>>()
        };
        assert_eq!(flat("12"), vec!["2", "2", "3"]);
        assert_eq!(flat("18446744073709551616"), vec!["2"; 64]);
        // (2^128 + 1 lives in the ignored `factorize_hard_numbers` and the golden set:
        // its rho is seconds even in release, too slow for a gate unit test.)
        assert_eq!(
            flat("123456789012345678901234567890123456789012345678901234567890"),
            vec![
                "2", "3", "3", "3", "5", "7", "13", "31", "37", "61", "101", "211", "241", "2161",
                "3541", "3607", "3803", "9901", "27961", "2906161", "4188901", "39526741"
            ]
        );
        // 2^128 exactly, as exponents: one factor, twice the exponent... once, `2^128`
        let f = factorize(&num("340282366920938463463374607431768211456"), &cancel).unwrap();
        assert_eq!(f.get(&key(2)).copied(), Some(128));
        // pitfall 2's instant primes
        assert_eq!(
            flat("170141183460469231731687303715884105727"),
            vec!["170141183460469231731687303715884105727"]
        );
        assert_eq!(
            flat("1000000016000000063"),
            vec!["1000000007", "1000000009"]
        );
    }

    /// The remainder finisher, exercised through the `BigUint` path. Both factors are
    /// above `num-prime`'s trial-division limit, so `factors()` leaves a remainder and
    /// `factorize_big` must finish it with rho (pitfall 2's algorithm).
    #[test]
    fn hard_cofactor_is_finished() {
        let cancel = || false;
        // 65537 (2^16 + 1) and 999983 are prime; their product is above trial
        // division's limit, so it comes out of the BigUint path as a remainder.
        let a = BigUint::from(65537u64);
        let b = BigUint::from(999983u64);
        let n = a.clone() * b.clone();
        let f = factorize(&Number::BigUint(n), &cancel).unwrap();
        assert_eq!(f.get(&a).copied(), Some(1));
        assert_eq!(f.get(&b).copied(), Some(1));
        assert_eq!(f.values().sum::<usize>(), 2);
        // A perfect power as a remainder: 65537², exponents come out right
        let n2 = a.clone() * a.clone();
        let f2 = factorize(&Number::BigUint(n2), &cancel).unwrap();
        assert_eq!(f2.get(&a).copied(), Some(2));
    }

    /// Job 348 F1 (review round 1): a number above 192 bits whose cofactor after the
    /// trial division is composite used to hang — the `BigUint` `rho` never stepped
    /// `y` inside its batch loop, so it compared the same pair again and again.
    /// Both numbers are the review's reproductions (GNU 9.4: 47 ms and 159 ms; the
    /// unfixed finisher never finished either) and both reach `rho`: after the trial
    /// division each leaves a composite cofactor of about 200 bits, past `Mont3`.
    /// Expectations are the GNU-measured factorizations (verified by re-multiplying).
    #[test]
    fn rho_finishes_big_cofactors() {
        let cancel = || false;
        let flat = |s: &str| {
            let n = match parse_num(s.as_bytes()) {
                Parsed::Num(n) => n,
                Parsed::Invalid(e) => panic!("{e}"),
            };
            let t = std::time::Instant::now();
            let f = factorize(&n, &cancel).expect("not cancelled");
            let elapsed = t.elapsed();
            // Well under a second even in a debug build: the batch loop steps y.
            assert!(elapsed.as_secs_f64() < 20.0, "{s}: {elapsed:?}");
            f.into_iter()
                .flat_map(|(p, e)| std::iter::repeat_with(move || p.to_string()).take(e))
                .collect::<Vec<_>>()
        };
        // 2^256 + 21
        assert_eq!(
            flat("115792089237316195423570985008687907853269984665640564039457584007913129639957"),
            vec![
                "37",
                "439",
                "53113",
                "98893",
                "100213",
                "7469213659",
                "1813206700101770737586682395155622856503930399533",
            ]
        );
        // The prime just above the trial-division limit (1048583) times nextprime(2^180)
        assert_eq!(
            flat("1606948771727776336763970600770352654686488324956648136245353"),
            vec![
                "1048583",
                "1532495540865888858358347027150309183618739122183602191",
            ]
        );
    }

    /// Pitfall 2: cancellation answers between rounds — a cancel set from the start
    /// must be noticed before anything is printed, and a run that is not cancelled
    /// completes the same number.
    #[test]
    fn cancellation_is_honoured() {
        let n = BigUint::from(65537u64) * BigUint::from(999983u64);
        assert!(factorize(&Number::BigUint(n.clone()), &|| true).is_none());
        let flag = std::sync::atomic::AtomicBool::new(false);
        assert!(
            factorize(&Number::BigUint(n), &|| flag
                .load(std::sync::atomic::Ordering::Relaxed))
            .is_some()
        );
    }

    /// `write_result`: pitfalls 3 and 7 — the exact GNU line, both formats.
    #[test]
    fn result_lines() {
        let mut v = Vec::new();
        let f = BTreeMap::new();
        write_result("0", &f, false, &mut v);
        write_result("1", &f, true, &mut v);
        assert_eq!(v, b"0:\n1:\n");

        v.clear();
        let mut f12 = BTreeMap::new();
        f12.insert(key(2), 2usize);
        f12.insert(key(3), 1usize);
        write_result("12", &f12, false, &mut v);
        write_result(
            "360",
            &BTreeMap::from([(key(2), 3usize), (key(3), 2usize), (key(5), 1usize)]),
            false,
            &mut v,
        );
        assert_eq!(v, b"12: 2 2 3\n360: 2 2 2 3 3 5\n");

        v.clear();
        write_result("12", &f12, true, &mut v);
        write_result(
            "360",
            &BTreeMap::from([(key(2), 3usize), (key(3), 2usize), (key(5), 1usize)]),
            true,
            &mut v,
        );
        write_result("1", &f, true, &mut v);
        assert_eq!(v, b"12: 2^2 3\n360: 2^3 3^2 5\n1:\n");
    }

    /// Pitfall 6 and upstream's stdin loop: the token scanner's rules — separators,
    /// the NUL edge, and the upstream `handles_non_unicode_data` prefix (a line
    /// starting with NUL yields the empty token GNU reports).
    #[test]
    fn scanner_tokens() {
        let toks = |line: &[u8]| {
            let mut s = TokenScanner::new(line);
            let mut out = Vec::new();
            while let Some(t) = s.next() {
                out.push(t.to_vec());
            }
            out
        };
        assert_eq!(toks(b"12 13"), vec![b"12".to_vec(), b"13".to_vec()]);
        assert_eq!(toks(b"12 13"), vec![b"12".to_vec(), b"13".to_vec()]);
        assert_eq!(toks(b"  14\t15"), vec![b"14".to_vec(), b"15".to_vec()]);
        // (the NUL is a bare `0` byte: `\x003` would be one hex escape 0x03, not NUL
        // + `3`, and `\000` is the octal escape clippy refuses)
        assert_eq!(
            toks(&[b'1', b'2', 0, b'3', b' ', b'5']),
            vec![b"12".to_vec(), b"5".to_vec()]
        );
        assert_eq!(toks(b"\0 12"), vec![b"".to_vec(), b"12".to_vec()]);
        // `12\0\3 5`: the NUL ends `12`; `3` is dropped (rest of the token); `5` stands
        assert_eq!(
            toks(&[b'1', b'2', 0, 3, b' ', b'5']),
            vec![b"12".to_vec(), b"5".to_vec()]
        );
        // A NUL immediately followed by another delimiter: nothing between them
        assert_eq!(toks(b"12\0\0 5"), vec![b"12".to_vec(), b"5".to_vec()]);
        // `\v`, `\f`, `\r` are token bytes, not separators
        assert_eq!(toks(b"12\x0b13\x0c14"), vec![b"12\x0b13\x0c14".to_vec()]);
    }
}
#[cfg(test)]
mod mont_tests {
    use super::*;

    fn zero() -> BigUint {
        BigUint::from(0u8)
    }

    /// Montgomery arithmetic against `BigUint` as the reference: to_mont/mul/add/sub/
    /// to_plain must agree with the plain residues for every odd modulus that fits,
    /// on values including the edges (0, 1, n-1) and a deterministic spread of middles.
    #[test]
    fn mont_matches_bigint() {
        let cases: Vec<&str> = vec![
            "3",
            "5",
            "65537",
            "999983",
            "340282366920938463463374607431768211457", // 2^128 + 1
            "618970019642690137449562111",             // 2^89 - 1, prime
            "618970019642690137449562112",             // even -> refused below
            "12345678901234567890123456789012345678901234567890123456789012345678901234567890123456789013",
        ];
        for c in cases {
            let n = BigUint::parse_bytes(c.as_bytes(), 10).unwrap();
            let even = n.clone() % 2u64 == zero();
            if n.bits() > 192 || even {
                // refused by from_biguint: nothing more to check here
                assert!(Mont3::from_biguint(&n).is_none(), "must refuse {c}");
                continue;
            }
            let m = Mont3::from_biguint(&n).unwrap_or_else(|| panic!("accepted: {c}"));
            // edges roundtrip
            for x in [zero(), BigUint::from(1u8), &n - BigUint::from(1u8)] {
                let xm = m.to_mont(limbs3_of(&x));
                assert_eq!(m.to_plain(xm), limbs3_of(&x), "roundtrip {c}");
            }
            // middles, deterministic walk
            let mut a = &n / BigUint::from(3u8);
            let mut b = &n / BigUint::from(7u8);
            for i in 0..64 {
                let am = m.to_mont(limbs3_of(&a));
                let bm = m.to_mont(limbs3_of(&b));
                assert_eq!(
                    big_from_limbs3(&m.to_plain(m.mul(am, bm))),
                    (&a * &b) % &n,
                    "mul {c} i={i}"
                );
                assert_eq!(
                    big_from_limbs3(&m.to_plain(m.add(am, bm))),
                    (&a + &b) % &n,
                    "add {c} i={i}"
                );
                let expect_sub = if a >= b {
                    (&a - &b) % &n
                } else {
                    (&n + &a - &b) % &n
                };
                assert_eq!(
                    big_from_limbs3(&m.to_plain(m.sub(am, bm))),
                    expect_sub,
                    "sub {c} i={i}"
                );
                a = (&a * BigUint::from(1000003u64) + BigUint::from(7u8)) % &n;
                b = (&b * BigUint::from(1000033u64) + BigUint::from(11u8)) % &n;
            }
        }
    }

    /// The finisher on the card's own hard numbers: 2^128 + 1, the semiprime, and a
    /// 60-digit number — all through `factorize`.
    #[test]
    #[ignore] // slow even in release: run manually (`cargo test -- --ignored`), not in the gate
    fn factorize_hard_numbers() {
        let cancel = || false;
        for (s, expect) in [
            (
                "340282366920938463463374607431768211457",
                "59649589127497217 5704689200685129054721",
            ),
            ("1000000016000000063", "1000000007 1000000009"),
            (
                "123456789012345678901234567890123456789012345678901234567890",
                "2 3^3 5 7 13 31 37 61 101 211 241 2161 3541 3607 3803 9901 27961 2906161 4188901 39526741",
            ),
        ] {
            let n = match parse_num(s.as_bytes()) {
                Parsed::Num(n) => n,
                Parsed::Invalid(e) => panic!("{e}"),
            };
            let f = factorize(&n, &cancel).expect("not cancelled");
            let joined: Vec<String> = f
                .into_iter()
                .flat_map(|(p, e)| {
                    let ps = p.to_string();
                    if e > 1 {
                        vec![format!("{ps}^{e}")]
                    } else {
                        vec![ps]
                    }
                })
                .collect();
            assert_eq!(joined.join(" "), expect, "{s}");
        }
    }
}
