// Code copied from vendor/uutils-* goes in this directory (08 §1.1): keep the MIT
// header and add `// upstream: <path>@<commit>` markers to every copied item.

// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

// spell-checker:ignore (ToDO) ints paren prec multibytes aaaabc

// upstream: src/uu/expr/src/syntax_tree.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`verify_range_quantifier`, `check_posix_regex_errors`, `transpile_bre_to_ere`,
// `is_end_of_expression`), ported verbatim with one change: the errors are this
// applet's own `crate::upstream::BreError`, whose `Display` texts are the GNU ones
// (upstream rendered them through uucore's localization). Only the back-reference
// fallback in `crate::engine` uses these (spec card §11); the main `:` path is the
// core's `gnu::posix_regex`.
//
// Adapted: GNU's own BRE errors come first in `crate::engine`, so the texts here are
// only reached for patterns the core's translation rejected as back-references.

/// The BRE-transpile errors, with GNU's message texts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BreError {
    UnmatchedOpeningParenthesis,
    UnmatchedClosingParenthesis,
    TrailingBackslash,
    UnmatchedOpeningBrace,
    InvalidBracketContent,
    TooBigRangeQuantifierIndex,
}

impl std::fmt::Display for BreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // glibc's texts, as `gnu::posix_regex::PosixRegexError` also has them.
        match self {
            Self::UnmatchedOpeningParenthesis => f.write_str("Unmatched ( or \\("),
            Self::UnmatchedClosingParenthesis => f.write_str("Unmatched ) or \\)"),
            Self::TrailingBackslash => f.write_str("Trailing backslash"),
            Self::UnmatchedOpeningBrace => f.write_str("Unmatched \\{"),
            Self::InvalidBracketContent => f.write_str("Invalid content of \\{\\}"),
            Self::TooBigRangeQuantifierIndex => f.write_str("Regular expression too big"),
        }
    }
}

/// Check if regex pattern character iterator is at the end of a regex expression or subexpression
// upstream: src/uu/expr/src/syntax_tree.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`is_end_of_expression`)
fn is_end_of_expression<I>(pattern_chars: &I) -> bool
where
    I: Iterator<Item = char> + Clone,
{
    let mut pattern_chars_clone = pattern_chars.clone();
    match pattern_chars_clone.next() {
        Some('\\') => matches!(pattern_chars_clone.next(), Some(')' | '|')),
        None => true, // No characters left
        _ => false,
    }
}

/// Check if regex pattern character iterator is at the start of a valid range quantifier.
/// The iterator's start position is expected to be after the opening brace.
/// Range quantifier ends to closing brace.
///
/// # Examples of valid range quantifiers
///
/// - `r"\{3\}"`
/// - `r"\{3,\}"`
/// - `r"\{,6\}"`
/// - `r"\{3,6\}"`
/// - `r"\{,\}"`
// upstream: src/uu/expr/src/syntax_tree.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`verify_range_quantifier`)
fn verify_range_quantifier<I>(pattern_chars: &I) -> Result<(), BreError>
where
    I: Iterator<Item = char> + Clone,
{
    let mut pattern_chars_clone = pattern_chars.clone().peekable();
    if pattern_chars_clone.peek().is_none() {
        return Err(BreError::UnmatchedOpeningBrace);
    }

    // Parse the string between braces
    let mut quantifier = String::new();
    let mut prev = '\0';
    let mut curr_is_escaped = false;
    while let Some(curr) = pattern_chars_clone.next() {
        curr_is_escaped = prev == '\\' && !curr_is_escaped;
        if curr_is_escaped && curr == '}' {
            break;
        }
        if pattern_chars_clone.peek().is_none() {
            return Err(BreError::UnmatchedOpeningBrace);
        }
        if prev != '\0' {
            quantifier.push(prev);
        }
        prev = curr;
    }

    // Check if parsed quantifier is valid. Upstream asks a constant regex
    // (`^([0-9]*,[0-9]*|[0-9]+)$`); the same language by hand, so the port has no panic
    // path (04 §7 forbids `.expect`).
    let matched = &quantifier;
    let valid = !matched.is_empty()
        && matched.matches(',').count() <= 1
        && matched.chars().all(|c| c.is_ascii_digit() || c == ',');
    if valid {
        match matched.split_once(',') {
            Some(("", "")) => Ok(()),
            Some((x, "") | ("", x)) if x.parse::<i16>().is_ok() => Ok(()),
            Some((_, "") | ("", _)) => Err(BreError::TooBigRangeQuantifierIndex),
            Some((f, l)) => match (f.parse::<i16>(), l.parse::<i16>()) {
                (Ok(f), Ok(l)) if f > l => Err(BreError::InvalidBracketContent),
                (Ok(_), Ok(_)) => Ok(()),
                _ => Err(BreError::TooBigRangeQuantifierIndex),
            },
            None if matched.parse::<i16>().is_ok() => Ok(()),
            None => Err(BreError::TooBigRangeQuantifierIndex),
        }
    } else {
        Err(BreError::InvalidBracketContent)
    }
}

/// Check for errors in a supplied regular expression
///
/// GNU coreutils shows messages for invalid regular expressions
/// differently from standard regex engines.
/// This method attempts to do these checks manually in one pass
/// through the regular expression.
///
/// This method is not comprehensively checking all cases in which
/// a regular expression could be invalid; any cases not caught will
/// result in an invalid-regular-expression error. This method is
/// intended to just identify a few situations for which GNU coreutils
/// has specific error messages.
// upstream: src/uu/expr/src/syntax_tree.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`check_posix_regex_errors`)
pub fn check_posix_regex_errors(pattern: &str) -> Result<(), BreError> {
    let mut escaped_parens: u64 = 0;
    let mut prev = '\0';
    let mut curr_is_escaped = false;

    for curr in pattern.chars() {
        curr_is_escaped = prev == '\\' && !curr_is_escaped;
        match (curr_is_escaped, curr) {
            (true, '(') => escaped_parens += 1,
            (true, ')') => {
                escaped_parens = escaped_parens
                    .checked_sub(1)
                    .ok_or(BreError::UnmatchedClosingParenthesis)?;
            }
            _ => {}
        }
        prev = curr;
    }

    match escaped_parens {
        0 => Ok(()),
        _ => Err(BreError::UnmatchedOpeningParenthesis),
    }
}

/// Transpile the input pattern from BRE syntax to ERE for fancy-regex
// upstream: src/uu/expr/src/syntax_tree.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`transpile_bre_to_ere`)
pub fn transpile_bre_to_ere(pattern_str: &str) -> Result<String, BreError> {
    let mut re_string = String::with_capacity(pattern_str.len() + 8);
    let mut pattern_chars = pattern_str.chars().peekable();
    let mut prev = '\0';
    let mut prev_is_escaped = false;
    let mut in_bracket = false;
    let mut bracket_start_idx = 0;
    let mut is_start_of_expression = true;
    let mut after_anchor_caret = false;

    // All patterns are anchored so they begin with a caret (^)
    if pattern_chars.peek() != Some(&'^') {
        re_string.push('^');
    }

    while let Some(curr) = pattern_chars.next() {
        let curr_is_escaped = prev == '\\' && !prev_is_escaped;
        let mut next_is_start = false;
        let mut next_after_anchor = false;

        if in_bracket {
            let is_first = re_string.len() == bracket_start_idx + 1
                || (re_string.ends_with("[^") && re_string.len() == bracket_start_idx + 2);
            if curr == ']' && !curr_is_escaped && !is_first {
                in_bracket = false;
            }
            re_string.push(curr);
        } else {
            match curr {
                '[' if !curr_is_escaped => {
                    in_bracket = true;
                    bracket_start_idx = re_string.len();
                    re_string.push('[');
                }
                // In BRE, '(', ')', '|', '+', '?', '{', '}' are literal by default,
                // and become operators only when escaped. ERE has the exact opposite convention.
                '(' | ')' | '|' | '+' | '?' | '{' | '}' => {
                    if curr_is_escaped {
                        if re_string.ends_with('\\') {
                            re_string.pop();
                        }
                        match curr {
                            '(' | '|' => {
                                re_string.push(curr);
                                next_is_start = true;
                            }
                            '+' | '?' => {
                                if is_start_of_expression || after_anchor_caret {
                                    re_string.push('\\');
                                }
                                re_string.push(curr);
                            }
                            '{' => {
                                // Handle '{' literally at the start of an expression
                                if is_start_of_expression || after_anchor_caret {
                                    re_string.push_str(r"\{");
                                } else {
                                    // Check if the following section is a valid range quantifier
                                    verify_range_quantifier(&pattern_chars)?;
                                    re_string.push('{');
                                    // Set the lower bound of range quantifier to 0 if it is missing
                                    if pattern_chars.peek() == Some(&',') {
                                        re_string.push('0');
                                    }
                                }
                            }
                            _ => re_string.push(curr), // ')' and '}'
                        }
                    } else {
                        // Unescaped metacharacter in BRE -> literal in ERE
                        re_string.push('\\');
                        re_string.push(curr);
                    }
                }
                '*' => {
                    if curr_is_escaped {
                        re_string.push('*');
                    } else if is_start_of_expression || after_anchor_caret {
                        re_string.push_str(r"\*");
                    } else {
                        re_string.push('*');
                    }
                }
                // Character class negation "[^a]"
                // Explicitly escaped caret "\^"
                '^' => {
                    if curr_is_escaped {
                        re_string.push('^');
                    } else if is_start_of_expression {
                        re_string.push('^');
                        next_after_anchor = true;
                    } else if prev == '[' && !prev_is_escaped {
                        re_string.push('^');
                    } else {
                        re_string.push_str(r"\^");
                    }
                }
                '$' if !curr_is_escaped && !is_end_of_expression(&pattern_chars) => {
                    re_string.push_str(r"\$");
                }
                '<' if curr_is_escaped => {
                    if re_string.ends_with('\\') {
                        re_string.pop();
                    }
                    re_string.push_str(r"\b(?=\w)");
                }
                '>' if curr_is_escaped => {
                    if re_string.ends_with('\\') {
                        re_string.pop();
                    }
                    re_string.push_str(r"\b(?<=\w)");
                }
                '\\' if !curr_is_escaped => {
                    if pattern_chars.peek().is_none() {
                        return Err(BreError::TrailingBackslash);
                    }
                    // Carry the expression-start / after-anchor state over the
                    // backslash so the escaped character is still treated as the
                    // first token of a (sub)expression.
                    next_is_start = is_start_of_expression;
                    next_after_anchor = after_anchor_caret;
                    re_string.push('\\');
                }
                _ => {
                    if curr_is_escaped
                        && !"123456789.*^$[]\\wWsSbB".contains(curr)
                        && re_string.ends_with('\\')
                    {
                        re_string.pop();
                    }
                    re_string.push(curr);
                }
            }
        }

        is_start_of_expression = next_is_start;
        after_anchor_caret = next_after_anchor;
        prev_is_escaped = curr_is_escaped;
        prev = curr;
    }

    Ok(re_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quantifier_bounds() {
        // The iterator covers what follows `\{`, closing brace included (upstream's call
        // site). `\{3\}` is fine; `\{1,0\}` has the bounds the wrong way round; `\{99999\}`
        // is over an i16.
        let ok = [
            "3\\}",
            "3,\\}",
            ",3\\}",
            "3,5\\}",
            ",\\}",
            "32767\\}anything",
        ];
        for q in ok {
            let it = q.chars().clone();
            assert!(verify_range_quantifier(&it).is_ok(), "{q}");
        }
        assert_eq!(
            verify_range_quantifier(&"1,0\\}".chars().clone()),
            Err(BreError::InvalidBracketContent)
        );
        assert_eq!(
            verify_range_quantifier(&"99999\\}".chars().clone()),
            Err(BreError::TooBigRangeQuantifierIndex)
        );
    }

    #[test]
    fn unescaped_parens_are_reported() {
        assert!(check_posix_regex_errors(r"\(a\)").is_ok());
        assert_eq!(
            check_posix_regex_errors(r"\(a"),
            Err(BreError::UnmatchedOpeningParenthesis)
        );
        assert_eq!(
            check_posix_regex_errors(r"a\)"),
            Err(BreError::UnmatchedClosingParenthesis)
        );
    }

    #[test]
    fn transpile_anchors_and_quotes() {
        // Upstream anchors every pattern with a leading caret (the GNU difference for
        // a pattern that already begins with `^` is recorded in UPSTREAM.md).
        assert_eq!(transpile_bre_to_ere("a").unwrap(), "^a");
        assert_eq!(transpile_bre_to_ere("^a").unwrap(), "^a");
        assert!(transpile_bre_to_ere(r"a\{1,0\}").is_err());
    }
}

#[cfg(test)]
mod port_tests {
    use super::*;

    #[test]
    fn error_texts_are_gnus() {
        assert_eq!(
            BreError::UnmatchedOpeningParenthesis.to_string(),
            "Unmatched ( or \\("
        );
        assert_eq!(
            BreError::UnmatchedClosingParenthesis.to_string(),
            "Unmatched ) or \\)"
        );
        assert_eq!(
            BreError::TrailingBackslash.to_string(),
            "Trailing backslash"
        );
        assert_eq!(BreError::UnmatchedOpeningBrace.to_string(), "Unmatched \\{");
        assert_eq!(
            BreError::InvalidBracketContent.to_string(),
            "Invalid content of \\{\\}"
        );
        assert_eq!(
            BreError::TooBigRangeQuantifierIndex.to_string(),
            "Regular expression too big"
        );
    }

    #[test]
    fn is_end_of_expression_detects_the_close() {
        assert!(is_end_of_expression(&"\\)".chars()));
        assert!(!is_end_of_expression(&"\\(".chars()));
        assert!(is_end_of_expression(&"".chars()));
        assert!(!is_end_of_expression(&"a".chars()));
    }

    #[test]
    fn check_errors_count_paren_groups() {
        assert!(check_posix_regex_errors("abc").is_ok());
        assert!(check_posix_regex_errors("a\\(b\\)c").is_ok());
        assert!(check_posix_regex_errors("a\\(b").is_err());
        assert!(check_posix_regex_errors("a\\)b").is_err());
        assert!(check_posix_regex_errors("a\\(b\\)\\)c").is_err());
    }

    #[test]
    fn transpile_covers_the_shapes() {
        // brackets, escaped metacharacters, anchors, word boundaries, intervals
        assert!(transpile_bre_to_ere("[a-c]+").is_ok());
        assert!(transpile_bre_to_ere("[^a-z]*").is_ok());
        assert!(transpile_bre_to_ere("a\\(b\\)c\\|d").is_ok());
        assert!(transpile_bre_to_ere("\\+?x").is_ok());
        assert!(transpile_bre_to_ere("a\\{2\\}b\\{,3\\}c\\{2,\\}").is_ok());
        assert!(transpile_bre_to_ere("\\<word\\>").is_ok());
        assert!(transpile_bre_to_ere("a^b$c\\^d").is_ok());
        // errors GNU names itself
        // a trailing backslash is named; unmatched parens are caught by check_posix_regex_errors
        assert!(transpile_bre_to_ere("a\\").is_err());
        assert!(transpile_bre_to_ere("a\\{").is_err());
        assert!(transpile_bre_to_ere("a\\{2,1\\}").is_err());
    }
}
