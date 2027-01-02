//! `--schema @NAME` / `--schema FILE` (02 §13.2, M4): the fields of decoded records,
//! declared instead of inferred.
//!
//! ```yaml
//! version: 1            # optional; 1 is the only version
//! fields:               # in this order
//!   - name: ts
//!     type: time
//!     unit: s           # numbers are epoch seconds (default ns); text is read as RFC 3339
//!   - name: level
//!     type: str
//!   - {name: ms, type: i64}
//! ```
//!
//! Types: `bool`, `i64` (`int`), `u64` (`uint`), `f64` (`float`), `str` (`string`, `text`),
//! `bytes`, `time`, `dur` (`duration`), `list`. `unit` (`s`, `ms`, `us`, `ns`) is for `time`
//! and `dur`. `@NAME` (no `/`, no `.yml`/`.yaml`) is `schemas/NAME.yml` (or `.yaml`) on the
//! search path (`./.gvnix`, `$GVNIX_HOME`, `/etc/gvnix`); anything else is a path.
//!
//! With a schema the field list is fixed before the command runs, so `--sql`, `--select` and
//! `--out_*` conditions are checked against it then; a record key the schema lacks, or a
//! value that does not fit its field, stops the stage with the record's number.

use gvnix_core::{FieldCost, FieldDef, LogicalType, Schema, SchemaId, Value};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    version: Option<u32>,
    fields: Vec<Field>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Field {
    name: String,
    #[serde(rename = "type")]
    ty: String,
    unit: Option<String>,
}

/// A schema file, ready for the decode stage.
#[derive(Debug)]
pub struct Declared {
    pub schema: Arc<Schema>,
    /// Nanoseconds per unit, for each `time`/`dur` field read from numbers.
    scale: Vec<i64>,
    pub path: PathBuf,
}

fn ty(name: &str) -> Option<LogicalType> {
    Some(match name {
        "bool" | "boolean" => LogicalType::Bool,
        "i64" | "int" | "integer" => LogicalType::I64,
        "u64" | "uint" => LogicalType::U64,
        "f64" | "float" | "number" => LogicalType::F64,
        "str" | "string" | "text" => LogicalType::Str,
        "bytes" => LogicalType::Bytes,
        "time" | "timestamp" => LogicalType::Time,
        "dur" | "duration" => LogicalType::Dur,
        "list" => LogicalType::List,
        _ => return None,
    })
}

/// Parses a schema file's text.
pub fn parse(text: &str, path: PathBuf) -> Result<Declared, String> {
    check(
        serde_norway::from_str(text).map_err(|e| e.to_string())?,
        path,
    )
}

/// The most fields that an input may declare.
const MOST_ON_TOP: usize = 1000;

/// The schema on top of an input (`$gvnix_schema`), JSON of the same form as a schema file.
pub fn on_top(text: &str) -> Result<Declared, String> {
    let bad = |m: String| format!("the schema on its first line: {m}");
    let f: File = serde_json::from_str(text).map_err(|e| bad(e.to_string()))?;
    if f.fields.len() > MOST_ON_TOP {
        return Err(bad(format!("more than {MOST_ON_TOP} fields")));
    }
    check(f, PathBuf::from("on its first line")).map_err(bad)
}

fn check(f: File, path: PathBuf) -> Result<Declared, String> {
    if let Some(v) = f.version
        && v != 1
    {
        return Err(format!("version {v} is not supported (only 1)"));
    }
    if f.fields.is_empty() {
        return Err("no fields".into());
    }
    let mut defs = Vec::new();
    let mut scale = Vec::new();
    for (i, x) in f.fields.iter().enumerate() {
        let n = i + 1;
        if x.name.is_empty() || x.name.chars().any(char::is_control) {
            return Err(format!(
                "field {n}: a name must be non-empty text without control characters"
            ));
        }
        if defs.iter().any(|d: &FieldDef| d.path.as_ref() == x.name) {
            return Err(format!("field {n}: '{}' is declared twice", x.name));
        }
        let t = ty(&x.ty.to_ascii_lowercase()).ok_or_else(|| {
            format!(
                "field {n} ('{}'): unknown type '{}' (bool, i64, u64, f64, str, bytes, time, dur, list)",
                x.name, x.ty
            )
        })?;
        let s = match (&x.unit, t) {
            (None, _) => 1,
            (Some(u), LogicalType::Time | LogicalType::Dur) => match u.as_str() {
                "s" => 1_000_000_000,
                "ms" => 1_000_000,
                "us" => 1_000,
                "ns" => 1,
                other => {
                    return Err(format!(
                        "field {n} ('{}'): unknown unit '{other}' (s, ms, us, ns)",
                        x.name
                    ));
                }
            },
            (Some(_), _) => {
                return Err(format!(
                    "field {n} ('{}'): 'unit' is only for time and dur fields",
                    x.name
                ));
            }
        };
        defs.push(FieldDef::new(
            &x.name,
            t,
            FieldCost::Free,
            "declared in a schema file",
        ));
        scale.push(s);
    }
    Ok(Declared {
        schema: Arc::new(Schema::new(SchemaId::new("gvnix.schema", "1"), defs)),
        scale,
        path,
    })
}

/// Finds and reads the file `--schema` names.
pub fn load(
    arg: &str,
    cwd: &Path,
    env: &dyn Fn(&str) -> Option<OsString>,
) -> Result<Declared, String> {
    let name = arg.strip_prefix('@').unwrap_or(arg);
    if name.is_empty() {
        return Err("--schema: missing a file or name".into());
    }
    let path = if name.contains('/')
        || name.ends_with(".yml")
        || name.ends_with(".yaml")
        || !arg.starts_with('@')
    {
        gvnix_sys::absolutize(cwd, Path::new(name))
    } else {
        let dirs = crate::config::search_path(cwd, env);
        let found = dirs.iter().find_map(|d| {
            ["yml", "yaml"]
                .iter()
                .map(|e| d.join("schemas").join(format!("{name}.{e}")))
                .find(|p| p.is_file())
        });
        match found {
            Some(p) => p,
            None => {
                let searched: Vec<String> = dirs
                    .iter()
                    .map(|d| d.join("schemas").display().to_string())
                    .collect();
                return Err(format!(
                    "--schema '@{name}': no {name}.yml in {}",
                    searched.join(", ")
                ));
            }
        }
    };
    let text = std::fs::read_to_string(&path).map_err(|e| {
        format!(
            "--schema: {}: {}",
            path.display(),
            gvnix_sys::error_text(&e)
        )
    })?;
    parse(&text, path.clone()).map_err(|m| format!("--schema: {}: {m}", path.display()))
}

/// The first whole date in a name, as `YYYY-MM-DD`: `2027-01-03`, `2027/01/03`, `20270103`,
/// `2027_01_03`, `2027.01.03` and `year=2027/month=01/day=03`.
pub fn date_in(name: &str) -> Option<String> {
    let b = name.as_bytes();
    let digits = |i: usize, n: usize| -> Option<u32> {
        let d = b.get(i..i + n)?;
        d.iter().all(u8::is_ascii_digit).then_some(())?;
        std::str::from_utf8(d).ok()?.parse().ok()
    };
    let after = |i: usize, seps: &[&'static str]| {
        let rest = b.get(i..)?;
        let s = seps.iter().find(|s| rest.starts_with(s.as_bytes()))?;
        Some((i + s.len(), *s))
    };
    let edge = |i: Option<usize>| !i.and_then(|i| b.get(i)).is_some_and(u8::is_ascii_digit);
    (0..b.len()).find_map(|i| {
        if !edge(i.checked_sub(1)) {
            return None;
        }
        let y = digits(i, 4)?;
        let (m_at, sep) = after(i + 4, &["-", "/month=", "/", "_", ".", ""])?;
        let m = digits(m_at, 2)?;
        let second = if sep == "/month=" { "/day=" } else { sep };
        let (d_at, _) = after(m_at + 2, &[second])?;
        let d = digits(d_at, 2)?;
        let ok = (1970..3000).contains(&y) && (1..=12).contains(&m) && (1..=31).contains(&d);
        (ok && edge(Some(d_at + 2))).then(|| format!("{y:04}-{m:02}-{d:02}"))
    })
}

/// An entry of `schemas:`, ready for use.
#[derive(Debug)]
pub struct Choice {
    pub when: gvnix_ports::SchemaFor,
    /// `None`: the first records decide.
    pub declared: Option<Arc<Declared>>,
    pub select: Option<Arc<crate::reshape::Reshape>>,
}

/// The first schema for an input. `key`: its key or path. `fields`: of its first records.
pub fn choose<'a>(
    all: &'a [Choice],
    key: &str,
    fields: &dyn Fn(&str) -> bool,
) -> Option<&'a Choice> {
    let date = date_in(key);
    all.iter().find(|c| {
        let w = &c.when;
        w.from
            .as_ref()
            .is_none_or(|f| date.as_ref().is_some_and(|d| d >= f))
            && w.key
                .as_ref()
                .is_none_or(|p| crate::inputs::fits(p.as_bytes(), key.as_bytes()))
            && w.has.iter().all(|f| fields(f))
    })
}

impl Declared {
    /// The fields and their types.
    pub fn fields(&self) -> Vec<(String, Option<LogicalType>)> {
        let f = self.schema.fields.iter();
        f.map(|f| (f.path.to_string(), Some(f.ty))).collect()
    }

    /// A decoded record as a row of the schema: keys the schema lacks are an error, numbers
    /// for `time`/`dur` fields are scaled by their unit, text times are read as RFC 3339.
    pub fn fit(&self, rec: gvnix_formats::Record) -> Result<Vec<Value>, String> {
        let rec: Result<_, String> = rec
            .into_iter()
            .map(|(k, v)| Ok((self.value(&k, v)?, k)).map(|(v, k)| (k, v)))
            .collect();
        gvnix_formats::fit(&self.schema, rec?).map_err(|e| e.0)
    }

    /// The value of the field `k` in its unit.
    pub fn value(&self, k: &str, v: Value) -> Result<Value, String> {
        {
            let Some(id) = self.schema.field_id(k) else {
                return Err(format!(
                    "field {} is not in the schema ({})",
                    gvnix_applet_api::quote_arg(k),
                    self.path.display()
                ));
            };
            let f = &self.schema.fields[id as usize];
            let s = self.scale[id as usize];
            Ok(match (f.ty, v) {
                (LogicalType::Time, Value::Str(t)) => match gvnix_sql::timetext::parse(&t) {
                    Some(ns) => Value::Time(ns),
                    None => return Err(format!("field '{k}': '{t}' is not a time")),
                },
                (LogicalType::Time | LogicalType::Dur, Value::I64(n)) if s != 1 => Value::I64(
                    n.checked_mul(s)
                        .ok_or_else(|| format!("field '{k}': {n} is out of range"))?,
                ),
                (LogicalType::Time | LogicalType::Dur, Value::F64(x)) if s != 1 => {
                    let ns = (x * s as f64).round();
                    if ns.is_nan() || ns.abs() >= 9.2e18 {
                        return Err(format!("field '{k}': {x} is out of range"));
                    }
                    Value::I64(ns as i64)
                }
                (LogicalType::Time | LogicalType::Dur, Value::F64(x)) if x.fract() != 0.0 => {
                    Value::I64(x.round() as i64)
                }
                (_, v) => v,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(t: &str) -> Result<Declared, String> {
        parse(t, PathBuf::from("/x/app.yml"))
    }

    #[test]
    fn parses_and_fits() {
        let s = d("fields:\n  - {name: ts, type: time, unit: s}\n  - {name: level, type: str}\n  - {name: ms, type: int}\n  - {name: t2, type: timestamp}\n").unwrap();
        assert_eq!(s.schema.present_names(), vec!["ts", "level", "ms", "t2"]);
        let row = s
            .fit(vec![
                ("ts".into(), Value::I64(1_767_225_600)),
                ("level".into(), Value::from("WARN")),
                ("t2".into(), Value::from("2026-01-01T00:00:01Z")),
            ])
            .unwrap();
        assert_eq!(
            row,
            vec![
                Value::Time(1_767_225_600_000_000_000),
                Value::from("WARN"),
                Value::Absent,
                Value::Time(1_767_225_601_000_000_000),
            ]
        );
        let r = s.fit(vec![("ts".into(), Value::F64(1.5))]).unwrap();
        assert_eq!(r[0], Value::Time(1_500_000_000));
        assert!(
            s.fit(vec![("nope".into(), Value::Null)])
                .unwrap_err()
                .contains("nope’ is not in the schema (/x/app.yml)")
        );
        assert!(
            s.fit(vec![("ms".into(), Value::from("x"))])
                .unwrap_err()
                .contains("field 'ms'")
        );
        assert!(
            s.fit(vec![("t2".into(), Value::from("yesterday"))])
                .unwrap_err()
                .contains("is not a time")
        );
    }

    #[test]
    fn dates_in_names() {
        for (n, want) in [
            ("2027/01/03/app.gz", "2027-01-03"),
            ("logs/app-2027-01-03.gz", "2027-01-03"),
            ("app20270103.gz", "2027-01-03"),
            ("l/year=2027/month=01/day=03/x", "2027-01-03"),
            ("v2/1234-99-01/2026_12_31", "2026-12-31"),
        ] {
            assert_eq!(date_in(n).as_deref(), Some(want), "{n}");
        }
        for n in [
            "2027/01/app.gz",
            "120270103",
            "202701031",
            "2027-01/03",
            "2027-13-01",
            "é2027",
        ] {
            assert_eq!(date_in(n), None, "{n}");
        }
    }

    #[test]
    fn rejects_mistakes() {
        for (t, want) in [
            ("fields: []\n", "no fields"),
            (
                "fields:\n  - {name: a, type: blob}\n",
                "unknown type 'blob'",
            ),
            (
                "fields:\n  - {name: a, type: str, unit: s}\n",
                "only for time and dur",
            ),
            (
                "fields:\n  - {name: a, type: time, unit: h}\n",
                "unknown unit 'h'",
            ),
            (
                "fields:\n  - {name: a, type: str}\n  - {name: a, type: str}\n",
                "declared twice",
            ),
            ("fields:\n  - {name: a, typ: str}\n", "unknown field `typ`"),
            (
                "version: 2\nfields:\n  - {name: a, type: str}\n",
                "version 2",
            ),
            (
                "fields:\n  - {name: \"a\\tb\", type: str}\n",
                "control characters",
            ),
        ] {
            let e = d(t).err().unwrap_or_default();
            assert!(e.contains(want), "{t}: {e}");
        }
    }
}
