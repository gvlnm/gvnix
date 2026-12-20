// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

//! Keeping the last N lines or bytes of an input that cannot be seeked back: the ring
//! buffers of upstream's `unbounded_tail`, which are GNU's `pipe_lines`/`pipe_bytes`.
//!
// upstream: src/uu/tail/src/chunks.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`BytesChunkBuffer::fill`/`write`, `LinesChunkBuffer::fill`/`write`,
// `LinesChunk::count_lines`, `LinesChunk::calculate_bytes_offset_from`,
// `BytesChunk::from_chunk`), with only the I/O adapted (08 §1.1 approach 2):
// `BytesChunk`/`LinesChunk`'s fixed `[u8; BUFFER_SIZE]` (8 KiB, sized for `read(2)`) is
// replaced by the chunks the core already has — `ChunkIter::next_chunk` hands out the
// bytes it read, so nothing is copied on the way in and a chunk is stored as it arrived
// (`gvnix: the core's read size is 128 KiB, so a chunk is that, not BUFSIZ`). Because a
// chunk can now be any length, the "at most one chunk may be dropped per read" rule of
// `fill` became a `while`, and the final skip is applied across chunks rather than
// assumed to fit in the first one; the invariant (what is stored never exceeds what was
// asked for plus one chunk) and the output are the same.
//!
//! `ends_with` and the counting in `after_nth` are not upstream's: they are
//! the byte-level parts of `tail.c`'s `file_lines` (coreutils 9.4, lines 513-580), which
//! walks one `BUFSIZ` buffer backwards with `memrchr`. Fresh, with the reason in
//! `UPSTREAM.md`.

use gvnix_applet_api::prelude::memchr::memchr_iter;
use gvnix_applet_api::{ChunkIter, Flow, Output};
use std::collections::VecDeque;
use std::io;

/// Whether a fill ran to the end of the input or stopped because the run was cancelled.
pub enum Filled {
    Complete,
    Cancelled,
}

/// One stored piece of the input, with the number of delimiter-terminated lines in it.
struct Chunk {
    bytes: Vec<u8>,
    lines: u64,
}

/// Keeps the last `keep` lines of an input as a list of chunks (`pipe_lines`' buffer
/// list, `LinesChunkBuffer` upstream).
pub struct LineRing {
    term: u8,
    keep: u64,
    chunks: VecDeque<Chunk>,
    lines: u64,
}

impl LineRing {
    pub fn new(term: u8, keep: u64) -> LineRing {
        LineRing {
            term,
            keep,
            chunks: VecDeque::new(),
            lines: 0,
        }
    }

    /// Reads the input, keeping only what the last `keep` lines need.
    pub fn fill(
        &mut self,
        it: &mut ChunkIter,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Filled, io::Error> {
        while let Some(c) = it.next_chunk() {
            let c = c?;
            if cancelled() {
                return Ok(Filled::Cancelled);
            }
            // upstream: `LinesChunk::count_lines` (memchr over the chunk).
            let lines = memchr_iter(self.term, c).count() as u64;
            self.lines += lines;
            self.chunks.push_back(Chunk {
                bytes: c.to_vec(),
                lines,
            });
            // upstream: `LinesChunkBuffer::fill` drops the oldest chunk once the rest is
            // still more than `keep` lines.
            while self.chunks.len() > 1 && self.lines - self.chunks[0].lines > self.keep {
                self.lines -= self.chunks.pop_front().map(|c| c.lines).unwrap_or(0);
            }
        }
        // "Count the incomplete line on files that don't end with a newline." (`tail.c`
        // `pipe_lines`, and upstream's `LinesChunkBuffer::fill`). An empty list means the
        // input was empty, which has no last line to count.
        let Some(last) = self.chunks.back_mut() else {
            return Ok(Filled::Complete);
        };
        if !ends_with(&last.bytes, self.term) {
            last.lines += 1;
            self.lines += 1;
        }
        Ok(Filled::Complete)
    }

    /// Writes the last `keep` lines.
    pub fn write(&self, out: &mut Output) -> Flow {
        // upstream: skip the buffers whose lines are all before the window, then skip
        // `lines - keep` delimiters inside the first kept one (`for (tmp = first;
        // total_lines - tmp->nlines > n_lines; …)` and the `rawmemchr` loop).
        let mut skip = self.lines.saturating_sub(self.keep);
        for c in &self.chunks {
            if skip == 0 {
                if out.bytes(&c.bytes) == Flow::Stop {
                    return Flow::Stop;
                }
                continue;
            }
            if c.lines < skip {
                // Every line of this chunk is before the window.
                skip -= c.lines;
                continue;
            }
            let from = after_nth(&c.bytes, self.term, skip);
            if out.bytes(&c.bytes[from..]) == Flow::Stop {
                return Flow::Stop;
            }
            skip = 0;
        }
        Flow::Continue
    }
}

/// Keeps the last `keep` bytes of an input (`pipe_bytes`' buffer list,
/// `BytesChunkBuffer` upstream).
pub struct ByteRing {
    keep: u64,
    chunks: VecDeque<Vec<u8>>,
    bytes: u64,
}

impl ByteRing {
    pub fn new(keep: u64) -> ByteRing {
        ByteRing {
            keep,
            chunks: VecDeque::new(),
            bytes: 0,
        }
    }

    pub fn fill(
        &mut self,
        it: &mut ChunkIter,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Filled, io::Error> {
        while let Some(c) = it.next_chunk() {
            let c = c?;
            if cancelled() {
                return Ok(Filled::Cancelled);
            }
            self.bytes += c.len() as u64;
            self.chunks.push_back(c.to_vec());
            while self.chunks.len() > 1 && self.bytes - self.chunks[0].len() as u64 > self.keep {
                self.bytes -= self.chunks.pop_front().map(|c| c.len() as u64).unwrap_or(0);
            }
        }
        Ok(Filled::Complete)
    }

    pub fn write(&self, out: &mut Output) -> Flow {
        let mut skip = self.bytes.saturating_sub(self.keep);
        for c in &self.chunks {
            if skip >= c.len() as u64 {
                skip -= c.len() as u64;
                continue;
            }
            if out.bytes(&c[skip as usize..]) == Flow::Stop {
                return Flow::Stop;
            }
            skip = 0;
        }
        Flow::Continue
    }
}

/// The byte index just after the `n`-th occurrence of `term` in `b`, or `b.len()` if
/// there are fewer (`LinesChunk::calculate_bytes_offset_from`, `tail.c`'s `rawmemchr`
/// loop).
pub fn after_nth(b: &[u8], term: u8, n: u64) -> usize {
    if n == 0 {
        return 0;
    }
    let mut k = n;
    for i in memchr_iter(term, b) {
        k -= 1;
        if k == 0 {
            return i + 1;
        }
    }
    b.len()
}

/// Whether `b` ends with the delimiter (an empty `b` ends with neither).
pub fn ends_with(b: &[u8], term: u8) -> bool {
    b.last() == Some(&term)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn after_nth_counts_delimiters() {
        let b = b"a\nb\nc\n";
        assert_eq!(after_nth(b, b'\n', 0), 0);
        assert_eq!(after_nth(b, b'\n', 1), 2);
        assert_eq!(after_nth(b, b'\n', 2), 4);
        assert_eq!(after_nth(b, b'\n', 3), 6);
        assert_eq!(after_nth(b, b'\n', 9), 6, "fewer than n: the end");
        assert_eq!(after_nth(b"abc", b'\n', 2), 3);
        assert_eq!(after_nth(b"a\0b", 0, 1), 2);
    }

    #[test]
    fn a_block_ending_on_the_delimiter_is_recognised() {
        // `file_lines` counts the incomplete line on a file that does not end with the
        // delimiter (tail.c:544-546); this is that test.
        assert!(ends_with(b"x\n", b'\n') && !ends_with(b"x", b'\n') && !ends_with(b"", b'\n'));
        assert!(ends_with(b"x\0", 0) && !ends_with(b"x", 0));
    }
}
