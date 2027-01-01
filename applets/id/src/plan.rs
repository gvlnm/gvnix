use gvnix_applet_api::prelude::*;

/// Output schema, presence mask, and plan lowering (spec card §4). Pure: no I/O.
///
/// The mask is §4.1 exactly: the default format makes all seven fields present, and
/// `-u`/`-g`/`-G` only the one they print, with its name field for `-n`. `-r` is not in
/// that table because it does not activate anything — it changes which id the same field
/// carries (`src/schema.rs`'s table, GNU's `id.c:431, 439`).
///
/// Card §4.2 says the lowering is `opaque`, and §4.3 projects: with `--select`/`--sql`
/// the fields asked for are added to the mask (every field of this schema can be computed
/// for any subject), and `run` reads the settled mask from the port. No filter pushdown:
/// there is no work before which a row's fields are known more cheaply — reading the ids
/// *is* the work.
pub fn describe(
    a: &crate::args::IdArgs,
    _: &[Arc<Schema>],
    req: &Requirements,
    _: &PlanCtx,
) -> Result<Described, PlanError> {
    let requested: Vec<&str> = req
        .fields
        .as_ref()
        .map(|v| v.iter().map(String::as_str).collect())
        .unwrap_or_default();
    Ok(Described::rows(crate::schema::with_present(
        &crate::schema::activated(a),
        &requested,
    )?)
    .lowering(PlanFragment::opaque())
    .supports(Supports {
        projection_pushdown: true,
        ..Default::default()
    })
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

    /// G3 item 3, spec card §4.1: the mask for each field-activating flag.
    #[test]
    fn the_mask_is_the_activation_table() {
        const ALL: [&str; 9] = [
            "uid",
            "user",
            "gid",
            "group",
            "groups",
            "euid",
            "egid",
            "euid_user",
            "egid_group",
        ];
        assert_eq!(present(&[]), ALL);
        assert_eq!(present(&["-a"]), ALL, "`-a` changes nothing");
        assert_eq!(present(&["root"]), ALL);
        assert_eq!(present(&["-u"]), ["uid"]);
        assert_eq!(present(&["-u", "-n"]), ["uid", "user"]);
        assert_eq!(present(&["-g"]), ["gid"]);
        assert_eq!(present(&["-g", "-n"]), ["gid", "group"]);
        assert_eq!(present(&["-G"]), ["groups"]);
        assert_eq!(
            present(&["-G", "-n"]),
            ["groups"],
            "the names are inside the list"
        );
        assert_eq!(present(&["-G", "-z"]), ["groups"]);
        assert_eq!(present(&["-u", "-r"]), ["uid"], "`-r` carries no field");
    }

    /// Card §4.2/§4.3: an opaque lowering, projection pushdown, no filter pushdown, rows.
    #[test]
    fn the_lowering_support_and_output_kind_are_the_cards() {
        for args in [&[][..], &["-u"][..], &["-Gn", "root"][..]] {
            let x = d(args, None);
            assert_eq!(x.schema.id.to_string(), "coreutils.id@1", "{args:?}");
            assert_eq!(x.schema.fields.len(), 9, "{args:?}");
            assert_eq!(x.lowering, PlanFragment::Opaque, "{args:?}");
            assert!(x.supports.projection_pushdown, "{args:?}");
            assert_eq!(x.supports.filter_pushdown, FilterSupport::None, "{args:?}");
            assert_eq!(x.output, OutputKind::Rows, "{args:?}");
        }
    }

    /// A query adds fields to the mask; the ones the arguments print stay in it, because
    /// the text of this stage's rows is what they ask for (04 §2.2).
    #[test]
    fn a_request_widens_the_mask_but_does_not_replace_it() {
        assert_eq!(
            d(&["-u"], Some(&["groups"])).schema.present_names(),
            ["uid", "groups"]
        );
        assert_eq!(
            d(&["-u", "-n"], Some(&["uid"])).schema.present_names(),
            ["uid", "user"]
        );
        // a name this schema does not have is the core's to report, not ours
        assert_eq!(d(&["-u"], Some(&["nope"])).schema.present_names(), ["uid"]);
        // the default format already has every field
        assert_eq!(d(&[], Some(&["uid"])).schema.present_names().len(), 9);
    }

    /// `id` reads no port (card: no input ports), so an announced input schema changes
    /// nothing.
    #[test]
    fn input_schemas_are_ignored() {
        let a = crate::args::parse_args(&["-u"]);
        for input in [
            vec![],
            vec![Schema::text()],
            vec![crate::schema::ID::schema()],
        ] {
            let x = describe(&a, &input, &Requirements::default(), &PlanCtx::default())
                .expect("describe");
            assert_eq!(x.schema.present_names(), ["uid"]);
        }
    }
}
