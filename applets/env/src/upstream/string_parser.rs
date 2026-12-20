// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

// upstream: src/uu/env/src/string_parser.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
//
// gvnix: adapted, not verbatim. Upstream reads a `NativeIntStr` (a `Vec<NativeCharInt>`:
// the platform's native string form, UTF-16 on Windows). The gvnix contract keeps data as
// `OsStr`/bytes (04 §7: no lossy conversion), and GNU's `build_argv` walks the *bytes* of
// the argument (`src/env.c:349-485`), so this parser walks bytes. A unit is one ASCII byte
// or one whole run of non-ASCII bytes — exactly upstream's
// `consume_one_ascii_or_all_non_ascii`, and equivalent for the splitting because every
// special character of GNU's grammar is ASCII. Positions are byte offsets, as upstream's
// are on Unix.
#![forbid(unsafe_code)]

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Error {
    pub peek_position: usize,
    pub err_type: ErrorType,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ErrorType {
    EndOfInput,
    #[allow(dead_code)] // the splitter only ever reads past the end; kept as upstream has it
    InternalError,
}

/// Provides a valid ASCII char or an invalid sequence of bytes.
///
/// Invalid byte sequences can't be split in any meaningful way.
/// Thus, they need to be consumed as one piece.
pub enum Chunk<'a> {
    InvalidEncoding(&'a [u8]),
    ValidSingleIntChar(char),
}

/// This class makes parsing an `OsStr`'s bytes one unit at a time more convenient.
///
/// It also allows capturing the intermediate positions for later splitting.
pub struct StringParser<'a> {
    input: &'a [u8],
    pointer: usize,
}

impl<'a> StringParser<'a> {
    pub fn new(input: &'a [u8]) -> Self {
        Self { input, pointer: 0 }
    }

    // gvnix: kept as upstream has it (`StringParser::new_at`), though the `-S` splice starts
    // a parser at 0 only, so nothing here calls it.
    #[allow(dead_code)]
    pub fn new_at(input: &'a [u8], pos: usize) -> Self {
        Self {
            input,
            pointer: pos.min(input.len()), // gvnix: clamp; a caller must not read past the end
        }
    }

    /// gvnix: kept as upstream has it; the error payloads GNU prints are built from
    /// `peek_remaining` and the caller's own copy of the string instead.
    #[allow(dead_code)]
    pub fn get_input(&self) -> &'a [u8] {
        self.input
    }

    pub fn get_peek_position(&self) -> usize {
        self.pointer
    }

    pub fn peek(&self) -> Result<char, Error> {
        self.peek_char_at_pointer(self.pointer)
    }

    fn make_err(&self, err_type: ErrorType) -> Error {
        Error {
            peek_position: self.get_peek_position(),
            err_type,
        }
    }

    pub fn peek_char_at_pointer(&self, at_pointer: usize) -> Result<char, Error> {
        match self.input.get(at_pointer) {
            None => Err(self.make_err(ErrorType::EndOfInput)),
            // gvnix: a non-ASCII byte is reported as the replacement character, which is
            // what upstream's `get_char_from_native_int` fails to yield for one too.
            Some(&b) if b < 0x80 => Ok(b as char),
            Some(_) => Ok('\u{FFFD}'),
        }
    }

    fn get_chunk_with_length_at(&self, pointer: usize) -> Result<(Chunk<'a>, usize), Error> {
        let after = &self.input[pointer.min(self.input.len())..];
        let Some(&after_0) = after.first() else {
            return Err(self.make_err(ErrorType::EndOfInput));
        };
        if after_0 < 0x80 {
            return Ok((Chunk::ValidSingleIntChar(after_0 as char), 1));
        }
        let mut i = 1;
        while after.get(i).is_some_and(|b| *b >= 0x80) {
            i += 1;
        }
        Ok((Chunk::InvalidEncoding(&after[..i]), i))
    }

    pub fn peek_chunk(&self) -> Option<Chunk<'a>> {
        self.get_chunk_with_length_at(self.pointer)
            .ok()
            .map(|(chunk, _)| chunk)
    }

    pub fn consume_chunk(&mut self) -> Result<Chunk<'a>, Error> {
        let (chunk, len) = self.get_chunk_with_length_at(self.pointer)?;
        self.set_pointer(self.pointer + len);
        Ok(chunk)
    }

    pub fn consume_one_ascii_or_all_non_ascii(&mut self) -> Result<Vec<Chunk<'a>>, Error> {
        let mut result = Vec::<Chunk<'a>>::new();
        loop {
            let data = self.consume_chunk()?;
            let was_ascii = matches!(data, Chunk::ValidSingleIntChar(c) if c.is_ascii());
            result.push(data);
            if was_ascii {
                return Ok(result);
            }

            match self.peek_chunk() {
                Some(Chunk::ValidSingleIntChar(c)) if c.is_ascii() => return Ok(result),
                None => return Ok(result),
                _ => {}
            }
        }
    }

    pub fn skip_multiple(&mut self, skip_byte_count: usize) {
        self.set_pointer(self.pointer + skip_byte_count);
    }

    /// gvnix: kept as upstream has it. It is what upstream's `#` comment handling called,
    /// and `env.c` has no such handling (see `split_iterator.rs`, "gvnix: fix").
    #[allow(dead_code)]
    pub fn skip_until_char_or_end(&mut self, c: char) {
        // gvnix: the caller only ever asks for an ASCII character (a newline), so the
        // search is a byte search; upstream maps the char through its native encoding.
        if !c.is_ascii() {
            return;
        }
        let needle = c as u8;
        match self.input[self.pointer.min(self.input.len())..]
            .iter()
            .position(|b| *b == needle)
        {
            Some(pos) => self.set_pointer(self.pointer + pos),
            None => self.set_pointer(self.input.len()),
        }
    }

    pub fn substring(&self, range: &std::ops::Range<usize>) -> &'a [u8] {
        let start = range.start.min(self.input.len());
        let end = range.end.max(start).min(self.input.len());
        &self.input[start..end]
    }

    pub fn peek_remaining(&self) -> &'a [u8] {
        &self.input[self.pointer.min(self.input.len())..]
    }

    pub fn set_pointer(&mut self, new_pointer: usize) {
        // gvnix: `remaining` is derived from the pointer instead of stored next to it.
        self.pointer = new_pointer.min(self.input.len());
    }
}
