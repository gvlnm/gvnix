use gvnix_applet_api::prelude::*;

/// Output schema, presence mask, and plan lowering (spec card §4). Pure: no I/O.
///
/// `-p` prints the built-in database, bytes that no field can express (the spec card's
/// rows are the entries of the *resulting* `LS_COLORS`, and `-p` produces none): the
/// output is bytes, as `cat`'s. Everything else is the rows of `coreutils.dircolors@1`
/// (§4.1's mask — the whole field list, NOTES.md), lowered `opaque` (§4.2) with no
/// pushdown (§4.3).
pub fn describe(
    a: &crate::args::DircolorsArgs,
    _: &[Arc<Schema>],
    _: &Requirements,
    _: &PlanCtx,
) -> Result<Described, PlanError> {
    if a.print_database {
        return Ok(Described {
            schema: Schema::text(),
            lowering: PlanFragment::opaque(),
            supports: Supports::default(),
            output: OutputKind::Bytes,
        });
    }
    Ok(Described {
        schema: crate::schema::schema(),
        ..Described::text_source()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(args: &[&str]) -> Described {
        let a = crate::args::parse_of(args);
        describe(
            &a,
            &[Schema::text()],
            &Requirements::default(),
            &PlanCtx::default(),
        )
        .expect("describe")
    }

    /// `-p`: bytes of the database, nothing else (§4).
    #[test]
    fn print_database_is_bytes() {
        assert_eq!(d(&["-p"]).output, OutputKind::Bytes);
    }

    /// The rest: the applet's rows, in every syntax (§4).
    #[test]
    fn the_other_modes_are_rows_of_the_schema() {
        for args in [&["-b"][..], &["-c"], &[], &["--print-ls-colors"], &["-"]] {
            let d = d(args);
            assert_eq!(d.output, OutputKind::Rows, "{args:?}");
            assert_eq!(d.schema.id.to_string(), "coreutils.dircolors@1");
        }
    }
}
