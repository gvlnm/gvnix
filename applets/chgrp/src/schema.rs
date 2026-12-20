use gvnix_applet_api::prelude::*;

// The output schema (spec card §4), in the card's order (append-only).
//
// What `chgrp -v`/`-c` prints for one file is `describe_change` choosing a format from
// two things here — whether the request asked for a group (it does, except for
// `--reference=RFILE` alone or an empty GROUP), the group the file had, and what came of
// the call (`src/chown-core.c:151-199`, as chown's does). The card gives four fields,
// and they carry it as follows; `src/text.rs` renders exactly this table and `USAGE.md`
// documents it. The first two columns are the row, the third is what the request said
// (`text::Wording`, from the arguments).
//
// | the row                                       | the request  | GNU's `describe_change` |
// |---|---|---|
// | `changed: true`, both texts                    | the group    | `changed group of X from old to new` |
// | `changed: false`, both texts                   | the group    | `group of X retained as old` |
// | `changed: null`, both texts                    | the group    | `failed to change group of X from old to new` |
// | `changed: null`, `old_group` null              | the group    | `failed to change group of X to new` |
// | `changed: false`, `new_group` null             | nothing      | `ownership of X retained` |
// | `changed: null`, `new_group` null              | nothing      | `failed to change ownership of X` |
// | `changed: null`, `old_group` null, `new_group` set | the group | a link the call did not apply |
//
// The two text fields are the strings GNU builds for the group part (`chown-core.c:120-137`
// `user_group_str`, used at 168-170 and 503-508): chgrp's request never asks for an owner,
// so `new_group` is just the group half — GROUP as the user typed it in every form
// (`chgrp ubuntu f` → `ubuntu`, `chgrp +4 f` → `+4`, `chgrp 0001000 f` → `0001000`,
// card §7 pitfall 4: GNU keeps `chopt.group_name` the argument), the looked-up name
// for `--reference`, and `null` when nothing was asked (empty GROUP, pitfall 6). Which wording GNU picks is a property of the **request**, not of the file
// (`describe_change` tests `user ?` and `group ?`, `chown-core.c:176-196`), and the request
// is the same for every row of a run — so `text::wording_of_request` reads it from the
// arguments, which is what `AppletImpl::text_formatter` is given (04 §9). A marker field
// here would be a string GNU never prints, inventing a difference of its own (the same
// reasoning as chown's schema comment).
//
// `old_group` carries no marker either: it is the group part of the owner-and-group string
// (`chown-core.c:171-173`), and chgrp's request only ever touches the group — so it is
// null exactly when the file's attributes were not read (`chown-core.c:399`, the
// `FTS_NOSTAT` fast path with no `-v`/`-c` and no `--from`).
define_schema! {
    pub CHGRP = "coreutils.chgrp" @ 1 {
        path       : Path [Free] "the operand or the walked path, spelled as the walk named it",
        old_group  : Str [Lookup] "the group it had (a name, else the number); null when its attributes were not read"
                                   ; platforms = UNIX,
        new_group  : Str [Free] "the group asked for, exactly as GNU's message spells it: the name as written, the decimal for a number; null when nothing was asked"
                                   ; platforms = UNIX,
        changed    : Bool [Free] "whether the group changed; null when the attempt failed or its result is unknown",
    }
}

/// The schema with the fields the arguments make present (spec card §4.1): `-v` or `-c`
/// makes all four present, nothing else does. There is no pushdown (card §4.3), so a
/// query never widens the mask.
pub fn with_present(report: bool) -> Result<Arc<Schema>, PlanError> {
    let names: &[&str] = if report {
        &["path", "old_group", "new_group", "changed"]
    } else {
        &[]
    };
    Ok(Arc::new(
        CHGRP::schema()
            .with_present(names)
            .map_err(PlanError::new)?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gvnix_applet_api::prelude::LogicalType;

    /// G3 item 3 / spec card §4: the field list, order, types, costs and platforms.
    #[test]
    fn the_schema_is_the_spec_card_table() {
        let s = CHGRP::schema();
        assert_eq!(s.id.to_string(), "coreutils.chgrp@1");
        let names: Vec<&str> = s.fields.iter().map(|f| f.path.as_ref()).collect();
        assert_eq!(names, ["path", "old_group", "new_group", "changed"]);
        let kinds: Vec<(LogicalType, FieldCost)> =
            s.fields.iter().map(|f| (f.ty, f.cost)).collect();
        assert_eq!(
            kinds,
            [
                (LogicalType::Path, FieldCost::Free),
                (LogicalType::Str, FieldCost::Lookup),
                (LogicalType::Str, FieldCost::Free),
                (LogicalType::Bool, FieldCost::Free),
            ]
        );
        for f in &s.fields {
            assert!(!f.doc.trim().is_empty(), "{}", f.path);
        }
        // card §4: the two group fields are UNIX-only, the other two every platform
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
        assert_eq!(CHGRP::PATH as usize, 0);
        assert_eq!(CHGRP::OLD_GROUP as usize, 1);
        assert_eq!(CHGRP::NEW_GROUP as usize, 2);
        assert_eq!(CHGRP::CHANGED as usize, 3);
        assert_eq!(s.field_id("old_group"), Some(CHGRP::OLD_GROUP));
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
            ["path", "old_group", "new_group", "changed"]
        );
        // the mask hides fields, never the field list
        assert_eq!(with_present(false).expect("s").fields.len(), 4);
    }
}
