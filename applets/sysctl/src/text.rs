use crate::schema::SYSCTL;
use gvnix_applet_api::prelude::*;
use std::io;

/// The bytes of one variable, as procps writes them (04 §9): `key = value` per line of the
/// value (pitfall 6 — a multi-line value repeats the key on every line), the bare value
/// bytes with `-n`, the bare key with `-N`.
///
/// The value bytes are the file's bytes with ONE trailing `\n` removed (G12 round 3 —
/// the row carries them that way, `run.rs::strip_final_newline`), which is exactly the
/// bytes the split below works on: a file holding only `\n` carries `""` and prints
/// `key = ` with its trailing space (`kernel.hotplug`), the trailing blank lines of
/// `dev.cdrom.info` are their own `key = ` lines (its value ends `\n\n`), and a 0-byte
/// file has no line at all, so `run.rs` emits no row for it (procps prints nothing;
/// `-N` still lists the key). `-n` puts the final newline back: procps writes each
/// `getline` buffer back verbatim, and every `/proc/sys` file ends with `\n`, so the
/// value plus one is the file's bytes.
///
/// This is the one place a `gvnix.sysctl@1` row becomes text: the text path and the row
/// path come through here, so they cannot disagree.
pub fn variable_of(vals: &[Value], names_only: bool, values_only: bool, out: &mut Vec<u8>) {
    let bytes = |id: FieldId| -> &[u8] {
        match vals.get(id as usize).unwrap_or(&Value::Absent) {
            Value::Str(s) => s.as_ref().as_bytes(),
            Value::Bytes(b) => b,
            _ => &[],
        }
    };
    let key = bytes(SYSCTL::KEY);
    if names_only {
        out.extend_from_slice(key);
        out.push(b'\n');
        return;
    }
    // A row a query thinned of its value has no line to print (04 §9.1: the formatter
    // is total, so it never panics).
    let value = match vals.get(SYSCTL::VALUE as usize) {
        Some(Value::Str(s)) => s.as_ref().as_bytes(),
        Some(Value::Bytes(b)) => b,
        _ => return,
    };
    if values_only {
        // `-n`: procps writes back each buffer getline returned, `\n` included; the
        // row dropped that final newline, so it goes back here.
        out.extend_from_slice(value);
        out.push(b'\n');
        return;
    }
    // Pitfall 6: every line of a multi-line value carries the key. The value is already
    // the file's bytes with the final separator `\n` off (G12 round 3), so the split is
    // plain: a `\n`-only file's `""` is one empty line, and `dev.cdrom.info`'s trailing
    // blank lines are their own.
    for line in value.split(|b| *b == b'\n') {
        out.extend_from_slice(key);
        out.extend_from_slice(b" = ");
        out.extend_from_slice(line);
        out.push(b'\n');
    }
}

/// `sysctl`'s GNU rendering (04 §9): one variable per row, in the order the rows come, no
/// header and no footer. What a row contributes depends on the *arguments* (`-n`, `-N`)
/// and not on the query, which is why this is built from the arguments (as `printenv`'s is).
pub struct SysctlText {
    names_only: bool,
    values_only: bool,
}

impl SysctlText {
    pub fn new(names_only: bool, values_only: bool) -> Self {
        SysctlText {
            names_only,
            values_only,
        }
    }
}

impl TextFormatter for SysctlText {
    fn row(&mut self, r: &RowRef<'_>, w: &mut TextWriter<'_>) -> io::Result<()> {
        let mut buf = Vec::new();
        variable_of(r.values(), self.names_only, self.values_only, &mut buf);
        w.write_all(&buf)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A row of `gvnix.sysctl@1` — the shape `run()` builds: the value is the file's
    /// bytes with the final newline removed (G12 round 3).
    fn row_of(key: &str, value: &str) -> Vec<Value> {
        let mut v = vec![Value::Absent; 2];
        v[SYSCTL::KEY as usize] = Value::Str(key.into());
        v[SYSCTL::VALUE as usize] = Value::from_bytes(value.as_bytes());
        v
    }

    /// The default form: `key = value`, one line.
    #[test]
    fn a_row_is_key_equals_value_and_an_lf() {
        let mut out = Vec::new();
        variable_of(&row_of("kernel.ostype", "Linux"), false, false, &mut out);
        assert_eq!(out, b"kernel.ostype = Linux\n");
    }

    /// Pitfall 6: a multi-line value repeats the key on every line.
    #[test]
    fn a_multiline_value_repeats_the_key() {
        let mut out = Vec::new();
        variable_of(&row_of("a.b", "line1\nline2"), false, false, &mut out);
        assert_eq!(out, b"a.b = line1\na.b = line2\n");
    }

    /// `-n`: the file's bytes back — the value with the final newline `run()` dropped,
    /// put on again (procps writes each getline buffer back verbatim).
    #[test]
    fn values_only_puts_the_final_newline_back() {
        // the file held `line1\nline2\n`: the row carries it without the last `\n`
        let mut out = Vec::new();
        variable_of(&row_of("a.b", "line1\nline2"), false, true, &mut out);
        assert_eq!(out, b"line1\nline2\n");
        let mut out = Vec::new();
        variable_of(&row_of("kernel.ostype", "Linux"), false, true, &mut out);
        assert_eq!(out, b"Linux\n");
        // a file that ended without one is indistinguishable in the row, and gains the
        // newline here (every /proc/sys file ends with one — NOTES.md)
    }

    /// A file holding only `\n` carries the row value `""` (G12 round 3) and prints one
    /// `key = ` line (`kernel.hotplug`), and `-n` prints its one empty line.
    #[test]
    fn a_newline_only_file_prints_one_empty_line() {
        let mut out = Vec::new();
        variable_of(&row_of("kernel.hotplug", ""), false, false, &mut out);
        assert_eq!(out, b"kernel.hotplug = \n");
        let mut out = Vec::new();
        variable_of(&row_of("kernel.hotplug", ""), false, true, &mut out);
        assert_eq!(out, b"\n");
    }

    /// Trailing blank lines are content and stay: `dev.cdrom.info`'s file ends
    /// `disk:\n\n\n`, its row value ends `disk:\n\n`, and the text is three lines (the
    /// last two empty).
    #[test]
    fn trailing_blank_lines_are_their_own_lines() {
        let mut out = Vec::new();
        variable_of(&row_of("a.b", "text\n\n"), false, false, &mut out);
        assert_eq!(out, b"a.b = text\na.b = \na.b = \n");
    }

    /// `-N`: the bare key.
    #[test]
    fn names_only_is_the_bare_key() {
        let mut out = Vec::new();
        variable_of(&row_of("kernel.ostype", "Linux"), true, false, &mut out);
        assert_eq!(out, b"kernel.ostype\n");
    }

    /// A row a query thinned or a route that lost a field renders as the empty string:
    /// the formatter is total, so it can never panic (04 §9.1).
    #[test]
    fn a_row_missing_a_field_renders_as_empty() {
        let mut out = Vec::new();
        let v = vec![Value::Absent; 2];
        variable_of(&v, false, false, &mut out);
        assert_eq!(out, b"");
        let mut out = Vec::new();
        variable_of(&Vec::new(), true, false, &mut out);
        assert_eq!(out, b"\n");
    }

    /// A 0-byte file never reaches the formatter: `run.rs` emits no row for it (procps
    /// prints nothing; G12 round 3). What the formatter does with an empty value it is
    /// handed is the `\n`-only file's line — one `key = ` line — which is the rule above;
    /// here the thinned-row totality is pinned: a row whose value a query removed prints
    /// nothing at all.
    #[test]
    fn a_thinned_value_prints_nothing() {
        let mut out = Vec::new();
        let mut v = row_of("kernel.sched_energy_aware", "");
        v[SYSCTL::VALUE as usize] = Value::Absent;
        variable_of(&v, false, false, &mut out);
        assert_eq!(out, b"");
        let mut out = Vec::new();
        variable_of(&v, false, true, &mut out);
        assert_eq!(out, b"");
    }
}
