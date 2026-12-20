// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

// upstream: src/uu/env/src/variable_parser.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
//
// gvnix: adapted to bytes (see `string_parser.rs`), and its four error variants are one:
// GNU answers every rejected variable reference with the same text,
// `only ${VARNAME} expansion is supported, error at: <the rest of the string>`
// (`src/env.c:443-468`). The syntax accepted here is GNU's `scan_varname`
// (`src/env.c:193-205`): `${` + a name starting with a letter or `_`, then letters,
// digits or `_`, then `}` — nothing else, in particular no `${VAR:-default}`.
#![forbid(unsafe_code)]

use super::split_iterator::SplitError;
use super::string_parser::StringParser;

pub struct VariableParser<'a, 'b> {
    pub parser: &'b mut StringParser<'a>,
}

/// GNU's `c_isalpha`/`c_isalnum` of `scan_varname`: the C locale's classes, not the
/// platform's (`src/env.c:196-199`).
fn name_start(c: u8) -> bool {
    c.is_ascii_alphabetic() || c == b'_'
}

fn name_char(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

impl<'a> VariableParser<'a, '_> {
    fn current_byte(&self) -> Option<u8> {
        self.parser.peek_remaining().first().copied()
    }

    fn skip_one(&mut self) {
        self.parser.skip_multiple(1);
    }

    fn parse_braced_variable_name(&mut self) -> Result<&'a [u8], SplitError> {
        let pos_start = self.parser.get_peek_position();

        if !self.current_byte().is_some_and(name_start) {
            // gvnix: GNU does not distinguish a digit, an empty name or a stray
            // character; every one of them is the same error at the `$`.
            return Err(SplitError::EnvVariableSyntax(pos_start));
        }
        self.skip_one();
        while self.current_byte().is_some_and(name_char) {
            self.skip_one();
        }
        if self.current_byte() != Some(b'}') {
            return Err(SplitError::EnvVariableSyntax(pos_start));
        }
        let varname_end = self.parser.get_peek_position();
        self.skip_one(); // the `}`
        Ok(self.parser.substring(&(pos_start..varname_end)))
    }

    pub fn parse_variable(&mut self) -> Result<&'a [u8], SplitError> {
        // The position of the `$`, which is where GNU's message starts.
        let dollar_pos = self.parser.get_peek_position();
        self.skip_one(); // the `$`
        if self.current_byte() != Some(b'{') {
            return Err(SplitError::EnvVariableSyntax(dollar_pos));
        }
        self.skip_one(); // the `{`
        self.parse_braced_variable_name()
            .map_err(|_| SplitError::EnvVariableSyntax(dollar_pos))
    }
}
