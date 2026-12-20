// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

// upstream: src/uu/env/src/string_expander.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
//
// gvnix: adapted — the output buffer is bytes (`Vec<u8>`) instead of upstream's
// `Vec<NativeCharInt>`; see the note in `string_parser.rs`. Nothing else changed: the
// method names, the `skip_one`/`take_one` unit rule, and the collected output are
// upstream's.
#![forbid(unsafe_code)]

use std::ffi::{OsStr, OsString};
use std::mem;

use super::string_parser::{Chunk, Error, StringParser};

/// This class makes parsing and word collection more convenient.
///
/// It manages an "output" buffer that is automatically filled.
/// It provides `skip_one` and `take_one` that focus on
/// working with ASCII separators. Thus, they will skip or take
/// all consecutive non-ascii char sequences at once.
pub struct StringExpander<'a> {
    parser: StringParser<'a>,
    output: Vec<u8>,
}

impl<'a> StringExpander<'a> {
    pub fn new(input: &'a [u8]) -> Self {
        Self {
            parser: StringParser::new(input),
            output: Vec::default(),
        }
    }

    // gvnix: kept as upstream has it, as `StringParser::new_at` is.
    #[allow(dead_code)]
    pub fn new_at(input: &'a [u8], pos: usize) -> Self {
        Self {
            parser: StringParser::new_at(input, pos),
            output: Vec::default(),
        }
    }

    pub fn get_parser(&self) -> &StringParser<'a> {
        &self.parser
    }

    pub fn get_parser_mut(&mut self) -> &mut StringParser<'a> {
        &mut self.parser
    }

    pub fn peek(&self) -> Result<char, Error> {
        self.parser.peek()
    }

    pub fn skip_one(&mut self) -> Result<(), Error> {
        self.get_parser_mut().consume_one_ascii_or_all_non_ascii()?;
        Ok(())
    }

    /// gvnix: kept as upstream has it; the positions GNU's messages need are taken from
    /// `get_parser()` directly, because the error carries a byte offset and not a snippet.
    #[allow(dead_code)]
    pub fn get_peek_position(&self) -> usize {
        self.get_parser().get_peek_position()
    }

    pub fn take_one(&mut self) -> Result<(), Error> {
        let chunks = self.parser.consume_one_ascii_or_all_non_ascii()?;
        for chunk in chunks {
            match chunk {
                Chunk::InvalidEncoding(invalid) => self.output.extend(invalid),
                Chunk::ValidSingleIntChar(c) => self
                    .output
                    .extend_from_slice(c.encode_utf8(&mut [0u8; 4]).as_bytes()),
            }
        }
        Ok(())
    }

    pub fn put_one_char(&mut self, c: char) {
        let os_str = OsString::from(c.to_string());
        self.put_string(os_str);
    }

    pub fn put_string<S: AsRef<OsStr>>(&mut self, os_str: S) {
        self.output.extend(os_str.as_ref().as_encoded_bytes());
    }

    pub fn take_collected_output(&mut self) -> Vec<u8> {
        mem::take(&mut self.output)
    }
}
