//! The text view of the rows (§7.3): the path column, `-0`'s terminator, and plocate's
//! terminal quoting.
//!
//! The rows carry raw path bytes; this is where they become text. A pipe gets them as they
//! are (§7.3, measured: a name with a byte that is not UTF-8 shows that byte through a pipe,
//! not `\303\251`). A terminal gets plocate's shell-quoted form of the same bytes, and `-N`
//! turns that off. `-c` renders the one number of `gvnix.locate.count@1`.
//!
//! The writing lives in `write_*` methods over `dyn Write`, and the trait methods only take
//! apart the row they were handed: the tests below drive the same code the core calls.

use std::io::{self, Write};

use gvnix_applet_api::prelude::*;

use crate::args::LocateArgs;
use crate::schema::{C, L};

pub fn formatter(a: &LocateArgs) -> Box<dyn TextFormatter> {
    if a.count {
        return Box::new(Count {
            nul: a.print_nul,
            wrote: false,
        });
    }
    Box::new(Paths {
        nul: a.print_nul,
        quote: a.stdout_tty && !a.literal,
        wrote: false,
    })
}

/// §7.3: a path at a terminal is quoted only when it holds something a terminal cannot show
/// as it stands — a control byte, one of `" ' \` \``, or a byte sequence that is not text.
/// A space, a `#`, a `$`, a `*`, a `~` and valid non-ASCII go out as they are (measured
/// under `script -qc`, which is the only way to reach the terminal case at all).
fn needs_quotes(name: &[u8]) -> bool {
    name.iter()
        .any(|&b| b < b' ' || matches!(b, b'"' | b'\'' | b'`' | b'\\'))
        || std::str::from_utf8(name).is_err()
}

/// The bytes of a path field, however the file stored it (§4: `Path`, which the snapshot
/// reader hands back as `Bytes`).
fn field(v: &Value) -> Option<&[u8]> {
    match v {
        Value::Bytes(b) => Some(b),
        Value::Str(s) => Some(s.as_bytes()),
        _ => None,
    }
}

/// One path per line, as plocate prints them (§7.3).
struct Paths {
    nul: bool,
    quote: bool,
    /// Whether a path has been written and its terminator is still owed.
    wrote: bool,
}

impl Paths {
    fn write_path(&mut self, name: &[u8], w: &mut dyn Write) -> io::Result<()> {
        if self.wrote {
            w.write_all(&[if self.nul { 0 } else { b'\n' }])?;
        }
        if self.quote && needs_quotes(name) {
            // The core's own GNU quoting, which is the shape plocate's terminal output takes:
            // `'/work/t/new'$'\n''line'`. The bytes become an `OsStr` through the platform
            // module, the same way the `-d` elements become paths (`run.rs`); only a name
            // that needs quoting pays for it.
            let osname = crate::platform::path_from_bytes(name).into_os_string();
            w.write_all(quote_name(osname.as_os_str(), QuoteStyle::ShellEscape).as_bytes())?;
        } else {
            w.write_all(name)?;
        }
        self.wrote = true;
        Ok(())
    }

    /// The terminator the last path still owes; `write_path` cannot know it is the last.
    fn finish(&mut self, w: &mut dyn Write) -> io::Result<()> {
        if self.wrote {
            w.write_all(&[if self.nul { 0 } else { b'\n' }])?;
            self.wrote = false;
        }
        Ok(())
    }
}

impl TextFormatter for Paths {
    fn row(&mut self, r: &RowRef, w: &mut TextWriter) -> io::Result<()> {
        // §4: `gvnix.locate@1` leads with `path`, and the core hands the formatter its whole
        // row; a row without one is not a locate row.
        match field(r.get(L::PATH)) {
            Some(name) => self.write_path(name, w),
            None => Ok(()),
        }
    }

    fn footer(&mut self, w: &mut TextWriter) -> io::Result<()> {
        self.finish(w)
    }
}

/// `-c`: the number, on a line of its own — §7.1 measured: a plain `0` and status 1 when
/// nothing matched, and `-0` does not change how the count prints.
struct Count {
    nul: bool,
    wrote: bool,
}

impl Count {
    fn write_count(&mut self, n: u64, w: &mut dyn Write) -> io::Result<()> {
        if self.wrote {
            w.write_all(&[if self.nul { 0 } else { b'\n' }])?;
        }
        w.write_all(n.to_string().as_bytes())?;
        self.wrote = true;
        Ok(())
    }

    fn finish(&mut self, w: &mut dyn Write) -> io::Result<()> {
        if self.wrote {
            w.write_all(b"\n")?;
            self.wrote = false;
        }
        Ok(())
    }
}

impl TextFormatter for Count {
    fn row(&mut self, r: &RowRef, w: &mut TextWriter) -> io::Result<()> {
        match r.get(C::COUNT) {
            Value::U64(n) => self.write_count(*n, w),
            Value::I64(n) if *n >= 0 => self.write_count(*n as u64, w),
            _ => Ok(()),
        }
    }

    fn footer(&mut self, w: &mut TextWriter) -> io::Result<()> {
        self.finish(w)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render(paths: &[&[u8]], nul: bool, quote: bool) -> Vec<u8> {
        let mut f = Paths {
            nul,
            quote,
            wrote: false,
        };
        let mut buf: Vec<u8> = Vec::new();
        for p in paths {
            f.write_path(p, &mut buf).unwrap();
        }
        f.finish(&mut buf).unwrap();
        buf
    }

    /// §7.3 measured, in a pipe: the bytes, newline-terminated.
    #[test]
    fn a_pipe_prints_the_bytes_as_they_are() {
        assert_eq!(
            render(&[b"/work/t/hello.txt", b"/work/t/a b"], false, false),
            b"/work/t/hello.txt\n/work/t/a b\n"
        );
    }

    /// §7.3 measured, at a terminal: nothing that prints as it stands gets quoted.
    #[test]
    fn a_terminal_quotes_only_what_cannot_print() {
        for name in [
            "/work/t/hello.txt",
            "/work/t/a b",
            "/work/t/dollar$x",
            "/work/t/hash#x",
            "/work/t/percent%x",
            "/work/t/tilde~x",
            "/work/t/star*x",
            "/work/t/brack[et",
            "/work/t/héllo",
            "/work/t/DEL\x7f",
        ] {
            assert_eq!(
                render(&[name.as_bytes()], false, true),
                format!("{name}\n").into_bytes(),
                "{name}: measured unquoted at a terminal"
            );
        }
    }

    /// §7.3 measured: a control byte brings out the quoting, in the `$'…'` shape; `-N`
    /// (here: `quote: false`) prints the bytes as they are.
    #[test]
    fn a_terminal_escapes_control_bytes() {
        let got = render(&[b"/work/t/new\nline"], false, true);
        assert!(
            got.starts_with(b"'/work/t/new'"),
            "{}",
            String::from_utf8_lossy(&got)
        );
        assert!(got.windows(5).any(|x| x == b"$'\\n'"), "{got:?}");
        assert!(got.ends_with(b"line'\n"), "{got:?}");
        assert_eq!(
            render(&[b"/work/t/new\nline"], false, false),
            b"/work/t/new\nline\n"
        );
    }

    /// A name that is not text is quoted at a terminal and raw in a pipe.
    #[test]
    fn a_name_that_is_not_text() {
        let raw: &[u8] = b"/work/t/caf\xe9";
        assert_eq!(
            render(&[raw], false, false),
            [raw.to_vec(), b"\n".to_vec()].concat()
        );
        let quoted = render(&[raw], false, true);
        assert!(
            quoted.starts_with(b"'"),
            "{}",
            String::from_utf8_lossy(&quoted)
        );
        assert_ne!(quoted, render(&[raw], false, false));
    }

    #[test]
    fn nul_terminates_and_the_terminal_never_sees_it() {
        assert_eq!(render(&[b"/a", b"/b"], true, true), b"/a\0/b\0");
    }

    #[test]
    fn the_quoting_triggers_are_plocate_s() {
        for b in [b'\x1b', b'"', b'\'', b'`', b'\\', 0, b'\n', b'\t'] {
            assert!(needs_quotes(&[b]), "{b}");
        }
        for b in [b'a', b'~', b' ', b'$', b'*', b'#', b'%', 0x7f] {
            assert!(!needs_quotes(&[b]), "{b}");
        }
        assert!(needs_quotes(b"\xc3\x28"), "invalid UTF-8");
        assert!(!needs_quotes(b"caf\xc3\xa9"), "valid UTF-8");
    }

    #[test]
    fn count_renders_the_number_alone() {
        let mut f = Count {
            nul: false,
            wrote: false,
        };
        let mut buf: Vec<u8> = Vec::new();
        f.write_count(0, &mut buf).unwrap();
        f.finish(&mut buf).unwrap();
        assert_eq!(buf, b"0\n");
    }
}
