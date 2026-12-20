use crate::args::FreeArgs;
use gvnix_applet_api::prelude::*;

/// Output schema, presence mask, and plan lowering (spec card §4). Pure: no I/O.
///
/// The rows are `gvnix.free@1`, the lowering opaque (spec card §4.2), no pushdown (§4.3).
/// The mask (§4.1): kind, total, used, free always; shared, buff_cache, available on the
/// `Mem:` row (always printed); buffers and cache with `-w`, where the one buff/cache
/// column becomes two.
pub fn describe(
    a: &FreeArgs,
    _: &[Arc<Schema>],
    _: &Requirements,
    _: &PlanCtx,
) -> Result<Described, PlanError> {
    let mut names = vec![
        "kind",
        "total",
        "used",
        "free",
        "shared",
        "buff_cache",
        "available",
    ];
    if a.wide {
        names.extend(["buffers", "cache"]);
    }
    Ok(Described::rows(crate::schema::with_present(&names)?)
        .lowering(PlanFragment::opaque())
        .build())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_words(words: &[&str]) -> FreeArgs {
        let m = crate::args::command()
            .get_matches_from(std::iter::once("free").chain(words.iter().copied()));
        let c = ParseCtx {
            args: words.iter().map(|w| std::ffi::OsString::from(*w)).collect(),
            ..ParseCtx::default()
        };
        crate::args::parse(&m, &c).expect("parse")
    }

    #[test]
    fn the_mask_follows_the_flags() {
        let names = |a: &FreeArgs| -> Result<Vec<String>, PlanError> {
            let d = describe(a, &[], &Requirements::default(), &PlanCtx::default())?;
            Ok(d.schema
                .present_names()
                .into_iter()
                .map(str::to_owned)
                .collect())
        };
        assert_eq!(
            names(&parse_words(&[])).unwrap(),
            [
                "kind",
                "total",
                "used",
                "free",
                "shared",
                "buff_cache",
                "available"
            ]
        );
        assert_eq!(
            names(&parse_words(&["-w"])).unwrap(),
            [
                "kind",
                "total",
                "used",
                "free",
                "shared",
                "buff_cache",
                "buffers",
                "cache",
                "available"
            ]
        );
    }
}
