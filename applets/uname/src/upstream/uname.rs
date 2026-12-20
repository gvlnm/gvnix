// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.
//
// Copied from uutils/coreutils (MIT) and adapted to the gvnix contract: `UNameOutput` becomes
// the byte-valued `Output` below, its `PlatformInfo` source becomes the `Values` that
// `run.rs` reads from uname(2) through `src/platform/` (04 §6), and its `OsString` /
// `translate!` use becomes plain bytes. Every copied item carries its `// upstream:`
// marker; `UPSTREAM.md` records the approach per item.

use crate::args::UnameOptions;
use crate::schema::Field;
use gvnix_applet_api::prelude::{RowRef, Value};

// upstream: src/uu/uname/src/uname.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// The field order of upstream's `UNameOutput::display()` — which is GNU's fixed print
// order (spec card §7 pitfall 1) and the field order of our schema (spec card §4), so the
// index and `crate::schema::ORDER` agree.
pub const FIELD_COUNT: usize = 8;
/// Index of `processor` in the field order.
pub const PROCESSOR: usize = 5;
/// Index of `hardware_platform` in the field order.
pub const HARDWARE_PLATFORM: usize = 6;

// upstream: src/uu/uname/src/uname.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (the value upstream puts behind `translate!("uname-unknown")`; GNU 9.4's
// `static char const unknown[]` in `main` is the same string).
pub const UNKNOWN: &[u8] = b"unknown";

/// The eight field values of this system. gvnix: bytes, not `OsString` — a uname(2) field
/// is a byte string and must never be re-encoded (04 §7, no lossy conversion).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Values {
    pub kernel_name: Vec<u8>,
    pub nodename: Vec<u8>,
    pub kernel_release: Vec<u8>,
    pub kernel_version: Vec<u8>,
    pub machine: Vec<u8>,
    pub processor: Vec<u8>,
    pub hardware_platform: Vec<u8>,
    pub operating_system: Vec<u8>,
}

impl Values {
    /// The value of field `i` in print order.
    pub fn get(&self, i: usize) -> &[u8] {
        match i {
            0 => &self.kernel_name,
            1 => &self.nodename,
            2 => &self.kernel_release,
            3 => &self.kernel_version,
            4 => &self.machine,
            PROCESSOR => &self.processor,
            HARDWARE_PLATFORM => &self.hardware_platform,
            _ => &self.operating_system,
        }
    }
}

// upstream: src/uu/uname/src/uname.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`UNameOutput`): one `Option` per field, `None` meaning "not printed". Kept: that shape
// and the activation expression (`opts.x || opts.all || none`), which is GNU's `toprint`
// mask. Adapted: byte values; no `all_labeled` (not an option of GNU 9.4); and the mask is
// the field list `describe()` made present, because gvnix may compute a field its flag does
// not select (projection pushdown, spec card §4.3).
pub struct Output {
    fields: Vec<Option<Vec<u8>>>,
}

impl Output {
    // upstream: src/uu/uname/src/uname.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
    // (`UNameOutput::new`), adapted: `PlatformInfo::new()` happens in `run.rs` through
    // `src/platform/`; and where upstream writes
    // `opts.processor.then(|| translate!("uname-unknown"))` — "we never determine either
    // one" — GNU 9.4 as pinned in the reference container reports the machine type, so the
    // values come from the caller (08 §1.1 approach 4; evidence in UPSTREAM.md, "Upstream
    // differences found"). GNU's own `-a` rule is kept verbatim in spirit: an `unknown`
    // processor or hardware platform is printed only when it was asked for by name.
    // `fields` is the mask of spec card §4.1 (`crate::schema::selected(&opts)` for the text
    // of a plain call, wider when a query named more of them).
    pub fn new(fields: &[&Field], opts: &UnameOptions, v: &Values) -> Output {
        let mut out = Vec::with_capacity(FIELD_COUNT);
        for f in crate::schema::ORDER {
            let i = f.id as usize;
            if !fields.iter().any(|p| p.id == f.id) {
                out.push(None);
                continue;
            }
            let val = v.get(i);
            let omittable = i == PROCESSOR || i == HARDWARE_PLATFORM;
            if omittable && opts.all && val == UNKNOWN {
                out.push(None);
            } else {
                out.push(Some(val.to_vec()));
            }
        }
        Output { fields: out }
    }

    /// `uname`'s text of a row, keeping only the fields `print` selects (the flags' own):
    /// a row may carry fields a query asked for that the text must not show (spec card
    /// §4.3). `Absent` (the field is not in the mask) and `Null` (GNU omits it) both mean
    /// "not printed". `text.rs` uses it so the row path and the text path have one renderer
    /// (04 §9.1).
    pub fn from_row_with(r: &RowRef, print: &[bool; FIELD_COUNT]) -> Output {
        Output::from_values_with(r.values(), print)
    }

    /// The same, from a row's value vector — the shape a unit test can build.
    pub fn from_values_with(vals: &[Value], print: &[bool; FIELD_COUNT]) -> Output {
        let mut fields = Vec::with_capacity(FIELD_COUNT);
        for f in crate::schema::ORDER {
            let val = if print[f.id as usize] {
                vals.get(f.id as usize)
            } else {
                None
            };
            match val {
                None | Some(Value::Absent) | Some(Value::Null) => fields.push(None),
                Some(v) => fields.push(v.as_bytes().map(|b| b.to_vec())),
            }
        }
        Output { fields }
    }

    pub fn get(&self, i: usize) -> Option<&[u8]> {
        self.fields.get(i).and_then(|o| o.as_deref())
    }

    // upstream: src/uu/uname/src/uname.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
    // (`UNameOutput::display`): join the printed fields with one space. Copied except for
    // the types; GNU's `print_element` does the same with its static `printed` flag. The
    // newline GNU's `putchar ('\n')` adds belongs to the caller.
    pub fn display(&self) -> Vec<u8> {
        let mut out = Vec::new();
        for v in self.fields.iter().flatten() {
            if !out.is_empty() {
                out.push(b' ');
            }
            out.extend_from_slice(v);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The `-a` of a system that reports everything, and the same system with
    /// `-p`/`-i` unknown.
    fn values(unknown_pi: bool) -> Values {
        let u = if unknown_pi {
            UNKNOWN.to_vec()
        } else {
            b"x86_64".to_vec()
        };
        Values {
            kernel_name: b"Linux".to_vec(),
            nodename: b"host-1".to_vec(),
            kernel_release: b"6.8.0-1".to_vec(),
            kernel_version: b"#1 SMP".to_vec(),
            machine: b"x86_64".to_vec(),
            processor: u.clone(),
            hardware_platform: u,
            operating_system: b"GNU/Linux".to_vec(),
        }
    }

    fn opts(flags: &[&str]) -> UnameOptions {
        let mut o = UnameOptions::default();
        for f in flags {
            match *f {
                "-a" => o.all = true,
                "-s" => o.kernel_name = true,
                "-n" => o.nodename = true,
                "-r" => o.kernel_release = true,
                "-v" => o.kernel_version = true,
                "-m" => o.machine = true,
                "-p" => o.processor = true,
                "-i" => o.hardware_platform = true,
                "-o" => o.operating_system = true,
                other => panic!("not a uname flag: {other}"),
            }
        }
        o
    }

    fn text(flags: &[&str], v: &Values) -> String {
        let o = opts(flags);
        let out = Output::new(&crate::schema::selected(&o), &o, v);
        // `unwrap` is fine in tests; the values this suite builds are all UTF-8.
        String::from_utf8(out.display()).expect("utf-8 test values")
    }

    /// Spec card §7 pitfall 1: the print order is the field order, never the flag order.
    #[test]
    fn print_order_is_fixed() {
        let v = values(false);
        assert_eq!(text(&["-m", "-r", "-s"], &v), "Linux 6.8.0-1 x86_64");
        assert_eq!(text(&["-s", "-m", "-r"], &v), "Linux 6.8.0-1 x86_64");
        assert_eq!(text(&["-o", "-n"], &v), "host-1 GNU/Linux");
        assert_eq!(text(&["-i", "-p"], &v), "x86_64 x86_64");
    }

    /// GNU: "With no OPTION, same as -s." (upstream's `none` rule).
    #[test]
    fn no_option_is_the_kernel_name() {
        assert_eq!(text(&[], &values(false)), "Linux");
    }

    #[test]
    fn all_prints_every_field() {
        assert_eq!(
            text(&["-a"], &values(false)),
            "Linux host-1 6.8.0-1 #1 SMP x86_64 x86_64 x86_64 GNU/Linux"
        );
        // every slot is filled: no `None` in the eight
        let out = Output::new(
            &crate::schema::selected(&opts(&["-a"])),
            &opts(&["-a"]),
            &values(false),
        );
        for i in 0..FIELD_COUNT {
            assert!(out.get(i).is_some(), "field {i} missing");
        }
    }

    /// Spec card §7 pitfall 2, GNU 9.4's `if (! (toprint == UINT_MAX && element ==
    /// unknown))`: only `-a` omits them; naming one explicitly prints it.
    #[test]
    fn a_omits_an_unknown_processor_and_hardware_platform() {
        let v = values(true);
        assert_eq!(
            text(&["-a"], &v),
            "Linux host-1 6.8.0-1 #1 SMP x86_64 GNU/Linux"
        );
        assert_eq!(text(&["-p"], &v), "unknown");
        assert_eq!(text(&["-i"], &v), "unknown");
        // `-a` sets the whole mask in GNU too, so `-a -p` behaves like `-a`
        assert_eq!(text(&["-a", "-p"], &v), text(&["-a"], &v));
        // an `unknown` in another field is never dropped
        let all_unknown = Values {
            kernel_name: UNKNOWN.to_vec(),
            nodename: UNKNOWN.to_vec(),
            kernel_release: UNKNOWN.to_vec(),
            kernel_version: UNKNOWN.to_vec(),
            machine: UNKNOWN.to_vec(),
            processor: UNKNOWN.to_vec(),
            hardware_platform: UNKNOWN.to_vec(),
            operating_system: UNKNOWN.to_vec(),
        };
        assert_eq!(text(&["-s"], &all_unknown), "unknown");
        assert_eq!(text(&["-m"], &all_unknown), "unknown");
    }

    #[test]
    fn values_are_read_in_print_order() {
        let v = values(false);
        for i in 0..FIELD_COUNT {
            assert!(!v.get(i).is_empty(), "field {i}");
        }
        assert_eq!(v.get(PROCESSOR), b"x86_64");
        assert_eq!(v.get(HARDWARE_PLATFORM), b"x86_64");
        assert_eq!(v.get(7), b"GNU/Linux");
    }
}
