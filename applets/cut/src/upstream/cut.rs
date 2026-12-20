// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

// The range-list parser and the per-line cutting of `cut`.
// upstream: src/uu/cut/src/cut.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`split_digits`, `parse_endpoint`, `parse_range`, `parse_range_list`, `list_to_ranges`,
// `RangeErrors`, `ItemError`, `write_line_bytes`, `write_fields_line`,
// `cut_fields_implicit_out_delim`, `cut_fields_newline_char_delim`).
//
// Two kinds of change, both marked where they are:
//   * I/O (08 §1.1 approach 2): the line loops read the stage's `LineIter` and write into
//     the buffer `run.rs` emits, instead of a `BufReader`/`BufWriter` over stdin/stdout.
//     A line reaches these functions *without* its terminator, and `terminated` says
//     whether the input had one — that is what the stage's iterator reports.
//   * messages: the Fluent keys become the English texts the pinned reference prints
//     (measured with `cargo xtask gnu-run cut -- …`), and quoting is the reference's
//     `‘…'` (`quote_name(.., Locale)`) rather than uucore's `'…'`.
// A third, small one: a list is handled as **bytes**, not `&str`, because a list argument
// may be any bytes at all and the reference quotes them C-style (`cut -b <0xFF>` answers
// `invalid byte/character position ‘\377'`). Upstream takes `&str`, which cannot say that.
//
// Not copied, on purpose:
//   * `cut_chars`, `CharCut`, `ascii_run`: upstream counts *characters* for `-c` (and
//     keeps multi-byte characters whole for `-b -n`) in a multi-byte locale. The pinned
//     GNU 9.4 treats `-c` as a byte list in every locale the reference image has
//     (C, C.UTF-8, POSIX) and ignores `-n`; see UPSTREAM.md, "Upstream bugs found".
//   * `MbExactMatcher`: matches a delimiter as a whole character. GNU 9.4 matches the
//     delimiter byte for byte (measured: `-d <0xA9>` splits "x\xc3\xa9y" inside the é).
//     `ExactMatcher` is the byte matcher, and it is what upstream itself uses for any
//     ASCII delimiter.
//   * `Delimiter::Whitespace`, `cut_fields_whitespace_trimmed`, `-F`,
//     `--whitespace-delimited`: options GNU does not have.
//   * `cut_bytes`, `cut_fields`, `cut_fields_with_matcher`, `cut_files`, `get_delimiters`,
//     `uumain`, `options`, `uu_app`: the reader/writer and option plumbing around the same
//     loops; here that is `run.rs` and `args.rs`.
//   * `Range::from_list` and the diagnostics rendering in `uucore::ranges`: `cut` parses
//     its own list (mode-aware messages), and the caret output has no GNU equivalent.

#[cfg(test)] // only the test-only per-line writers below take a matcher
use super::matcher::Matcher;
use super::ranges::{Range, RangeError, RangeErrorKind, complement, merge};
#[cfg(test)] // ... or the searcher they walk delimiters with
use super::searcher::Searcher;
use crate::args::FieldOptions;
use crate::platform::os_from_bytes;
use gvnix_applet_api::{LineIter, QuoteStyle, quote_name};
use std::io::Write;

/// GNU's range-list diagnostics, worded for field mode (`-f`) or for
/// byte/character mode (`-b`/`-c`).
/// upstream: src/uu/cut/src/cut.rs (`RangeErrors`, `FIELD_ERRORS`, `POSITION_ERRORS`):
/// the same table, with the reference's texts instead of Fluent keys. `too_large` is the
/// subject of "<subject> ‘N’ is too large", which is how those two messages read.
struct RangeErrors {
    numbered_from_1: &'static str,
    invalid_range: &'static str,
    invalid_value: &'static str,
    too_large: &'static str,
}

const FIELD_ERRORS: RangeErrors = RangeErrors {
    numbered_from_1: "fields are numbered from 1",
    invalid_range: "invalid field range",
    invalid_value: "invalid field value",
    too_large: "field number",
};

const POSITION_ERRORS: RangeErrors = RangeErrors {
    numbered_from_1: "byte/character positions are numbered from 1",
    invalid_range: "invalid byte or character range",
    invalid_value: "invalid byte/character position",
    too_large: "byte/character offset",
};

/// Fill in a message that names the offending text.
/// upstream: src/uu/cut/src/cut.rs (`about`), on bytes and with the reference's quoting.
fn about(key: &str, text: &[u8]) -> String {
    format!(
        "{key} {}",
        quote_name(&os_from_bytes(text), QuoteStyle::Locale)
    )
}

/// The same for a bound that does not fit: "<subject> ‘N’ is too large".
/// upstream: src/uu/cut/src/cut.rs (`about` with the `*-too-large` keys).
fn too_large(errors: &RangeErrors, text: &[u8]) -> String {
    format!(
        "{} {} is too large",
        errors.too_large,
        quote_name(&os_from_bytes(text), QuoteStyle::Locale)
    )
}

/// Split the leading run of ASCII digits off `s`, returning it along with the
/// rest of `s`. The run is empty when `s` does not start with a digit.
/// upstream: src/uu/cut/src/cut.rs (`split_digits`), over bytes.
fn split_digits(s: &[u8]) -> (&[u8], &[u8]) {
    let n = s
        .iter()
        .position(|&c| !c.is_ascii_digit())
        .unwrap_or(s.len());
    s.split_at(n)
}

/// One item of a range list that does not parse: GNU's wording for it, plus
/// which label a caret should carry.
/// upstream: src/uu/cut/src/cut.rs (`ItemError`)
struct ItemError {
    message: String,
    kind: RangeErrorKind,
}

/// Parse one endpoint of a range, `default` standing in for an omitted one.
/// GNU rejects `usize::MAX` itself, so the highest value taken is `MAX - 1`.
/// upstream: src/uu/cut/src/cut.rs (`parse_endpoint`); gvnix: the digits are
/// accumulated a byte at a time instead of `str::parse::<usize>()` — the same integer
/// for an ASCII run, and it keeps the list as bytes (see the note at the top of the
/// file). Overflow and `usize::MAX` are the reference's "too large", as upstream's
/// `Ok(n @ ..usize::MAX)` is: `src/set-fields.c:247-261` detects the overflow with
/// `DECIMAL_DIGIT_ACCUMULATE` or `value == UINTMAX_MAX` and quotes only the offending
/// number (`num_start` plus `strspn (num_start, "0123456789")`).
fn parse_endpoint(digits: &[u8], default: usize, errors: &RangeErrors) -> Result<usize, ItemError> {
    if digits.is_empty() {
        return Ok(default);
    }
    let too_large = || ItemError {
        message: too_large(errors, digits),
        kind: RangeErrorKind::TooLarge,
    };
    let mut n: usize = 0;
    for d in digits {
        n = match n
            .checked_mul(10)
            .and_then(|m| m.checked_add(usize::from(d - b'0')))
        {
            Some(v) => v,
            None => return Err(too_large()),
        };
    }
    // the reference refuses `usize::MAX` itself, so it is an error, not a position
    if n == usize::MAX {
        return Err(too_large());
    }
    Ok(n)
}

/// Parse a single `N`, `N-`, `-N` or `N-M` item into a range.
///
/// `rest` is the part of the whole list that starts at `item`: the reference names
/// everything from the byte it stopped at to the end of the list, not just the item —
/// `cut -f 1,x,2` answers `invalid field value ‘x,2’`. That is `src/set-fields.c:265-271`,
/// where the fall-through branch reports `quote (fieldstr)` and `fieldstr` is still the
/// suffix it was walking; upstream quotes `x` alone, listed in UPSTREAM.md.
/// upstream: src/uu/cut/src/cut.rs (`parse_range`), gvnix: fix the quoted text.
fn parse_range(item: &[u8], rest: &[u8], errors: &RangeErrors) -> Result<Range, ItemError> {
    // Everything the message quotes: from offset `p` inside the item to the end of `rest`.
    let about = |key: &str, p: usize| about(key, &rest[p..]);
    let (low_digits, rest_of_item) = split_digits(item);
    // GNU reports everything it could not consume, not just the first byte.
    if low_digits.is_empty() && !rest_of_item.starts_with(b"-") {
        return Err(ItemError {
            message: about(errors.invalid_value, 0),
            kind: RangeErrorKind::NotANumber,
        });
    }
    let Some(high_part) = rest_of_item.strip_prefix(b"-") else {
        // No dash at all: a lone number, or trailing junk after it.
        if !rest_of_item.is_empty() {
            return Err(ItemError {
                message: about(errors.invalid_value, low_digits.len()),
                kind: RangeErrorKind::NotANumber,
            });
        }
        let n = parse_endpoint(low_digits, 0, errors)?;
        return Ok(Range { low: n, high: n });
    };

    let (high_digits, tail) = split_digits(high_part);
    if !tail.is_empty() {
        // A second dash makes the item a malformed range, anything else a bad
        // value.
        return Err(if tail.starts_with(b"-") {
            ItemError {
                message: errors.invalid_range.to_string(),
                kind: RangeErrorKind::NoEndpoint,
            }
        } else {
            ItemError {
                message: about(errors.invalid_value, item.len() - tail.len()),
                kind: RangeErrorKind::NotANumber,
            }
        });
    }
    if low_digits.is_empty() && high_digits.is_empty() {
        return Err(ItemError {
            // the reference prints the bare item here, not the rest of the list
            message: format!(
                "invalid range with no endpoint: {item}",
                // lint: allow(lossy) only a list that is not UTF-8 looks different here
                item = String::from_utf8_lossy(item)
            ),
            kind: RangeErrorKind::NoEndpoint,
        });
    }

    let low = parse_endpoint(low_digits, 1, errors)?;
    let high = parse_endpoint(high_digits, usize::MAX - 1, errors)?;
    if low > high {
        return Err(ItemError {
            message: "invalid decreasing range".to_string(),
            kind: RangeErrorKind::Inverted,
        });
    }
    Ok(Range { low, high })
}

/// The end of the first item of a list: a comma or a blank separates items —
/// `src/set-fields.c:178-179` (`*fieldstr == ',' || isblank (to_uchar (*fieldstr)) ||
/// *fieldstr == '\0'`), the parser `set_fields` runs on the whole argument.
fn item_end(list: &[u8]) -> usize {
    list.iter()
        .position(|&b| b == b',' || b == b' ')
        .unwrap_or(list.len())
}

/// Parse a range list, reporting GNU's exact diagnostics.
///
/// GNU distinguishes its messages by mode and by the kind of problem, which the
/// shared `Range::from_list` parser does not, so the list is parsed here and the
/// resulting ranges are merged directly.
/// upstream: src/uu/cut/src/cut.rs (`parse_range_list`), over bytes, without the byte
/// span each error carries (only uutils' caret rendering used it), and walking the list
/// by suffix so that a message can name the rest of it (see [`parse_range`]).
pub fn parse_range_list(list: &[u8], is_field: bool) -> Result<Vec<Range>, RangeError> {
    let errors = if is_field {
        &FIELD_ERRORS
    } else {
        &POSITION_ERRORS
    };
    let mut ranges = Vec::new();
    let mut rest = list;
    loop {
        let end = item_end(rest);
        let item = &rest[..end];
        // A stray separator leaves an empty item, which GNU reads as position
        // zero -- the same complaint as an explicit `0`.
        let zero_bound = || RangeError {
            message: errors.numbered_from_1.to_string(),
            kind: RangeErrorKind::ZeroBound,
        };
        if item.is_empty() {
            return Err(zero_bound());
        }
        let range = parse_range(item, rest, errors).map_err(|e| RangeError {
            message: e.message,
            kind: e.kind,
        })?;
        if range.low == 0 {
            return Err(zero_bound());
        }
        ranges.push(range);
        if end == rest.len() {
            break;
        }
        rest = &rest[end + 1..];
    }

    Ok(merge(ranges))
}

/// upstream: src/uu/cut/src/cut.rs (`list_to_ranges`)
pub fn list_to_ranges(
    list: &[u8],
    complement_on: bool,
    is_field: bool,
) -> Result<Vec<Range>, RangeError> {
    let ranges = parse_range_list(list, is_field)?;
    Ok(if complement_on {
        complement(&ranges)
    } else {
        ranges
    })
}

/// The items of a list, as the reference splits them (a separator is a comma or a
/// blank). Only the field-name extension needs them individually.
pub fn list_items(list: &[u8]) -> Vec<&[u8]> {
    list.split(|&b| b == b',' || b == b' ').collect()
}

/// Write the parts of `line` selected by `ranges`, treating every byte as a
/// character.
///
/// Always inlined: it is the body of the per-line loop, and a call per line
/// costs more than the work it does on short lines.
/// upstream: src/uu/cut/src/cut.rs (`write_line_bytes`), verbatim.
#[inline(always)]
#[cfg(test)] // the streaming machines in `super::stream` are what runs; this is their test reference
pub fn write_line_bytes<W: Write>(
    line: &[u8],
    out: &mut W,
    ranges: &[Range],
    out_delim: &[u8],
    explicit_delim: bool,
) -> std::io::Result<()> {
    let mut print_delim = false;
    for &Range { low, high } in ranges {
        if low > line.len() {
            break;
        }
        if print_delim {
            out.write_all(out_delim)?;
        } else if explicit_delim {
            print_delim = true;
        }
        // change `low` from 1-indexed value to 0-index value
        let low = low - 1;
        let high = high.min(line.len());
        out.write_all(&line[low..high])?;
    }
    Ok(())
}

/// Write the fields of `line` selected by `ranges`, separated by `out_delim`.
///
/// `line` carries no terminator (the stage's `LineIter` hands out records without one),
/// and neither does the output: the caller ends the line, and `Ok(false)` means there is
/// no line to end (`only_delimited` and no delimiter in `line`).
/// upstream: src/uu/cut/src/cut.rs (`write_fields_line`). Two changes: the terminator is
/// no longer part of `line` — upstream tested `line[len - 1] == newline_char` to know it
/// had written one — and with it gone the parameter has nothing to report, so it is not
/// there. See the `return` in the loop for the third.
#[inline]
#[cfg(test)] // the streaming machines in `super::stream` are what runs; this is their test reference
pub fn write_fields_line<W: Write, M: Matcher>(
    line: &[u8],
    out: &mut W,
    matcher: &M,
    ranges: &[Range],
    only_delimited: bool,
    out_delim: &[u8],
) -> std::io::Result<bool> {
    let mut fields_pos = 1;
    let mut low_idx = 0;
    let mut delim_search = Searcher::new(matcher, line).peekable();
    let mut print_delim = false;

    if delim_search.peek().is_none() {
        if !only_delimited {
            // gvnix: the line has no terminator, and the caller is the one that ends
            // the output line (it emits one row per line) — so this writes the line
            // alone, which is the same bytes as upstream's "write the line, and a
            // terminator if the line did not end with one".
            out.write_all(line)?;
            return Ok(true);
        }
        // gvnix: `-s` and no delimiter: there is no line to emit at all, which the
        // caller has to be told (`Ok(())` would print an empty one).
        return Ok(false);
    }

    for &Range { low, high } in ranges {
        if low - fields_pos > 0 {
            // current field is not in the range, so jump to the field corresponding to the
            // beginning of the range if any
            low_idx = match delim_search.nth(low - fields_pos - 1) {
                Some((_, last)) => last,
                None => break,
            };
        }

        // at this point, current field is the first in the range
        for _ in 0..=high - low {
            // skip printing delimiter if this is the first matching field for this line
            if print_delim {
                out.write_all(out_delim)?;
            } else {
                print_delim = true;
            }

            if let Some((first, last)) = delim_search.next() {
                // print the current field up to the next field delim
                let segment = &line[low_idx..first];

                out.write_all(segment)?;

                low_idx = last;
                fields_pos = high + 1;
            } else {
                // this is the last field in the line, so print the rest
                let segment = &line[low_idx..];

                out.write_all(segment)?;

                // gvnix: fix — upstream returns here only when the segment it just wrote
                // ended with the terminator (its lines carry it, an unterminated last line
                // does not), and otherwise falls out to the next range, which prints the
                // same tail a second time: `printf 'f:g:h' | cut -d: -f-7,8
                // --output-delimiter=X` is `fXgXh` in the reference and `fXgXhXh` in the
                // pinned upstream, whose code has this branch unchanged (UPSTREAM.md,
                // "Differences from the reference" §3). After the last field of a line
                // there is nothing left to print, whatever `terminated` says.
                return Ok(true);
            }
        }
    }

    // gvnix: the caller ends the output line (it emits one row per line).
    Ok(true)
}

/// Write the fields of `line` when the output delimiter is the input one, so a
/// delimiter the input already has is not printed twice.
/// upstream: src/uu/cut/src/cut.rs (the closure inside
/// `cut_fields_implicit_out_delim`), lifted into a function and given the same
/// terminator treatment as [`write_fields_line`].
#[inline]
#[cfg(test)] // the streaming machines in `super::stream` are what runs; this is their test reference
pub fn write_fields_line_implicit<W: Write, M: Matcher>(
    line: &[u8],
    out: &mut W,
    matcher: &M,
    ranges: &[Range],
    only_delimited: bool,
    terminated: bool,
) -> std::io::Result<bool> {
    let mut fields_pos = 1;
    let mut low_idx = 0;
    let mut delim_search = Searcher::new(matcher, line).peekable();
    let mut print_delim = false;

    if delim_search.peek().is_none() {
        if !only_delimited {
            out.write_all(line)?;
            return Ok(true);
        }
        // gvnix: `-s` and no delimiter: no line at all (see `write_fields_line`).
        return Ok(false);
    }

    for &Range { low, high } in ranges {
        if low - fields_pos > 0 {
            if let Some((first, last)) = delim_search.nth(low - fields_pos - 1) {
                low_idx = if print_delim { first } else { last }
            } else {
                break;
            }
        }

        if let Some((first, _)) = delim_search.nth(high - low) {
            let segment = &line[low_idx..first];

            out.write_all(segment)?;

            print_delim = true;
            low_idx = first;
            fields_pos = high + 1;
        } else {
            let segment = &line[low_idx..line.len()];

            out.write_all(segment)?;

            // gvnix: as in `write_fields_line`: the terminator is the caller's.
            if terminated {
                return Ok(true);
            }
            break;
        }
    }

    // gvnix: the caller ends the output line (it emits one row per line).
    Ok(true)
}

/// Streams and filters fields where the record terminator and the field delimiter
/// are the same byte (`-d '\n'`, or `-d '' -z`): the input is one record whose
/// fields are its lines.
///
/// `lines` hands out records without their terminator, so the terminator test of the
/// original (`line.last() != Some(&newline_char)`) is `terminated`, and a record's
/// content needs no trimming.
/// upstream: src/uu/cut/src/cut.rs (`cut_fields_newline_char_delim`), with the
/// `BufReader` replaced by the stage's `LineIter`. Upstream skipped a record it did not
/// select without copying it (`fill_buf`/`consume`); the stage's line iterator always
/// copies, which costs one memcpy per skipped record and changes nothing else — one
/// record is held either way.
pub fn cut_fields_newline_char_delim<W: Write>(
    lines: &mut LineIter<'_>,
    out: &mut W,
    ranges: &[Range],
    opts: &FieldOptions,
    out_delim: &[u8],
) -> std::io::Result<bool> {
    // We start at 1 because 'cut' field indexing is 1-based
    let mut current_field_idx = 1;
    let mut first_field_printed = false;
    let mut has_data = false;
    // Fields (lines) this record produced. GNU's end-of-record test asks whether
    // `field_idx == 1`, meaning "no delimiter was consumed", and with this delimiter the
    // only way to consume none is for the input to be a single line (cut.c:400-408 does
    // not count the last separator as a delimiter).
    let mut fields = 0usize;

    let mut range_idx = 0;
    let mut record: Vec<u8> = Vec::new();

    loop {
        // gvnix: upstream first asked whether this field is selected, to decide between
        // copying the record and only scanning past it; the stage's iterator copies
        // either way, so the question has the same answer twice and is asked once below.
        // gvnix: the record is copied into our own buffer, which releases the borrow the
        // iterator holds over the stage input; `terminated()` needs that borrow back.
        let r = match lines.next_line() {
            None => break,
            Some(Err(e)) => return Err(e),
            Some(Ok(l)) => l,
        };
        record.clear();
        record.extend_from_slice(r);
        let terminated = lines.terminated();
        let line = &record[..];
        has_data = true;
        fields += 1;

        // To comply with -s when the stream consists of only a single field.
        if current_field_idx == 1 && !terminated {
            if !opts.only_delimited {
                // GNU cut prints the whole line if no delimiter is found.
                out.write_all(line)?;
            }
            break;
        }

        if range_idx < ranges.len() && current_field_idx > ranges[range_idx].high {
            range_idx += 1;

            // EARLY EXIT: If we've exhausted all ranges, stop reading the stream entirely.
            if range_idx == ranges.len() {
                break;
            }
        }

        // Check if the current field falls inside the current active range
        let is_selected = range_idx < ranges.len() && current_field_idx >= ranges[range_idx].low;

        if is_selected {
            if first_field_printed {
                out.write_all(out_delim)?;
            }

            out.write_all(line)?;
            first_field_printed = true;
        }

        current_field_idx += 1;
    }

    // GNU 9.4 src/cut.c:414-415, the end-of-record branch of `cut_fields`:
    //
    //     if (found_any_selected_field
    //         || !(suppress_non_delimited && field_idx == 1))
    //
    // `-s` suppresses a record of exactly one field. A record that *had* a delimiter but
    // holds no selected field is still emitted — empty, with its terminator. Upstream has
    // the same bug as the first version of this port: `first_field_printed ||
    // !only_delimited` (vendor/…/cut.rs:764) drops the delimited record too. The
    // terminator test right below it (`c == line_delim || prev_c != line_delim ||
    // delim == line_delim`, cut.c:418-419) is always true on this path, because here the
    // delimiter *is* the line delimiter — so "emit the record" means "write its
    // terminator", which is what `true` tells the caller to do.
    //
    // gvnix: the trailing terminator is the caller's, so this only says whether there is
    // a line at all — `false` for no line.
    if !has_data || (!first_field_printed && opts.only_delimited && fields <= 1) {
        return Ok(false);
    }

    Ok(true)
}

#[cfg(test)]
mod parser_tests {
    // The rows of `tests/by-util/test_cut.rs` (`test_range_error_messages`) as unit
    // tests of the parser itself, with the reference's quoting; the same rows are in the
    // ported test file, which is what the gate runs.
    use super::*;

    fn err(list: &str, field: bool) -> String {
        list_to_ranges(list.as_bytes(), false, field)
            .err()
            .map(|e| e.message)
            .unwrap_or_default()
    }

    #[test]
    fn positions_are_numbered_from_one() {
        assert_eq!(
            err("0", false),
            "byte/character positions are numbered from 1"
        );
        assert_eq!(
            err("0-7", false),
            "byte/character positions are numbered from 1"
        );
        assert_eq!(
            err("", false),
            "byte/character positions are numbered from 1"
        );
        assert_eq!(err("0-9", true), "fields are numbered from 1");
        assert_eq!(err("", true), "fields are numbered from 1");
        assert_eq!(err("1,,2", true), "fields are numbered from 1");
        assert_eq!(err("1,", true), "fields are numbered from 1");
        assert_eq!(err(" 1", true), "fields are numbered from 1");
        // a suffix range is fine
        assert!(list_to_ranges(b"1-", false, true).is_ok());
        assert!(list_to_ranges(b"2 4", false, false).is_ok());
    }

    #[test]
    fn bad_values_name_the_part_that_did_not_parse() {
        let q = |s: &str| format!("\u{2018}{s}\u{2019}");
        assert_eq!(err("q", true), format!("invalid field value {}", q("q")));
        assert_eq!(err("7k", true), format!("invalid field value {}", q("k")));
        assert_eq!(
            err("4-w2", true),
            format!("invalid field value {}", q("w2"))
        );
        assert_eq!(err("+6", true), format!("invalid field value {}", q("+6")));
        assert_eq!(
            err("3x-5", false),
            format!("invalid byte/character position {}", q("x-5"))
        );
        assert_eq!(
            err("zz", false),
            format!("invalid byte/character position {}", q("zz"))
        );
    }

    #[test]
    fn a_list_that_is_not_text_is_quoted_byte_by_byte() {
        // Neither the differential matrix nor the goldens can carry an argument that is
        // not valid UTF-8 (their arguments are text), so this is measured by hand:
        // `printf abc | cut -b "$(printf '\377')"` answers
        //     invalid byte/character position ‘\377'
        // and `cut -f "$(printf '\201')"` answers `invalid field value ‘\201'`. A valid
        // UTF-8 argument that is merely not printable is quoted as itself, which the
        // `cut-err-list-non-utf8` golden case pins.
        let raw = |bytes: &[u8], field: bool| {
            list_to_ranges(bytes, false, field)
                .err()
                .map(|e| e.message)
                .unwrap_or_default()
        };
        assert_eq!(
            raw(&[0xff], false),
            "invalid byte/character position \u{2018}\\377\u{2019}"
        );
        assert_eq!(
            raw(&[0x81], true),
            "invalid field value \u{2018}\\201\u{2019}"
        );
        // text is quoted as itself, printable or not (measured: `-b <c3 bf>` → ‘ÿ')
        assert_eq!(
            raw("\u{ff}".as_bytes(), false),
            "invalid byte/character position \u{2018}\u{ff}\u{2019}"
        );
    }

    #[test]
    fn the_message_names_the_rest_of_the_list() {
        // measured against the reference: `cut -f 1,x,2` → ‘x,2'
        let q = |s: &str| format!("\u{2018}{s}\u{2019}");
        assert_eq!(
            err("x,2", true),
            format!("invalid field value {}", q("x,2"))
        );
        assert_eq!(
            err("1,x,2", true),
            format!("invalid field value {}", q("x,2"))
        );
        assert_eq!(
            err("1,-x,2", true),
            format!("invalid field value {}", q("x,2"))
        );
        assert_eq!(
            err("1,2-1x,3", true),
            format!("invalid field value {}", q("x,3"))
        );
        assert_eq!(
            err("q 4", true),
            format!("invalid field value {}", q("q 4"))
        );
        assert_eq!(err("8,-,2", true), "invalid range with no endpoint: -");
    }

    #[test]
    fn bad_ranges() {
        assert_eq!(err("9-4", true), "invalid decreasing range");
        assert_eq!(err("2-5-8", true), "invalid field range");
        assert_eq!(err("3--6", false), "invalid byte or character range");
        assert_eq!(err("-", false), "invalid range with no endpoint: -");
        assert_eq!(err("8,-", true), "invalid range with no endpoint: -");
    }

    #[test]
    fn a_bound_at_usize_max_is_too_large() {
        let q = |s: &str| format!("\u{2018}{s}\u{2019}");
        assert_eq!(
            err("18446744073709551615", true),
            format!("field number {} is too large", q("18446744073709551615"))
        );
        assert_eq!(
            err("4-77777777777777777777777", false),
            format!(
                "byte/character offset {} is too large",
                q("77777777777777777777777")
            )
        );
        // one below it is the largest the reference takes
        let r = list_to_ranges(b"18446744073709551614", false, false).expect("parse");
        assert_eq!(
            r,
            vec![Range {
                low: 18446744073709551614,
                high: 18446744073709551614
            }]
        );
    }

    #[test]
    fn lists_merge_and_sort_but_keep_one_pass_over_the_line() {
        let r = list_to_ranges(b"9-,6-7,-2,4", false, true).expect("parse");
        assert_eq!(
            r,
            vec![
                Range { low: 1, high: 2 },
                Range { low: 4, high: 4 },
                Range { low: 6, high: 7 },
                Range {
                    low: 9,
                    high: usize::MAX - 1
                },
            ]
        );
        // overlapping ranges are joined, adjacent ones are not (`-b 1,2` prints a
        // delimiter between them, as the reference does)
        let r = list_to_ranges(b"1-2,2-3", false, false).expect("parse");
        assert_eq!(r, vec![Range { low: 1, high: 3 }]);
        let r = list_to_ranges(b"1,2", false, false).expect("parse");
        assert_eq!(
            r,
            vec![Range { low: 1, high: 1 }, Range { low: 2, high: 2 }]
        );
    }

    #[test]
    fn a_space_separates_items_like_a_comma() {
        let r = list_to_ranges(b"1 3", false, true).expect("parse");
        assert_eq!(
            r,
            vec![Range { low: 1, high: 1 }, Range { low: 3, high: 3 }]
        );
    }

    #[test]
    fn complement_extends_the_request() {
        let r = list_to_ranges(b"2", true, false).expect("parse");
        assert_eq!(
            r,
            vec![
                Range { low: 1, high: 1 },
                Range {
                    low: 3,
                    high: usize::MAX - 1
                }
            ]
        );
    }

    #[test]
    fn a_non_utf8_list_item_is_quoted_as_bytes() {
        // the reference: `cut: invalid byte/character position ‘\377'`
        let e = list_to_ranges(&[0xff], false, false).err();
        assert_eq!(
            e.map(|e| e.message).unwrap_or_default(),
            "invalid byte/character position \u{2018}\\377\u{2019}"
        );
    }
}
