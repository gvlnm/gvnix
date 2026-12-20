use gvnix_applet_api::prelude::*;

// The output schema, exactly as the spec card §4 defines it: `coreutils.comm@1`, these two
// fields in this order (append-only), both free (the stage knows them from the line itself,
// there is nothing to look up or compute beyond the comparison), on every platform.
//
// `column` is which of GNU's three columns a line belongs to; its text form is the
// indentation (`text.rs`), and it is what a query can filter on:
// `gvnix comm a b --sql "WHERE column = 3"`.
define_schema! {
    pub COMM = "coreutils.comm" @ 1 {
        line   : Str [Free] "the line",
        column : U64 [Free] "1 = only in FILE1, 2 = only in FILE2, 3 = both",
    }
}

// The `--total` summary (spec card §7.2) is not a comparison result: there is no line it
// belongs to, and the card's field list is append-only, so it is a side row
// (`Output::side_row`, 04 §4 — the mechanism `ls` uses for its `total` line). Its text is
// GNU's summary line; like any side row it passes through a query that keeps this stage's
// schema and is dropped by one that projects it away.
define_schema! {
    pub TOTAL = "coreutils.comm.total" @ 1 {
        unique1 : U64 [Free] "lines unique to FILE1",
        unique2 : U64 [Free] "lines unique to FILE2",
        shared  : U64 [Free] "lines in both files",
    }
}

/// The mask of every row (spec card §4.1): always both fields. No flag leaves one out —
/// `-1`/`-2`/`-3` decide what is *printed*, and that is the formatter's indentation, not a
/// field.
pub fn present() -> Vec<&'static str> {
    vec!["line", "column"]
}

/// The schema with that mask. `with_present` only fails on a name the schema does not
/// declare, which would be a bug in this file, so it is a `PlanError` the caller reports.
pub fn schema() -> Result<Arc<Schema>, PlanError> {
    COMM.with_present(&present())
        .map(Arc::new)
        .map_err(PlanError::new)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_schema_is_the_spec_card_table() {
        let s = COMM.clone();
        assert_eq!(s.id.applet, "coreutils.comm");
        assert_eq!(&*s.id.version, "1");
        let names: Vec<&str> = s.fields.iter().map(|f| &*f.path).collect();
        assert_eq!(names, ["line", "column"]);
        assert_eq!((COMM::LINE, COMM::COLUMN), (0, 1));
        let types = [LogicalType::Str, LogicalType::U64];
        for (f, ty) in s.fields.iter().zip(types) {
            assert_eq!(f.ty, ty, "{}", f.path);
            assert_eq!(f.cost, FieldCost::Free, "{}", f.path);
            assert_eq!(f.platforms, PlatformSet::ALL, "{}", f.path);
            assert!(!f.doc.is_empty(), "{}", f.path);
        }
    }

    #[test]
    fn the_summary_row_is_a_side_row_of_its_own_schema() {
        let s = TOTAL.clone();
        assert_eq!(s.id.applet, "coreutils.comm.total");
        let names: Vec<&str> = s.fields.iter().map(|f| &*f.path).collect();
        assert_eq!(names, ["unique1", "unique2", "shared"]);
        assert_eq!((TOTAL::UNIQUE1, TOTAL::UNIQUE2, TOTAL::SHARED), (0, 1, 2));
        assert_ne!(s.id, COMM.id);
    }

    /// Spec card §4.1: both fields, whatever the arguments.
    #[test]
    fn every_row_carries_both_fields() {
        let s = schema().expect("schema");
        assert_eq!(s.present_names(), ["line", "column"]);
        assert_eq!(present(), vec!["line", "column"]);
    }
}
