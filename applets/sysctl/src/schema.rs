use gvnix_applet_api::prelude::*;

// The output schema (spec card §4): `gvnix.sysctl@1`, the fields in the card's order.
// `key` is text (a `/proc/sys` name is ASCII by convention and procps prints it raw);
// `value` is `StrOrBytes` because a `/proc/sys` file holds bytes and 04 §7 never does a
// lossy conversion — a value that happens to be UTF-8 stays text (`Value::from_bytes`
// makes that choice per value).
define_schema! {
    pub SYSCTL = "gvnix.sysctl" @ 1 {
        key   : Str        [Free] "the variable name in dot form (kernel.ostype)",
        value : StrOrBytes [Free] "the /proc/sys file's bytes with its final newline removed — the bytes the text splits into `key = value` lines, so a file holding only a newline has value \"\" and a 0-byte file has no line to report (no row); a `-N` listing carries `key` with no `value` (null), because `-N` never opens the file",
    }
}

/// One field of the schema.
pub struct Field {
    /// Its id in `SYSCTL`.
    pub id: FieldId,
}

/// The two fields in schema order. `ORDER[i].id == i`.
pub const ORDER: &[Field] = &[Field { id: SYSCTL::KEY }, Field { id: SYSCTL::VALUE }];

/// The output schema: `gvnix.sysctl@1` with the mask of spec card §4.1 — **no** argument of
/// `sysctl` activates a field, every row carries both `key` and `value`. That is the mask
/// `define_schema!` generates (`schema()` returns the full schema, every field present), so
/// there is nothing to filter.
pub fn schema() -> Arc<Schema> {
    SYSCTL::schema()
}

/// The fields the output schema announces as present, in `ORDER` order. `run()` fills
/// exactly these, so the row builder never rejects one (04 §3).
pub fn present_of(s: &Schema) -> Vec<&'static Field> {
    ORDER.iter().filter(|f| s.is_present(f.id)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Spec card §4: the field list, order, types, costs and docs.
    #[test]
    fn schema_fields_are_the_two_of_the_spec_card_in_order() {
        let s = SYSCTL::schema();
        let names: Vec<&str> = s.fields.iter().map(|f| f.path.as_ref()).collect();
        assert_eq!(names, ["key", "value"]);
        assert_eq!(s.id.to_string(), "gvnix.sysctl@1");
        assert_eq!(s.fields[0].ty, LogicalType::Str, "key");
        assert_eq!(s.fields[1].ty, LogicalType::StrOrBytes, "value");
        for f in &s.fields {
            assert_eq!(f.cost, FieldCost::Free, "{}", f.path);
            assert!(!f.doc.trim().is_empty(), "{}", f.path);
        }
        for (i, f) in ORDER.iter().enumerate() {
            assert_eq!(f.id as usize, i);
        }
        assert_eq!(SYSCTL.field_id("key"), Some(SYSCTL::KEY));
        assert_eq!(SYSCTL.field_id("value"), Some(SYSCTL::VALUE));
    }

    /// Spec card §4.1: nothing activates anything; the mask is always both fields.
    #[test]
    fn the_mask_is_always_both_fields() {
        let s = schema();
        assert_eq!(s.present_names(), vec!["key", "value"]);
        assert_eq!(present_of(&s).len(), 2);
    }
}
