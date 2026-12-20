use gvnix_applet_api::prelude::*;

/// The text rendering of the entries (04 §9): GNU's output shape per mode, built from the
/// rows `run()` emits. GNU's `main` (`dircolors.c:518-536`) and `append_entry`
/// (`dircolors.c:139-159`):
///
/// * Bourne (`-b`, or `$SHELL` guessing to it): `LS_COLORS='` … `';\nexport LS_COLORS\n`,
///   each entry as shell-escaped `key=value` followed by `:`;
/// * C shell (`-c`, or `$SHELL` guessing to it): `setenv LS_COLORS '` … `'` + newline;
/// * `--print-ls-colors`: no prefix or suffix, one line per entry
///   `ESC[<value>m<key>\t<value>ESC[0m`, bytes unescaped.
pub struct DircolorsText {
    fmt: Fmt,
}

/// The three output shapes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fmt {
    Bourne,
    Csh,
    Display,
}

impl DircolorsText {
    /// The formatter for these arguments. With no explicit syntax and no
    /// `--print-ls-colors`, `parse` has already failed (`no SHELL environment variable`),
    /// so the `None` arm never renders; it prints nothing rather than guess.
    pub fn new(a: &crate::args::DircolorsArgs) -> DircolorsText {
        DircolorsText {
            fmt: crate::text::DircolorsText::fmt(a),
        }
    }
}

impl DircolorsText {
    /// The output shape these arguments produce.
    pub fn fmt(a: &crate::args::DircolorsArgs) -> Fmt {
        if a.print_ls_colors {
            Fmt::Display
        } else {
            match a.shell {
                Some(crate::args::ShellSyntax::Bourne) => Fmt::Bourne,
                Some(crate::args::ShellSyntax::Csh) => Fmt::Csh,
                None => Fmt::Bourne,
            }
        }
    }
}

impl TextFormatter for DircolorsText {
    fn header(&mut self, w: &mut TextWriter<'_>) -> std::io::Result<()> {
        w.write_all(header_bytes(self.fmt))
    }

    /// Never here. GNU prints the `LS_COLORS=''` wrapper for an empty database, but
    /// prints *nothing at all* when the config failed (measured: an unrecognized keyword
    /// or a missing second token leave stdout empty, exit 1). A formatter cannot tell the
    /// two from its rows, so `run()` writes the zero-entry wrapper itself and the header
    /// is left to the first row (api: `header_without_rows` false means no automatic
    /// header, which is exactly this).
    fn header_without_rows(&self) -> bool {
        false
    }

    fn row(&mut self, r: &RowRef<'_>, w: &mut TextWriter<'_>) -> std::io::Result<()> {
        let key = r.get_named("key");
        let value = r.get_named("value");
        w.write_all(&entry_bytes(self.fmt, key, value))
    }
    fn footer(&mut self, w: &mut TextWriter<'_>) -> std::io::Result<()> {
        w.write_all(footer_bytes(self.fmt))
    }
}

/// The shell-syntax prefix and suffix of `main` (`dircolors.c:522-531`).
fn header_bytes(fmt: Fmt) -> &'static [u8] {
    match fmt {
        Fmt::Bourne => b"LS_COLORS='",
        Fmt::Csh => b"setenv LS_COLORS '",
        Fmt::Display => b"",
    }
}

fn footer_bytes(fmt: Fmt) -> &'static [u8] {
    match fmt {
        Fmt::Bourne => b"';\nexport LS_COLORS\n",
        Fmt::Csh => b"'\n",
        Fmt::Display => b"",
    }
}

/// The bytes a successful run with no entries prints: the shell wrapper and nothing
/// else (display mode prints nothing). `run()` writes these when the rows are empty.
pub fn empty_run_bytes(fmt: Fmt) -> Vec<u8> {
    let mut out = header_bytes(fmt).to_vec();
    out.extend_from_slice(footer_bytes(fmt));
    out
}

/// One entry's text, as GNU's `append_entry` (`dircolors.c:139-159`) accumulates it:
/// the display line, or the shell-escaped `key=value` the `:` ends.
fn entry_bytes(fmt: Fmt, key: Option<&Value>, value: Option<&Value>) -> Vec<u8> {
    let key = bytes_of(key.unwrap_or(&Value::Absent));
    let value = bytes_of(value.unwrap_or(&Value::Absent));
    match fmt {
        Fmt::Display => {
            // `append_entry`, `print_ls_colors` arm (`dircolors.c:141-148`): raw bytes.
            let mut out = vec![b'\x1b', b'['];
            out.extend_from_slice(&value);
            out.push(b'm');
            out.extend_from_slice(&key);
            out.push(b'\t');
            out.extend_from_slice(&value);
            out.extend_from_slice(b"\x1b[0m\n");
            out
        }
        Fmt::Bourne | Fmt::Csh => {
            let mut out = Vec::with_capacity(key.len() + value.len() + 2);
            crate::parse::append_shell_quoted(&mut out, &key);
            out.push(b'=');
            crate::parse::append_shell_quoted(&mut out, &value);
            out.push(b':');
            out
        }
    }
}

/// A row field as bytes: `Value::Bytes` as it is, `Value::Str` as its text (04 §7 keeps
/// text text; either way the bytes GNU would print are here).
fn bytes_of(v: &Value) -> Vec<u8> {
    match v {
        Value::Bytes(b) => b.to_vec(),
        Value::Str(s) => s.as_bytes().to_vec(),
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::{DircolorsArgs, ShellSyntax};

    fn render(fmt: Fmt, entries: &[(&[u8], &[u8])]) -> Vec<u8> {
        // The shape `TextFormatter` drives: header, one `entry_bytes` per row, footer.
        let mut out = Vec::new();
        out.extend_from_slice(header_bytes(fmt));
        for (key, value) in entries {
            out.extend_from_slice(&entry_bytes(
                fmt,
                Some(&crate::schema::value_of(key)),
                Some(&crate::schema::value_of(value)),
            ));
        }
        out.extend_from_slice(footer_bytes(fmt));
        out
    }

    /// The three shapes, byte for byte against GNU 9.4 (`dircolors.c:139-159,518-536`;
    /// spec card §7 pitfall 4).
    #[test]
    fn the_three_shapes_are_gnuss() {
        assert_eq!(
            render(Fmt::Bourne, &[(b"di", b"01;34"), (b"*.c", b"01;32")]),
            b"LS_COLORS='di=01;34:*.c=01;32:';\nexport LS_COLORS\n"
        );
        assert_eq!(
            render(Fmt::Csh, &[(b"di", b"01;34")]),
            b"setenv LS_COLORS 'di=01;34:'\n"
        );
        assert_eq!(
            render(Fmt::Display, &[(b"tw", b"40;33")]),
            b"\x1b[40;33mtw\t40;33\x1b[0m\n"
        );
        // No entries: the shell syntax still prints, the display mode prints nothing.
        assert_eq!(
            render(Fmt::Bourne, &[]),
            b"LS_COLORS='';\nexport LS_COLORS\n"
        );
        assert_eq!(render(Fmt::Csh, &[]), b"setenv LS_COLORS ''\n");
        assert_eq!(render(Fmt::Display, &[]), b"");
    }

    /// GNU's `append_quoted` inside the shapes (measured: `exec 'echo Hello;:'` →
    /// `LS_COLORS='ex='\''echo Hello;\:'\'':';`).
    #[test]
    fn entries_are_quoted_in_shell_syntax() {
        assert_eq!(
            render(Fmt::Bourne, &[(b"ex", b"'echo Hello;:'")]),
            b"LS_COLORS='ex='\\''echo Hello;\\:'\\'':';\nexport LS_COLORS\n"
        );
    }

    /// The formatter follows the arguments (spec card §2).
    #[test]
    fn the_format_follows_the_arguments() {
        let a = |shell: Option<ShellSyntax>, ls: bool| DircolorsArgs {
            print_database: false,
            print_ls_colors: ls,
            shell,
            operands: Vec::new(),
            display: None,
        };
        assert!(matches!(
            DircolorsText::new(&a(Some(ShellSyntax::Bourne), false)).fmt,
            Fmt::Bourne
        ));
        assert!(matches!(
            DircolorsText::new(&a(Some(ShellSyntax::Csh), false)).fmt,
            Fmt::Csh
        ));
        assert!(matches!(
            DircolorsText::new(&a(None, true)).fmt,
            Fmt::Display
        ));
    }
}
