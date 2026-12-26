use crate::args::PsArgs;
use gvnix_applet_api::prelude::*;
use gvnix_applet_api::procs::PROCESS;

/// Output schema, presence mask, and plan lowering (spec card §4). Pure: no I/O.
///
/// The rows are `proc.process@1`. Present are the fields the columns read, the fields
/// `--sort` reads, and every field a query names (projection pushdown, §4.3); the text
/// stays the columns'. With a syntax error pending the mask is the whole table: the core
/// checks `--sql`/`--select` before `run()` prints procps's error, so a query must not be
/// the thing the user sees.
pub fn describe(
    a: &PsArgs,
    _: &[Arc<Schema>],
    req: &Requirements,
    _: &PlanCtx,
) -> Result<Described, PlanError> {
    if a.display.is_some() {
        return Ok(Described {
            schema: Schema::text(),
            lowering: PlanFragment::opaque(),
            supports: Supports::default(),
            output: OutputKind::Bytes,
        });
    }
    if a.error.is_some() {
        // A syntax error is pending: `run()` prints procps's error and its usage text and
        // exits 1 without a row. The stage still has to answer a schema, and the core checks
        // `--sql`/`--select` against it *before* `run()`: answering `Schema::text()` there
        // made every query fail with "unknown field 'pid' (fields: line, lineno)" and hid
        // procps's error. Answer ps's full field set instead: any query on ps's fields
        // passes the check, and `run()` still prints the error before any row (and marks the
        // run failed, so the formatter prints no header). Not `UsageError`: the core prints
        // `<prog>: ` before a usage message, and procps's has no prefix.
        let s = PROCESS::schema();
        let all: Vec<&str> = s.fields.iter().map(|f| f.path.as_ref()).collect();
        return Ok(Described::rows(crate::schema::with_present(&all)?)
            .lowering(PlanFragment::opaque())
            .build());
    }
    let names = present_fields(a, req);
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    Ok(Described::rows(crate::schema::with_present(&names)?)
        .lowering(PlanFragment::opaque())
        .supports(Supports {
            projection_pushdown: true,
            filter_pushdown: FilterSupport::None,
        })
        .build())
}

/// The present fields, in schema order.
pub fn present_fields(a: &PsArgs, req: &Requirements) -> Vec<String> {
    let s = PROCESS::schema();
    let mut want: Vec<&str> = Vec::new();
    for (c, _) in &a.cols {
        want.extend(c.fields.iter().copied());
    }
    for k in &a.sort {
        want.extend(k.col.fields.iter().copied());
    }
    let asked: Vec<String> = req.fields.iter().flatten().cloned().collect();
    s.fields
        .iter()
        .filter(|f| f.platforms.contains(PlatformSet::current()))
        .map(|f| f.path.to_string())
        .filter(|n| want.contains(&n.as_str()) || asked.iter().any(|q| q == n))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_columns_decide_the_mask_and_a_query_widens_it() {
        let a = crate::args::parse_words(&[]);
        assert_eq!(
            present_fields(&a, &Requirements::default()),
            ["pid", "tty", "cputime", "comm"]
        );
        let req = Requirements {
            fields: Some(vec!["rss".into(), "user".into()]),
            ..Default::default()
        };
        assert_eq!(
            present_fields(&a, &req),
            ["pid", "tty", "user", "rss", "cputime", "comm"]
        );
    }

    /// A pending `-o` error must not turn into a SQL error: the stage answers ps's own
    /// fields, so any query on them passes the check and `run()` prints procps's error.
    #[test]
    fn a_pending_error_answers_every_ps_field() {
        for words in [&["-o", "pid,bad"][..], &["-eo", "pid,vsz/10^9,comm"][..]] {
            let a = crate::args::parse_words(words);
            assert!(a.error.is_some(), "{words:?}");
            let d =
                describe(&a, &[], &Requirements::default(), &PlanCtx::default()).expect("describe");
            assert_eq!(d.output, OutputKind::Rows, "{words:?}");
            let s = PROCESS::schema();
            let want: Vec<&str> = s.fields.iter().map(|f| f.path.as_ref()).collect();
            assert_eq!(d.schema.present_names(), want, "{words:?}");
        }
    }
}
