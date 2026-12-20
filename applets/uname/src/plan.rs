use crate::args::UnameArgs;
use crate::schema::Field;
use gvnix_applet_api::prelude::*;

/// Output schema, presence mask, and plan lowering (spec card §4). Pure: no I/O.
///
/// `uname` is a source: it reads no input, and no argument of it maps to a plan operation,
/// so the lowering is `opaque` (§4.2). The mask is spec card §4.1: the default is
/// `kernel_name`, each flag adds its own field, `-a` adds all of them, and projection
/// pushdown (§4.3) adds every `uname` field a query names — every field comes from the one
/// `uname(2)` call, so computing one more costs nothing. The **text** stays what the flags
/// select (`text.rs`); only the rows carry the extra fields.
pub fn describe(
    a: &UnameArgs,
    _: &[Arc<Schema>],
    req: &Requirements,
    _: &PlanCtx,
) -> Result<Described, PlanError> {
    // `--help`/`--version`: GNU prints its own text and exits — no row, and the bytes are
    // the applet's, so they go out as text like `cat`'s do.
    if a.display.is_some() {
        return Ok(Described {
            schema: Schema::text(),
            lowering: PlanFragment::opaque(),
            supports: Supports::default(),
            output: OutputKind::Bytes,
        });
    }
    Ok(
        Described::rows(crate::schema::with_present(&present_fields(a, req))?)
            .lowering(PlanFragment::opaque())
            .supports(Supports {
                projection_pushdown: true,
                // Every field of this schema comes from the one `uname(2)` call: there is
                // no work before a row to skip, so no `WHERE` term can be applied early.
                filter_pushdown: FilterSupport::None,
            })
            .build(),
    )
}

/// The fields this invocation makes present, in schema order (spec card §4.1): the flags'
/// fields plus everything `req.fields` asks for — a field named by `--sql`, `--select`, a
/// route or an `--emit 'fmt:…'` template is computed too (04 §2.2, applets/USAGE.md §1).
/// Names this schema does not have are left out: the core reports those, not the applet.
pub fn present_fields(a: &UnameArgs, req: &Requirements) -> Vec<&'static Field> {
    let mut fields = crate::schema::selected(&a.opts);
    for name in req.fields.iter().flatten() {
        if let Some(f) = crate::schema::ORDER
            .iter()
            .find(|f| f.name == name.as_str())
            && !fields.iter().any(|g| g.id == f.id)
        {
            fields.push(f);
        }
    }
    // The mask is always in schema order, whatever order the names came in.
    fields.sort_by_key(|f| f.id);
    fields
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::UNAME;

    fn d_with(args: &[&str], req: &Requirements) -> Described {
        let a = crate::args::parse(&crate::args::matches_for(args), &crate::args::ctx_for(args))
            .expect("parse");
        describe(&a, &[], req, &PlanCtx::default()).expect("describe")
    }

    fn d(args: &[&str]) -> Described {
        d_with(args, &Requirements::default())
    }

    /// The mask of `args` when a query asks for `fields` (pushdown, spec card §4.3).
    fn present_with(args: &[&str], fields: &[&str]) -> Vec<String> {
        let req = Requirements {
            fields: Some(fields.iter().map(|f| f.to_string()).collect()),
            ..Default::default()
        };
        d_with(args, &req)
            .schema
            .present_names()
            .into_iter()
            .map(str::to_string)
            .collect()
    }

    fn present(args: &[&str]) -> Vec<String> {
        d(args)
            .schema
            .present_names()
            .into_iter()
            .map(str::to_string)
            .collect()
    }

    /// G3 item 3, spec card §4.1: the mask for each field-activating flag.
    #[test]
    fn the_mask_is_the_spec_cards_activation_table() {
        assert_eq!(present(&[]), ["kernel_name"], "default");
        for (flag, field) in [
            ("-s", "kernel_name"),
            ("--kernel-name", "kernel_name"),
            ("--sysname", "kernel_name"),
            ("-n", "nodename"),
            ("-r", "kernel_release"),
            ("-v", "kernel_version"),
            ("-m", "machine"),
            ("-p", "processor"),
            ("-i", "hardware_platform"),
            ("-o", "operating_system"),
        ] {
            assert_eq!(present(&[flag]), [field], "{flag}");
        }
        assert_eq!(
            present(&["-a"]),
            [
                "kernel_name",
                "nodename",
                "kernel_release",
                "kernel_version",
                "machine",
                "processor",
                "hardware_platform",
                "operating_system"
            ],
            "-a: all fields"
        );
        // combined and repeated flags add up; the order is always the schema order
        assert_eq!(
            present(&["-mrs"]),
            ["kernel_name", "kernel_release", "machine"]
        );
        assert_eq!(
            present(&["-srm"]),
            ["kernel_name", "kernel_release", "machine"]
        );
        assert_eq!(
            present(&["-n", "-n", "-o"]),
            ["nodename", "operating_system"]
        );
        assert_eq!(present(&["-a", "-m"]), present(&["-a"]));
    }

    /// Spec card §4: the schema itself, whatever the mask.
    #[test]
    fn the_schema_is_coreutils_uname_1() {
        let s = d(&["-a"]).schema;
        assert_eq!(s.id.to_string(), "coreutils.uname@1");
        assert_eq!(s.fields.len(), 8);
        assert_eq!(
            s.field_id("hardware_platform"),
            Some(UNAME::HARDWARE_PLATFORM)
        );
        let full = d(&[]).schema;
        assert_eq!(
            full.fields.len(),
            8,
            "the mask hides fields, never the list"
        );
    }

    /// Spec card §4.2/§4.3: no plan operation, projection pushdown and no filter
    /// pushdown; the output is rows (§4).
    #[test]
    fn lowering_is_opaque_and_only_projection_is_pushed_down() {
        let supports = Supports {
            projection_pushdown: true,
            filter_pushdown: FilterSupport::None,
        };
        for args in [&[][..], &["-a"][..], &["-mrs"][..], &["-p", "-i"][..]] {
            let x = d(args);
            assert_eq!(x.lowering, PlanFragment::Opaque, "{args:?}");
            assert_eq!(x.supports, supports, "{args:?}");
            assert_eq!(x.output, OutputKind::Rows, "{args:?}");
        }
    }

    /// Spec card §4.1 last row, §4.3: a field a query names is present without its flag.
    /// Every value comes from the same `uname(2)` call, so it costs nothing.
    #[test]
    fn a_field_a_query_names_is_computed_too() {
        assert_eq!(
            present_with(&[], &["nodename"]),
            ["kernel_name", "nodename"]
        );
        assert_eq!(
            present_with(&["-m"], &["nodename"]),
            ["nodename", "machine"]
        );
        assert_eq!(
            present_with(&["-mrs"], &["operating_system", "nodename"]),
            [
                "kernel_name",
                "nodename",
                "kernel_release",
                "machine",
                "operating_system"
            ],
            "the mask is in schema order, not in the order the names were asked for"
        );
        // a name this schema does not have is the core's to report (04 §2.2), never an
        // error here and never a field of its own
        assert_eq!(present_with(&["-s"], &["nope", "line"]), ["kernel_name"]);
        assert_eq!(present_with(&["-m"], &["machine", "machine"]), ["machine"]);
        // `-a` already computes everything, so pushdown adds nothing
        assert_eq!(present_with(&["-a"], &["nodename"]), present(&["-a"]));
        // an empty request changes nothing
        assert_eq!(present_with(&["-mrs"], &[]), present(&["-mrs"]));
    }

    /// `--help`/`--version`: GNU's text, not rows.
    #[test]
    fn help_and_version_describe_as_text() {
        for args in [&["--help"][..], &["--version"][..]] {
            let x = d(args);
            assert_eq!(x.schema.id.applet, "gvnix.text", "{args:?}");
            assert_eq!(x.output, OutputKind::Bytes, "{args:?}");
            assert_eq!(x.lowering, PlanFragment::Opaque, "{args:?}");
        }
    }

    /// `uname` is a source: an announced input schema changes nothing, and a projection
    /// request can only add fields to an `-a` mask that already holds all eight.
    #[test]
    fn ignores_input_schemas_and_widens_requirements() {
        let a = crate::args::parse(
            &crate::args::matches_for(&["-a"]),
            &crate::args::ctx_for(&["-a"]),
        )
        .expect("parse");
        for input in [
            vec![],
            vec![Schema::text()],
            vec![Schema::err()],
            vec![UNAME::schema(), Schema::text()],
        ] {
            for fields in [
                None,
                Some(vec!["kernel_name".to_string()]),
                Some(vec!["nodename".to_string(), "machine".to_string()]),
            ] {
                let x = describe(
                    &a,
                    &input,
                    &Requirements {
                        fields: fields.clone(),
                        ..Default::default()
                    },
                    &PlanCtx::default(),
                )
                .expect("describe");
                assert_eq!(x.schema.present_names().len(), 8);
            }
        }
    }
}
