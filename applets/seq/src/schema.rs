use gvnix_applet_api::prelude::*;

// The output schema, exactly as spec card §4 defines it: `coreutils.seq@1`, fields in that
// order, both always present (§4.1). `n` is the number and `line` is how it is written —
// the two are different things for `seq`: `-f`, `-w` and the operand-derived precision
// change `line` and never `n`, and `n` is what `--sql WHERE n > 100` filters on.
define_schema! {
    pub SEQ = "coreutils.seq" @ 1 {
        n    : F64 [Free] "the number (I64 when every operand is an integer)",
        line : Str [Free] "the formatted text",
    }
}

/// The schema of one run (spec card §4): both fields present for every argument vector
/// (§4.1 — no flag turns either off), and `n` typed as the values that run emits: `I64`
/// when every row can carry an `i64`, `F64` otherwise. `args::Invocation::n_type` answers
/// it, and `run::Fmt` asks the same question to build the value, so the type a consumer is
/// told and the value it is given are decided in one place.
///
/// The id stays `coreutils.seq@1` and the field list does not move (02 §2.2 append-only
/// governs fields, not types): the type is part of what the schema announces, so `help
/// --schema`, `--sql`'s messages and any consumer that types `n` see the difference.
pub fn schema(n_ty: LogicalType) -> Result<Arc<Schema>, PlanError> {
    let mut s = (*SEQ::schema()).clone();
    s.fields[SEQ::N as usize].ty = n_ty;
    Ok(Arc::new(
        s.with_present(&["n", "line"]).map_err(PlanError::new)?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Spec card §4: id, field order, types, costs, platforms.
    #[test]
    fn schema_matches_the_spec_card() {
        let s = SEQ.clone();
        assert_eq!(s.id.to_string(), "coreutils.seq@1");
        assert_eq!((SEQ::N, SEQ::LINE), (0, 1));
        assert_eq!(&*s.fields[0].path, "n");
        assert_eq!(&*s.fields[1].path, "line");
        assert_eq!(s.fields[0].ty, LogicalType::F64);
        assert_eq!(s.fields[1].ty, LogicalType::Str);
        for f in &s.fields {
            assert_eq!(f.cost, FieldCost::Free, "{}", f.path);
            assert_eq!(f.platforms, PlatformSet::ALL, "{}", f.path);
            assert!(!f.doc.is_empty(), "{}", f.path);
        }
        assert_eq!(s.field_id("n"), Some(SEQ::N));
        assert_eq!(s.field_id("line"), Some(SEQ::LINE));
    }

    /// Spec card §4.1: both fields are present in the schema `describe()` returns, whatever
    /// the type of `n` (`seq 3` is integers; `seq 0.5 2` keeps the §4 base type).
    #[test]
    fn both_fields_are_present() {
        for t in [LogicalType::I64, LogicalType::F64] {
            let s = schema(t).expect("schema");
            assert_eq!(s.present_names(), vec!["n", "line"]);
            assert!(s.is_present(SEQ::N) && s.is_present(SEQ::LINE));
            assert_eq!(s.fields[SEQ::N as usize].ty, t, "{t:?}");
            // the other field and the identity do not move
            assert_eq!(s.id.to_string(), "coreutils.seq@1");
            assert_eq!(s.fields[SEQ::LINE as usize].ty, LogicalType::Str);
            assert_eq!(s.fields.len(), 2);
        }
    }
}
