use gvnix_applet_api::prelude::*;

// Spec card §4: the fields, in this order (append-only within major version 1). The ids
// `define_schema!` generates (`PRINTENV::NAME`, `PRINTENV::VALUE`) are the field numbers, so
// the schema and `ORDER` below can never disagree. Both are `StrOrBytes`: the environment
// holds byte strings, and a byte string that happens to be UTF-8 stays text (04 §7 — never a
// lossy conversion); `Value::from_bytes` makes that choice per entry.
define_schema! {
    pub PRINTENV = "coreutils.printenv" @ 1 {
        name  : StrOrBytes [Free] "the variable's name, as the environment holds it",
        value : StrOrBytes [Free] "its value, as the environment holds it (bytes stay bytes)",
    }
}

/// One field of the schema.
pub struct Field {
    /// The schema field name (spec card §4).
    pub name: &'static str,
    /// Its id in `PRINTENV`.
    pub id: FieldId,
}

/// The two fields in schema order. `ORDER[i].id == i`.
pub const ORDER: &[Field] = &[
    Field {
        name: "name",
        id: PRINTENV::NAME,
    },
    Field {
        name: "value",
        id: PRINTENV::VALUE,
    },
];

/// Spec card §4.1: **no** argument of `printenv` activates a field — every row of a
/// `printenv` run carries both, whether the names were given or not. The list is therefore
/// constant, and it is the whole field list: a query can never name a field this applet would
/// have to leave out, which is also why `describe()` declares no projection pushdown.
pub fn activated() -> Vec<&'static Field> {
    ORDER.iter().collect()
}

/// The output schema: `coreutils.printenv@1` with the mask of spec card §4.1 — both fields,
/// always. That is the mask `define_schema!` generates (`schema()` returns the full schema,
/// every field present), so there is nothing to filter: 04 §3's `with_present` step would
/// return the same schema, and a call through it could only fail on names this module cannot
/// spell.
pub fn schema() -> Arc<Schema> {
    debug_assert_eq!(
        activated().iter().map(|f| f.name).collect::<Vec<_>>().len(),
        PRINTENV::schema().fields.len(),
        "the mask of spec card §4.1 is the whole field list"
    );
    PRINTENV::schema()
}

/// The fields the output schema announces as present, in `ORDER` order. `run()` fills exactly
/// these, so the row builder never rejects one (04 §3).
pub fn present_of(s: &Schema) -> Vec<&'static Field> {
    ORDER.iter().filter(|f| s.is_present(f.id)).collect()
}

/// The value of one environment entry: its bytes, as text where they are text (04 §7).
pub fn value_of(bytes: &OsStr) -> Value {
    Value::from_bytes(bytes.as_encoded_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use gvnix_applet_api::prelude::LogicalType;

    /// Spec card §4: the field list, order, types, costs and docs.
    #[test]
    fn schema_fields_are_the_two_of_the_spec_card_in_order() {
        let s = PRINTENV::schema();
        let names: Vec<&str> = s.fields.iter().map(|f| f.path.as_ref()).collect();
        assert_eq!(names, ["name", "value"]);
        assert_eq!(s.id.to_string(), "coreutils.printenv@1");
        for f in &s.fields {
            assert_eq!(f.ty, LogicalType::StrOrBytes, "{}", f.path);
            assert_eq!(f.cost, FieldCost::Free, "{}", f.path);
            assert!(!f.doc.trim().is_empty(), "{}", f.path);
        }
        // `ORDER` is the schema order, and the generated ids agree with it.
        for (i, f) in ORDER.iter().enumerate() {
            assert_eq!(f.id as usize, i, "{}", f.name);
            assert_eq!(PRINTENV.field_id(f.name), Some(f.id));
        }
    }

    /// Spec card §4.1: nothing activates anything; the mask is always both fields, and the
    /// field list stays whole (04 §3).
    #[test]
    fn the_mask_is_always_both_fields() {
        let s = schema();
        assert_eq!(s.present_names(), vec!["name", "value"]);
        assert_eq!(present_of(&s).len(), 2);
        assert_eq!(activated().len(), ORDER.len());
        assert_eq!(s.fields.len(), 2);
    }

    /// §4: a value that is not UTF-8 stays bytes (04 §7); one that is stays text.
    #[test]
    fn a_value_keeps_its_bytes_when_they_are_not_text() {
        assert_eq!(value_of(OsStr::new("v")), Value::Str("v".into()));
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStringExt;
            let raw = OsString::from_vec(b"hello\x80world".to_vec());
            assert_eq!(
                value_of(&raw),
                Value::Bytes(Arc::from(&b"hello\x80world"[..])),
                "bytes stay bytes"
            );
        }
    }
}
