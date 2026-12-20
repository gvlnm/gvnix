// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

//! GNU's `--random-source` byte consumer: the reference's `randread` (read the bytes)
//! and `randint_genmax` (consume them without bias), in upstream's reverse-engineered
//! port. Kept as-is except for the I/O and the error type (08 §1.1 approach 2): the
//! differences from upstream are marked `// gvnix:`, and `UPSTREAM.md` records the
//! two methods of the copied struct that this applet does not need.

use std::ops::RangeInclusive;

use crate::rand::RandErr;

/// A uniform integer generator that tries to exactly match GNU shuf's --random-source.
///
/// It's not particularly efficient and possibly not quite uniform. It should *only* be
/// used for compatibility with GNU: other modes shouldn't touch this code.
///
/// All the logic here was black box reverse engineered. It might not match up in all edge
/// cases but it gives identical results on many different large and small inputs.
///
/// To do your own experiments, start with commands like these:
///
///   printf '\x01\x02\x03\x04' | shuf -i0-255 -r --random-source=/dev/stdin
///
/// Then vary the integer range and the input and the input length. It can be useful to
/// see when exactly shuf crashes with an "end of file" error.
///
/// To spot small inconsistencies it's useful to run:
///
///   diff -y <(my_shuf ...) <(shuf -i0-{MAX} -r --random-source={INPUT}) | head -n 50
///
// upstream: src/uu/shuf/src/compat_random_source.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`RandomSourceAdapter`, `generate_at_most`, `choose_from_range`), adapted only as marked:
// the two `uucore` error constructors become the reference's two messages (`RandErr`, 04 §8:
// an applet reports an error, it does not print and exit), bytes come from the core's
// authorized `ReadHandle` through a `BufRead` (`ctx.fs().open_read`), and the tail-recursive
// retry is the loop the reference has (lib/randint.c:120-174 `while (1)`), because one
// rejected byte per iteration would otherwise be one stack frame per random byte.
// The upstream claim that this "might not match up in all edge cases" was checked here
// against the reference for the ranges GNU is called with: 200 random argument vectors,
// 12 draws each over `0..n` for n in {2,3,5,7,10,100,255,256,1000}, with 200-byte
// sources — 0 differences (the transcript of that comparison is in `UPSTREAM.md`).
pub struct RandomSourceAdapter<R> {
    reader: R,
    state: u64,
    entropy: u64,
}

impl<R> RandomSourceAdapter<R> {
    pub fn new(reader: R) -> Self {
        Self {
            reader,
            state: 0,
            entropy: 0,
        }
    }
}

impl<R: BufRead> RandomSourceAdapter<R> {
    /// `randint_genmax (s, genmax)` (lib/randint.c:114-174) with `at_most = genmax`:
    /// rejection sampling over the bytes, keeping the entropy of a rejected attempt.
    fn generate_at_most(&mut self, at_most: u64) -> Result<u64, RandErr> {
        loop {
            while self.entropy < at_most {
                let next: Option<u8> = match self.reader.fill_buf() {
                    // gvnix: `readsource`' `errno` reaches the reference through
                    // `randread_error`; the empty buffer is its `errno = 0` case
                    // ("end of file"), a failed read is its `read error` case.
                    Err(e) => return Err(RandErr::Read(e)),
                    Ok(buf) => buf.first().copied(),
                };
                match next {
                    None => return Err(RandErr::Eof),
                    Some(byte) => {
                        self.reader.consume(1);
                        // Is overflow OK here? Won't it cause bias? (Seems to work out...)
                        self.state = self.state.wrapping_mul(256).wrapping_add(byte as u64);
                        self.entropy = self.entropy.wrapping_mul(256).wrapping_add(255);
                    }
                }
            }

            if at_most == u64::MAX {
                // at_most + 1 would overflow but this case is easy.
                let val = self.state;
                self.entropy = 0;
                self.state = 0;
                return Ok(val);
            }

            let num_possibilities = at_most + 1;

            // If the generated number falls within this margin at the upper end of the
            // range then we retry to avoid modulo bias.
            let margin = ((self.entropy as u128 + 1) % num_possibilities as u128) as u64;
            let safe_zone = self.entropy - margin;

            if self.state <= safe_zone {
                let val = self.state % num_possibilities;
                // Reuse the rest of the state.
                self.state /= num_possibilities;
                // We need this subtraction, otherwise we consume new input slightly more
                // slowly than GNU. Not sure if it checks out mathematically.
                self.entropy -= at_most;
                self.entropy /= num_possibilities;
                return Ok(val);
            }

            self.state %= num_possibilities;
            self.entropy %= num_possibilities;
            // gvnix: the reference loops (lib/randint.c:119-174); upstream recursed.
        }
    }

    /// `randint_choose (s, n)` over the inclusive range `lo..=hi` (lib/randint.h:50).
    pub fn choose_from_range(&mut self, range: RangeInclusive<u64>) -> Result<u64, RandErr> {
        let offset = self.generate_at_most(*range.end() - *range.start())?;
        Ok(*range.start() + offset)
    }
}

// The same two `BufRead` imports upstream reaches through `uucore`; here they come from
// `std::io`, which the prelude re-exports as `io` — listed explicitly to keep the copied
// body free of a prelude dependency.
use std::io::BufRead; // gvnix: import, not code
