//! `--emit 'fmt:…'` (02 §13.1, M4): one line per row from an inline template.
//!
//! ```text
//! fmt:{ts|iso} {level:5} {service}: {msg}
//! fmt:{name:<30} {size|human:>6}
//! ```
//!
//! - `{field}` is the field's value; `{{` and `}}` are literal braces.
//! - Filters after `|`, applied left to right: `human` / `si` (sizes as `ls -lh` / `ls --si`
//!   print them), `iso` (a time as RFC 3339 UTC), `json` (the value as JSON), `quote` (the
//!   text as a JSON string, so control characters are escaped), and every one-argument SQL
//!   scalar function (`upper`, `lower`, `basename`, `dirname`, `ext`, `trim`, `length`,
//!   `abs`, `round`, … — see `gvnix help functions`).
//! - A spec after `:` sets the width: `{level:5}` pads to 5 characters, `<` / `>` / `^`
//!   align left, right or centre (numbers default to the right, everything else to the
//!   left), a leading `0` pads a number with zeros (`{n:05}`), `.N` gives N decimals to a
//!   number or cuts a text to N characters. A width never cuts.
//! - Unknown fields, unknown filters and bad specs are errors when the command is planned.
//! - NULL and absent values print as nothing; a time prints as `YYYY-MM-DD HH:MM:SS[.f]`
//!   unless `iso` is asked for.

use crate::{Encoder, json, scalar_text};
use gvnix_core::{Schema, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Align {
    Left,
    Right,
    Centre,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Spec {
    align: Option<Align>,
    /// `:05`: pad a number with zeros (after its sign).
    zero: bool,
    width: usize,
    precision: Option<usize>,
}

enum Filter {
    Human(bool),
    Iso,
    Json,
    Quote,
    Sql(std::sync::Arc<dyn gvnix_sql::ScalarFn>),
}

enum Seg {
    Lit(String),
    Field {
        id: usize,
        filters: Vec<Filter>,
        spec: Spec,
    },
}

/// The parts of a template: literal text, and `(field name, filters, spec text)`.
type Parts = Vec<Result<String, (String, Vec<String>, String, usize)>>;

fn split(t: &str) -> Result<Parts, String> {
    let cs: Vec<char> = t.chars().collect();
    let mut out: Parts = Vec::new();
    let mut lit = String::new();
    let mut i = 0;
    while i < cs.len() {
        match cs[i] {
            '{' if cs.get(i + 1) == Some(&'{') => {
                lit.push('{');
                i += 2;
            }
            '}' if cs.get(i + 1) == Some(&'}') => {
                lit.push('}');
                i += 2;
            }
            '}' => return Err(format!("column {}: a lone '}}' (write '}}}}')", i + 1)),
            '{' => {
                let col = i + 1;
                let Some(end) = cs[i + 1..].iter().position(|&c| c == '}') else {
                    return Err(format!("column {col}: '{{' without a closing '}}'"));
                };
                let inner: String = cs[i + 1..i + 1 + end].iter().collect();
                if inner.contains('{') {
                    return Err(format!("column {col}: '{{' inside a placeholder"));
                }
                let (head, spec) = match inner.rsplit_once(':') {
                    // a ':' inside a filter name cannot happen; the last ':' starts the spec
                    Some((h, s)) => (h.to_string(), s.to_string()),
                    None => (inner.clone(), String::new()),
                };
                let mut it = head.split('|');
                let field = it.next().unwrap_or("").trim().to_string();
                if field.is_empty() {
                    return Err(format!("column {col}: an empty placeholder '{{{inner}}}'"));
                }
                let filters = it.map(|f| f.trim().to_ascii_lowercase()).collect();
                if !lit.is_empty() {
                    out.push(Ok(std::mem::take(&mut lit)));
                }
                out.push(Err((field, filters, spec, col)));
                i += end + 2;
            }
            c => {
                lit.push(c);
                i += 1;
            }
        }
    }
    if !lit.is_empty() {
        out.push(Ok(lit));
    }
    Ok(out)
}

/// The field names a template reads (for pushdown); empty if it does not parse.
pub fn template_fields(t: &str) -> Vec<String> {
    split(t)
        .map(|p| {
            p.into_iter()
                .filter_map(|x| x.err().map(|(f, ..)| f))
                .collect()
        })
        .unwrap_or_default()
}

fn parse_spec(s: &str, col: usize) -> Result<Spec, String> {
    let bad = || format!("column {col}: bad width ':{s}' (e.g. :5, :<30, :>8, :.2)");
    let mut spec = Spec::default();
    let mut rest = s.trim();
    if let Some(c) = rest.chars().next() {
        spec.align = match c {
            '<' => Some(Align::Left),
            '>' => Some(Align::Right),
            '^' => Some(Align::Centre),
            _ => None,
        };
        if spec.align.is_some() {
            rest = &rest[1..];
        }
    }
    if rest.len() > 1 && rest.starts_with('0') && !rest.starts_with("0.") {
        spec.zero = true;
        rest = &rest[1..];
    }
    let (w, p) = match rest.split_once('.') {
        Some((w, p)) => (w, Some(p)),
        None => (rest, None),
    };
    if !w.is_empty() {
        spec.width = w.parse().map_err(|_| bad())?;
        if spec.width > 4096 {
            return Err(format!(
                "column {col}: width {} is larger than 4096",
                spec.width
            ));
        }
    }
    if let Some(p) = p {
        spec.precision = Some(p.parse().map_err(|_| bad())?);
    }
    Ok(spec)
}

pub struct TemplateEncoder {
    id: gvnix_core::SchemaId,
    segs: Vec<Seg>,
}

impl TemplateEncoder {
    /// `t` is the text after `fmt:`.
    pub fn new(t: &str, schema: &Schema) -> Result<TemplateEncoder, String> {
        let reg = gvnix_sql::FunctionRegistry::builtin();
        let mut segs = Vec::new();
        for p in split(t)? {
            match p {
                Ok(l) => segs.push(Seg::Lit(l)),
                Err((field, filters, spec, col)) => {
                    let Some(id) = schema.field_id(&field) else {
                        let names: Vec<&str> =
                            schema.fields.iter().map(|f| f.path.as_ref()).collect();
                        return Err(format!(
                            "column {col}: unknown field '{field}' (fields: {})",
                            names.join(", ")
                        ));
                    };
                    if !schema.is_present(id) {
                        // after pushdown: the command cannot compute it with these arguments
                        return Err(format!(
                            "column {col}: field '{field}' is not computed with these arguments"
                        ));
                    }
                    let mut fs = Vec::new();
                    for f in filters {
                        fs.push(match f.as_str() {
                            "human" => Filter::Human(false),
                            "si" => Filter::Human(true),
                            "iso" => Filter::Iso,
                            "json" => Filter::Json,
                            "quote" => Filter::Quote,
                            name => match reg.scalar(name) {
                                Some(s)
                                    if !s.volatile()
                                        && s.check(&[gvnix_sql::Ty::Any]).is_ok() =>
                                {
                                    Filter::Sql(s.clone())
                                }
                                _ => {
                                    return Err(format!(
                                        "column {col}: unknown filter '{name}' (human, si, iso, json, quote, or a one-argument SQL function)"
                                    ));
                                }
                            },
                        });
                    }
                    segs.push(Seg::Field {
                        id: id as usize,
                        filters: fs,
                        spec: parse_spec(&spec, col)?,
                    });
                }
            }
        }
        Ok(TemplateEncoder {
            id: schema.id.clone(),
            segs,
        })
    }
}

fn apply(f: &Filter, v: Value) -> Value {
    match f {
        Filter::Human(si) => match v {
            Value::U64(n) => Value::Str(gvnix_core::human_size(n, *si).into()),
            Value::I64(n) if n >= 0 => Value::Str(gvnix_core::human_size(n as u64, *si).into()),
            Value::F64(x) if x >= 0.0 && x.is_finite() => {
                Value::Str(gvnix_core::human_size(x.round() as u64, *si).into())
            }
            other => other,
        },
        Filter::Iso => match v {
            Value::Time(ns) => {
                let t = gvnix_sql::timetext::format(ns);
                Value::Str(format!("{}Z", t.replacen(' ', "T", 1)).into())
            }
            other => other,
        },
        Filter::Json => {
            let mut b = Vec::new();
            json::write_value(&v, &mut b);
            Value::Str(String::from_utf8(b).unwrap_or_default().into())
        }
        Filter::Quote => {
            let mut t = Vec::new();
            plain(&v, &mut t);
            let s = String::from_utf8_lossy(&t).into_owned(); // lint: allow(lossy) display text
            let mut b = Vec::new();
            json::write_value(&Value::Str(s.into()), &mut b);
            Value::Str(String::from_utf8(b).unwrap_or_default().into())
        }
        Filter::Sql(f) => f.call(&[v], &gvnix_sql::Env::new(0)),
    }
}

/// A value as text for people.
fn plain(v: &Value, out: &mut Vec<u8>) {
    match v {
        Value::Time(ns) => out.extend_from_slice(gvnix_sql::timetext::format(*ns).as_bytes()),
        other => scalar_text(other, out),
    }
}

fn is_number(v: &Value) -> bool {
    matches!(
        v,
        Value::I64(_) | Value::U64(_) | Value::F64(_) | Value::Dur(_)
    )
}

impl Encoder for TemplateEncoder {
    fn row(&mut self, schema: &Schema, row: &[Value], out: &mut Vec<u8>) {
        if schema.id != self.id {
            return;
        }
        for s in &self.segs {
            match s {
                Seg::Lit(l) => out.extend_from_slice(l.as_bytes()),
                Seg::Field { id, filters, spec } => {
                    let mut v = row.get(*id).cloned().unwrap_or(Value::Absent);
                    for f in filters {
                        v = apply(f, v);
                    }
                    let number = is_number(&v);
                    let mut text = Vec::new();
                    match (spec.precision, &v) {
                        (Some(p), Value::F64(x)) => {
                            text.extend_from_slice(format!("{x:.p$}").as_bytes())
                        }
                        (Some(p), Value::I64(_) | Value::U64(_)) => {
                            plain(&v, &mut text);
                            if p > 0 {
                                text.push(b'.');
                                text.extend(std::iter::repeat_n(b'0', p));
                            }
                        }
                        (Some(p), _) => {
                            plain(&v, &mut text);
                            if let Ok(s) = std::str::from_utf8(&text)
                                && s.chars().count() > p
                            {
                                let cut: String = s.chars().take(p).collect();
                                text = cut.into_bytes();
                            }
                        }
                        (None, _) => plain(&v, &mut text),
                    }
                    let len = std::str::from_utf8(&text).map_or(text.len(), |s| s.chars().count());
                    let pad = spec.width.saturating_sub(len);
                    if spec.zero && number && pad > 0 && spec.align.is_none() {
                        let sign = usize::from(text.first() == Some(&b'-'));
                        out.extend_from_slice(&text[..sign]);
                        out.extend(std::iter::repeat_n(b'0', pad));
                        out.extend_from_slice(&text[sign..]);
                        continue;
                    }
                    let align =
                        spec.align
                            .unwrap_or(if number { Align::Right } else { Align::Left });
                    let (l, r) = match align {
                        Align::Left => (0, pad),
                        Align::Right => (pad, 0),
                        Align::Centre => (pad / 2, pad - pad / 2),
                    };
                    out.extend(std::iter::repeat_n(b' ', l));
                    out.extend_from_slice(&text);
                    out.extend(std::iter::repeat_n(b' ', r));
                }
            }
        }
        out.push(b'\n');
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gvnix_core::{FieldCost, FieldDef, LogicalType, SchemaId};

    fn schema() -> Schema {
        let f = |n: &str, t| FieldDef::new(n, t, FieldCost::Free, "test");
        Schema::new(
            SchemaId::new("test.fmt", "1"),
            vec![
                f("name", LogicalType::Path),
                f("size", LogicalType::U64),
                f("ts", LogicalType::Time),
                f("level", LogicalType::Str),
                f("x", LogicalType::F64),
                f("gone", LogicalType::Str),
            ],
        )
    }

    fn row() -> Vec<Value> {
        vec![
            Value::from("dir/report.log"),
            Value::U64(1_536_000),
            Value::Time(1_767_225_600_500_000_000),
            Value::from("WARN"),
            Value::F64(2.0 / 3.0),
            Value::Null,
        ]
    }

    fn render(t: &str) -> String {
        let s = schema();
        let mut e = TemplateEncoder::new(t, &s).unwrap();
        let mut out = Vec::new();
        e.row(&s, &row(), &mut out);
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn placeholders_filters_and_widths() {
        assert_eq!(
            render("{ts|iso} {level:5} {name}: x"),
            "2026-01-01T00:00:00.500000000Z WARN  dir/report.log: x\n"
        );
        assert_eq!(
            render("{size|human:>6}|{size|si}|{size}"),
            "  1.5M|1.6M|1536000\n"
        );
        assert_eq!(
            render("[{level:^8}][{size:10}][{x:.2}][{level:.2}]"),
            "[  WARN  ][   1536000][0.67][WA]\n"
        );
        assert_eq!(
            render("{name|basename|upper} {name|dirname} {name|ext}"),
            "REPORT.LOG dir log\n"
        );
        assert_eq!(render("{ts}"), "2026-01-01 00:00:00.500000000\n");
        assert_eq!(render("[{gone}] {{literal}}"), "[] {literal}\n");
        assert_eq!(
            render("{level|json} {name|quote}"),
            "\"WARN\" \"dir/report.log\"\n"
        );
        assert_eq!(render("{level|lower|length}"), "4\n");
        assert_eq!(
            render("{size:010}|{x:07.3}|{level:05}"),
            "0001536000|000.667|WARN \n"
        );
    }

    #[test]
    fn mistakes_are_errors_with_a_column() {
        let s = schema();
        for (t, want) in [
            (
                "{nope}",
                "column 1: unknown field 'nope' (fields: name, size",
            ),
            ("a {size|bogus}", "column 3: unknown filter 'bogus'"),
            ("{size|random}", "unknown filter 'random'"),
            ("{size:x}", "bad width ':x'"),
            ("{size:99999}", "larger than 4096"),
            ("{size", "'{' without a closing '}'"),
            ("a } b", "a lone '}'"),
            ("{}", "an empty placeholder"),
        ] {
            let e = TemplateEncoder::new(t, &s).err().unwrap_or_default();
            assert!(e.contains(want), "{t}: {e}");
        }
        assert_eq!(template_fields("{a} {b|upper:5} {{c}}"), vec!["a", "b"]);
    }
}
