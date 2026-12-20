//! `--debug`: the warnings about questionable keys (stderr, before any output) and the
//! key annotations under each output line, as GNU 9.4 prints them.

use crate::args::SortArgs;
use crate::cmp::{Cmp, Numeric, blank, month_len};
use crate::gnum;
use crate::keys::{Ignore, Key, NONE};
use gvnix_applet_api::prelude::*;

/// The display width of `s`, counting a tab as one column (GNU `debug_width`).
fn width(s: &[u8], utf8: bool) -> usize {
    let tabs = s.iter().filter(|&&c| c == b'\t').count();
    if utf8 {
        gnu::mbswidth(s) + tabs
    } else {
        // one column per byte, none for a control character
        s.iter().filter(|c| !c.is_ascii_control()).count() + tabs
    }
}

fn mark(out: &mut Vec<u8>, offset: usize, w: usize) {
    out.extend(std::iter::repeat_n(b' ', offset));
    if w == 0 {
        out.extend_from_slice(b"^ no match for key\n");
    } else {
        out.extend(std::iter::repeat_n(b'_', w));
        out.push(b'\n');
    }
}

/// The end of the number at the start of `s` (digits, one thousands separator between
/// digits, a fraction), and whether it had a digit (GNU `traverse_raw_number`).
fn raw_number(s: &[u8], num: Numeric) -> (usize, bool) {
    let mut i = 0;
    let mut any = false;
    while i < s.len() && s[i].is_ascii_digit() {
        any = true;
        i += 1;
        if num.thousands_sep.is_some() && s.get(i).copied() == num.thousands_sep {
            if s.get(i + 1).is_some_and(u8::is_ascii_digit) {
                i += 1;
            } else {
                return (i, any);
            }
        }
    }
    if i < s.len() && s[i] == num.decimal_point {
        let mut j = i + 1;
        while j < s.len() && s[j].is_ascii_digit() {
            any = true;
            j += 1;
        }
        i = j;
    }
    (i, any)
}

fn unit(c: Option<&u8>) -> bool {
    matches!(
        c,
        Some(b'K' | b'k' | b'M' | b'G' | b'T' | b'P' | b'E' | b'Z' | b'Y' | b'R' | b'Q')
    )
}

/// One underline: the part of `line` that `key` (or, `None`, the whole line) compares.
fn debug_key(cmp: &Cmp, line: &[u8], key: Option<&Key>, out: &mut Vec<u8>) {
    let mut beg = 0;
    let mut lim = line.len();
    if let Some(k) = key {
        if k.sword != NONE {
            beg = cmp.begfield(line, k);
        }
        if k.eword != NONE {
            lim = cmp.limfield(line, k);
        }
        if (k.skipsblanks && k.sword == NONE) || k.month || k.is_numeric() {
            // the key text ends at `lim` (GNU puts a NUL there), the line at its end
            let stop = if beg <= lim { lim } else { line.len() };
            while beg < stop && blank(line[beg]) {
                beg += 1;
            }
            let tighter = if lim < beg {
                lim
            } else {
                let t = &line[beg..lim];
                if k.month {
                    let (m, n) = month_len(t);
                    if m != 0 { beg + n } else { beg }
                } else if k.general {
                    beg + gnum::parse(t, cmp.num.decimal_point).1
                } else if k.numeric || k.human {
                    let p = usize::from(!t.is_empty() && t[0] == b'-');
                    let (e, any) = raw_number(&t[p..], cmp.num);
                    if any {
                        beg + p + e + usize::from(k.human && unit(t.get(p + e)))
                    } else {
                        beg
                    }
                } else {
                    lim
                }
            };
            lim = tighter;
        }
    }
    let offset = width(&line[..beg.min(line.len())], cmp.utf8);
    let w = if lim > beg {
        width(&line[beg..lim], cmp.utf8)
    } else {
        0
    };
    mark(out, offset, w);
}

/// A line as `--debug` prints it: tabs as `>`, then one underline per key and one for the
/// last-resort comparison.
pub fn annotate(cmp: &Cmp, line: &[u8], out: &mut Vec<u8>) {
    out.extend(line.iter().map(|&c| if c == b'\t' { b'>' } else { c }));
    out.push(b'\n');
    if cmp.keys.is_empty() {
        debug_key(cmp, line, None, out);
        return;
    }
    for k in &cmp.keys {
        debug_key(cmp, line, Some(k), out);
    }
    if !(cmp.unique || cmp.stable) {
        debug_key(cmp, line, None, out);
    }
}

/// The warnings `--debug` prints before sorting (GNU `key_warnings` and the locale line).
pub fn warnings(
    a: &SortArgs,
    collate_name: &str,
    hard: bool,
    num: Numeric,
    utf8: bool,
) -> Vec<String> {
    let quote_arg = |s: &str| crate::keys::quote_l(s, utf8);
    let mut w = Vec::new();
    if hard {
        w.push(format!(
            "text ordering performed using {} sorting rules",
            quote_arg(collate_name)
        ));
    } else {
        w.push("text ordering performed using simple byte comparison".into());
    }
    let mut ug = a.gkey.clone();
    let mut basic = false;
    let mut general = false;
    let mut basic_span = false;
    let mut general_span = false;
    for (n, k) in a.keys.iter().enumerate() {
        let keynum = n + 1;
        if k.is_numeric() {
            if k.general {
                general = true;
            } else {
                basic = true;
            }
        }
        if k.traditional {
            let sword = if k.sword == NONE { 0 } else { k.sword };
            let mut o = format!("+{sword}");
            let mut nk = format!("-k {}", sword + 1);
            if k.eword != NONE {
                o.push_str(&format!(" -{}", k.eword.wrapping_add(1)));
                nk.push_str(&format!(",{}", k.eword.wrapping_add(1)));
            }
            w.push(format!(
                "obsolescent key {} used; consider {} instead",
                quote_arg(&o),
                quote_arg(&nk)
            ));
        }
        let zero_width = k.sword != NONE && k.eword < k.sword;
        if zero_width {
            w.push(format!("key {keynum} has zero width and will be ignored"));
        }
        let implicit_skip = k.is_numeric() || k.month;
        let line_offset = k.eword == 0 && k.echar != 0;
        if !zero_width
            && !a.gkey_only
            && a.tab.is_none()
            && !line_offset
            && ((!k.skipsblanks && (!implicit_skip || k.schar != 0))
                || (!k.skipeblanks && k.echar != 0))
        {
            w.push(format!(
                "leading blanks are significant in key {keynum}; consider also specifying 'b'"
            ));
        }
        if !a.gkey_only && k.is_numeric() {
            let sword = k.sword.wrapping_add(1).max(1);
            let eword = k.eword.wrapping_add(1);
            if eword == 0 || sword < eword {
                w.push(format!("key {keynum} is numeric and spans multiple fields"));
                if k.general {
                    general_span = true;
                } else {
                    basic_span = true;
                }
            }
        }
        if ug.ignore != Ignore::None && ug.ignore == k.ignore {
            ug.ignore = Ignore::None;
        }
        if ug.fold && k.fold {
            ug.fold = false;
        }
        ug.skipsblanks &= !k.skipsblanks;
        ug.skipeblanks &= !k.skipeblanks;
        ug.month &= !k.month;
        ug.numeric &= !k.numeric;
        ug.general &= !k.general;
        ug.human &= !k.human;
        ug.random &= !k.random;
        ug.version &= !k.version;
        ug.reverse &= !k.reverse;
    }
    let mut warned = false;
    let isblank = |c: u8| c == b' ' || c == b'\t';
    if basic_span {
        let hit = match a.tab {
            None => num.thousands_sep.is_some_and(isblank),
            Some(t) => Some(t) == num.thousands_sep,
        };
        if hit {
            let s = [num.thousands_sep.unwrap_or(b' ')];
            w.push(format!(
                "field separator {} is treated as a group separator in numbers",
                quote_arg(&String::from_utf8_lossy(&s)) // lint: allow(lossy) one ASCII byte
            ));
            warned = true;
        }
    }
    if basic_span || general_span {
        let hit = match a.tab {
            None => num.thousands_sep.is_some() && isblank(num.decimal_point),
            Some(t) => t == num.decimal_point,
        };
        if hit {
            w.push(format!(
                "field separator {} is treated as a decimal point in numbers",
                quote_arg(&char::from(num.decimal_point).to_string())
            ));
            warned = true;
        } else if a.tab == Some(b'-') {
            w.push(format!(
                "field separator {} is treated as a minus sign in numbers",
                quote_arg("-")
            ));
        } else if general_span && a.tab == Some(b'+') {
            w.push(format!(
                "field separator {} is treated as a plus sign in numbers",
                quote_arg("+")
            ));
        }
    }
    if (basic || general) && !warned {
        w.push(format!(
            "{}numbers use {} as a decimal point in this locale",
            if a.tab == Some(num.decimal_point) {
                ""
            } else {
                "note "
            },
            quote_arg(&char::from(num.decimal_point).to_string())
        ));
    }
    let su = a.stable || a.unique;
    let keylist = !a.keys.is_empty();
    if !ug.is_default() || (ug.reverse && su && keylist) {
        let mut o = ug.clone();
        if !su {
            o.reverse = false;
        }
        let opts = o.opts();
        if opts.len() == 1 {
            w.push(format!("option '-{opts}' is ignored"));
        } else {
            w.push(format!("options '-{opts}' are ignored"));
        }
    }
    if ug.reverse && !su && keylist {
        w.push("option '-r' only applies to last-resort comparison".into());
    }
    w
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::tests::p;

    fn ann(argv: &[&str], line: &str) -> String {
        let a = p(argv).unwrap();
        let mut c = Cmp::new(&a, Collation::bytes(), true, Numeric::C, None);
        c.utf8 = true;
        let mut out = Vec::new();
        annotate(&c, line.as_bytes(), &mut out);
        String::from_utf8(out).unwrap()
    }

    fn warn(argv: &[&str]) -> Vec<String> {
        warnings(&p(argv).unwrap(), "C.UTF-8", true, Numeric::C, true)
    }

    #[test]
    fn annotations_match_gnu() {
        assert_eq!(
            ann(&["-k3,2"], "a b c"),
            "a b c\n   ^ no match for key\n_____\n"
        );
        assert_eq!(ann(&["-n"], " 10\tx"), " 10>x\n __\n_____\n");
        assert_eq!(ann(&["-M", "-k1,1"], " feb 2"), " feb 2\n ___\n______\n");
        assert_eq!(
            ann(&["-M", "-k1,1"], "xyz"),
            "xyz\n^ no match for key\n___\n"
        );
        assert_eq!(ann(&["-h"], "-3G"), "-3G\n___\n___\n");
        assert_eq!(ann(&["-g"], "0x10"), "0x10\n____\n____\n");
        assert_eq!(ann(&["-g"], "abc"), "abc\n^ no match for key\n___\n");
        assert_eq!(ann(&["-s", "-k1,1"], "b"), "b\n_\n");
        assert_eq!(ann(&[], ""), "\n^ no match for key\n");
    }

    #[test]
    fn warnings_match_gnu() {
        assert_eq!(
            warn(&[]),
            ["text ordering performed using ‘C.UTF-8’ sorting rules"]
        );
        assert_eq!(
            warnings(&p(&[]).unwrap(), "C", false, Numeric::C, false),
            ["text ordering performed using simple byte comparison"]
        );
        let w = warn(&["-k", "1n", "-k", "2M"]);
        assert_eq!(
            &w[1..],
            [
                "key 1 is numeric and spans multiple fields",
                "note numbers use ‘.’ as a decimal point in this locale"
            ]
        );
        assert_eq!(
            warn(&["-k3,2"])[1],
            "key 1 has zero width and will be ignored"
        );
        assert_eq!(
            warn(&["-s", "-k1,1"])[1],
            "leading blanks are significant in key 1; consider also specifying 'b'"
        );
        assert_eq!(
            warn(&["-r", "-k1,1n"]).last().map(String::as_str),
            Some("option '-r' only applies to last-resort comparison")
        );
        assert!(warn(&["-n", "-k1,1M"]).contains(&"option '-n' is ignored".to_string()));
        assert!(
            warn(&["+1", "-2"])
                .contains(&"obsolescent key ‘+1 -2’ used; consider ‘-k 2,2’ instead".to_string())
        );
        assert!(
            warn(&["-t.", "-k1n"]).contains(
                &"field separator ‘.’ is treated as a decimal point in numbers".to_string()
            )
        );
        assert!(
            warn(&["-t-", "-k1n"])
                .contains(&"field separator ‘-’ is treated as a minus sign in numbers".to_string())
        );
    }
}
