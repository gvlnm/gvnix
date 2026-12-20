// upstream: vendor/uutils-coreutils/src/uu/tac/src/tac.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.
//
// gvnix: copied and adapted from `vendor/uutils-coreutils/src/uu/tac/src/tac.rs`
// (uutils commit `dc1efd8`, the pin in `Cargo.lock`). The arithmetic of
// `buffer_tac`'s reverse scan is kept as it is; what changed is where the pieces
// go — a `gvnix` stage hands records to an output port instead of writing to
// stdout. UPSTREAM.md lists every difference.
//
// `buffer_tac_regex` and `translate_regex_flavor` are deliberately absent: `-r`
// is refused in step 1 (NOTES.md), so there is nothing here for them to serve.

use gvnix_applet_api::prelude::memchr::memmem;

/// One record of the reversed output.
///
/// [adapted] upstream prints each piece straight to stdout, separator included.
/// A stage cannot do that: in rows mode the separator is not data but
/// *structure* — the `TextFormatter` in `src/text.rs` puts it back on each row —
/// so a record carries the flag saying whether the bytes it was cut from end in
/// a separator, and `run.rs` sends an unterminated record as raw bytes (04 §9.1)
/// exactly as `rev` and `paste` do for a final line without a newline.
pub struct Record<'a> {
    /// The record's own bytes, without any separator.
    pub content: &'a [u8],
    /// Whether a separator follows these bytes in the input. With `-b` the
    /// separator precedes them instead, so every record cut by a match carries
    /// one and only the leading piece of the input lacks it.
    pub terminated: bool,
}

/// The reverse walk of upstream's `buffer_tac`, as an iterator over records.
///
/// upstream: `buffer_tac` (`data`, `before`, `separator`, and its
/// `following_line_start`), which is also the shape of the reference's
/// `tac_seekable`/`tac_non_seekable`: the pieces tile the input and each one ends
/// where the previous began, so walking the separators from the right prints them
/// in order.
///
/// [adapted] upstream owns the buffer it scans and keeps it to the end of the scan.
/// A stage cannot: every record it hands to its consumer becomes a value of that
/// consumer's, so holding the input as well holds it twice (a 64 MiB record costs
/// 128 MiB — G7's `tac-long-line`, NOTES.md "Memory"). So the walked region is a
/// parameter of [`Reverser::next`] rather than of the walk: what is kept here is the
/// offsets, all of them absolute, and a region that only ever gets shorter at the
/// back is all a step needs, because [`Reverser::handed_over`] bounds what the walk
/// still reads.
pub struct Reverser<'s> {
    /// The separator every step cuts at (`-s`, NUL for an empty one).
    separator: &'s [u8],
    /// Whether the separator goes in front of each record (`-b`).
    before: bool,
    /// upstream's `following_line_start`: the offset the piece printed next ends at.
    following: usize,
    /// The offset the next separator search is bounded by. upstream's literal scan
    /// gets this for free from `memmem::rfind_iter` (each search starts before the
    /// previous match); its regex scan writes it out as `this_line_end`
    /// (`&data[..this_line_end]`). It is spelled here because a caller that walks a
    /// *window* of the input rather than the whole of it (the seekable path,
    /// NOTES.md) has to stop the search at its left edge.
    limit: usize,
    /// Whether nothing has been printed yet.
    first: bool,
    /// Whether the leading piece has been printed.
    done: bool,
}

impl<'s> Reverser<'s> {
    /// Reverse the records of a region of `len` bytes, cutting it at `separator` (`-s`,
    /// NUL for an empty one — see `TacArgs::separator`), attaching each separator to the
    /// record that follows it when `before` (`-b`). The region is the one handed to the
    /// first [`Reverser::next`].
    pub fn new(separator: &'s [u8], before: bool, len: usize) -> Reverser<'s> {
        Reverser {
            separator,
            before,
            following: len,
            limit: len,
            first: true,
            done: false,
        }
    }

    /// The offset everything from on has been handed out. The bytes in front of it are
    /// all the walk still reads, so a caller may give the rest of its buffer back; the
    /// offset never grows on its own — a window walk shifts it up when it reads a block
    /// below ([`Reverser::rebase`]) — and `limit` is always inside it.
    pub fn handed_over(&self) -> usize {
        self.following
    }

    /// Shift every offset up by `added` bytes: the walked region grew at its front — a
    /// window walk ran [`Reverser::next_step`] out and read a block below the window —
    /// and every offset the scan keeps is relative to the region's start.
    pub fn rebase(&mut self, added: usize) {
        self.following += added;
        self.limit += added;
    }

    /// The leftmost offset a separator search may report: the start of the separator of
    /// the record printed last. Both bounds are upstream's — its literal scan gets the
    /// one for free from `memmem::rfind_iter`, which restarts each search below the
    /// previous match, and its regex scan writes the other out as `this_line_end`
    /// (`memmem::find_iter(&data[..this_line_end], …)`) — and they are what §7.5's
    /// "separators that overlap are not matches" rests on. `next` maintains them; they are
    /// read back here by the tests, which is where the walk is checked against upstream.
    #[cfg(test)]
    fn bounds(&self) -> (usize, usize) {
        (self.following, self.limit)
    }

    /// The next record of `data`, `None` when the region is exhausted. This is
    /// [`Reverser::next_step`] plus the leading piece ([`Reverser::finish`]); a window
    /// walk calls the two separately, because there the leading piece is only leading
    /// once the walk has reached the start of the input.
    ///
    /// `data` is the region walked so far, and it has to reach [`Reverser::handed_over`]:
    /// the piece handed out next ends there, and so does the separator of the piece
    /// before it — which the record model puts back on its own row out of `separator`,
    /// not out of these bytes.
    ///
    /// The whole-region convenience the whole-buffer walk in `run.rs` drives — the memory
    /// fallback and the unit tests' reference; the production block walk calls
    /// [`Reverser::next_step`] and [`Reverser::finish`] separately, so the two are checked
    /// against the same records.
    pub fn next<'a>(&mut self, data: &'a [u8]) -> Option<Record<'a>> {
        match self.next_step(data) {
            Some(rec) => Some(rec),
            None if !self.done => self.finish(data),
            None => None,
        }
    }

    /// The next record, or `None` when the region holds no more separator. Unlike
    /// [`Reverser::next`], this leaves the region where it is when the search runs out:
    /// a window walk reads another block below the window and continues
    /// ([`Reverser::rebase`]), and the leading piece is cut only once the walk has
    /// reached the start of the input ([`Reverser::finish`]).
    ///
    /// A record with no bytes and no separator is not returned: cutting `"b\n"` at its own
    /// newline leaves such an empty piece in front of nothing, upstream writes nothing for
    /// it, and a stage should not have to pass an empty row on for it. The state advances
    /// on every step, so skipping one cannot loop.
    pub fn next_step<'a>(&mut self, data: &'a [u8]) -> Option<Record<'a>> {
        debug_assert!(
            self.following <= data.len() && self.limit <= data.len(),
            "the walk was handed {} bytes, which does not reach its region at {}",
            data.len(),
            self.following
        );
        loop {
            if self.done {
                return None;
            }
            match memmem::rfind(&data[..self.limit], self.separator) {
                Some(i) => {
                    let slen = self.separator.len();
                    // upstream: `if before { write data[i..following]; following = i }
                    //            else { write data[i + slen..following]; following = i + slen }`
                    // The piece that is written is `content` plus its separator, which is
                    // in front of it with `-b` and behind it without.
                    let (content, terminated) = if self.before {
                        (&data[i + slen..self.following], true)
                    } else {
                        let end = if self.first {
                            self.following
                        } else {
                            self.following - slen
                        };
                        (&data[i + slen..end], !self.first)
                    };
                    self.following = if self.before { i } else { i + slen };
                    self.limit = i;
                    self.first = false;
                    if content.is_empty() && !terminated {
                        // Upstream writes nothing for this piece either (`buffer_tac`'s
                        // `written` of an empty range).
                        continue;
                    }
                    return Some(Record {
                        content,
                        terminated,
                    });
                }
                None => return None,
            }
        }
    }

    /// The leading piece: what is left of the region when no separator is found in it —
    /// the whole of it when nothing was terminated, and from the start to the first
    /// separator when something was. Upstream's tail: `write_all(&data[0..following_line_start])`.
    /// The piece still in front of the leftmost separator found carries that separator at
    /// its end when there is one — that is the common `"a\n"` left after the newline at the
    /// end of a line is cut. [`Reverser::next`] returns this itself and then `None`; a
    /// window walk calls this once the walk has reached the start of the input.
    pub fn finish<'a>(&mut self, data: &'a [u8]) -> Option<Record<'a>> {
        debug_assert!(
            self.following <= data.len(),
            "the walk was handed {} bytes, which does not reach its region at {}",
            data.len(),
            self.following
        );
        if self.done {
            return None;
        }
        let region = &data[..self.following];
        let slen = self.separator.len();
        let (content, terminated) =
            if region.len() >= slen && &region[region.len() - slen..] == self.separator {
                (&region[..region.len() - slen], true)
            } else {
                (region, false)
            };
        self.following = 0;
        self.limit = 0;
        self.first = false;
        self.done = true;
        if content.is_empty() && !terminated {
            return None;
        }
        Some(Record {
            content,
            terminated,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The bytes upstream's `buffer_tac` would write for the same arguments: the
    /// reference's own algorithm, run here so the record walk above can be checked
    /// against it without a container (`vendor/…/tac.rs`, `buffer_tac`).
    fn upstream(data: &[u8], before: bool, separator: &[u8]) -> Vec<u8> {
        let slen = separator.len();
        let mut out = Vec::new();
        let mut following_line_start = data.len();
        for i in memmem::rfind_iter(data, separator) {
            if before {
                out.extend_from_slice(&data[i..following_line_start]);
                following_line_start = i;
            } else {
                out.extend_from_slice(&data[i + slen..following_line_start]);
                following_line_start = i + slen;
            }
        }
        out.extend_from_slice(&data[0..following_line_start]);
        out
    }

    /// What `run.rs` writes for these records: raw bytes where the record carries no
    /// separator, and the `TextFormatter`'s rendering where it does.
    fn printed(records: &[(&[u8], bool)], separator: &[u8], before: bool) -> Vec<u8> {
        let mut out = Vec::new();
        for (content, terminated) in records {
            if !*terminated {
                out.extend_from_slice(content);
            } else if before {
                out.extend_from_slice(separator);
                out.extend_from_slice(content);
            } else {
                out.extend_from_slice(content);
                out.extend_from_slice(separator);
            }
        }
        out
    }

    fn collect<'a>(r: &mut Reverser<'_>, data: &'a [u8]) -> Vec<(&'a [u8], bool)> {
        let mut v = Vec::new();
        while let Some(rec) = r.next(data) {
            v.push((rec.content, rec.terminated));
        }
        v
    }

    /// The same walk on a buffer that gives its handed-over tail back as it goes — what
    /// `run.rs` does in rows mode — must cut the input into the same records in the same
    /// order. The region shrinks; the offsets must not move.
    fn agrees_released(data: &[u8], separator: &[u8], before: bool) {
        let whole = {
            let mut r = Reverser::new(separator, before, data.len());
            collect(&mut r, data)
        };
        let mut buf = data.to_vec();
        let mut r = Reverser::new(separator, before, buf.len());
        let mut released: Vec<(Vec<u8>, bool)> = Vec::new();
        while let Some(rec) = r.next(&buf) {
            // Copied out, the way `run.rs` builds the row's value, before the buffer
            // gives the bytes back; the borrow of `buf` ends with the last of `rec`.
            let (content, terminated) = (rec.content.to_vec(), rec.terminated);
            let keep = r.handed_over();
            released.push((content, terminated));
            assert!(keep <= buf.len(), "handed over past the region: {keep}");
            buf.truncate(keep);
        }
        assert_eq!(r.bounds(), (0, 0), "no bytes left to walk");
        assert_eq!(released.len(), whole.len(), "records={released:?}");
        let released: Vec<(&[u8], bool)> = released.iter().map(|(c, t)| (&c[..], *t)).collect();
        assert_eq!(
            printed(&released, separator, before),
            printed(&whole, separator, before),
            "data={data:?} sep={separator:?} before={before}"
        );
    }

    /// The pieces must tile the input, and printing them must be what upstream prints.
    fn agrees(data: &[u8], separator: &[u8], before: bool) {
        let mut r = Reverser::new(separator, before, data.len());
        let records = collect(&mut r, data);
        assert!(r.done, "the walk ended before the region was handed out");
        assert_eq!(r.bounds(), (0, 0), "no bytes left to walk");
        assert_eq!(
            printed(&records, separator, before),
            upstream(data, before, separator),
            "data={data:?} sep={separator:?} before={before}"
        );
        // Every byte of the input is in exactly one record or is a separator that
        // the record model puts back on its own.
        let held: usize = records
            .iter()
            .map(|(c, t)| c.len() + usize::from(*t) * separator.len())
            .sum();
        assert_eq!(held, data.len(), "records={records:?}");
    }

    #[test]
    fn releasing_the_handed_over_tail_changes_no_record() {
        for (data, separator, before) in [
            (&b"a\nb\n"[..], &b"\n"[..], false),
            (&b"a\nb\n"[..], &b"\n"[..], true),
            (&b"a\nb"[..], &b"\n"[..], false),
            (&b"\n"[..], &b"\n"[..], false),
            (&b""[..], &b"\n"[..], false),
            (&b"a\n\n\nb\n"[..], &b"\n"[..], false),
            (&b"a,b,c,"[..], &b","[..], false),
            (&b"a,b,c"[..], &b","[..], false),
            (&b"a,,b"[..], &b","[..], false),
            (&b"aaaa"[..], &b"aa"[..], false),
            (&b"aaaa"[..], &b"aa"[..], true),
            (&b"abababab"[..], &b"ab"[..], false),
            (&b"a\x00b\x00"[..], &b"\0"[..], true),
        ] {
            agrees_released(data, separator, before);
        }
    }

    /// The block walk of `run.rs`, with the input in hand: the window starts at the top
    /// of the input, a block is prepended when the records in it are exhausted and the
    /// start has not been reached, the offsets shift up with it, and the leading piece is
    /// cut only once the window has reached the start. The records must be the same ones
    /// the whole-region walk cuts, in the same order.
    fn agrees_windowed(data: &[u8], block: usize, separator: &[u8], before: bool) {
        let whole = {
            let mut r = Reverser::new(separator, before, data.len());
            collect(&mut r, data)
        };
        let mut block = block;
        let mut win: Vec<u8> = Vec::new();
        let mut lo = data.len(); // the lowest offset examined
        let mut r: Option<Reverser<'_>> = None;
        let mut got: Vec<(Vec<u8>, bool)> = Vec::new();
        if !data.is_empty() {
            loop {
                // The block below the window: the first round reads the top of the input.
                let blk = block.min(lo);
                let base = lo - blk;
                let blk_bytes = &data[base..lo];
                match r.as_mut() {
                    None => win.extend_from_slice(blk_bytes),
                    Some(r) => {
                        let keep = r.handed_over();
                        let mut wider = Vec::with_capacity(blk_bytes.len() + keep);
                        wider.extend_from_slice(blk_bytes);
                        wider.extend_from_slice(&win[..keep]);
                        win = wider;
                        r.rebase(blk_bytes.len());
                    }
                }
                if r.is_none() {
                    r = Some(Reverser::new(separator, before, win.len()));
                }
                lo = base;
                // Drain the records the window holds.
                let r = r.as_mut().unwrap();
                loop {
                    let Some(rec) = r.next_step(&win) else { break };
                    got.push((rec.content.to_vec(), rec.terminated));
                }
                if base == 0 {
                    if let Some(rec) = r.finish(&win) {
                        got.push((rec.content.to_vec(), rec.terminated));
                    }
                    break;
                }
                // A record that outgrew the block grows the block, as GNU's buffer does.
                if r.handed_over() >= block {
                    block *= 2;
                }
            }
        }
        assert_eq!(got.len(), whole.len(), "records={got:?}");
        for ((a, ta), (b, tb)) in got.iter().zip(&whole) {
            assert_eq!(a, b, "a record differs: {got:?}");
            assert_eq!(ta, tb);
        }
        let got_ref: Vec<(&[u8], bool)> = got.iter().map(|(c, t)| (&c[..], *t)).collect();
        assert_eq!(
            printed(&got_ref, separator, before),
            upstream(data, before, separator),
            "data={data:?} sep={separator:?} before={before}"
        );
    }

    #[test]
    fn the_window_walk_cuts_the_same_records() {
        for (data, separator, before) in [
            (&b"a\nb\n"[..], &b"\n"[..], false),
            (&b"a\nb\n"[..], &b"\n"[..], true),
            (&b"a\nb"[..], &b"\n"[..], false),
            (&b"\n"[..], &b"\n"[..], false),
            (&b""[..], &b"\n"[..], false),
            (&b"a\n\n\nb\n"[..], &b"\n"[..], false),
            (&b"a,b,c,"[..], &b","[..], false),
            (&b"aaaa"[..], &b"aa"[..], false),
            (&b"abababab"[..], &b"ab"[..], false),
            (&b"a\x00b\x00"[..], &b"\0"[..], true),
        ] {
            for block in [1usize, 3, 8, 64] {
                agrees_windowed(data, block, separator, before);
            }
        }
    }

    /// An input many blocks long, and a record longer than a block: the window grows at
    /// its front as blocks are prepended, and the record that outgrew a block grows it.
    #[test]
    fn the_window_walk_spans_many_blocks_and_one_long_record() {
        let mut many = Vec::new();
        for i in 0..5000u32 {
            many.extend_from_slice(format!("line {i}\n").as_bytes());
        }
        agrees_windowed(&many, 64, b"\n", false);
        agrees_windowed(&many, 64, b"\n", true);
        // One record of 1000 bytes, walked with 64-byte blocks: the block doubles until
        // the record fits.
        let long = vec![b'x'; 1000];
        agrees_windowed(&long, 64, b"\n", false);
        // A long record among normal ones.
        let mut mixed = b"before\n".to_vec();
        mixed.extend_from_slice(&vec![b'x'; 300]);
        mixed.extend_from_slice(b"\nafter\n");
        agrees_windowed(&mixed, 32, b"\n", false);
        agrees_windowed(&mixed, 32, b"\n", true);
    }

    #[test]
    fn newline_records() {
        agrees(b"a\nb\n", b"\n", false);
        agrees(b"a\nb", b"\n", false);
        agrees(b"\n", b"\n", false);
        agrees(b"", b"\n", false);
        agrees(b"a\n\n\nb\n", b"\n", false);
        agrees(b"\xff\xfe\n\x80\n", b"\n", false);
    }

    #[test]
    fn before_records() {
        agrees(b"a\nb\n", b"\n", true);
        agrees(b"\na", b"\n", true);
        agrees(b"a\n\nb\n", b"\n", true);
        agrees(b"", b"\n", true);
    }

    #[test]
    fn literal_separators() {
        agrees(b"a,b,c,", b",", false);
        agrees(b"a,b,c", b",", false);
        agrees(b"a,,b", b",", false);
        agrees(b",,", b",", false);
        agrees(b"abc", b",", false);
        agrees(b"a,b,c,", b",", true);
        agrees(b"a b c", b" ", false);
        agrees(b"abXabYab", b"ab", false);
        agrees(b"a][b][", b"][", false);
        agrees(b"a\x00b\x00", b"\0", false);
        agrees(b"a\x00b\x00", b"\0", true);
    }

    #[test]
    fn overlapping_separators() {
        // The search is bounded by the previous match (`limit`), so a separator that
        // would straddle its neighbour is not a match, exactly as upstream's
        // `rfind_iter` skips it.
        agrees(b"aaaa", b"aa", false);
        agrees(b"aaaa", b"aa", true);
        agrees(b"abababab", b"ab", false);
        agrees(b"aabbaabbaabb", b"aabb", false);
    }

    #[test]
    fn the_records_of_a_simple_input_are_its_lines_reversed() {
        // The common case, spelled out: `tac` of two terminated lines is two records
        // and no raw bytes — the phantom empty piece after the last newline carries
        // neither bytes nor a separator.
        let data = b"a\nb\n";
        let mut r = Reverser::new(b"\n", false, data.len());
        let records = collect(&mut r, data);
        assert_eq!(records.len(), 2, "{records:?}");
        assert_eq!(records[0].0, b"b");
        assert!(records[0].1);
        assert_eq!(records[1].0, b"a");
        assert!(records[1].1);
    }

    #[test]
    fn an_unterminated_last_line_is_the_record_without_a_separator() {
        let data = b"a\nb";
        let mut r = Reverser::new(b"\n", false, data.len());
        let records = collect(&mut r, data);
        assert_eq!(records.len(), 2, "{records:?}");
        assert_eq!(records[0].0, b"b");
        assert!(!records[0].1, "the input's last line had no newline");
        assert_eq!(records[1].0, b"a");
        assert!(records[1].1);
    }

    #[test]
    fn empty_input_produces_nothing() {
        for before in [false, true] {
            let data = b"";
            let mut r = Reverser::new(b"\n", before, data.len());
            let records = collect(&mut r, data);
            assert!(records.is_empty(), "before={before}: {records:?}");
            assert_eq!(printed(&records, b"\n", before), b"");
        }
    }
}
