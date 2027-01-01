use gvnix_applet_api::prelude::*;

/// Output schema, presence mask, and plan lowering (spec card §4). Pure: no I/O.
///
/// The mask is §4.1 exactly: `groups` alone without an operand (GNU prints no `user :`
/// prefix, `groups.c:99-110`), `user` and `groups` with one. Card §4.2 says the lowering
/// is `opaque`, and §4.3 lists no pushdown: with `--select`/`--sql` the settled mask is
/// the query's field list and no others (04 §2.2, the G12 note of 0.1.0 — `run` reads the
/// settled mask from the port and computes nothing it does not carry), and without one it
/// is the §4.1 activation table. No filter pushdown: there is no work before which a
/// row's fields are known more cheaply — reading the group list *is* the work.
pub fn describe(
    a: &crate::args::GroupsArgs,
    _: &[Arc<Schema>],
    req: &Requirements,
    _: &PlanCtx,
) -> Result<Described, PlanError> {
    Ok(Described::rows(crate::schema::settled(a, req)?)
        .lowering(PlanFragment::opaque())
        .supports(Supports::default())
        .build())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(args: &[&str], req: Option<&[&str]>) -> Described {
        let a = crate::args::parse_args(args);
        describe(
            &a,
            &[],
            &Requirements {
                fields: req.map(|v| v.iter().map(|s| s.to_string()).collect()),
                filters: Vec::new(),
                ..Default::default()
            },
            &PlanCtx::default(),
        )
        .expect("describe")
    }

    fn present(args: &[&str]) -> Vec<String> {
        d(args, None)
            .schema
            .present_names()
            .into_iter()
            .map(str::to_string)
            .collect()
    }

    /// G3 item 3, spec card §4.1: the mask for each form of the arguments.
    #[test]
    fn the_mask_is_the_activation_table() {
        assert_eq!(present(&[]), ["groups"]);
        assert_eq!(present(&["--"]), ["groups"]);
        assert_eq!(present(&["root"]), ["user", "groups"]);
        assert_eq!(present(&["root", "ubuntu"]), ["user", "groups"]);
    }

    /// Card §4.2/§4.3: an opaque lowering, no pushdown, rows.
    #[test]
    fn the_lowering_support_and_output_kind_are_the_cards() {
        for args in [&[][..], &["root"][..], &["a", "b"][..]] {
            let x = d(args, None);
            assert_eq!(x.schema.id.to_string(), "coreutils.groups@1", "{args:?}");
            assert_eq!(x.schema.fields.len(), 2, "{args:?}");
            assert_eq!(x.lowering, PlanFragment::Opaque, "{args:?}");
            assert!(!x.supports.projection_pushdown, "{args:?}");
            assert_eq!(x.supports.filter_pushdown, FilterSupport::None, "{args:?}");
            assert_eq!(x.output, OutputKind::Rows, "{args:?}");
        }
    }

    /// 04 §2.2 and the G12 note of 0.1.0: with a query the settled mask is its field
    /// list and no others, so `run` computes nothing the query leaves out; without one
    /// it is the activation table. A name this schema does not have is the core's to
    /// report, not ours.
    #[test]
    fn a_query_is_the_mask_and_nothing_else() {
        assert_eq!(
            d(&["root"], Some(&["user"])).schema.present_names(),
            ["user"]
        );
        assert_eq!(d(&[], Some(&["user"])).schema.present_names(), ["user"]);
        assert_eq!(
            d(&["root"], Some(&["groups"])).schema.present_names(),
            ["groups"]
        );
        assert_eq!(
            d(&["root"], Some(&["nope"])).schema.present_names(),
            Vec::<&str>::new()
        );
        // no request: §4.1
        assert_eq!(d(&[], None).schema.present_names(), ["groups"]);
        assert_eq!(
            d(&["root"], None).schema.present_names(),
            ["user", "groups"]
        );
    }

    /// `groups` reads no port (card: no input ports), so an announced input schema changes
    /// nothing.
    #[test]
    fn input_schemas_are_ignored() {
        let a = crate::args::parse_args(&[]);
        for input in [
            vec![],
            vec![Schema::text()],
            vec![crate::schema::GROUPS::schema()],
        ] {
            let x = describe(&a, &input, &Requirements::default(), &PlanCtx::default())
                .expect("describe");
            assert_eq!(x.schema.present_names(), ["groups"]);
        }
    }
}
