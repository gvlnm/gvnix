//! Output schema, presence mask and plan lowering (spec card §4). Pure: no I/O.

use std::sync::Arc;

use crate::args::PingArgs;
use gvnix_applet_api::prelude::*;

/// The rows are `net.ping@1` (§4), every field present (§4.1). The plan is always
/// opaque: `-c N` is not a limit on the source — N probes are N probe rows **plus**
/// the summary row, timeout rows for probes whose wait expires, and with a `-w`
/// deadline more probes than N may go out (review round 1, should-fix 12). `--sql`
/// sees the rows, and a `WHERE status = 'timeout'` filter does not change what is
/// sent. No pushdown (§4.3).
pub fn describe(
    a: &PingArgs,
    _: &[Arc<Schema>],
    _: &Requirements,
    _: &PlanCtx,
) -> Result<Described, PlanError> {
    Ok(Described::rows(crate::schema::schema())
        .lowering(lowering(a))
        .supports(Supports {
            projection_pushdown: true,
            filter_pushdown: FilterSupport::None,
        })
        .build())
}

/// The plan is opaque whatever the args: the applet owns its stream (spec card §2),
/// and `-c N` counts probes, not rows (should-fix 12: N probes + the summary +
/// anything else the run emits, so a row limit would be wrong).
fn lowering(_a: &PingArgs) -> PlanFragment {
    PlanFragment::opaque()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args;

    fn args_for(argv: &[&str]) -> PingArgs {
        let m =
            args::command().get_matches_from(std::iter::once("ping").chain(argv.iter().copied()));
        args::parse(&m, &ParseCtx::default()).expect("parse")
    }

    #[test]
    fn the_schema_is_net_ping_1() {
        let a = args_for(&["db"]);
        let d = describe(&a, &[], &Requirements::default(), &PlanCtx::default()).unwrap();
        let s = d.schema;
        assert_eq!(s.id.applet.as_ref(), "net.ping");
        assert_eq!(s.id.version.as_ref(), "1");
        assert!(s.present.iter().all(|p| *p));
    }

    #[test]
    fn no_pushdown_beyond_projection() {
        let a = args_for(&["db"]);
        let d = describe(&a, &[], &Requirements::default(), &PlanCtx::default()).unwrap();
        assert_eq!(d.supports.filter_pushdown, FilterSupport::None);
        assert!(d.supports.projection_pushdown);
    }

    #[test]
    fn the_plan_is_opaque_whatever_the_count() {
        // `-c N` counts probes, not rows: N probes + the summary + timeout rows means
        // a `limit(N)` fragment would drop rows (review round 1, should-fix 12).
        let a = args_for(&["-c", "3", "db"]);
        let d = describe(&a, &[], &Requirements::default(), &PlanCtx::default()).unwrap();
        assert_eq!(d.lowering, PlanFragment::Opaque);
        let a = args_for(&["db"]);
        let d = describe(&a, &[], &Requirements::default(), &PlanCtx::default()).unwrap();
        assert_eq!(d.lowering, PlanFragment::Opaque);
    }
}
