use gvnix_applet_api::prelude::*;

// The output schema (spec card §4), in the card's order (append-only), with `id`'s names.
//
// One row per subject: the current process when there is no USERNAME operand, and each
// USERNAME operand that resolved (`src/run.rs`). The two fields are the card's table:
//
// | field    | the value it carries |
//|---|---|
//| `user`   | the operand as typed — the name the line starts with (`groups.c:120`:
//            `printf ("%s : ", argv[optind])`); null when the operand resolved to a user
//            whose name the look-up did not echo. Absent without an operand (`groups.c:99-110`
//            prints no line prefix at all). |
//| `groups` | the group list of the subject, in GNU's order: the real gid, the effective gid
//            when it differs, then the `getgroups()`/`getgrouplist` list without those two
//            (`src/group-list.c:49-83`); each element a map of the group id and its name. |
//
// A `groups` element is a `Value::Map` keyed **by position**: 0 is the group id and 1 the
// name (the constants below). The text formats spell a map key as the name of the field's
// [`FieldDef::keys`] entry at that position (api-0.57/0.60, `crates/gvnix-formats/src/json.rs`),
// and `Schema::producer` would give this schema's `groups` field the keys `user`/`groups` —
// this schema's own two fields — which would print the id under the name `user`. The card's
// two-field schema has no `gid`/`group` field to borrow, so [`key_defs`] names the two
// positions the way `id`'s schema names its own (`id/src/schema.rs`: "a map keyed by this
// schema's own `gid` and `group` field ids"), and [`row_schema`] attaches them to the field.
// `--emit jsonl` therefore writes `{"gid":0,"group":"root"}`, exactly the shape `id` writes.
define_schema! {
    pub GROUPS = "coreutils.groups" @ 1 {
        user   : Str  [Lookup] "the USERNAME operand this row reports, as typed; absent without one" ; platforms = UNIX,
        groups : List [Lookup] "the group list of the subject, in GNU's order; each element a map of the group id and its name" ; platforms = UNIX,
    }
}

/// The map key of a `groups` element's group id (`src/run.rs` writes it, `src/text.rs`
/// reads it; the JSON name comes from [`key_defs`]).
pub const MAP_GID: FieldId = 0;
/// The map key of a `groups` element's name: `Value::Null` when the group database has
/// none, which is what the text prints as the number (`group-list.c:88-113`).
pub const MAP_NAME: FieldId = 1;

/// The field definitions that name the two map positions, for the `groups` field's
/// [`FieldDef::keys`] (api-0.60): what a text format writes a key as.
fn key_defs() -> Arc<[gvnix_applet_api::__private::FieldDef]> {
    use gvnix_applet_api::__private::FieldDef;
    Arc::from(vec![
        FieldDef::new(
            "gid",
            LogicalType::U64,
            FieldCost::Lookup,
            "the group id of the element",
        )
        .platforms(PlatformSet::UNIX),
        FieldDef::new(
            "group",
            LogicalType::Str,
            FieldCost::Lookup,
            "the group's name, null when the database has none",
        )
        .platforms(PlatformSet::UNIX),
    ])
}

/// The producer schema of this applet, with the `groups` field's keys named (the schema
/// `describe` publishes and the rows are written under).
pub fn row_schema() -> Arc<Schema> {
    use std::sync::OnceLock;
    static S: OnceLock<Arc<Schema>> = OnceLock::new();
    S.get_or_init(|| {
        let mut s: Schema = GROUPS::schema().as_ref().clone();
        s.fields[GROUPS::GROUPS as usize].keys = Some(key_defs());
        Arc::new(s)
    })
    .clone()
}

/// The fields the arguments make present (spec card §4.1): `groups` alone without an
/// operand, `user` and `groups` with one.
pub fn activated(a: &crate::args::GroupsArgs) -> Vec<&'static str> {
    if a.operands.is_empty() {
        vec!["groups"]
    } else {
        vec!["user", "groups"]
    }
}

/// The settled mask of these arguments (spec card §4.1, 04 §2.2). Without requirements
/// it is the activation table. A query's field list (`Some`) **is** the mask: the fields
/// it names that this schema knows, and no others — a field the query leaves out is not
/// computed, which is what `run`'s look-ups gate on (the G12 note of 0.1.0). A query
/// that reads a field this stage does not compute is the core's plan-time error to
/// report, so an unknown name here changes nothing.
pub fn settled(a: &crate::args::GroupsArgs, req: &Requirements) -> Result<Arc<Schema>, PlanError> {
    let names: Vec<&str> = match req.fields.as_ref() {
        None => activated(a),
        Some(list) => list
            .iter()
            .map(String::as_str)
            .filter(|f| row_schema().field_id(f).is_some())
            .collect(),
    };
    Ok(Arc::new(
        row_schema().with_present(&names).map_err(PlanError::new)?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// G3 item 3 / spec card §4: the field list, order, types, costs and platforms.
    #[test]
    fn the_schema_is_the_spec_card_table() {
        let s = row_schema();
        assert_eq!(s.id.to_string(), "coreutils.groups@1");
        let names: Vec<&str> = s.fields.iter().map(|f| f.path.as_ref()).collect();
        assert_eq!(names, ["user", "groups"]);
        let kinds: Vec<(LogicalType, FieldCost)> =
            s.fields.iter().map(|f| (f.ty, f.cost)).collect();
        assert_eq!(
            kinds,
            [
                (LogicalType::Str, FieldCost::Lookup),
                (LogicalType::List, FieldCost::Lookup),
            ]
        );
        for f in &s.fields {
            assert!(!f.doc.trim().is_empty(), "{}", f.path);
            // card §4: every field is UNIX-only (the applet is UNIX-only, §6)
            assert_eq!(f.platforms, PlatformSet::UNIX, "{}", f.path);
        }
        assert_eq!(GROUPS::USER as usize, 0);
        assert_eq!(GROUPS::GROUPS as usize, 1);
        // the `groups` field's keys name the two map positions (the schema.rs note above)
        let keys = s.fields[GROUPS::GROUPS as usize]
            .keys
            .as_deref()
            .expect("keys");
        let key_names: Vec<&str> = keys.iter().map(|f| f.path.as_ref()).collect();
        assert_eq!(key_names, ["gid", "group"]);
    }

    /// Spec card §4.1: the activation table, both rows.
    #[test]
    fn the_activation_table() {
        let a = |args: &[&str]| crate::args::parse_args(args);
        assert_eq!(activated(&a(&[])), ["groups"]);
        assert_eq!(activated(&a(&["--"])), ["groups"]);
        assert_eq!(activated(&a(&["root"])), ["user", "groups"]);
        assert_eq!(activated(&a(&["root", "ubuntu"])), ["user", "groups"]);
    }

    /// 04 §2.2 and the G12 note of 0.1.0: a query's field list is the mask — exactly the
    /// fields it names that this schema knows, so `--select user` settles `user` alone
    /// and `run` computes nothing else. Unknown names are the core's to report.
    #[test]
    fn a_query_is_the_mask_and_nothing_else() {
        let req = |fields: Option<&[&str]>| Requirements {
            fields: fields.map(|v| v.iter().map(|s| (*s).to_string()).collect()),
            filters: Vec::new(),
            ..Default::default()
        };
        let a = |args: &[&str]| crate::args::parse_args(args);
        // no query: the activation table
        assert_eq!(
            settled(&a(&[]), &req(None)).expect("s").present_names(),
            ["groups"]
        );
        assert_eq!(
            settled(&a(&["root"]), &req(None))
                .expect("s")
                .present_names(),
            ["user", "groups"]
        );
        // a query narrows to what it names
        assert_eq!(
            settled(&a(&["root"]), &req(Some(&["user"])))
                .expect("s")
                .present_names(),
            ["user"]
        );
        assert_eq!(
            settled(&a(&[]), &req(Some(&["user"])))
                .expect("s")
                .present_names(),
            ["user"]
        );
        assert_eq!(
            settled(&a(&["root"]), &req(Some(&["groups"])))
                .expect("s")
                .present_names(),
            ["groups"]
        );
        // an unknown name changes nothing (the core reports it)
        assert_eq!(
            settled(&a(&["root"]), &req(Some(&["nope", "user"])))
                .expect("s")
                .present_names(),
            ["user"]
        );
        // the mask hides fields, never the field list
        let s = settled(&a(&["root"]), &req(Some(&["user"]))).expect("s");
        assert_eq!(s.fields.len(), 2);
    }
}
