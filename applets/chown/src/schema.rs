use gvnix_applet_api::prelude::*;

// The output schema (spec card §4), in the card's order (append-only).
//
// What `chown -v`/`-c` prints for one file is `describe_change` choosing a format from
// four things (`src/chown-core.c:151-199`): whether the request asked for an owner,
// whether it asked for a group, the owner the file had, and what came of the call. The
// card gives four fields, and three of them carry it as follows; `src/text.rs` renders
// exactly this table and `USAGE.md` documents it. The first two columns are the row, the
// third is what the request said (`text::Parts`, from the arguments — see below).
//
// | the row                                       | the request          | GNU's `describe_change` |
// |---|---|---|
// | `changed: true`, both texts                    | owner and/or group   | `changed … from old to new` |
// | `changed: false`, both texts                   | owner and/or group   | `ownership of X retained as old` |
// | `changed: null`, both texts                    | owner and/or group   | `failed to change … from old to new` |
// | `changed: null`, `old_owner` null              | owner and/or group   | `failed to change … to new` |
// | `changed: false`, `new_owner` null             | neither part         | `ownership of X retained` |
// | `changed: false`, `old_owner` null, `new_owner` set | any           | a link the call did not apply |
// | either of the two `… group of …` forms        | the group only       | (below, and only the request says so) |
//
// The two text fields are the strings GNU builds as `spec` and `old_spec`
// (`chown-core.c:120-137` `user_group_str`, used at 168-170 and 503-508): the owner part
// and the group part joined with `:`, each part left out when the request does not touch
// it. So the *shape* of `new_owner` is also the shape of the request:
//
// | `new_owner`                | what was asked for |
// |---|---|
// | `OWNER`                    | the owner only |
// | `OWNER:GROUP`              | owner and group |
// | `:GROUP`                   | the group, named; the owner stays, but GNU's wording is the owner-including one (`chown.c:294-299`) |
// | `GROUP`                    | the group only, as a number — the same string as the first row |
// | `null`                     | nothing (the spec was `:`, `.`, or empty) |
//
// That last collision is not a defect to work around but the reference's own text: GNU
// picks the wording from the **request**, not from the file — `describe_change` tests
// `user ?` and `group ?` (`chown-core.c:176-196`) where those are `new_usr`/`new_grp`
// (`chown-core.c:503-508`), the same two values for every file of a run. So
// `chown -v :4 f` prints `changed group of 'f' from staff to 4` and `chown -v 4 f`
// prints `changed ownership of 'f' from alice to 4`, with the same `new_owner` in the row
// and different lines: which part was asked for is a property of the run, and
// `text::parts_of_request` reads it from the arguments, which is what
// `AppletImpl::text_formatter` is given (04 §9). A field of the row cannot carry it, and
// the schema is append-only after the merge, so a marker here would be a string GNU never
// prints, inventing a difference of its own.
//
// `old_owner` carries no marker either: which parts it names follows from what the request
// touched (`chown-core.c:171-173`: `user ? old_user : nullptr`).
define_schema! {
    pub CHOWN = "coreutils.chown" @ 1 {
        path      : Path [Free] "the file, spelled as its operand or the walk named it",
        old_owner : Str [Lookup] "the owner it had, part by part as the request touches them; null when its attributes were not read"
                                   ; platforms = UNIX,
        new_owner : Str [Free] "the owner asked for, exactly as GNU's message spells it: USER[:GROUP], or a bare number when only a group was asked for by number; null when nothing was asked"
                                   ; platforms = UNIX,
        changed   : Bool [Free] "whether the ownership changed; null when the attempt failed or its result is unknown",
    }
}

/// The schema with the fields the arguments make present (spec card §4.1): `-v` or `-c`
/// makes all four present, nothing else does. There is no pushdown (card §4.3), so a
/// query never widens the mask.
pub fn with_present(report: bool) -> Result<Arc<Schema>, PlanError> {
    let names: &[&str] = if report {
        &["path", "old_owner", "new_owner", "changed"]
    } else {
        &[]
    };
    Ok(Arc::new(
        CHOWN::schema()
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
        let s = CHOWN::schema();
        assert_eq!(s.id.to_string(), "coreutils.chown@1");
        let names: Vec<&str> = s.fields.iter().map(|f| f.path.as_ref()).collect();
        assert_eq!(names, ["path", "old_owner", "new_owner", "changed"]);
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
        // card §4: the two owner fields are UNIX-only, the other two every platform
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
        assert_eq!(CHOWN::PATH as usize, 0);
        assert_eq!(CHOWN::OLD_OWNER as usize, 1);
        assert_eq!(CHOWN::NEW_OWNER as usize, 2);
        assert_eq!(CHOWN::CHANGED as usize, 3);
        assert_eq!(s.field_id("old_owner"), Some(CHOWN::OLD_OWNER));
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
            ["path", "old_owner", "new_owner", "changed"]
        );
        // the mask hides fields, never the field list
        assert_eq!(with_present(false).expect("s").fields.len(), 4);
    }
}
