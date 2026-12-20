use gvnix_applet_api::prelude::*;

// The output schema (spec card §4): one field, `path`, in this order (append-only).
define_schema! {
    pub RMDIR = "coreutils.rmdir" @ 1 {
        path : Path [Free] "removed directory",
    }
}

/// The schema with the fields the arguments make present (spec card §4.1): `-v` activates
/// `path`, nothing else does, and no pushdown widens the mask (spec card §4.3 says None).
pub fn with_present(verbose: bool) -> Result<Arc<Schema>, PlanError> {
    let names: &[&str] = if verbose { &["path"] } else { &[] };
    Ok(Arc::new(
        RMDIR::schema()
            .with_present(names)
            .map_err(PlanError::new)?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gvnix_applet_api::prelude::LogicalType;

    /// Spec card §4: the field list, order, type and cost.
    #[test]
    fn the_schema_is_the_spec_card_table() {
        let s = RMDIR::schema();
        assert_eq!(s.id.to_string(), "coreutils.rmdir@1");
        let names: Vec<&str> = s.fields.iter().map(|f| f.path.as_ref()).collect();
        assert_eq!(names, ["path"]);
        let f = &s.fields[0];
        assert_eq!(f.ty, LogicalType::Path);
        assert_eq!(f.cost, FieldCost::Free);
        assert!(!f.doc.trim().is_empty());
        assert_eq!(RMDIR::schema().field_id("path"), Some(RMDIR::PATH));
        assert_eq!(RMDIR::PATH as usize, 0);
    }

    /// Spec card §4.1: only `-v` makes a field present.
    #[test]
    fn only_verbose_activates_a_field() {
        assert_eq!(
            with_present(false).expect("s").present_names(),
            Vec::<&str>::new()
        );
        assert_eq!(with_present(true).expect("s").present_names(), ["path"]);
        // the mask hides fields, never the field list
        assert_eq!(with_present(false).expect("s").fields.len(), 1);
    }
}
