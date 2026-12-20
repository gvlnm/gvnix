use gvnix_applet_api::prelude::*;

// The output schema, exactly as spec card §4 defines it: `coreutils.factor@1`, fields in
// that order, all three always present (§4.1 — no flag turns any off, and an invalid token
// produces no row at all, only the message on stderr). `n` is Str because it may exceed
// `u64` (pitfall 1), and canonical decimal — no `+`, no leading zeros (pitfall 4).
define_schema! {
    pub FACTOR = "coreutils.factor" @ 1 {
        n       : Str [Free] "the number in canonical decimal (no +, no leading zeros); Str because it may exceed u64",
        factors : Str [Free] "the factors as printed after `: ` (space-separated, ascending; p^e with -h); empty for 0 and 1",
        line    : Str [Free] "the whole output line, `n:` + ` factor`…",
    }
}

/// The schema of one run (spec card §4): all three fields present for every argument
/// vector (§4.1), no flag changes the mask.
pub fn schema() -> Arc<Schema> {
    FACTOR::schema()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Spec card §4: id, field order, types, costs, platforms.
    #[test]
    fn schema_matches_the_spec_card() {
        let s = FACTOR.clone();
        assert_eq!(s.id.to_string(), "coreutils.factor@1");
        assert_eq!((FACTOR::N, FACTOR::FACTORS, FACTOR::LINE), (0, 1, 2));
        assert_eq!(&*s.fields[0].path, "n");
        assert_eq!(&*s.fields[1].path, "factors");
        assert_eq!(&*s.fields[2].path, "line");
        for f in &s.fields {
            assert_eq!(f.ty, LogicalType::Str, "{}", f.path);
            assert_eq!(f.cost, FieldCost::Free, "{}", f.path);
            assert_eq!(f.platforms, PlatformSet::ALL, "{}", f.path);
            assert!(!f.doc.is_empty(), "{}", f.path);
        }
        assert_eq!(s.field_id("n"), Some(FACTOR::N));
        assert_eq!(s.field_id("factors"), Some(FACTOR::FACTORS));
        assert_eq!(s.field_id("line"), Some(FACTOR::LINE));
    }

    /// Spec card §4.1: all three fields are present in the schema `describe()` returns,
    /// whatever the arguments are.
    #[test]
    fn all_fields_are_present() {
        let s = schema();
        assert_eq!(s.present_names(), vec!["n", "factors", "line"]);
        assert!(
            s.is_present(FACTOR::N) && s.is_present(FACTOR::FACTORS) && s.is_present(FACTOR::LINE)
        );
    }
}
