// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

// upstream: src/uu/env/src/split_iterator.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
//
// The state machine, its method names, the escape table and the error shape are
// upstream's. Three things were changed, each marked `gvnix: fix` and listed in
// UPSTREAM.md under "Upstream bugs found", because the pinned reference (GNU
// coreutils 9.4, `src/env.c:349-485`, `build_argv`) answers differently:
//
//  * `\<newline>` is not a line continuation (upstream skips both characters);
//  * `#` at the start of an argument ends the whole `-S` string (upstream reads a
//    comment to the end of the line and goes on with the next line);
//  * an unset `${VAR}` does not start an argument (upstream yields an empty one).
//
// It is also adapted to bytes (see `string_parser.rs`) and takes the environment to
// expand `${VAR}` from as a parameter instead of reading the process environment:
// an applet never touches the process environment (04 §7, spec card §7.1).
#![forbid(unsafe_code)]

use std::ffi::{OsStr, OsString};

use super::string_expander::StringExpander;
use super::variable_parser::VariableParser;

const BACKSLASH: char = '\\';
const DOUBLE_QUOTES: char = '\"';
const SINGLE_QUOTES: char = '\'';
const DOLLAR: char = '$';

const REPLACEMENTS: [(char, char); 9] = [
    ('r', '\r'),
    ('n', '\n'),
    ('t', '\t'),
    ('f', '\x0C'),
    ('v', '\x0B'),
    ('_', ' '),
    ('#', '#'),
    ('$', '$'),
    ('"', '"'),
];

/// The isspace characters in the C locale (`C_ISSPACE_CHARS`, `src/env.c:74`).
const ASCII_WHITESPACE_CHARS: [char; 6] = [' ', '\t', '\r', '\n', '\x0B', '\x0C'];

/// Why an `-S` string does not split. The payloads are what the reference's message
/// needs (`src/env.c:423-479`); upstream carries parse positions, which GNU does not
/// print.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SplitError {
    /// `no terminating quote in -S string`
    EnvMissingClosingQuote(char),
    /// `invalid backslash at end of string in -S`
    EnvInvalidBackslashAtEndOfStringInMinusS,
    /// `'\c' must not appear in double-quoted -S string`
    EnvBackslashCNotAllowedInDoubleQuotes,
    /// `invalid sequence '\<byte>' in -S` — GNU prints the byte after the backslash as
    /// it stands, which is why this keeps a byte and not a char.
    EnvInvalidSequenceBackslashXInMinusS(u8),
    /// `only ${VARNAME} expansion is supported, error at: <the rest of the string>`;
    /// the payload is the offset of the `$`.
    EnvVariableSyntax(usize),
    /// Control flow, never returned to the caller.
    EnvReachedEnd,
    /// Control flow, never returned to the caller.
    EnvContinueWithDelimiter,
}

impl SplitError {
    /// The reference's message, as bytes: an invalid byte of the `-S` string can be part
    /// of it (`\%c` of the byte after a backslash, the text after a `$`).
    pub fn message(&self, input: &[u8]) -> Vec<u8> {
        match self {
            SplitError::EnvMissingClosingQuote(_) => b"no terminating quote in -S string".to_vec(),
            SplitError::EnvInvalidBackslashAtEndOfStringInMinusS => {
                b"invalid backslash at end of string in -S".to_vec()
            }
            SplitError::EnvBackslashCNotAllowedInDoubleQuotes => {
                br#"'\c' must not appear in double-quoted -S string"#.to_vec()
            }
            SplitError::EnvInvalidSequenceBackslashXInMinusS(b) => {
                let mut v = b"invalid sequence '\\".to_vec();
                v.push(*b);
                v.extend_from_slice(b"' in -S");
                v
            }
            SplitError::EnvVariableSyntax(pos) => {
                let mut v = b"only ${VARNAME} expansion is supported, error at: ".to_vec();
                v.extend_from_slice(&input[(*pos).min(input.len())..]);
                v
            }
            // not reached: the state machine resolves these before returning
            SplitError::EnvReachedEnd | SplitError::EnvContinueWithDelimiter => Vec::new(),
        }
    }
}

pub struct SplitIterator<'a> {
    expander: StringExpander<'a>,
    words: Vec<Vec<u8>>,
    /// Whether the argument being built exists at all. GNU counts an argument when the
    /// first byte is appended to it, or when a quote opens one (`check_start_new_arg`,
    /// `src/env.c:295-308`); an expansion of an unset variable appends nothing, so it
    /// creates no argument.
    word_open: bool,
    env: &'a dyn Fn(&OsStr) -> Option<OsString>,
}

impl<'a> SplitIterator<'a> {
    pub fn new(s: &'a [u8], env: &'a dyn Fn(&OsStr) -> Option<OsString>) -> Self {
        Self {
            expander: StringExpander::new(s),
            words: Vec::new(),
            word_open: false,
            env,
        }
    }

    fn skip_one(&mut self) {
        let _ = self.expander.skip_one();
    }

    fn take_one(&mut self) {
        // gvnix: appending a byte is what makes the argument exist
        self.word_open = true;
        let _ = self.expander.take_one();
    }

    fn get_current_char(&self) -> Option<char> {
        self.expander.peek().ok()
    }

    fn put_char_to_word(&mut self, c: char) {
        self.word_open = true;
        self.expander.put_one_char(c);
    }

    fn put_string_to_word<S: AsRef<OsStr>>(&mut self, s: S) {
        self.word_open = true;
        self.expander.put_string(s);
    }

    fn push_word_to_words(&mut self) {
        let word = self.expander.take_collected_output();
        if self.word_open {
            self.words.push(word);
        }
        self.word_open = false;
    }

    fn get_parser_mut(&mut self) -> &mut super::string_parser::StringParser<'a> {
        self.expander.get_parser_mut()
    }

    fn substitute_variable(&mut self) -> Result<(), SplitError> {
        let mut var_parse = VariableParser {
            parser: self.get_parser_mut(),
        };
        let name = var_parse.parse_variable()?;
        // gvnix: the environment comes from the caller, not from the process
        if let Some(value) = (self.env)(crate::platform::os_from_bytes(name).as_os_str()) {
            self.put_string_to_word(value);
        }
        Ok(())
    }

    fn check_and_replace_ascii_escape_code(&mut self, c: char) -> bool {
        if let Some(replace) = REPLACEMENTS.iter().find(|&x| x.0 == c) {
            self.skip_one();
            self.put_char_to_word(replace.1);
            return true;
        }
        false
    }

    /// The byte the reference would print for `invalid sequence '\%c' in -S`.
    fn invalid_sequence_byte(&self) -> u8 {
        self.expander
            .get_parser()
            .peek_remaining()
            .first()
            .copied()
            .unwrap_or(b'?') // lint: allow(unwrap) unreachable: a char was seen
    }

    fn state_root(&mut self) -> Result<(), SplitError> {
        loop {
            match self.state_delimiter() {
                Err(SplitError::EnvContinueWithDelimiter) => {}
                Err(SplitError::EnvReachedEnd) => return Ok(()),
                result => return result,
            }
        }
    }

    fn state_delimiter(&mut self) -> Result<(), SplitError> {
        loop {
            match self.get_current_char() {
                None => return Ok(()),
                Some('#') => {
                    // gvnix: fix GNU ends the whole string here (`goto eos`,
                    // src/env.c:393-396); upstream read a comment up to the end of the
                    // line and went on parsing the next one.
                    self.skip_one();
                    return Err(SplitError::EnvReachedEnd);
                }
                Some(BACKSLASH) => {
                    self.skip_one();
                    self.state_delimiter_backslash()?;
                }
                Some(c) if ASCII_WHITESPACE_CHARS.contains(&c) => {
                    self.skip_one();
                }
                Some(_) => {
                    // Don't consume char. Will be done in unquoted state.
                    self.state_unquoted()?;
                }
            }
        }
    }

    fn state_delimiter_backslash(&mut self) -> Result<(), SplitError> {
        match self.get_current_char() {
            None => Err(SplitError::EnvInvalidBackslashAtEndOfStringInMinusS),
            Some('_') => {
                self.skip_one();
                Ok(())
            }
            Some(DOLLAR | BACKSLASH | '#' | SINGLE_QUOTES | DOUBLE_QUOTES) => {
                self.take_one();
                self.state_unquoted()
            }
            Some('c') => Err(SplitError::EnvReachedEnd),
            Some(c) if self.check_and_replace_ascii_escape_code(c) => self.state_unquoted(),
            Some(_) => Err(SplitError::EnvInvalidSequenceBackslashXInMinusS(
                self.invalid_sequence_byte(),
            )),
        }
    }

    fn state_unquoted(&mut self) -> Result<(), SplitError> {
        loop {
            match self.get_current_char() {
                None => {
                    self.push_word_to_words();
                    return Err(SplitError::EnvReachedEnd);
                }
                Some(DOLLAR) => {
                    self.substitute_variable()?;
                }
                Some(SINGLE_QUOTES) => {
                    self.word_open = true; // gvnix: a quote opens its argument
                    self.skip_one();
                    self.state_single_quoted()?;
                }
                Some(DOUBLE_QUOTES) => {
                    self.word_open = true; // gvnix: a quote opens its argument
                    self.skip_one();
                    self.state_double_quoted()?;
                }
                Some(BACKSLASH) => {
                    self.skip_one();
                    self.state_unquoted_backslash()?;
                }
                Some(c) if ASCII_WHITESPACE_CHARS.contains(&c) => {
                    self.push_word_to_words();
                    self.skip_one();
                    return Ok(());
                }
                Some(_) => {
                    self.take_one();
                }
            }
        }
    }

    fn state_unquoted_backslash(&mut self) -> Result<(), SplitError> {
        match self.get_current_char() {
            None => Err(SplitError::EnvInvalidBackslashAtEndOfStringInMinusS),
            // gvnix: fix `\<newline>` has no case in GNU's switch, so it is the
            // `invalid sequence` error like any other unknown escape
            // (src/env.c:405-441; upstream skipped both characters).
            Some('_') => {
                self.skip_one();
                self.push_word_to_words();
                Err(SplitError::EnvContinueWithDelimiter)
            }
            Some('c') => {
                self.push_word_to_words();
                Err(SplitError::EnvReachedEnd)
            }
            Some(DOLLAR | BACKSLASH | SINGLE_QUOTES | DOUBLE_QUOTES | '#') => {
                self.take_one();
                Ok(())
            }
            Some(c) if self.check_and_replace_ascii_escape_code(c) => Ok(()),
            Some(_) => Err(SplitError::EnvInvalidSequenceBackslashXInMinusS(
                self.invalid_sequence_byte(),
            )),
        }
    }

    fn state_single_quoted(&mut self) -> Result<(), SplitError> {
        loop {
            match self.get_current_char() {
                None => return Err(SplitError::EnvMissingClosingQuote('\'')),
                Some(SINGLE_QUOTES) => {
                    self.skip_one();
                    return Ok(());
                }
                Some(BACKSLASH) => {
                    self.skip_one();
                    self.split_single_quoted_backslash()?;
                }
                Some(_) => {
                    self.take_one();
                }
            }
        }
    }

    fn split_single_quoted_backslash(&mut self) -> Result<(), SplitError> {
        match self.get_current_char() {
            None => Err(SplitError::EnvMissingClosingQuote('\'')),
            // gvnix: fix inside single quotes only `\\` and `\'` are escapes for GNU
            // (src/env.c:398-401); a backslash before anything else — a newline
            // included — stands for itself, and the next character follows as literal
            // text. Upstream dropped a backslash before a newline.
            Some(SINGLE_QUOTES | BACKSLASH) => {
                self.take_one();
                Ok(())
            }
            Some(_) => {
                self.put_char_to_word(BACKSLASH);
                Ok(())
            }
        }
    }

    fn state_double_quoted(&mut self) -> Result<(), SplitError> {
        loop {
            match self.get_current_char() {
                None => return Err(SplitError::EnvMissingClosingQuote('\"')),
                Some(DOLLAR) => {
                    self.substitute_variable()?;
                }
                Some(DOUBLE_QUOTES) => {
                    self.skip_one();
                    return Ok(());
                }
                Some(BACKSLASH) => {
                    self.skip_one();
                    self.state_double_quoted_backslash()?;
                }
                Some(_) => {
                    self.take_one();
                }
            }
        }
    }

    fn state_double_quoted_backslash(&mut self) -> Result<(), SplitError> {
        match self.get_current_char() {
            None => Err(SplitError::EnvMissingClosingQuote('\"')),
            // gvnix: fix `\<newline>` is rejected in double quotes too (see
            // `state_unquoted_backslash`).
            Some(DOUBLE_QUOTES | DOLLAR | BACKSLASH | SINGLE_QUOTES) => {
                self.take_one();
                Ok(())
            }
            Some('c') => Err(SplitError::EnvBackslashCNotAllowedInDoubleQuotes),
            Some(c) if self.check_and_replace_ascii_escape_code(c) => Ok(()),
            Some(_) => Err(SplitError::EnvInvalidSequenceBackslashXInMinusS(
                self.invalid_sequence_byte(),
            )),
        }
    }
}

pub fn split(
    s: &[u8],
    env: &dyn Fn(&OsStr) -> Option<OsString>,
) -> Result<Vec<Vec<u8>>, SplitError> {
    let mut it = SplitIterator::new(s, env);
    it.state_root()?;
    Ok(it.words)
}
