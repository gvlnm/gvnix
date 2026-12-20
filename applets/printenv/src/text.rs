use crate::args::PrintenvArgs;
use gvnix_applet_api::prelude::*;
use std::io;

/// The bytes of one entry, as GNU writes them: the value alone when the names were given,
/// `NAME=value` when every variable is printed, then the run's line ending.
///
/// This is `printenv.c`'s two `fwrite` pairs (`printenv.c:90-95` for all, `:115-119` for the
/// names) and upstream's `print_all_env_vars` / per-name write loop, in one function: the row
/// path and the text path both come through here, so they cannot disagree (04 §9.1).
pub fn entry(name: &[u8], value: &[u8], named: bool, sep: u8, out: &mut Vec<u8>) {
    if !named {
        out.extend_from_slice(name);
        out.push(b'=');
    }
    out.extend_from_slice(value);
    out.push(sep);
}

/// The bytes of the entry of one row: its `name` and `value` fields, read by field id, so the
/// order of the vector cannot matter.
///
/// A field the row does not carry renders as the empty string (`render_value`'s own rule for
/// `Absent` and `Null`). `printenv` itself always fills both — its mask is constant, spec card
/// §4.1 — but a row that reaches this formatter through a route may not, and a formatter must
/// not panic on it.
pub fn entry_of_row(vals: &[Value], named: bool, sep: u8, out: &mut Vec<u8>) {
    let bytes = |id: FieldId| -> &[u8] {
        match vals.get(id as usize).unwrap_or(&Value::Absent) {
            Value::Str(s) => s.as_ref().as_bytes(),
            Value::Bytes(b) => b,
            _ => &[],
        }
    };
    entry(
        bytes(crate::schema::PRINTENV::NAME),
        bytes(crate::schema::PRINTENV::VALUE),
        named,
        sep,
        out,
    );
}

/// `printenv`'s GNU rendering (04 §9): one entry per row, in the order the rows come, with no
/// header and no footer.
///
/// What a row contributes depends on the *arguments* and not on the query: with names, the
/// value alone; without, `NAME=value`. That is the one thing about a `printenv` row the core
/// cannot know, and the reason this is built from `PrintenvArgs`. A field a query added (there
/// is none in this schema, spec card §4.1) could never change it either.
pub struct PrintenvText {
    named: bool,
    sep: u8,
}

impl PrintenvText {
    pub fn new(a: &PrintenvArgs) -> Self {
        PrintenvText {
            named: a.named(),
            sep: a.separator(),
        }
    }
}

impl TextFormatter for PrintenvText {
    fn row(&mut self, r: &RowRef<'_>, w: &mut TextWriter) -> io::Result<()> {
        let mut buf = Vec::new();
        entry_of_row(r.values(), self.named, self.sep, &mut buf);
        w.write_all(&buf)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::{PRINTENV, value_of};

    /// The text of one row, for these arguments: `entry_of_row` is what
    /// `PrintenvText::row` calls, and the row is what `run()` emits.
    fn text_of(argv: &[&str], name: &str, value: &str) -> Vec<u8> {
        let a = crate::args::parse_of(argv);
        let mut out = Vec::new();
        entry_of_row(&row_of(name, value), a.named(), a.separator(), &mut out);
        out
    }

    /// A row of `coreutils.printenv@1` — the shape `run()` builds.
    fn row_of(name: &str, value: &str) -> Vec<Value> {
        let mut v = vec![Value::Absent; 2];
        v[PRINTENV::NAME as usize] = value_of(OsStr::new(name));
        v[PRINTENV::VALUE as usize] = value_of(OsStr::new(value));
        v
    }

    /// §1: with no operand, each row is `NAME=value` + LF.
    #[test]
    fn with_no_names_a_row_is_name_value_and_a_lf() {
        assert_eq!(text_of(&[], "KEY", "VALUE"), b"KEY=VALUE\n");
        assert_eq!(text_of(&[], "EMPTY", ""), b"EMPTY=\n");
        assert_eq!(text_of(&[], "MULTI", "a\nb"), b"MULTI=a\nb\n");
    }

    /// §1: with names, each row is the value + LF: the name is in the row for the query, but
    /// GNU never prints it here.
    #[test]
    fn with_names_a_row_is_the_value_and_a_lf() {
        assert_eq!(text_of(&["KEY"], "KEY", "VALUE"), b"VALUE\n");
        assert_eq!(text_of(&["EMPTY"], "EMPTY", ""), b"\n");
        assert_eq!(text_of(&["MULTI"], "MULTI", "a\nb"), b"a\nb\n");
    }

    /// §2, §8 `printenv-zero`: `-0` changes the ending and nothing else, in either mode.
    #[test]
    fn the_zero_flag_ends_each_row_with_a_nul() {
        for f in ["-0", "--null"] {
            assert_eq!(text_of(&[f, "KEY"], "KEY", "VALUE"), b"VALUE\0");
            assert_eq!(text_of(&[f], "KEY", "VALUE"), b"KEY=VALUE\0");
            assert_eq!(
                text_of(&[f, "MULTI"], "MULTI", "a\nb"),
                b"a\nb\0",
                "a value with an LF inside"
            );
        }
    }

    /// The `=` of the unnamed mode is the only separator: a value is never quoted, escaped or
    /// wrapped, whatever it holds (measured: a value with a newline in it prints raw).
    #[test]
    fn a_value_is_written_as_it_is() {
        for value in ["", " ", "\n", "=", "a\n\nb"] {
            assert_eq!(
                text_of(&["X"], "X", value),
                format!("{value}\n").into_bytes(),
                "{value:?}"
            );
        }
    }

    /// A non-UTF-8 value is a `Bytes` value, and its bytes go out unchanged (04 §7).
    #[test]
    fn bytes_in_the_row_are_bytes_out() {
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStringExt;
            let a = crate::args::parse_of(&["RAW"]);
            let mut v = vec![Value::Absent; 2];
            v[PRINTENV::NAME as usize] = value_of(OsStr::new("RAW"));
            v[PRINTENV::VALUE as usize] = value_of(&OsString::from_vec(b"hello\x80world".to_vec()));
            let mut out = Vec::new();
            entry_of_row(&v, a.named(), a.separator(), &mut out);
            assert_eq!(out, b"hello\x80world\n");
        }
    }

    /// A row with a field it does not carry prints as the empty string: the formatter is
    /// total, so a route or a mask can never make it panic.
    #[test]
    fn a_row_missing_a_field_prints_as_empty() {
        for (vals, want) in [
            (vec![Value::Absent, Value::Null], b"=\n".to_vec()),
            (Vec::new(), b"=\n".to_vec()),
        ] {
            let mut out = Vec::new();
            entry_of_row(&vals, false, b'\n', &mut out);
            assert_eq!(out, want);
        }
        let mut out = Vec::new();
        entry_of_row(&[Value::Absent, Value::Null], true, b'\0', &mut out);
        assert_eq!(out, b"\0");
    }

    /// The formatter's two settings come from the arguments alone (never from a query).
    #[test]
    fn the_formatter_is_the_arguments_shaped() {
        for (argv, named, sep) in [
            (&[][..], false, b'\n'),
            (&["-0"][..], false, b'\0'),
            (&["KEY"][..], true, b'\n'),
            (&["--null", "KEY"][..], true, b'\0'),
            (&["--help"][..], false, b'\n'),
        ] {
            let a = crate::args::parse_of(argv);
            let f = PrintenvText::new(&a);
            assert_eq!(f.named, named, "{argv:?}");
            assert_eq!(f.sep, sep, "{argv:?}");
        }
    }
}
