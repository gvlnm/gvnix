use gvnix_applet_api::prelude::*;

// The output schema (spec card §4): `src`, `dst`, `op`, in that order (append-only).
// One row per move `mv` announces with `-v`; `op` says which of the two ways GNU's
// `do_move` (src/mv.c:169-232) performed it: a plain `rename`, or a copy of the source
// to the destination followed by the removal of the source (the cross-device case,
// card §6).
define_schema! {
    pub MV = "coreutils.mv" @ 1 {
        src : Path [Free] "the source path, as the operand spelled it",
        dst : Path [Free] "the destination path",
        op  : Str  [Free] "rename / copy+remove",
    }
}

/// The field ids of a move announcement.
pub const MOVE_FIELDS: &[&str] = &["src", "dst", "op"];

/// The schema with the fields the arguments make present (spec card §4.1): `-v` activates
/// `src`, `dst` and `op`; nothing else does, and there is no pushdown (card §4.3), so the
/// mask is exactly §4.1.
pub fn with_present(verbose: bool) -> Result<Arc<Schema>, PlanError> {
    let names: &[&str] = if verbose { MOVE_FIELDS } else { &[] };
    Ok(Arc::new(
        MV::schema().with_present(names).map_err(PlanError::new)?,
    ))
}

/// The two values of `op`. The text `mv` prints for them is `text.rs`'s job.
pub const OP_RENAME: &str = "rename";
pub const OP_COPY_REMOVE: &str = "copy+remove";

#[cfg(test)]
mod tests {
    use super::*;
    use gvnix_applet_api::prelude::LogicalType;

    /// Spec card §4: the field list, order, types and costs.
    #[test]
    fn the_schema_is_the_spec_card_table() {
        let s = MV::schema();
        assert_eq!(s.id.to_string(), "coreutils.mv@1");
        let names: Vec<&str> = s.fields.iter().map(|f| f.path.as_ref()).collect();
        assert_eq!(names, ["src", "dst", "op"]);
        for f in &s.fields {
            assert_eq!(f.cost, FieldCost::Free);
            assert!(!f.doc.trim().is_empty());
        }
        assert_eq!(s.fields[0].ty, LogicalType::Path);
        assert_eq!(s.fields[1].ty, LogicalType::Path);
        assert_eq!(s.fields[2].ty, LogicalType::Str);
        assert_eq!(MV::schema().field_id("src"), Some(MV::SRC));
        assert_eq!(MV::schema().field_id("dst"), Some(MV::DST));
        assert_eq!(MV::schema().field_id("op"), Some(MV::OP));
        assert_eq!(MV::SRC as usize, 0);
    }

    /// Spec card §4.1: only `-v` makes fields present; the field list never changes.
    #[test]
    fn only_verbose_activates_the_fields() {
        assert_eq!(
            with_present(false).expect("s").present_names(),
            Vec::<&str>::new()
        );
        assert_eq!(with_present(true).expect("s").present_names(), MOVE_FIELDS);
        assert_eq!(with_present(false).expect("s").fields.len(), 3);
    }
}
