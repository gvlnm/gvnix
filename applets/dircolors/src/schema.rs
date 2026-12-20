use gvnix_applet_api::prelude::*;

// Spec card §4: `line` always; `key`, `value` per entry of the resulting `LS_COLORS`.
// The three are `StrOrBytes`, not the card's `Str`: a config file may hold bytes that
// are not text (GNU appends them raw, `dircolors.c:94-131`), and 04 §7 never allows a
// lossy conversion (NOTES.md, "Deliberate deviations"). `Value::from_bytes` keeps text
// text and bytes bytes, per entry.
define_schema! {
    pub DICOLORS = "coreutils.dircolors" @ 1 {
        line  : StrOrBytes [Free] "the entry as it appears in LS_COLORS, `key=value` (bytes stay bytes)",
        key   : StrOrBytes [Free] "the entry's LS_COLORS key (`di`, `*.c`, …) (bytes stay bytes)",
        value : StrOrBytes [Free] "the entry's colour value, as the config file holds it (bytes stay bytes)",
    }
}

/// One field of the schema.
pub struct Field {
    /// The schema field name (spec card §4).
    pub name: &'static str,
}

/// The three fields in schema order.
pub const ORDER: &[Field] = &[
    Field { name: "line" },
    Field { name: "key" },
    Field { name: "value" },
];

/// The fields of the output schema, in `ORDER` order: all three, always. Spec card §4.1
/// gates `key`/`value` on "rows requested", but the shell-syntax text rendering escapes
/// the key and the value separately (a `:` inside either becomes `\:` — the `=` between
/// them stays bare), which needs both fields whatever the consumer asked for. They are
/// therefore always present, as in printenv §4.1 (NOTES.md, "Deliberate deviations").
pub fn activated() -> Vec<&'static Field> {
    ORDER.iter().collect()
}

/// The output schema (spec card §4): `coreutils.dircolors@1` with every field present.
pub fn schema() -> Arc<Schema> {
    debug_assert_eq!(
        activated().iter().map(|f| f.name).collect::<Vec<_>>().len(),
        DICOLORS::schema().fields.len(),
        "the mask is the whole field list"
    );
    DICOLORS::schema()
}

/// The bytes of one field value: text where they are text, bytes where they are not
/// (04 §7).
pub fn value_of(bytes: &[u8]) -> Value {
    Value::from_bytes(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gvnix_applet_api::prelude::LogicalType;

    /// Spec card §4: the field list, order, types and docs.
    #[test]
    fn schema_fields_are_the_three_of_the_spec_card_in_order() {
        let s = DICOLORS::schema();
        let names: Vec<&str> = s.fields.iter().map(|f| f.path.as_ref()).collect();
        assert_eq!(names, ["line", "key", "value"]);
        assert_eq!(s.id.to_string(), "coreutils.dircolors@1");
        for f in &s.fields {
            assert_eq!(f.ty, LogicalType::StrOrBytes, "{}", f.path);
            assert_eq!(f.cost, FieldCost::Free, "{}", f.path);
            assert!(!f.doc.trim().is_empty(), "{}", f.path);
        }
        for (i, f) in ORDER.iter().enumerate() {
            assert_eq!(
                DICOLORS.field_id(f.name).map(|id| id as usize),
                Some(i),
                "{}",
                f.name
            );
        }
    }

    /// The mask is the whole field list, always (§4.1 as NOTES.md records it).
    #[test]
    fn the_mask_is_always_the_three_fields() {
        let s = schema();
        assert_eq!(s.present_names(), vec!["line", "key", "value"]);
        assert_eq!(activated().len(), ORDER.len());
    }

    /// §4/04 §7: bytes that are not text stay bytes.
    #[test]
    fn a_value_keeps_its_bytes_when_they_are_not_text() {
        assert_eq!(value_of(b"01;34"), Value::Str("01;34".into()));
        assert_eq!(
            value_of(b"a\x80b"),
            Value::Bytes(std::sync::Arc::from(&b"a\x80b"[..])),
            "bytes stay bytes"
        );
    }
}
