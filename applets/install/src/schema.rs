use gvnix_applet_api::prelude::*;

// The output schema (spec card §4): three fields, in this order (append-only). One row is
// emitted for each thing `-v` reports: a copied file (`copy`), a directory `-d`/`-D` made
// (`mkdir`), a backup taken (`backup`), and — the one value the card's list does not have,
// as `cp`'s `removed` op is — the destination an existing one was unlinked for (`removed`).
// The backup row carries the original destination in `source` and the backup path in
// `dest`; on the text path its suffix is folded into the next `copy` row (text.rs keeps the
// one row of state), which is where GNU prints it: `'a' -> 'h' (backup: 'h~')`.

define_schema! {
    pub INSTALL = "coreutils.install" @ 1 {
        source : Str [Free] "source",
        dest : Str [Free] "destination",
        action : Str [Free] "copy / mkdir / backup / removed",
    }
}

/// The action a row reports, as the `action` field's value (spec card §4): `copy` is a
/// file installed, `mkdir` a directory `-d`/`-D` made, `backup` a backup taken of a
/// destination before it was replaced. `removed` is the extra value (documented in
/// `NOTES.md`, as `cp` did for its two): GNU's `-v` prints `removed '<dst>'` as a line of
/// its own when an existing destination is unlinked before the copy, and rows are how an
/// applet writes text (04 §9), so the line needs a row.
pub mod action {
    pub const COPY: &str = "copy";
    pub const MKDIR: &str = "mkdir";
    pub const BACKUP: &str = "backup";
    pub const REMOVED: &str = "removed";
}

/// The schema with the fields the arguments make present (spec card §4.1): `-v`/`--debug`
/// activates all three, nothing else does, and no pushdown widens the mask (spec card §4.3
/// says None).
pub fn with_present(verbose: bool) -> Result<Arc<Schema>, PlanError> {
    let names: &[&str] = if verbose {
        &["source", "dest", "action"]
    } else {
        &[]
    };
    Ok(Arc::new(
        INSTALL::schema()
            .with_present(names)
            .map_err(PlanError::new)?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gvnix_applet_api::prelude::LogicalType;

    /// Spec card §4: the field list, order, types and costs.
    #[test]
    fn the_schema_is_the_spec_card_table() {
        let s = INSTALL::schema();
        assert_eq!(s.id.to_string(), "coreutils.install@1");
        let names: Vec<&str> = s.fields.iter().map(|f| f.path.as_ref()).collect();
        assert_eq!(names, ["source", "dest", "action"]);
        for i in 0..3 {
            assert_eq!(
                s.fields[i].ty,
                LogicalType::Str,
                "field {}",
                s.fields[i].path
            );
            assert_eq!(s.fields[i].cost, FieldCost::Free);
            assert!(!s.fields[i].doc.trim().is_empty());
        }
        assert_eq!(INSTALL::schema().field_id("source"), Some(INSTALL::SOURCE));
        assert_eq!(INSTALL::SOURCE as usize, 0);
        assert_eq!(INSTALL::DEST as usize, 1);
        assert_eq!(INSTALL::ACTION as usize, 2);
    }

    /// Spec card §4.1: only `-v`/`--debug` makes fields present; §4.3: no pushdown.
    #[test]
    fn only_verbose_activates_the_fields() {
        for verbose in [false, true] {
            let s = with_present(verbose).expect("schema");
            assert_eq!(
                s.fields.len(),
                3,
                "the mask hides fields, not the field list"
            );
        }
        assert_eq!(
            with_present(false).expect("s").present_names(),
            Vec::<&str>::new()
        );
        assert_eq!(
            with_present(true).expect("s").present_names(),
            ["source", "dest", "action"]
        );
        // the field doc is the card's list plus the one extra value; NOTES.md says why
        assert!(
            INSTALL::schema().fields[2]
                .doc
                .contains("copy / mkdir / backup")
        );
    }
}
