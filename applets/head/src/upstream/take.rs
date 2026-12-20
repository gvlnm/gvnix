// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

//! Take the first, or all but the last, N lines or bytes of the stage input.

use gvnix_applet_api::prelude::*;
use gvnix_applet_api::{ChunkIter, Output};
use std::collections::VecDeque;

/// What stopped a copy: a read error (reported GNU-style by the caller), a downstream that
/// closed (`Flow::Stop`), or a cancelled run.
#[derive(Debug)]
pub enum TakeError {
    Io(std::io::Error),
    Stopped,
    Cancelled,
}

// gvnix: upstream reads from an `impl Read`; the stage hands out borrowed chunks, and a long
// copy must watch for cancellation (05 §G7). Every algorithm below pulls its input here.
//
// GNU `head` stops reading at the byte after the last one it prints — `head_bytes` reads at
// most what it still has to print, `head_lines` seeks back past the line it ended on, and
// the backwards forms seek back over what they held — so a later reader of the same
// descriptor continues there. The contract owns that now: `next_chunk_max` bounds the read
// and `unread` gives consumed bytes back by seeking (04 §5, api-0.14). Only a shared
// seekable file (the stage's stdin when it is a regular file, or `< f`) can be seeked
// back; a pipe, a plain operand file or an in-process edge keeps what it read, and the
// copies below do not care which one they have.
pub struct Chunks<'a> {
    it: ChunkIter<'a>,
    ctx: &'a RunCtx,
}

impl<'a> Chunks<'a> {
    pub fn new(it: ChunkIter<'a>, ctx: &'a RunCtx) -> Chunks<'a> {
        Chunks { it, ctx }
    }

    /// The next non-empty chunk, `None` at end of input.
    fn next(&mut self) -> Result<Option<&[u8]>, TakeError> {
        self.next_max(usize::MAX)
    }

    /// `next`, but the input is asked for at most `max` bytes (`ChunkIter::next_chunk_max`):
    /// an OS stream is read for no more than that, and what is already buffered is handed
    /// out up to that point with the rest left in the input.
    fn next_max(&mut self, max: usize) -> Result<Option<&[u8]>, TakeError> {
        if self.ctx.cancelled() {
            return Err(TakeError::Cancelled);
        }
        match self.it.next_chunk_max(max) {
            Some(Ok(c)) => Ok(Some(c)),
            Some(Err(e)) => Err(TakeError::Io(e)),
            None => Ok(None),
        }
    }

    /// Gives back the last `n` bytes this copy took and did not print, and says how many the
    /// input took back (`ChunkIter::unread`). That is the core's version of GNU's seek past
    /// the bytes it printed: on a shared seekable stdin the next read — another `-` operand,
    /// or the next process that inherits the descriptor — starts at those bytes. Everywhere
    /// else it returns 0 and the read-ahead is gone, exactly as GNU's failed seek leaves it.
    pub fn unread(&mut self, n: u64) -> u64 {
        self.it.unread(n)
    }
}

// gvnix: upstream writes through `io::Write` into process stdout; here it is the stage's
// output port, and `Flow::Stop` ends the run (04 §4).
fn write(out: &mut Output, b: &[u8]) -> Result<(), TakeError> {
    if out.bytes(b) == Flow::Stop {
        return Err(TakeError::Stopped);
    }
    Ok(())
}

/// upstream: src/uu/head/src/head.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
/// (`print_n_bytes`, which is `io::copy(input.take(n), stdout)`). The read is bounded by
/// what is left of the count, as GNU's `head_bytes` reads `MIN (bytes_remaining, size)`.
pub fn take_bytes(chunks: &mut Chunks, out: &mut Output, n: u64) -> Result<(), TakeError> {
    let mut left = n;
    while left > 0 {
        // Never read past the count: `head -c 2` takes two bytes and leaves the rest of a
        // pipe to whoever reads it next, as GNU does.
        let want = usize::try_from(left).unwrap_or(usize::MAX);
        let Some(chunk) = chunks.next_max(want)? else {
            return Ok(());
        };
        write(out, chunk)?;
        // `next_chunk_max` asked for at most `want`, so this cannot underflow.
        left -= chunk.len() as u64;
    }
    Ok(())
}

/// upstream: src/uu/head/src/take.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
/// (`TakeLines::read` and `take_lines`) with src/uu/head/src/head.rs's `print_n_lines`,
/// adapted: instead of wrapping a reader, the bytes up to and including the `n`th separator
/// are written as they are found and the read stops there — what GNU's `head_lines` does,
/// including seeking back over the rest of the buffer so a shared stdin continues at the
/// next byte.
pub fn take_lines(
    chunks: &mut Chunks,
    out: &mut Output,
    n: u64,
    separator: u8,
) -> Result<(), TakeError> {
    let mut left = n;
    while left > 0 {
        let Some(chunk) = chunks.next()? else {
            return Ok(());
        };
        for at in memchr::memchr_iter(separator, chunk) {
            left -= 1;
            if left == 0 {
                write(out, &chunk[..=at])?;
                // GNU: `lseek (infd, bytes_read - (p - buffer), SEEK_CUR)` — the rest of the
                // buffer goes back. On a pipe that seek fails and the read-ahead is lost,
                // exactly as it is in GNU (04 §5).
                let rest = (chunk.len() - (at + 1)) as u64;
                if rest > 0 {
                    chunks.unread(rest);
                }
                return Ok(());
            }
        }
        write(out, chunk)?;
    }
    Ok(())
}

// upstream: src/uu/head/src/take.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`TakeAllBuffer`). `fill_buffer` read one block from a `Read`; here one stage chunk fills
// one buffer, which is the same thing to this algorithm: it never assumes a chunk size.
struct TakeAllBuffer {
    buffer: Vec<u8>,
    start_index: usize,
}

impl TakeAllBuffer {
    fn new() -> Self {
        Self {
            buffer: Vec::new(),
            start_index: 0,
        }
    }

    fn fill(&mut self, chunk: &[u8]) -> usize {
        self.buffer.clear();
        self.buffer.extend_from_slice(chunk);
        self.start_index = 0;
        chunk.len()
    }

    fn write_bytes_exact(&mut self, out: &mut Output, bytes: usize) -> Result<(), TakeError> {
        let end = self.start_index + bytes;
        write(out, &self.buffer[self.start_index..end])?;
        self.start_index = end;
        debug_assert!(self.start_index <= self.buffer.len());
        Ok(())
    }

    fn write_all(&mut self, out: &mut Output) -> Result<usize, TakeError> {
        let remaining_bytes = self.remaining_bytes();
        self.write_bytes_exact(out, remaining_bytes)?;
        Ok(remaining_bytes)
    }

    fn write_bytes_limit(
        &mut self,
        out: &mut Output,
        max_bytes: usize,
    ) -> Result<usize, TakeError> {
        let bytes_to_write = self.remaining_bytes().min(max_bytes);
        self.write_bytes_exact(out, bytes_to_write)?;
        Ok(bytes_to_write)
    }

    fn remaining_buffer(&self) -> &[u8] {
        &self.buffer[self.start_index..]
    }

    fn remaining_bytes(&self) -> usize {
        self.remaining_buffer().len()
    }

    fn is_empty(&self) -> bool {
        debug_assert!(self.start_index <= self.buffer.len());
        self.start_index == self.buffer.len()
    }
}

/// Copy all but `n` bytes of the input to the output; if the input is `n` bytes or shorter
/// nothing is copied.
///
// upstream: src/uu/head/src/take.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`copy_all_but_n_bytes`), adapted: the reader is the stage's chunk iterator and the
// writer its output, and one step is done differently (below). The invariant and the
// memory bound are upstream's — the buffers hold the last `min(n, input so far)` bytes and
// never more, so memory stays proportional to `n` and one chunk, never to the input
// (spec card §7.3) — and so are the bytes it writes.
//
// gvnix: upstream copies every chunk into a `TakeAllBuffer` and only then writes what it
// can prove is not in the last `n` bytes. Here the part of a chunk that is *not* held back
// is written straight from the chunk, and only the tail that has to be held back is
// copied: `min(n, chunk)` bytes per chunk instead of `chunk` bytes. `head -c -1` over a
// 1 MiB input copies one byte per chunk this way, where it otherwise copies the whole
// input twice. It cannot borrow the held bytes from the chunk instead: the chunk iterator
// reuses its buffer, so `next_chunk` invalidates what it handed out.
pub fn copy_all_but_n_bytes(
    chunks: &mut Chunks,
    out: &mut Output,
    n: usize,
) -> Result<(), TakeError> {
    let mut buffers: VecDeque<TakeAllBuffer> = VecDeque::new();
    let mut empty_buffer_pool: Vec<TakeAllBuffer> = Vec::new();
    let mut buffered_bytes: usize = 0;
    loop {
        let Some(chunk) = chunks.next()? else {
            break;
        };
        if chunk.is_empty() {
            continue;
        }
        // The invariant says `buffered_bytes <= n`, and a chunk is at most `isize::MAX`
        // bytes, so this saturates only for an `n` no input could ever fill.
        let total = buffered_bytes.saturating_add(chunk.len());
        if total <= n {
            // Nothing is provably outside the last `n` bytes yet: hold the whole chunk.
            let mut new_buffer = empty_buffer_pool.pop().unwrap_or_else(TakeAllBuffer::new);
            new_buffer.fill(chunk);
            buffers.push_back(new_buffer);
            buffered_bytes = total;
            continue;
        }
        let mut to_write = total - n;
        // Older bytes first, and everything in the buffers is older than the chunk.
        while to_write > 0 {
            let written = match buffers.front_mut() {
                Some(front) => {
                    let w = front.write_bytes_limit(out, to_write)?;
                    if front.is_empty()
                        && let Some(b) = buffers.pop_front()
                    {
                        empty_buffer_pool.push(b);
                    }
                    w
                }
                None => 0,
            };
            if written == 0 {
                break;
            }
            to_write -= written;
            buffered_bytes -= written;
        }
        // Then the chunk's own prefix, which needs no copy.
        let from_chunk = to_write.min(chunk.len());
        if from_chunk > 0 {
            write(out, &chunk[..from_chunk])?;
        }
        let hold = &chunk[from_chunk..];
        if !hold.is_empty() {
            let mut new_buffer = empty_buffer_pool.pop().unwrap_or_else(TakeAllBuffer::new);
            new_buffer.fill(hold);
            buffers.push_back(new_buffer);
            buffered_bytes += hold.len();
        }
    }
    // Everything provably outside the last `n` bytes has been written, so the buffers hold
    // exactly the `min(n, input)` bytes that must not be. GNU's backwards path seeks back
    // to the byte after the last one it printed, leaving those bytes to the next reader of
    // the descriptor; `unread` is the contract's version of that seek.
    chunks.unread(buffered_bytes as u64);
    Ok(())
}

// upstream: src/uu/head/src/take.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`TakeAllLinesBuffer`, `BytesAndLines`).
struct TakeAllLinesBuffer {
    inner: TakeAllBuffer,
    terminated_lines: usize,
    partial_line: bool,
}

struct BytesAndLines {
    bytes: usize,
    terminated_lines: usize,
}

impl TakeAllLinesBuffer {
    fn new() -> Self {
        Self {
            inner: TakeAllBuffer::new(),
            terminated_lines: 0,
            partial_line: false,
        }
    }

    fn fill(&mut self, chunk: &[u8], separator: u8) -> BytesAndLines {
        let bytes_read = self.inner.fill(chunk);
        self.terminated_lines =
            memchr::memchr_iter(separator, self.inner.remaining_buffer()).count();
        self.partial_line = self
            .inner
            .remaining_buffer()
            .last()
            .is_some_and(|&c| c != separator);
        BytesAndLines {
            bytes: bytes_read,
            terminated_lines: self.terminated_lines,
        }
    }

    fn write_lines(
        &mut self,
        out: &mut Output,
        max_lines: usize,
        separator: u8,
    ) -> Result<BytesAndLines, TakeError> {
        debug_assert!(max_lines > 0, "must request at least 1 line");
        let ret;
        if max_lines > self.terminated_lines {
            ret = BytesAndLines {
                bytes: self.inner.write_all(out)?,
                terminated_lines: self.terminated_lines,
            };
            self.terminated_lines = 0;
        } else {
            // upstream asserts this case cannot happen; keep it total instead of panicking.
            let Some(index) =
                memchr::memchr_iter(separator, self.inner.remaining_buffer()).nth(max_lines - 1)
            else {
                return Ok(BytesAndLines {
                    bytes: 0,
                    terminated_lines: 0,
                });
            };
            // index is the offset of the separator, zero indexed: +1 bytes to write.
            let bytes_to_write = index + 1;
            self.inner.write_bytes_exact(out, bytes_to_write)?;
            ret = BytesAndLines {
                bytes: bytes_to_write,
                terminated_lines: max_lines,
            };
            self.terminated_lines -= max_lines;
        }
        Ok(ret)
    }

    fn is_empty(&self) -> bool {
        self.inner.is_empty()
    }

    fn terminated_lines(&self) -> usize {
        self.terminated_lines
    }

    /// Bytes this buffer still holds back, i.e. has taken from the input and not written.
    fn held_bytes(&self) -> usize {
        self.inner.remaining_bytes()
    }

    fn partial_line(&self) -> bool {
        self.partial_line
    }
}

/// Copy all but the last `n` lines of the input to the output; lines end with
/// `separator`, and the last line need not be terminated.
///
// upstream: src/uu/head/src/take.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`copy_all_but_n_lines`), adapted to the stage's chunk input and output. `n == 0` (copy
// everything) is handled by the caller, as upstream's `print_but_last_n_lines` does.
pub fn copy_all_but_n_lines(
    chunks: &mut Chunks,
    out: &mut Output,
    n: usize,
    separator: u8,
) -> Result<(), TakeError> {
    debug_assert!(n > 0);
    let mut buffers: VecDeque<TakeAllLinesBuffer> = VecDeque::new();
    let mut buffered_terminated_lines: usize = 0;
    let mut empty_buffers: Vec<TakeAllLinesBuffer> = Vec::new();
    loop {
        // Try to buffer enough lines that the whole front buffer can be written while
        // still keeping `n` lines back.
        loop {
            let front_buffer = buffers.front();
            if front_buffer.is_some_and(|b| {
                n.checked_add(b.terminated_lines())
                    .is_some_and(|needed| buffered_terminated_lines > needed)
            }) {
                break;
            }
            let Some(chunk) = chunks.next()? else {
                break; // end of input
            };
            let mut new_buffer = empty_buffers.pop().unwrap_or_else(TakeAllLinesBuffer::new);
            let filled = new_buffer.fill(chunk, separator);
            if filled.bytes == 0 {
                break; // end of input
            }
            buffered_terminated_lines += filled.terminated_lines;
            buffers.push_back(new_buffer);
        }

        // If we have not buffered more lines than we need to hold back, we are done.
        let last_partial = buffers.back().is_some_and(|b| b.partial_line());
        if buffered_terminated_lines < n || (buffered_terminated_lines == n && !last_partial) {
            break;
        }

        let excess_buffered_terminated_lines = buffered_terminated_lines - n;
        let lines_to_write = if last_partial {
            excess_buffered_terminated_lines + 1
        } else {
            excess_buffered_terminated_lines
        };
        let Some(front_buffer) = buffers.front_mut() else {
            break;
        };
        let write_result = front_buffer.write_lines(out, lines_to_write, separator)?;
        buffered_terminated_lines -= write_result.terminated_lines;
        if front_buffer.is_empty()
            && let Some(b) = buffers.pop_front()
        {
            empty_buffers.push(b);
        }
    }
    // As in the byte form: the buffers now hold exactly the `n` last lines (plus a trailing
    // unterminated one) that must not be written, so they go back to the input. GNU's
    // backwards path seeks to the byte after the last one it printed, and a later reader of
    // that descriptor continues there.
    let held: u64 = buffers.iter().map(|b| b.held_bytes() as u64).sum();
    chunks.unread(held);
    Ok(())
}
