use gvnix_applet_api::prelude::*;

// The output schema (spec card §4): `path` then `kind`, in that order (append-only), both
// `Path`/`Str` with free cost on every platform. `kind` is one of the two shared names
// (04 §3.1) that `rm` can tell without a `stat` of its own after the fact: `file` for
// anything it unlinks, `dir` for anything it rmdirs. A symbolic link is `file`: GNU's
// `excise` (src/remove.c:393-394, 570) calls `unlinkat` without `AT_REMOVEDIR` for it, and the
// `-v` line for it is `removed '<name>'` (measured: `rm -v lndir`).
define_schema! {
    pub RM = "coreutils.rm" @ 1 {
        path : Path [Free] "the operand or directory entry removed, spelled as the walk reached it",
        kind : Str   [Free] "file / dir",
    }
}

/// The two values of `kind` (spec card §4: "file / dir").
pub const KIND_FILE: &str = "file";
pub const KIND_DIR: &str = "dir";

/// The schema with the fields the arguments make present (spec card §4.1): `-v` activates
/// `path` and `kind`, nothing else does, and no pushdown widens the mask (spec card §4.3
/// says None). Rows exist only for the removals `-v` reports, so with no `-v` the mask is
/// empty.
pub fn with_present(verbose: bool) -> Result<Arc<Schema>, PlanError> {
    let names: &[&str] = if verbose { &["path", "kind"] } else { &[] };
    Ok(Arc::new(
        RM::schema().with_present(names).map_err(PlanError::new)?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gvnix_applet_api::prelude::LogicalType;

    /// Spec card §4: the field list, order, types and costs.
    #[test]
    fn the_schema_is_the_spec_card_table() {
        let s = RM::schema();
        assert_eq!(s.id.to_string(), "coreutils.rm@1");
        let names: Vec<&str> = s.fields.iter().map(|f| f.path.as_ref()).collect();
        assert_eq!(names, ["path", "kind"], "append-only order");
        for f in &s.fields {
            assert_eq!(f.cost, FieldCost::Free, "{}", f.path);
            assert!(!f.doc.trim().is_empty(), "{}", f.path);
        }
        assert_eq!(s.fields[0].ty, LogicalType::Path);
        assert_eq!(s.fields[1].ty, LogicalType::Str);
        assert_eq!(RM::schema().field_id("path"), Some(RM::PATH));
        assert_eq!(RM::schema().field_id("kind"), Some(RM::KIND));
        assert_eq!(RM::PATH as usize, 0);
        assert_eq!(RM::KIND as usize, 1);
    }

    /// Spec card §4.1: only `-v` makes fields present.
    #[test]
    fn only_verbose_activates_the_fields() {
        assert_eq!(
            with_present(false).expect("s").present_names(),
            Vec::<&str>::new()
        );
        assert_eq!(
            with_present(true).expect("s").present_names(),
            ["path", "kind"]
        );
        // the mask hides fields, never the field list
        assert_eq!(with_present(false).expect("s").fields.len(), 2);
    }
}
