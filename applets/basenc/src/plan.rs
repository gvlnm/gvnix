use gvnix_applet_api::prelude::*;

/// Output schema, presence mask, and plan lowering (spec card §4). Pure: no I/O.
///
/// `basenc` is a byte transform: the schema is the text schema with every field present
/// (spec card §4.1 — "always: bytes"), nothing of it is expressible as a plan operation
/// (`opaque`, §4.2), and it supports no pushdown (§4.3). The output is bytes, as `base64`'s:
/// there is no formatter, because the applet's own bytes *are* the text.
pub fn describe(
    _: &crate::args::BasencArgs,
    _: &[Arc<Schema>],
    _: &Requirements,
    _: &PlanCtx,
) -> Result<Described, PlanError> {
    Ok(Described {
        schema: crate::schema::schema(),
        lowering: PlanFragment::opaque(),
        supports: Supports::default(),
        output: OutputKind::Bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(args: &[&str]) -> Described {
        let a = crate::args::parse(&crate::args::matches_for(args), &crate::args::ctx_for(args))
            .expect("parse");
        describe(
            &a,
            &[Schema::text()],
            &Requirements::default(),
            &PlanCtx::default(),
        )
        .expect("describe")
    }

    #[test]
    fn text_schema_with_every_field_present() {
        let s = d(&["--base64"]).schema;
        assert_eq!(s.id.applet, "gvnix.text");
        assert_eq!(s.present_names(), vec!["line", "lineno"]);
    }

    /// Spec card §4.2/§4.3: the lowering is opaque and no pushdown is claimed, whatever the
    /// flags are.
    #[test]
    fn lowering_is_opaque_and_nothing_is_pushed_down() {
        for a in [
            vec!["--base64"],
            vec!["--base64", "-d"],
            vec!["--z85"],
            vec!["--base58"],
            vec!["--ascii85", "-i"],
            vec!["--base91", "-w", "0"],
            vec!["--base16", "f"],
            vec!["--help"],
        ] {
            let r = d(&a);
            assert_eq!(r.lowering, PlanFragment::Opaque, "{a:?}");
            assert_eq!(r.supports, Supports::default(), "{a:?}");
            assert_eq!(r.output, OutputKind::Bytes, "{a:?}");
        }
    }
}
