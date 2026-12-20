//! Output-name suffixes for `split` (`xaa`, `x00`, `x0a`, …) and random `mktemp` names.

use std::fmt;

const ALPHA: &[u8] = b"abcdefghijklmnopqrstuvwxyz";
const DIGITS: &[u8] = b"0123456789";
const HEX: &[u8] = b"0123456789abcdef";
/// gnulib `tempname.c` letters.
const MKTEMP: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";

/// The character set of a [`SuffixGen`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SuffixAlphabet {
    /// `a`–`z` (the `split` default).
    Alphabetic,
    /// `0`–`9` (`split -d`, `--numeric-suffixes`).
    Numeric,
    /// `0`–`9a`–`f` (`split -x`, `--hex-suffixes`).
    Hex,
}

impl SuffixAlphabet {
    fn chars(self) -> &'static [u8] {
        match self {
            SuffixAlphabet::Alphabetic => ALPHA,
            SuffixAlphabet::Numeric => DIGITS,
            SuffixAlphabet::Hex => HEX,
        }
    }
}

/// Why a [`SuffixGen`] could not be built, or a name could not be produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SuffixError {
    /// GNU: `split: ‘x’: invalid start value for numerical suffix`.
    InvalidStart,
    /// GNU: `split: numerical suffix start value is too large for the suffix length`.
    StartTooLarge,
    /// A start value was given for alphabetic suffixes.
    StartNotNumeric,
    /// The suffix buffer could not be allocated. GNU allocates it at the first `make_name`
    /// (`split.c:211-296`), not at option parsing, and dies there:
    /// `split: memory exhausted`, exit 1 — so a run that creates no file succeeds whatever
    /// the length is.
    MemoryExhausted,
}

impl fmt::Display for SuffixError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            SuffixError::InvalidStart => "invalid start value for numerical suffix",
            SuffixError::StartTooLarge => {
                "numerical suffix start value is too large for the suffix length"
            }
            SuffixError::StartNotNumeric => "a start value needs numeric or hex suffixes",
            SuffixError::MemoryExhausted => "memory exhausted",
        })
    }
}

impl std::error::Error for SuffixError {}

/// Generates `split` output suffixes in GNU order.
///
/// * Fixed length (`split -a N`): every suffix has `N` characters; after the last one
///   (`zz`, `99`, `ff`) the iterator returns `None` — GNU's `output file suffixes exhausted`.
/// * Automatic length (no `-a`, no start value): starts at 2 characters and widens like GNU:
///   `aa … yz`, then `zaaa … zyzz`, then `zzaaaa …` (numeric: `00 … 89`, `9000 … 9899`,
///   `990000 …`), so names keep sorting in creation order.
/// * A start value (`--numeric-suffixes=FROM`) fixes the length (no widening, as in GNU) and
///   must fit in it; leading zeros are ignored. Hex start values are read as hex (GNU 9.4
///   mis-reads hex digits `a`–`f` here; we use their real value).
///
/// Each item is the suffix only; the caller prepends the prefix and appends
/// `--additional-suffix`.
#[derive(Debug, Clone)]
pub struct SuffixGen {
    chars: &'static [u8],
    /// Characters absorbed into the prefix by widening (`z`, `9`, `f`).
    fixed: Vec<u8>,
    /// Indices into `chars` of the variable part, materialized at the first name — the
    /// reference's `xmalloc` in `make_name` (`split.c:211-296`), which is also where a
    /// too-large `-a` fails (`memory exhausted`).
    idx: Option<Vec<usize>>,
    /// The variable part's length, before materialization.
    init_len: usize,
    /// The start value's digits (leading zeros off), right-justified, before
    /// materialization.
    init_start: Option<Vec<usize>>,
    auto: bool,
    started: bool,
    done: bool,
}

impl SuffixGen {
    /// `length: None` (or `Some(0)`, which GNU treats the same) means the default of 2 with
    /// automatic widening; `start` is the `--numeric-suffixes=`/`--hex-suffixes=` value.
    pub fn new(
        alphabet: SuffixAlphabet,
        length: Option<usize>,
        start: Option<&str>,
    ) -> Result<SuffixGen, SuffixError> {
        let chars = alphabet.chars();
        let explicit = length.filter(|&l| l > 0);
        let len = explicit.unwrap_or(2);
        // The variable part's buffer is not built here: the reference builds it at the
        // first `make_name`, and an allocation failure there is `memory exhausted` —
        // building it now would die at option parsing, where the reference does not.
        let mut init_start = None;
        if let Some(s) = start {
            if alphabet == SuffixAlphabet::Alphabetic {
                return Err(SuffixError::StartNotNumeric);
            }
            if s.is_empty() {
                return Err(SuffixError::InvalidStart);
            }
            let mut digits = Vec::with_capacity(s.len());
            for c in s.bytes() {
                let i = chars
                    .iter()
                    .position(|&a| a == c.to_ascii_lowercase())
                    .ok_or(SuffixError::InvalidStart)?;
                digits.push(i);
            }
            let first_nonzero = digits
                .iter()
                .position(|&d| d != 0)
                .unwrap_or(digits.len() - 1);
            let digits = &digits[first_nonzero..];
            if digits.len() > len {
                return Err(SuffixError::StartTooLarge);
            }
            init_start = Some(digits.to_vec());
        }
        Ok(SuffixGen {
            chars,
            fixed: Vec::new(),
            idx: None,
            init_len: len,
            init_start,
            auto: explicit.is_none() && start.is_none(),
            started: false,
            done: false,
        })
    }

    /// Alphabetic suffixes with GNU's default automatic length (`xaa`, `xab`, …).
    pub fn alphabetic() -> SuffixGen {
        SuffixGen {
            chars: ALPHA,
            fixed: Vec::new(),
            idx: None,
            init_len: 2,
            init_start: None,
            auto: true,
            started: false,
            done: false,
        }
    }

    /// Materializes the variable part's buffer: the reference's `xmalloc` at the first
    /// `make_name`. `false` when the allocation fails — the caller answers with the
    /// reference's `memory exhausted`.
    fn materialize(&mut self) -> bool {
        if self.idx.is_some() {
            return true;
        }
        let mut v = Vec::new();
        if v.try_reserve_exact(self.init_len).is_err() {
            return false;
        }
        v.resize(self.init_len, 0);
        if let Some(d) = &self.init_start {
            v[self.init_len - d.len()..].copy_from_slice(d);
        }
        self.idx = Some(v);
        true
    }

    /// The suffix length `split -n COUNT` needs: the fewest characters that can number
    /// `start + count` files (GNU: `the suffix length needs to be at least N` when `-a` is
    /// smaller; otherwise it uses this length instead of the default 2 when larger).
    pub fn required_length(alphabet: SuffixAlphabet, count: u64, start: u64) -> usize {
        let base = alphabet.chars().len() as u128;
        let need = u128::from(start) + u128::from(count);
        let mut len = 1;
        let mut cap = base;
        while cap < need {
            cap *= base;
            len += 1;
        }
        len
    }

    fn current(&self) -> Option<String> {
        let idx = self.idx.as_ref()?;
        let mut s = String::with_capacity(self.fixed.len() + idx.len());
        s.extend(self.fixed.iter().map(|&c| char::from(c)));
        s.extend(idx.iter().map(|&i| char::from(self.chars[i])));
        Some(s)
    }

    /// The next suffix in place: `Ok(false)` when the names run out, `Err` when widening
    /// cannot allocate the longer suffix (`memory exhausted`, as at the first name).
    fn advance(&mut self) -> Result<bool, SuffixError> {
        let Some(idx) = self.idx.as_mut() else {
            return Err(SuffixError::MemoryExhausted);
        };
        let last = self.chars.len() - 1;
        let mut i = idx.len();
        while i > 0 {
            i -= 1;
            idx[i] += 1;
            if self.auto && i == 0 && idx[0] == last {
                // Widen: the leading character joins the fixed part and the variable part
                // grows by one, restarting at all-first-characters.
                self.fixed.push(self.chars[last]);
                let n = idx.len() + 1;
                idx.clear();
                if idx.try_reserve_exact(n).is_err() {
                    return Err(SuffixError::MemoryExhausted);
                }
                idx.resize(n, 0);
                return Ok(true);
            }
            if idx[i] <= last {
                return Ok(true);
            }
            idx[i] = 0;
        }
        Ok(false)
    }
}

impl Iterator for SuffixGen {
    /// The suffix, or the reason it could not be produced (the first one fails there when
    /// the buffer's allocation fails: the reference's `memory exhausted`); `None` when
    /// the names run out.
    type Item = Result<String, SuffixError>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.done {
            return None;
        }
        if !self.started {
            if !self.materialize() {
                self.done = true;
                return Some(Err(SuffixError::MemoryExhausted));
            }
            self.started = true;
        } else {
            match self.advance() {
                Ok(true) => {}
                Ok(false) => {
                    self.done = true;
                    return None;
                }
                Err(e) => {
                    self.done = true;
                    return Some(Err(e));
                }
            }
        }
        match self.current() {
            Some(name) => Some(Ok(name)),
            None => {
                self.done = true;
                Some(Err(SuffixError::MemoryExhausted))
            }
        }
    }
}

/// A random `mktemp` replacement for a run of `len` `X`s, from gnulib's 62-letter alphabet
/// (`a-zA-Z0-9`). `random` supplies entropy (the applet takes it from its context; helpers
/// never read the system RNG).
pub fn mktemp_suffix(len: usize, random: &mut dyn FnMut() -> u64) -> String {
    let n = MKTEMP.len() as u64;
    // Ten letters come from one draw, so a draw is kept only below the largest multiple of
    // 62^10 that fits; a multiple of 62 alone leaves the tenth letter biased. This is
    // gnulib's `BIASED_MIN` (lib/tempname.c, `random_bits` callers).
    const POW10: u64 = 62u64.pow(10);
    let limit = u64::MAX - u64::MAX % POW10;
    let mut s = String::with_capacity(len);
    let mut pool = 0u64;
    let mut left = 0;
    while s.len() < len {
        if left == 0 {
            pool = loop {
                let v = random();
                if v < limit {
                    break v;
                }
            };
            // 62^10 < 2^64: ten letters per draw.
            left = 10;
        }
        s.push(char::from(MKTEMP[(pool % n) as usize]));
        pool /= n;
        left -= 1;
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk(a: SuffixAlphabet, len: Option<usize>, start: Option<&str>) -> SuffixGen {
        match SuffixGen::new(a, len, start) {
            Ok(g) => g,
            Err(e) => panic!("{e}"),
        }
    }

    /// The suffixes, unwrapped: the test lengths are small, so the materialization never
    /// fails here.
    fn names<I>(it: I) -> Vec<String>
    where
        I: Iterator<Item = Result<String, SuffixError>>,
    {
        it.map(|r| r.unwrap()).collect()
    }

    /// api-0.89 (split's review): `split -a 66542562175252` builds the generator without
    /// allocating (GNU parses it and exits 0 on empty input); the first name is `memory
    /// exhausted`, and the generator ends there.
    #[test]
    fn a_huge_length_fails_at_the_first_name_not_before() {
        let t = std::time::Instant::now();
        let mut g = mk(SuffixAlphabet::Alphabetic, Some(66_542_562_175_252), None);
        assert!(t.elapsed() < std::time::Duration::from_secs(1));
        assert_eq!(g.next(), Some(Err(SuffixError::MemoryExhausted)));
        assert_eq!(g.next(), None);
        let mut g = mk(SuffixAlphabet::Numeric, Some(usize::MAX / 4), Some("7"));
        assert_eq!(g.next(), Some(Err(SuffixError::MemoryExhausted)));
        assert_eq!(SuffixError::MemoryExhausted.to_string(), "memory exhausted");
    }

    // `seq N | split -l1` in a temp dir; `ls` (GNU 9.4)
    #[test]
    fn alphabetic_auto_widening() {
        let all = names(SuffixGen::alphabetic().take(700));
        assert_eq!(&all[..3], ["aa", "ab", "ac"]);
        assert_eq!(all[25], "az");
        assert_eq!(all[26], "ba");
        assert_eq!(all[649], "yz");
        assert_eq!(all[650], "zaaa");
        assert_eq!(all[675], "zaaz");
        assert_eq!(all[676], "zaba");
        assert_eq!(all[699], "zabx");
        let mut sorted = all.clone();
        sorted.sort();
        assert_eq!(sorted, all, "names sort in creation order");
        // The second widening: after zyzz comes zzaaaa.
        let g = SuffixGen::alphabetic();
        let n = 650 + 25 * 26 * 26;
        let v = names(g.skip(n - 1).take(2));
        assert_eq!(v, ["zyzz", "zzaaaa"]);
    }

    #[test]
    fn numeric_and_hex_auto() {
        let d = names(mk(SuffixAlphabet::Numeric, None, None).take(9101));
        assert_eq!(&d[..2], ["00", "01"]);
        assert_eq!(&d[88..92], ["88", "89", "9000", "9001"]);
        assert_eq!(d.len(), 9101);
        assert_eq!(d[989], "9899");
        assert_eq!(d[990], "990000");
        // `seq 9100 | split -d -l1`: file 9000 (0-based 8997) is x998007.
        assert_eq!(&d[8997..9000], ["998007", "998008", "998009"]);
        let x = names(mk(SuffixAlphabet::Hex, None, None).take(300));
        assert_eq!(&x[237..242], ["ed", "ee", "ef", "f000", "f001"]);
        assert_eq!(x[253], "f00d");
    }

    #[test]
    fn fixed_length_exhaustion() {
        // `split -a1 -l1` on 30 lines: xa … xz, then "output file suffixes exhausted".
        let v = names(mk(SuffixAlphabet::Alphabetic, Some(1), None));
        assert_eq!(v.len(), 26);
        assert_eq!((v[0].as_str(), v[25].as_str()), ("a", "z"));
        // `split -a2 -l1` on 677 lines: 676 files ending in xzz.
        let mut g = mk(SuffixAlphabet::Alphabetic, Some(2), None);
        assert_eq!(g.by_ref().count(), 676);
        assert_eq!(g.next(), None);
        let v = names(mk(SuffixAlphabet::Numeric, Some(3), None).take(3));
        assert_eq!(v, ["000", "001", "002"]);
        assert_eq!(
            mk(SuffixAlphabet::Numeric, Some(2), None).last(),
            Some(Ok("99".to_string()))
        );
        assert_eq!(mk(SuffixAlphabet::Hex, Some(2), None).count(), 256);
        // -a0 is the default.
        let v = names(
            mk(SuffixAlphabet::Alphabetic, Some(0), None)
                .skip(650)
                .take(1),
        );
        assert_eq!(v, ["zaaa"]);
    }

    // `split --numeric-suffixes=FROM -l1`
    #[test]
    fn start_values() {
        let v = names(mk(SuffixAlphabet::Numeric, None, Some("7")).take(5));
        assert_eq!(v, ["07", "08", "09", "10", "11"]);
        // Start disables widening: x95 … x99, then exhausted.
        let v = names(mk(SuffixAlphabet::Numeric, None, Some("95")));
        assert_eq!(v, ["95", "96", "97", "98", "99"]);
        let v = names(mk(SuffixAlphabet::Numeric, None, Some("007")).take(1));
        assert_eq!(v, ["07"]);
        let v = names(mk(SuffixAlphabet::Numeric, Some(3), Some("5")).take(1));
        assert_eq!(v, ["005"]);
        let v = names(mk(SuffixAlphabet::Hex, None, Some("fe")));
        assert_eq!(v, ["fe", "ff"]);
        let v = names(mk(SuffixAlphabet::Numeric, Some(1), Some("9")));
        assert_eq!(v, ["9"]);
        let v = names(mk(SuffixAlphabet::Numeric, Some(2), Some("0")).take(1));
        assert_eq!(v, ["00"]);
        let err = |l, s| SuffixGen::new(SuffixAlphabet::Numeric, l, Some(s)).err();
        assert_eq!(err(None, "123"), Some(SuffixError::StartTooLarge));
        assert_eq!(err(Some(1), "12"), Some(SuffixError::StartTooLarge));
        assert_eq!(err(None, "x"), Some(SuffixError::InvalidStart));
        assert_eq!(err(None, ""), Some(SuffixError::InvalidStart));
        assert_eq!(err(None, "1a"), Some(SuffixError::InvalidStart));
        assert_eq!(
            SuffixGen::new(SuffixAlphabet::Alphabetic, None, Some("1")).err(),
            Some(SuffixError::StartNotNumeric)
        );
        assert_eq!(
            SuffixError::StartTooLarge.to_string(),
            "numerical suffix start value is too large for the suffix length"
        );
    }

    // `split -n COUNT` (GNU 9.4): -n 700 → xaaa…, -d -n 101 → x000…, -a1 -n 27 → "needs to be
    // at least 2", --numeric-suffixes=5 -n 96 → x005 … x100.
    #[test]
    fn required_lengths() {
        use SuffixAlphabet::*;
        assert_eq!(SuffixGen::required_length(Alphabetic, 26, 0), 1);
        assert_eq!(SuffixGen::required_length(Alphabetic, 27, 0), 2);
        assert_eq!(SuffixGen::required_length(Alphabetic, 52, 0), 2);
        assert_eq!(SuffixGen::required_length(Alphabetic, 676, 0), 2);
        assert_eq!(SuffixGen::required_length(Alphabetic, 677, 0), 3);
        assert_eq!(SuffixGen::required_length(Alphabetic, 700, 0), 3);
        assert_eq!(SuffixGen::required_length(Numeric, 11, 0), 2);
        assert_eq!(SuffixGen::required_length(Numeric, 101, 0), 3);
        assert_eq!(SuffixGen::required_length(Numeric, 96, 5), 3);
        assert_eq!(SuffixGen::required_length(Numeric, 95, 5), 2);
        assert_eq!(SuffixGen::required_length(Hex, 300, 0), 3);
        assert_eq!(SuffixGen::required_length(Numeric, 1, 0), 1);
        assert_eq!(SuffixGen::required_length(Numeric, u64::MAX, u64::MAX), 20);
    }

    #[test]
    fn mktemp_names() {
        let mut state = 0x1234_5678_9abc_def0u64;
        let mut rng = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        let a = mktemp_suffix(10, &mut rng);
        let b = mktemp_suffix(25, &mut rng);
        assert_eq!(a.len(), 10);
        assert_eq!(b.len(), 25);
        assert_ne!(a, b[..10]);
        assert!(
            a.bytes()
                .chain(b.bytes())
                .all(|c| c.is_ascii_alphanumeric())
        );
        assert_eq!(mktemp_suffix(0, &mut rng), "");
        // Rejection sampling: values in the biased tail are skipped.
        let mut seq = [u64::MAX, 0].into_iter();
        let mut r = || seq.next().unwrap_or(0);
        assert_eq!(mktemp_suffix(3, &mut r), "aaa");
        let mut one = || 1u64;
        assert_eq!(mktemp_suffix(2, &mut one), "ba");
        // The tail above the last multiple of 62^10 is skipped too, not only above the last
        // multiple of 62 (the tenth letter would be biased otherwise; gnulib's BIASED_MIN).
        let pow10 = 62u64.pow(10);
        let tail = u64::MAX - u64::MAX % pow10; // first rejected value
        assert_eq!(tail % 62, 0, "a multiple of 62: the old limit kept it");
        let mut seq = [tail, 0].into_iter();
        let mut r = || seq.next().unwrap_or(0);
        assert_eq!(mktemp_suffix(10, &mut r), "aaaaaaaaaa");
    }
}
