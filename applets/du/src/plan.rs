//! `describe()`: the output schema and its presence mask (spec card §4, §4.1), the plan
//! lowering (§4.2) and what may be pushed into the stage (§4.3). Pure: no I/O.

use gvnix_applet_api::prelude::*;

pub fn describe(
    a: &crate::args::DuArgs,
    _input: &[Arc<Schema>],
    req: &Requirements,
    _ctx: &PlanCtx,
) -> Result<Described, PlanError> {
    Ok(Described {
        schema: crate::schema::schema(a, req.fields.as_deref())?,
        lowering: lowering(a),
        supports: Supports {
            // §4.3 "Projection: yes": which fields a consumer reads decides what `run()`
            // fills, and a field nothing reads (a `btime` no route asks for) is not even
            // put in the mask. `run()` follows the settled mask through `Output::schema()`.
            projection_pushdown: true,
            // §4.3 offers to let `depth` predicates prune the traversal. They cannot: every
            // row's `size` is the sum over the entries below it, so skipping the entries a
            // `depth` term would drop changes the rows the term keeps — 04 §2.2's first
            // rule ("rows computed from other rows must not change"). The same argument
            // covers `path`, `kind` and `size` terms: an excluded entry still contributes
            // to its parent's total, which is what GNU prints (`du.c:642-646`). So no
            // field is declared, and the query stage does the filtering after us.
            filter_pushdown: FilterSupport::None,
        },
        output: OutputKind::Rows,
    })
}

/// Spec card §4.2: `-t SIZE` lowers to a `size` comparison and `-d N` stays in the applet
/// because it changes the walk. `PlanFragment::Filter` needs an `Expr`, which
/// `gvnix-applet-api` does not re-export (only `filter_eq`/`filter_regex`/`aggregate_count`
/// are reachable, and neither compares numbers) — see `CONTRACT_REQUEST.md`. Until that is
/// answered the lowering is `opaque`, which is what the other source applets answer for a
/// flag they cannot express; nothing about the output changes, only that the planner cannot
/// see the filter.
fn lowering(a: &crate::args::DuArgs) -> PlanFragment {
    let _ = a.threshold;
    PlanFragment::opaque()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::DU;

    fn d(argv: &[&str], req: Requirements) -> Described {
        let a = crate::args::parse(&crate::args::matches_for(argv), &crate::args::ctx_for(argv))
            .expect("parse");
        describe(&a, &[], &req, &PlanCtx::default()).expect("describe")
    }

    /// The fields a mask publishes, in schema order — the order `present_names()` gives.
    const BASE: [&str; 5] = ["path", "size", "blocks", "depth", "kind"];

    #[test]
    fn every_argument_describes_rows_of_the_du_schema() {
        for argv in [
            &[] as &[&str],
            &["-a"],
            &["-s"],
            &["--inodes"],
            &["--time"],
            &["-b"],
            &["-x", "-l", "-L"],
            &["-d", "1"],
            &["-t", "10K"],
            &["--exclude=x"],
        ] {
            let g = d(argv, Requirements::default());
            assert_eq!(g.output, OutputKind::Rows, "{argv:?}");
            assert_eq!(g.schema.id.applet, "coreutils.du", "{argv:?}");
            assert!(
                g.supports.projection_pushdown,
                "§4.3: projection is offered ({argv:?})"
            );
            assert_eq!(g.supports.filter_pushdown, FilterSupport::None, "{argv:?}");
        }
    }

    /// §4.1, through `describe`: the mask is the flags' — and only `--time`, `--inodes`,
    /// `-b`/`--apparent-size` and `-c` add their field.
    #[test]
    fn the_mask_follows_the_activation_table() {
        for (argv, want) in [
            (&[][..], BASE.to_vec()),
            (
                &["-a", "-s", "-c"][..],
                [BASE.as_slice(), &["is_total"]][..].concat(),
            ),
            (
                &["--apparent-size"][..],
                ["path", "size", "apparent_size", "blocks", "depth", "kind"].to_vec(),
            ),
            (
                &["-b"][..],
                ["path", "size", "apparent_size", "blocks", "depth", "kind"].to_vec(),
            ),
            (
                &["--inodes"][..],
                ["path", "size", "blocks", "inodes", "depth", "kind"].to_vec(),
            ),
            (
                &["--time"][..],
                ["path", "size", "blocks", "depth", "kind", "mtime"].to_vec(),
            ),
            (
                &["--time=ctime"][..],
                ["path", "size", "blocks", "depth", "kind", "mtime"].to_vec(),
            ),
        ] {
            let g = d(argv, Requirements::default());
            assert_eq!(g.schema.present_names(), want, "{argv:?}");
        }
    }

    /// §4.3: `btime` is the field no argument activates — it appears exactly when the
    /// caller reads it (the card's routing showcase, `--out_Max='btime >= …'`).
    #[test]
    fn btime_appears_only_when_downstream_reads_it() {
        let base = d(&[], Requirements::default());
        assert!(!base.schema.is_present(DU::BTIME));
        let mut all: Vec<String> = base
            .schema
            .present_names()
            .iter()
            .map(|s| s.to_string())
            .collect();
        all.push("btime".to_string());
        let g = d(
            &[],
            Requirements {
                fields: Some(all),
                ..Default::default()
            },
        );
        assert!(g.schema.is_present(DU::BTIME));
        // and a request for a field the arguments cannot provide (`mtime` without --time)
        // narrows, never widens
        let g = d(
            &[],
            Requirements {
                fields: Some(vec!["mtime".to_string(), "size".to_string()]),
                ..Default::default()
            },
        );
        assert_eq!(g.schema.present_names(), ["size"]);
    }

    /// Being asked for the fields is not a reason to change the lowering or the support.
    #[test]
    fn the_lowering_is_opaque_for_every_argument() {
        for argv in [&[] as &[&str], &["-t", "10K"], &["-d", "1"], &["--inodes"]] {
            assert_eq!(
                d(argv, Requirements::default()).lowering,
                PlanFragment::Opaque,
                "{argv:?}"
            );
        }
    }

    /// `du` reads nothing: the input edge carries no rows for it (04 §2.2), and an
    /// upstream schema changes no answer.
    #[test]
    fn the_input_schemas_change_nothing() {
        let a = crate::args::parse(&crate::args::matches_for(&[]), &crate::args::ctx_for(&[]))
            .expect("parse");
        for input in [
            vec![],
            vec![Schema::text()],
            vec![crate::schema::DU.clone()],
        ] {
            let g = describe(&a, &input, &Requirements::default(), &PlanCtx::default())
                .expect("describe");
            assert_eq!(g.schema.present_names(), BASE);
        }
    }
}
