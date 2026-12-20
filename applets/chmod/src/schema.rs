use gvnix_applet_api::prelude::*;

// The output schema (spec card §4), in the card's order (append-only).
//
// The five things GNU's `chmod` can report for one file (`src/chmod.c:44-53`,
// `struct change_status`) are carried by these four fields as follows; the text
// formatter (`src/text.rs`) renders exactly this table, and `USAGE.md` documents it.
//
// | GNU status            | `old_mode` | `new_mode` | `changed` |
// |---|---|---|---|
// | changed               | the old bits | the new bits | `true`  |
// | nothing to change     | the old bits | the new bits | `false` |
// | `chmod` failed        | the old bits | the bits asked for | `null` |
// | a symlink in `-R`     | `null` | `null` | `false` |
// | the stat failed       | `null` | `null` | `null` |
define_schema! {
    pub CHMOD = "coreutils.chmod" @ 1 {
        path      : Path [Free] "the file, spelled as its operand or the walk named it",
        old_mode  : Mode [Stat] "its mode bits before, null when it was not chmodded"
                                     ; platforms = UNIX,
        new_mode  : Mode [Free] "the mode bits asked for, null when it was not chmodded"
                                     ; platforms = UNIX,
        changed   : Bool [Free] "whether the bits changed; null when the attempt failed or was unknown",
    }
}

/// The schema with the fields the arguments make present (spec card §4.1): `-v` or `-c`
/// makes all four present, nothing else does. There is no pushdown (card §4.3), so a
/// query never widens the mask.
pub fn with_present(report: bool) -> Result<Arc<Schema>, PlanError> {
    let names: &[&str] = if report {
        &["path", "old_mode", "new_mode", "changed"]
    } else {
        &[]
    };
    Ok(Arc::new(
        CHMOD::schema()
            .with_present(names)
            .map_err(PlanError::new)?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gvnix_applet_api::prelude::LogicalType;

    /// G3 item 3 / spec card §4: the field list, order, types and costs.
    #[test]
    fn the_schema_is_the_spec_card_table() {
        let s = CHMOD::schema();
        assert_eq!(s.id.to_string(), "coreutils.chmod@1");
        let names: Vec<&str> = s.fields.iter().map(|f| f.path.as_ref()).collect();
        assert_eq!(names, ["path", "old_mode", "new_mode", "changed"]);
        let kinds: Vec<(LogicalType, FieldCost)> =
            s.fields.iter().map(|f| (f.ty, f.cost)).collect();
        assert_eq!(
            kinds,
            [
                (LogicalType::Path, FieldCost::Free),
                (LogicalType::Mode, FieldCost::Stat),
                (LogicalType::Mode, FieldCost::Free),
                (LogicalType::Bool, FieldCost::Free),
            ]
        );
        for f in &s.fields {
            assert!(!f.doc.trim().is_empty(), "{}", f.path);
        }
        // card §4: the two mode fields are UNIX-only, the other two every platform
        let plats: Vec<Vec<PlatformSet>> = s.fields.iter().map(|f| vec![f.platforms]).collect();
        assert_eq!(
            plats,
            vec![
                vec![PlatformSet::ALL],
                vec![PlatformSet::UNIX],
                vec![PlatformSet::UNIX],
                vec![PlatformSet::ALL],
            ]
        );
        assert_eq!(CHMOD::PATH as usize, 0);
        assert_eq!(CHMOD::OLD_MODE as usize, 1);
        assert_eq!(CHMOD::NEW_MODE as usize, 2);
        assert_eq!(CHMOD::CHANGED as usize, 3);
        assert_eq!(s.field_id("old_mode"), Some(CHMOD::OLD_MODE));
    }

    /// Spec card §4.1: `-v` and `-c` activate all four fields; nothing else does.
    #[test]
    fn the_activation_table() {
        assert_eq!(
            with_present(false).expect("s").present_names(),
            Vec::<&str>::new()
        );
        assert_eq!(
            with_present(true).expect("s").present_names(),
            ["path", "old_mode", "new_mode", "changed"]
        );
        // the mask hides fields, never the field list
        assert_eq!(with_present(false).expect("s").fields.len(), 4);
    }
}
