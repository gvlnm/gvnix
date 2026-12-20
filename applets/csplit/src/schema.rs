use gvnix_applet_api::prelude::*;

// The output schema, exactly as spec card §4 defines it: `coreutils.csplit@1`, these
// fields in this order (append-only), both free (they are what this stage computes) and
// available on every platform. One row per piece: `file` names the piece's output file
// (`xx00`, …) and `bytes` is its size — the number GNU prints on its own line.
define_schema! {
    pub CSPLIT = "coreutils.csplit" @ 1 {
        file  : Str [Free] "the output piece's file name (`xx00`, …)",
        bytes : U64 [Free] "the piece's size in bytes",
    }
}

/// The schema of one run (spec card §4/§4.1): both fields present for every argument
/// vector. `csplit` emits one row per piece whether or not a consumer asked for rows; the
/// text form (just the sizes, one per line) is this applet's `TextFormatter` (04 §9), and
/// the row form adds the piece's name.
pub fn schema() -> Result<Arc<Schema>, PlanError> {
    let s = (*CSPLIT::schema()).clone();
    Ok(Arc::new(
        s.with_present(&["file", "bytes"]).map_err(PlanError::new)?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Spec card §4: id, field order, types, costs, platforms.
    #[test]
    fn schema_matches_the_spec_card() {
        let s = CSPLIT.clone();
        assert_eq!(s.id.to_string(), "coreutils.csplit@1");
        assert_eq!((CSPLIT::FILE, CSPLIT::BYTES), (0, 1));
        assert_eq!(&*s.fields[0].path, "file");
        assert_eq!(&*s.fields[1].path, "bytes");
        assert_eq!(s.fields[0].ty, LogicalType::Str);
        assert_eq!(s.fields[1].ty, LogicalType::U64);
        for f in &s.fields {
            assert_eq!(f.cost, FieldCost::Free, "{}", f.path);
            assert_eq!(f.platforms, PlatformSet::ALL, "{}", f.path);
            assert!(!f.doc.is_empty(), "{}", f.path);
        }
        assert_eq!(s.field_id("file"), Some(CSPLIT::FILE));
        assert_eq!(s.field_id("bytes"), Some(CSPLIT::BYTES));
    }

    /// Spec card §4.1: both fields are present in the schema `describe()` returns, for
    /// every argument vector (`csplit` has no flag that turns a field off).
    #[test]
    fn both_fields_are_present() {
        let s = schema().expect("schema");
        assert_eq!(s.present_names(), vec!["file", "bytes"]);
        assert!(s.is_present(CSPLIT::FILE) && s.is_present(CSPLIT::BYTES));
        assert_eq!(s.id.to_string(), "coreutils.csplit@1");
        assert_eq!(s.fields.len(), 2);
    }
}
