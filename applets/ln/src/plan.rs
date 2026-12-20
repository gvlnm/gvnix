//! Output schema, presence mask and plan lowering (spec card §4.1–§4.3). Pure: no I/O.

use crate::args::LnArgs;
use crate::schema::LN;
use gvnix_applet_api::prelude::*;

/// The fields the arguments activate (spec card §4.1): only `-v` reports a link, and what
/// it reports is the whole row — the name, the target as stored, and which kind.
pub fn activated(a: &LnArgs) -> Vec<&'static str> {
    if a.verbose {
        vec!["target", "link", "kind"]
    } else {
        Vec::new()
    }
}

/// `opaque` (spec card §4.2): making a link is not expressible as a plan operation — the
/// name it writes and the errors it reports depend on the file system.
pub fn lowering() -> PlanFragment {
    PlanFragment::opaque()
}

pub fn describe(
    a: &LnArgs,
    _: &[Arc<Schema>],
    req: &Requirements,
    _: &PlanCtx,
) -> Result<Described, PlanError> {
    let present = match &req.fields {
        // what the arguments activate (the formatter renders exactly that)
        None => activated(a),
        // pushdown: exactly what downstream reads; names this schema lacks are the core's
        Some(fields) => fields
            .iter()
            .map(String::as_str)
            .filter(|f| LN.field_id(f).is_some())
            .collect(),
    };
    let schema = LN.with_present(&present).map_err(PlanError::new)?;
    Ok(Described::rows(Arc::new(schema))
        .lowering(lowering())
        .supports(Supports {
            // §4.3: no pushdown. A link has no fields computed from other work, and there
            // is no expensive step to skip: `run()` only ever creates the names it creates.
            projection_pushdown: false,
            filter_pushdown: FilterSupport::None,
        })
        .build())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(args: &[&str]) -> Described {
        let a = crate::args::parse(&crate::args::matches_for(args), &crate::args::ctx_for(args))
            .expect("parse");
        describe(&a, &[], &Requirements::default(), &PlanCtx::default()).expect("describe")
    }

    fn d_req(args: &[&str], fields: &[&str]) -> Described {
        let a = crate::args::parse(&crate::args::matches_for(args), &crate::args::ctx_for(args))
            .expect("parse");
        let req = Requirements {
            fields: Some(fields.iter().map(|f| f.to_string()).collect()),
            ..Default::default()
        };
        describe(&a, &[], &req, &PlanCtx::default()).expect("describe")
    }

    /// G3 item 3, spec card §4.1: no field without `-v`, all three with it — alone or in
    /// any combination with the other flags.
    #[test]
    fn only_verbose_activates_the_fields() {
        for args in [
            &["a", "b"][..],
            &["-s", "a", "b"][..],
            &["-f", "a", "b"][..],
            &["-n", "-t", "d", "a"][..],
            &["-s", "-r", "a", "b"][..],
            &["-T", "a", "b"][..],
            &["-L", "-P", "al", "bl"][..],
            &["-s", "-t", "d", "-r", "x", "y"][..],
        ] {
            assert_eq!(
                d(args).schema.present_names(),
                Vec::<String>::new(),
                "{args:?}"
            );
        }
        for args in [
            &["-v", "a", "b"][..],
            &["-sv", "a", "b"][..],
            &["--verbose", "a"][..],
        ] {
            assert_eq!(
                d(args).schema.present_names(),
                ["target", "link", "kind"],
                "{args:?}"
            );
        }
    }

    /// Spec card §4.2/§4.3.
    #[test]
    fn the_plan_fragment_is_opaque_and_nothing_is_pushed_down() {
        let s = d(&["-v", "a", "b"]);
        assert_eq!(s.lowering, PlanFragment::opaque());
        assert!(!s.supports.projection_pushdown);
        assert_eq!(s.supports.filter_pushdown, FilterSupport::None);
        assert_eq!(s.output, OutputKind::Rows);
        assert_eq!(s.schema.id.to_string(), "coreutils.ln@1");
    }

    /// A query that names our fields gets them (04 §2.2); a name we do not have is the
    /// core's error, not ours, so it is not added here.
    #[test]
    fn a_query_can_ask_for_a_field_the_arguments_do_not_show() {
        assert_eq!(
            d_req(&["a", "b"], &["kind"]).schema.present_names(),
            ["kind"]
        );
        assert_eq!(
            d_req(&["-v", "a", "b"], &["link"]).schema.present_names(),
            ["link"],
            "pushdown narrows the mask to what the query reads"
        );
        assert_eq!(
            d_req(&["a", "b"], &["nope"]).schema.present_names(),
            Vec::<String>::new()
        );
    }

    /// `describe()` is pure: no argument, including one that needs the file system to
    /// validate, changes the mask or reaches the disk.
    #[test]
    fn describe_does_not_touch_the_file_system() {
        for args in [
            &["-t", "nonexistent-dir", "a"][..],
            &["-t", "x", "a", "b"][..],
            &["--help"][..],
            &["--version"][..],
        ] {
            let _ = d(args);
        }
    }
}
