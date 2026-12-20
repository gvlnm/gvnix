use gvnix_applet_api::prelude::*;

// The output schema (spec card §4): three fields, in this order (append-only). One row is
// emitted for each file `cp` copies, links or makes — the work it did, which is what the
// `-v` output is: the row for a directory is emitted when the directory itself is made,
// before its contents (src/copy.c:2998-3003).

define_schema! {
    pub CP = "coreutils.cp" @ 1 {
        src : Path [Free] "source",
        dst : Path [Free] "destination",
        op : Str [Free] "copy / link / symlink / mkdir / mkdir-parents / removed / skip",
    }
}

/// The operation a row reports, as the `op` field's value (spec card §4). `copy` is the
/// content copy, `link` a hard link (`-l`, or a preserved hard link with `-a`), `symlink` a
/// symbolic link (`-s`, or a copied link), `mkdir` a directory made, and `skip` a file left
/// alone (`-n`, `--update=none`, `-u`).
///
/// The card's list has five values; two more are needed because `-v` has two lines that are
/// not the `src -> dst` pair and rows are how an applet writes text (04 §9): `removed` for
/// a destination `--remove-destination`/`-f` unlinked first, and `mkdir-parents` for a
/// directory `--parents` had to make, which GNU prints **without** quoting (cp.c:521) while
/// a made directory is quoted (copy.c:2998). Recorded as a deviation in `NOTES.md`.
pub mod op {
    pub const COPY: &str = "copy";
    pub const LINK: &str = "link";
    pub const SYMLINK: &str = "symlink";
    pub const MKDIR: &str = "mkdir";
    pub const MKDIR_PARENTS: &str = "mkdir-parents";
    pub const REMOVED: &str = "removed";
    pub const SKIP: &str = "skip";
}

/// The schema with the fields the arguments make present (spec card §4.1): `-v` activates
/// all three, nothing else does, and no pushdown widens the mask (spec card §4.3 says
/// None).
pub fn with_present(verbose: bool) -> Result<Arc<Schema>, PlanError> {
    let names: &[&str] = if verbose { &["src", "dst", "op"] } else { &[] };
    Ok(Arc::new(
        CP::schema().with_present(names).map_err(PlanError::new)?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gvnix_applet_api::prelude::LogicalType;

    /// Spec card §4: the field list, order, types and costs.
    #[test]
    fn the_schema_is_the_spec_card_table() {
        let s = CP::schema();
        assert_eq!(s.id.to_string(), "coreutils.cp@1");
        let names: Vec<&str> = s.fields.iter().map(|f| f.path.as_ref()).collect();
        assert_eq!(names, ["src", "dst", "op"]);
        for (i, ty) in [
            (0, LogicalType::Path),
            (1, LogicalType::Path),
            (2, LogicalType::Str),
        ] {
            assert_eq!(s.fields[i].ty, ty, "field {}", s.fields[i].path);
            assert_eq!(s.fields[i].cost, FieldCost::Free);
            assert!(!s.fields[i].doc.trim().is_empty());
        }
        assert_eq!(CP::schema().field_id("src"), Some(CP::SRC));
        assert_eq!(CP::SRC as usize, 0);
        assert_eq!(CP::DST as usize, 1);
        assert_eq!(CP::OP as usize, 2);
    }

    /// Spec card §4.1: only `-v` makes fields present.
    #[test]
    fn only_verbose_activates_the_fields() {
        for args in [false, true] {
            let s = with_present(args).expect("schema");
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
            ["src", "dst", "op"]
        );
        // the field doc is the card's list; `NOTES.md` records the two extra values and why
        assert!(
            CP::schema().fields[2]
                .doc
                .contains("copy / link / symlink / mkdir")
        );
    }
}
