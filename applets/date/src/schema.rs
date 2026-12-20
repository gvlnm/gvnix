use gvnix_applet_api::prelude::*;

// The output schema, exactly as spec card §4 defines it: `coreutils.date@1`, fields in that
// order, both always present (§4.1 — no flag turns either off).
//
// `time` is the instant and `text` is how this run's format renders it. They are different
// things, and that is the point of the schema: `--sql "WHERE time > …"` and `--select time`
// work on the instant, while the text rendering (`src/text.rs`) prints only `text`, exactly
// as GNU does. `-d`, `-r`, `-f` and the format options all change one of the two, never
// which fields exist.
//
// `time` holds nanoseconds since the epoch (02 §2.1, `Value::Time`). An instant whose
// seconds do not fit in a nanosecond count (GNU prints years to 2147485547) carries
// `Value::Null` there and still prints its text; see NOTES.md.
define_schema! {
    pub DATE = "coreutils.date" @ 1 {
        time : Time [Free] "the instant, in nanoseconds since the epoch",
        text : Str  [Free] "the formatted output line",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Spec card §4: id, field order, types, costs, platforms.
    #[test]
    fn schema_matches_the_spec_card() {
        let s = DATE.clone();
        assert_eq!(s.id.to_string(), "coreutils.date@1");
        assert_eq!((DATE::TIME, DATE::TEXT), (0, 1));
        assert_eq!(&*s.fields[0].path, "time");
        assert_eq!(&*s.fields[1].path, "text");
        assert_eq!(s.fields[0].ty, LogicalType::Time);
        assert_eq!(s.fields[1].ty, LogicalType::Str);
        for f in &s.fields {
            assert_eq!(f.cost, FieldCost::Free, "{}", f.path);
            assert_eq!(f.platforms, PlatformSet::ALL, "{}", f.path);
            assert!(!f.doc.is_empty(), "{}", f.path);
        }
        assert_eq!(s.field_id("time"), Some(DATE::TIME));
        assert_eq!(s.field_id("text"), Some(DATE::TEXT));
    }

    /// Spec card §4.1: both fields present, for every argument vector.
    #[test]
    fn both_fields_are_present() {
        let s = DATE::schema().with_present(&["time", "text"]).unwrap();
        assert_eq!(s.present_names(), vec!["time", "text"]);
        assert!(s.is_present(DATE::TIME) && s.is_present(DATE::TEXT));
    }
}
