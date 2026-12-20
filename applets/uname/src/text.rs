use crate::args::UnameOptions;
use crate::upstream::uname::{FIELD_COUNT, Output};
use gvnix_applet_api::prelude::*;
use std::io;

/// Which fields the flags select, by field id (spec card §4.1 without pushdown). The text
/// of a `uname` run is exactly those, never more (spec card §4.3).
pub fn print_mask(o: &UnameOptions) -> [bool; FIELD_COUNT] {
    let mut m = [false; FIELD_COUNT];
    for f in crate::schema::selected(o) {
        m[f.id as usize] = true;
    }
    m
}

/// The bytes of one row: the fields GNU prints, in its fixed order, separated by one blank
/// each, then the newline GNU adds after the line (spec card §7 pitfall 1). It goes through
/// `Output::display()`, the same function the values are joined by, so the row path and the
/// text path cannot disagree (04 §9.1).
pub fn render(o: &Output, out: &mut Vec<u8>) {
    out.extend_from_slice(&o.display());
    out.push(b'\n');
}

/// `uname`'s GNU rendering (04 §9): one line, no header, no footer.
///
/// It prints the fields the **flags** select, in GNU's order — never a field that is
/// present only because `--sql`, `--select`, a route or an `--emit 'fmt:…'` template named
/// it (projection pushdown, spec card §4.3). `uname --sql "WHERE machine = 'x86_64'"`
/// therefore prints exactly what plain `uname` prints.
pub struct UnameText {
    print: [bool; FIELD_COUNT],
}

impl UnameText {
    pub fn new(a: &crate::args::UnameArgs) -> Self {
        UnameText {
            print: print_mask(&a.opts),
        }
    }
}

impl TextFormatter for UnameText {
    fn row(&mut self, r: &RowRef<'_>, w: &mut TextWriter) -> io::Result<()> {
        let mut buf = Vec::new();
        render(&Output::from_row_with(r, &self.print), &mut buf);
        w.write_all(&buf)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::run::row_values;
    use crate::schema::ORDER;
    use crate::upstream::uname::Values;

    /// The formatter's bytes for these flags, built from the row `run()` really emits:
    /// `row_values` → the row → `Output::from_values_with` → `render`, which is the body of
    /// `UnameText::row`.
    fn text_of(flags: &[&str]) -> Vec<u8> {
        text_of_requested(flags, &[])
    }

    /// The same, with a query asking for `asked` — the row then carries more fields than
    /// the text may show (`UnameText`'s mask comes from the flags alone).
    fn text_of_requested(flags: &[&str], asked: &[&str]) -> Vec<u8> {
        let v = Values {
            kernel_name: b"Linux".to_vec(),
            nodename: b"host.example".to_vec(),
            kernel_release: b"6.8.0-1-generic".to_vec(),
            kernel_version: b"#1-SMP".to_vec(),
            machine: b"x86_64".to_vec(),
            processor: b"x86_64".to_vec(),
            hardware_platform: b"x86_64".to_vec(),
            operating_system: b"GNU/Linux".to_vec(),
        };
        let a = crate::args::parse(
            &crate::args::matches_for(flags),
            &crate::args::ctx_for(flags),
        )
        .expect("parse");
        let req = Requirements {
            fields: Some(asked.iter().map(|f| f.to_string()).collect()),
            ..Default::default()
        };
        let mut vals: Vec<Value> = vec![Value::Absent; ORDER.len()];
        for (id, value) in row_values(&a.opts, &crate::plan::present_fields(&a, &req), &v) {
            vals[id as usize] = value;
        }
        let mut text = Vec::new();
        render(
            &Output::from_values_with(&vals, &print_mask(&a.opts)),
            &mut text,
        );
        text
    }

    /// GNU's line: one blank between fields, a newline at the end, nothing else.
    #[test]
    fn one_line_blank_separated() {
        assert_eq!(text_of(&[]), b"Linux\n");
        assert_eq!(text_of(&["-s", "-n"]), b"Linux host.example\n");
        assert_eq!(
            text_of(&["-a"]),
            b"Linux host.example 6.8.0-1-generic #1-SMP x86_64 x86_64 x86_64 GNU/Linux\n"
        );
    }

    /// Spec card §4.3: a field that is present only because a query named it never reaches
    /// the text; the text of a row with extra present fields is the text without them.
    #[test]
    fn the_text_never_prints_a_field_only_a_query_asked_for() {
        for flags in [
            &[][..],
            &["-s"][..],
            &["-mrs"][..],
            &["-o", "-n"][..],
            &["-a"][..],
        ] {
            let plain = text_of(flags);
            for asked in [
                vec!["nodename", "machine"],
                vec!["operating_system"],
                vec!["processor", "hardware_platform"],
                vec!["kernel_name"],
                vec!["nope"],
            ] {
                assert_eq!(
                    text_of_requested(flags, &asked),
                    plain,
                    "{flags:?} with {asked:?}"
                );
            }
        }
        // the two cases the spec card names: `--select` prints the node name only because
        // the projection does; a `WHERE` on another field leaves plain `uname`'s text
        assert_eq!(text_of(&[]), b"Linux\n");
        assert_eq!(text_of_requested(&[], &["machine"]), b"Linux\n");
        assert_eq!(text_of_requested(&[], &["nodename"]), b"Linux\n");
    }

    /// A field the mask leaves out is `Absent`, and a field GNU omits is `Null`: neither
    /// prints, and neither leaves a blank behind.
    #[test]
    fn absent_and_null_fields_leave_nothing() {
        let mut vals: Vec<Value> = vec![Value::Absent; ORDER.len()];
        vals[0] = Value::from_bytes(b"Linux");
        vals[5] = Value::Null;
        vals[6] = Value::Null;
        vals[7] = Value::from_bytes(b"GNU/Linux");
        let mut text = Vec::new();
        render(
            &Output::from_values_with(&vals, &[true; FIELD_COUNT]),
            &mut text,
        );
        assert_eq!(text, b"Linux GNU/Linux\n");
    }

    #[test]
    fn an_empty_row_is_just_a_newline() {
        let vals = vec![Value::Absent; ORDER.len()];
        let mut text = Vec::new();
        render(
            &Output::from_values_with(&vals, &[true; FIELD_COUNT]),
            &mut text,
        );
        assert_eq!(text, b"\n");
    }

    /// The formatter's mask is the flags' fields, whatever a query asked for: this is what
    /// `UnameText::new` builds.
    #[test]
    fn the_print_mask_is_the_flags_fields_only() {
        assert_eq!(
            print_mask(&UnameOptions::default()),
            [true, false, false, false, false, false, false, false]
        );
        let o = UnameOptions {
            machine: true,
            nodename: true,
            ..Default::default()
        };
        assert_eq!(
            print_mask(&o),
            [false, true, false, false, true, false, false, false]
        );
        let o = UnameOptions {
            all: true,
            ..Default::default()
        };
        assert_eq!(print_mask(&o), [true; FIELD_COUNT]);
    }
}
