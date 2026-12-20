// The u64 factorizer (job 274, gate G10): the applet's own, like the u128/BigUint
// finisher in `super` — not vendored code. It replaced the `num-prime` `factorize64`
// call on the U64 path because that path decided the benchmark rows: on the bench's
// 13-digit row (10^12..10^12+10^5) `factorize64` spent 3.8 µs a number and its bounded
// rho left semiprimes near 2^64 at up to 11 ms a number, and G10's wall budget is 1.5×
// GNU's whole pipeline. The shape follows coreutils' own (and `num-prime`'s): trial
// division by the primes below 256, a deterministic Miller-Rabin, then Pollard's rho —
// Floyd's tortoise-and-hare here, with the differences batched 32 deep into one
// Montgomery product so a gcd runs every 32 steps instead of every step — driven to
// completion, escalating to `num-prime`'s `factorize64` if eight polynomials fail
// (they never do on the corpora; the escalation is the "never give up" floor).
// The multiset of factors is the same for every method, so the bytes are unchanged;
// `tests` below pin this against `num-prime` over 2..200 000, the benchmark rows' own
// ranges, and a seeded sweep of random u64s.
//
// Cancellation: rho checks `cancelled` between polynomials, and each polynomial has a
// step budget, so a cancelled run answers within ~100 ms like the u128 finisher.

const SMALL_PRIMES: [u64; 54] = [
    2, 3, 5, 7, 11, 13, 17, 19, 23, 29, 31, 37, 41, 43, 47, 53, 59, 61, 67, 71, 73, 79, 83, 89, 97,
    101, 103, 107, 109, 113, 127, 131, 137, 139, 149, 151, 157, 163, 167, 173, 179, 181, 191, 193,
    197, 199, 211, 223, 227, 229, 233, 239, 241, 251,
];

/// The odd primes above with their floor reciprocals `m = ⌊(2^64 − 1)/p⌋`, for the
/// division-free divisibility test in `factor_into` (Granlund–Montgomery): the estimate
/// `q = ⌊t·m / 2^64⌋` is the true `⌊t/p⌋` or one less, so `t − q·p` is the remainder
/// or that plus `p`, and one conditional subtraction gives the exact remainder in five
/// or six cycles instead of the ~22 of a `u64` divide — the walk over the 53 primes is
/// what the benchmark rows spend their time in (job 274).
const TRIAL_DIV: [(u64, u64); 53] = {
    let mut table = [(0u64, 0u64); 53];
    let mut i = 0;
    while i < 53 {
        let p = SMALL_PRIMES[i + 1];
        table[i] = (p, (((1u128 << 64) - 1) / p as u128) as u64);
        i += 1;
    }
    table
};

/// 64-bit Montgomery arithmetic for an odd modulus.
struct Mont64 {
    n: u64,
    /// −n⁻¹ mod 2^64 (REDC's multiplier).
    ninv: u64,
    /// 2^128 mod n (the `to` factor).
    r2: u128,
}

impl Mont64 {
    fn new(n: u64) -> Self {
        // Newton's iteration for n⁻¹ mod 2^64: one bit per step, six steps from the
        // one bit every odd modulus shares.
        let mut inv = 1u64;
        for _ in 0..6 {
            inv = inv.wrapping_mul(2u64.wrapping_sub(n.wrapping_mul(inv)));
        }
        let r1 = (1u128 << 64) % n as u128;
        Mont64 {
            n,
            ninv: inv.wrapping_neg(),
            r2: (r1 * r1) % n as u128,
        }
    }

    /// REDC: `t·2^-64 mod n` for `t < n·2^64`. `t + m·n` can exceed 2^128 when
    /// `n ≥ 2^63`, so the halves are added separately (job 274: with the plain sum the
    /// product wrapped and rho spun forever on the semiprimes near 2^64).
    #[inline(always)]
    fn reduce(&self, t: u128) -> u64 {
        let m = (t as u64).wrapping_mul(self.ninv);
        let mn = m as u128 * self.n as u128;
        let lo = (t & 0xFFFF_FFFF_FFFF_FFFF) + (mn & 0xFFFF_FFFF_FFFF_FFFF);
        let mut r = (t >> 64) + (mn >> 64) + (lo >> 64);
        if r >= self.n as u128 {
            r -= self.n as u128;
        }
        r as u64
    }

    #[inline(always)]
    fn mul(&self, a: u64, b: u64) -> u64 {
        self.reduce(a as u128 * b as u128)
    }

    #[inline(always)]
    fn add(&self, a: u64, b: u64) -> u64 {
        let s = a as u128 + b as u128;
        if s >= self.n as u128 {
            (s - self.n as u128) as u64
        } else {
            s as u64
        }
    }

    /// `a` into the Montgomery domain.
    #[inline(always)]
    fn to(&self, a: u64) -> u64 {
        self.reduce(a as u128 * self.r2)
    }
}

/// `a·b mod m` by way of u128, for `m < 2^64`.
#[inline(always)]
fn mulmod(a: u64, b: u64, m: u64) -> u64 {
    ((a as u128 * b as u128) % m as u128) as u64
}

/// `a^e mod m` by squaring.
fn powmod(mut b: u64, mut e: u64, m: u64) -> u64 {
    let mut r = 1u64;
    b %= m;
    while e > 0 {
        if e & 1 == 1 {
            r = mulmod(r, b, m);
        }
        b = mulmod(b, b, m);
        e >>= 1;
    }
    r
}

/// Deterministic Miller-Rabin for `n < 2^64`: the seven bases of
/// <https://doi.org/10.1090/mcom/3165> (Forišek–Jančina), so the answer is exact for
/// every u64 — no probabilistic residue.
fn is_prime_mr(n: u64) -> bool {
    if n < 2 {
        return false;
    }
    for &p in &[2u64, 3, 5, 7, 11, 13, 17, 19, 23, 29, 31, 37] {
        if n % p == 0 {
            return n == p;
        }
    }
    // n − 1 = d·2^s with d odd: the test is a^d, then s squarings (job 319's bug:
    // d was never shifted, so the test was a^(n−1), and 2152302898747, 3474749660383
    // and 3825123056546413051 — composites this test must catch — came out prime).
    let mut d = n - 1;
    let s = d.trailing_zeros();
    d >>= s;
    'witness: for &a in &[2u64, 325, 9375, 28178, 450775, 9780504, 1795265022] {
        let mut x = if a % n == 0 {
            continue;
        } else {
            powmod(a, d, n)
        };
        if x == 1 || x == n - 1 {
            continue;
        }
        for _ in 1..s {
            x = mulmod(x, x, n);
            if x == n - 1 {
                continue 'witness;
            }
        }
        return false;
    }
    true
}

fn gcd(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

/// How one rho polynomial ended.
enum Rho {
    /// A non-trivial divisor.
    Factor(u64),
    /// Eight polynomials ran out of budget or cycled: escalate.
    Failed,
    /// `cancelled` between polynomials.
    Cancelled,
}

/// One polynomial `x² + c` over `Z/n`, Floyd's tortoise-and-hare, the 32 differences
/// of a batch multiplied into one Montgomery residue so the gcd runs every 32 steps.
/// A batch whose gcd is `n` re-walks its own 32 steps one gcd at a time to find the
/// first difference that shares a factor. Step budget per polynomial: 2^20 steps
/// (~10 ms), eight polynomials, `cancelled` checked between them.
fn rho(m: &Mont64, n: u64, cancel: &dyn Fn() -> bool) -> Rho {
    const ATTEMPTS: u32 = 8;
    const STEP_BUDGET: u64 = 1 << 20;
    let mut c = 1u64;
    for _ in 0..ATTEMPTS {
        let f = |x: u64| m.add(m.mul(x, x), c);
        let mut x = m.to(2);
        let mut y = m.to(2);
        let mut prod = 1u64;
        let mut steps = 0u32;
        let (mut bx, mut by) = (x, y);
        let mut budget = STEP_BUDGET;
        let result = loop {
            x = f(x);
            let t = f(y);
            y = f(t);
            let d = x.abs_diff(y);
            if d == 0 {
                break None; // cycled without a factor
            }
            prod = m.mul(prod, d);
            steps += 1;
            budget -= 1;
            if budget == 0 {
                break None;
            }
            if steps == 32 {
                let g = gcd(prod, n);
                if g == 1 {
                    prod = 1;
                    steps = 0;
                    bx = x;
                    by = y;
                } else if g < n {
                    break Some(g);
                } else {
                    let mut x = bx;
                    let mut y = by;
                    let mut found = None;
                    for _ in 0..32 {
                        x = f(x);
                        let t = f(y);
                        y = f(t);
                        let d = x.abs_diff(y);
                        if d == 0 {
                            break;
                        }
                        let g1 = gcd(d, n);
                        if g1 > 1 {
                            found = Some(g1);
                            break;
                        }
                    }
                    break found;
                }
            }
        };
        if let Some(g) = result {
            return Rho::Factor(g);
        }
        if cancel() {
            return Rho::Cancelled;
        }
        c = c.wrapping_add(65537);
        if c == 0 {
            c = 1;
        }
    }
    Rho::Failed
}

/// The prime factors of one `u64` above 1, ascending, with exponents.
///
/// `None` means the run was cancelled mid-factorization (pitfall 2), like [`crate::upstream::factorize`].
pub fn factor_pairs_u64(x: u64, cancel: &dyn Fn() -> bool) -> Option<Vec<(u64, usize)>> {
    if cancel() {
        return None;
    }

    let mut out = Vec::new();
    factor_into(x, cancel, &mut out)?;
    Some(out)
}

/// The recursion: strip the 2s, trial-divide the primes below 256, then MR and rho.
fn factor_into(x: u64, cancel: &dyn Fn() -> bool, out: &mut Vec<(u64, usize)>) -> Option<()> {
    if x < 2 {
        return Some(());
    }
    let mut t = x;
    if t % 2 == 0 {
        let mut e = 0;
        while t % 2 == 0 {
            t /= 2;
            e += 1;
        }
        out.push((2, e));
        if t == 1 {
            return Some(());
        }
    }
    // Trial division: the loop breaks at p² > t, so what survives the table is prime;
    // what survives the table's end (t > 251²) goes to MR and rho. The divisibility
    // test is multiplication, not division (see `TRIAL_DIV`).
    for &(p, m) in &TRIAL_DIV {
        if p * p > t {
            out.push((t, 1));
            return Some(());
        }
        let q = ((t as u128 * m as u128) >> 64) as u64;
        let r = t - q.wrapping_mul(p);
        let r = if r >= p { r - p } else { r };
        if r == 0 {
            let mut e = 0;
            while t % p == 0 {
                t /= p;
                e += 1;
            }
            out.push((p, e));
            if t == 1 {
                return Some(());
            }
        }
    }
    // The residual under 317² has no factor above 316, and the eleven primes from 257
    // to 313 settle it without Miller–Rabin (job 274: the bench row is 2..100 001 and
    // MR was about half of the row's factorizing time; every composite below 100 489
    // has a factor at most 316).
    if t < 100_489 {
        for &p in &[257u64, 263, 269, 271, 277, 281, 283, 293, 307, 311, 313] {
            if p * p > t {
                break;
            }
            if t % p == 0 {
                let mut e = 0;
                while t % p == 0 {
                    t /= p;
                    e += 1;
                }
                out.push((p, e));
                if t == 1 {
                    return Some(());
                }
            }
        }
        // What the walk leaves is prime: its least factor would have to be above
        // 316, so at least 317² — but we are under it.
        out.push((t, 1));
        return Some(());
    }
    if is_prime_mr(t) {
        out.push((t, 1));
        return Some(());
    }
    let m = Mont64::new(t);
    match rho(&m, t, cancel) {
        Rho::Factor(d) => {
            factor_into(d, cancel, out)?;
            factor_into(t / d, cancel, out)?;
            merge(out);
            Some(())
        }
        Rho::Failed => {
            // The "never give up" floor: num-prime's own finisher, which is correct
            // for every u64 (it just takes longer on the hard ones).
            for (p, e) in num_prime::nt_funcs::factorize64(t) {
                out.push((p, e));
            }
            merge(out);
            Some(())
        }
        Rho::Cancelled => None,
    }
}

/// Sort and sum equal keys (the two rho halves can carry the same prime).
fn merge(out: &mut Vec<(u64, usize)>) {
    out.sort_unstable();
    let mut i = 1;
    while i < out.len() {
        if out[i].0 == out[i - 1].0 {
            out[i - 1].1 += out[i].1;
            out.remove(i);
        } else {
            i += 1;
        }
    }
}

/// A u64 in decimal, no allocation (the canonical form of pitfall 4).
fn push_u64(out: &mut Vec<u8>, mut x: u64) {
    if x < 10 {
        // the common factor on the benchmark rows is a single digit (job 274)
        out.push(b'0' + x as u8);
        return;
    }
    let mut buf = [0u8; 20];
    let mut i = buf.len();
    debug_assert!(x > 0);
    while x > 0 {
        i -= 1;
        buf[i] = b'0' + (x % 10) as u8;
        x /= 10;
    }
    out.extend_from_slice(&buf[i..]);
}

/// [`crate::upstream::write_result`] for the U64 path: the same bytes — `N:` then ` p` per factor
/// ascending and repeated, or ` p^e` with `--exponents`, `N:` alone for 0 and 1 — with
/// no `BigUint` anywhere. Pinned against `write_result` in `tests` below.
pub fn write_result_u64(
    num: u64,
    factors: &[(u64, usize)],
    print_exponents: bool,
    out: &mut Vec<u8>,
) {
    push_u64(out, num);
    out.push(b':');
    for (factor, n) in factors {
        let n = *n as u64; // an exponent counts the factors: far below u64::MAX
        if print_exponents && n > 1 {
            out.push(b' ');
            push_u64(out, *factor);
            out.push(b'^');
            push_u64(out, n);
        } else {
            for _ in 0..n {
                out.push(b' ');
                push_u64(out, *factor);
            }
        }
    }
    out.push(b'\n');
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pairs(x: u64) -> Vec<(u64, usize)> {
        factor_pairs_u64(x, &|| false).unwrap()
    }

    fn lib(x: u64) -> Vec<(u64, usize)> {
        num_prime::nt_funcs::factorize64(x).into_iter().collect()
    }

    #[test]
    fn agrees_with_num_prime_up_to_200_000() {
        for x in 2..=200_000u64 {
            assert_eq!(pairs(x), lib(x), "mismatch for {x}");
        }
    }

    #[test]
    fn agrees_on_the_bench_rows_and_hard_numbers() {
        // the benchmark rows' own ranges, sparsely and densely
        for x in (1_000_000_000_000u64..1_000_000_099_999).step_by(97) {
            assert_eq!(pairs(x), lib(x), "mismatch for {x}");
        }
        for x in (18_446_744_073_709_550_616u64..=18_446_744_073_709_551_615).step_by(7) {
            assert_eq!(pairs(x), lib(x), "mismatch for {x}");
        }
        // the known-hard ones: balanced semiprimes, Mersenne, squares of primes
        for &x in &[
            18446744073709551615u64,
            9223372036854775783,  // 2^63 − 1, prime
            4611686018427387847,  // Mersenne prime
            18446744073709549589, // 2^64 − 10000000003? whatever it factors to, lib agrees
            1000000007 * 1000000009,
            3421377637 * 5391612979,
            139646831 * 132095686967,
            999999937 * 999999893,
            65537 * 65537,
            u64::MAX,
        ] {
            assert_eq!(pairs(x), lib(x), "mismatch for {x}");
        }
    }

    #[test]
    fn agrees_on_a_seeded_sweep_of_random_u64s() {
        // xorshift64*, seeded — deterministic, no rand dependency
        let mut s = 0x243F6A8885A308D3u64;
        for _ in 0..2_000 {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            let x = 2 + (s % (1u64 << (64 - 2)));
            assert_eq!(pairs(x), lib(x), "mismatch for {x}");
        }
    }

    #[test]
    fn is_prime_mr_catches_the_three_missed_composites() {
        // job 319: these three printed as primes because is_prime_mr tested a^(n−1)
        // instead of a^d. GNU factors them exactly as:
        //   2152302898747          = 6763 · 10627 · 29947
        //   3474749660383          = 1303 · 16927 · 157543
        //   3825123056546413051    = 149491 · 747451 · 34233211
        assert_eq!(
            pairs(2152302898747),
            vec![(6763, 1), (10627, 1), (29947, 1)]
        );
        assert_eq!(
            pairs(3474749660383),
            vec![(1303, 1), (16927, 1), (157543, 1)]
        );
        assert_eq!(
            pairs(3825123056546413051),
            vec![(149491, 1), (747451, 1), (34233211, 1)]
        );
        assert!(!is_prime_mr(2152302898747));
        assert!(!is_prime_mr(3474749660383));
        assert!(!is_prime_mr(3825123056546413051));
        // and the two primes near the top of the range stay prime
        assert!(is_prime_mr((1u64 << 61) - 1)); // 2^61 − 1, Mersenne prime
        assert!(is_prime_mr(u64::MAX - 58)); // 2^64 − 59
        assert_eq!(pairs((1u64 << 61) - 1), vec![((1u64 << 61) - 1, 1)]);
        assert_eq!(pairs(u64::MAX - 58), vec![(18446744073709551557, 1)]);
    }

    #[test]
    fn cancellation_is_answered() {
        let raised = || true;
        assert!(factor_pairs_u64(18446744073709550623, &raised).is_none());
    }

    #[test]
    fn write_result_u64_matches_write_result() {
        // the text route's writer must produce the very bytes the rows route prints
        for x in [
            0u64,
            1,
            2,
            12,
            360,
            1000000007,
            18446744073709551615,
            1000000016000000063,
        ] {
            let factors = if x > 1 {
                Some(pairs(x))
            } else {
                Some(Vec::new())
            };
            let factors = factors.unwrap();
            for &exp in &[false, true] {
                let canon = x.to_string();
                let map: std::collections::BTreeMap<num_bigint::BigUint, usize> = factors
                    .iter()
                    .map(|(p, e)| (num_bigint::BigUint::from(*p), *e))
                    .collect();
                let mut a = Vec::new();
                crate::upstream::write_result(&canon, &map, exp, &mut a);
                let mut b = Vec::new();
                write_result_u64(x, &factors, exp, &mut b);
                assert_eq!(a, b, "mismatch for {x}, exponents={exp}");
            }
        }
    }
}
