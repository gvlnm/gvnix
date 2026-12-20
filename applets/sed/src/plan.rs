//! Output schema and plan lowering (spec card §4). Pure: no I/O.

use crate::args::SedArgs;
use crate::compile::{Addr, Kind};
use gvnix_applet_api::prelude::*;

/// `sed -n '/re/p'` is `WHERE line REGEXP re` (spec card §4.2); everything else opaque.
pub fn lowering(a: &SedArgs) -> PlanFragment {
    let Some(p) = &a.program else {
        return PlanFragment::opaque();
    };
    if (a.quiet || p.quiet)
        && let [c] = &p.cmds[..]
        && matches!(c.kind, Kind::Print)
        && c.a2.is_none()
        && !c.neg
        && let Some(Addr::Re(re)) = &c.a1
        && let Some(r) = &re.0
        && a.in_place.is_none()
        && !a.null_data
    {
        return PlanFragment::filter_regex("line", r.translated());
    }
    PlanFragment::opaque()
}

pub fn describe(
    a: &SedArgs,
    _: &[Arc<Schema>],
    _: &Requirements,
    _: &PlanCtx,
) -> Result<Described, PlanError> {
    Ok(Described {
        schema: crate::schema::schema(),
        lowering: lowering(a),
        ..Described::text_transform()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn low(v: &[&str]) -> PlanFragment {
        let mut argv = vec!["sed"];
        argv.extend_from_slice(v);
        let m = crate::args::command().try_get_matches_from(argv).unwrap();
        lowering(&crate::args::parse(&m, &ParseCtx::default()).unwrap())
    }

    #[test]
    fn only_n_re_p_is_a_filter() {
        assert!(matches!(low(&["-n", "/a.b/p"]), PlanFragment::Filter(_)));
        assert!(!low(&["/a/p"]).reads_fields());
        assert!(!low(&["-n", "/a/p;p"]).reads_fields());
        assert!(!low(&["s/a/b/"]).reads_fields());
    }
}
