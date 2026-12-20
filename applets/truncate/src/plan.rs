use gvnix_applet_api::prelude::*;

/// Output schema, presence mask and plan lowering (spec card section 4), as the card says:
/// `truncate` is an Effect, so it announces the text schema with **no** field present
/// (section 4.1: "always: no output"), no argument maps to a plan operation (section 4.2:
/// `opaque` — which size a file ends at is arithmetic on the file system's state, not on the
/// upstream rows), and nothing is pushed down (section 4.3: none). `run()` writes nothing at
/// all, so the output kind is bytes: the kind that means "no rows to render" (as in `touch`,
/// and in `chmod` without `-v`/`-c`). The description does not depend on the arguments: what
/// they choose is which files are sized to what, never which fields exist.
pub fn describe(
    _: &crate::args::TruncateArgs,
    _: &[Arc<Schema>],
    _: &Requirements,
    _: &PlanCtx,
) -> Result<Described, PlanError> {
    Ok(Described {
        schema: crate::schema::schema()?,
        lowering: PlanFragment::opaque(),
        supports: Supports::default(),
        output: OutputKind::Bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::{Display, Size, TruncateArgs};
    use crate::upstream::Mode;

    fn described(a: &TruncateArgs) -> Described {
        describe(a, &[], &Requirements::default(), &PlanCtx::default()).expect("describe")
    }

    /// Card §4.2 and §4.3: opaque, nothing pushed down, and no field present (§4.1 "always:
    /// no output") — there is nothing for a stage to fold into a plan operation.
    #[test]
    fn opaque_with_no_field_present() {
        let d = described(&TruncateArgs::default());
        assert!(
            matches!(d.lowering, PlanFragment::Opaque),
            "card §4.2: opaque"
        );
        assert!(
            !d.supports.projection_pushdown,
            "card §4.3: no projection pushdown"
        );
        assert_eq!(
            d.supports.filter_pushdown,
            FilterSupport::None,
            "card §4.3: no filter pushdown"
        );
        assert!(d.schema.present_names().is_empty(), "card §4.1: no output");
        assert!(matches!(d.output, OutputKind::Bytes), "run() emits nothing");
    }

    /// No argument changes which fields exist: a bare `-s`, `-o`, `-c` with `-r`, `--help`,
    /// `--version` and a size GNU refuses all describe the same text schema with nothing
    /// present, so a pipeline may put `truncate` anywhere without renegotiating the schema.
    #[test]
    fn all_arguments_describe_the_same() {
        let size = |m: Mode, v: u64| Some(Size { mode: m, value: v });
        for (what, a) in [
            ("no argument", TruncateArgs::default()),
            (
                "-s 5 f",
                TruncateArgs {
                    operands: vec!["f".into()],
                    size: size(Mode::Absolute, 5),
                    ..Default::default()
                },
            ),
            (
                "-o -s 2 f",
                TruncateArgs {
                    operands: vec!["f".into()],
                    io_blocks: true,
                    size: size(Mode::Absolute, 2),
                    ..Default::default()
                },
            ),
            (
                "-c -r ref -s +1 a b",
                TruncateArgs {
                    operands: vec!["a".into(), "b".into()],
                    no_create: true,
                    reference: Some("ref".into()),
                    size: size(Mode::Plus, 1),
                    ..Default::default()
                },
            ),
            (
                "-r ref f",
                TruncateArgs {
                    operands: vec!["f".into()],
                    reference: Some("ref".into()),
                    ..Default::default()
                },
            ),
            (
                "--help",
                TruncateArgs {
                    display: Some(Display::Help),
                    ..Default::default()
                },
            ),
            (
                "--version",
                TruncateArgs {
                    display: Some(Display::Version),
                    ..Default::default()
                },
            ),
            (
                "-s abc f (refused)",
                TruncateArgs {
                    operands: vec!["f".into()],
                    error: Some("Invalid number: ‘abc’".into()),
                    ..Default::default()
                },
            ),
        ] {
            let d = described(&a);
            assert_eq!(d.schema.id.applet, "gvnix.text", "{what}");
            assert!(d.schema.present_names().is_empty(), "{what}");
            assert!(matches!(d.lowering, PlanFragment::Opaque), "{what}: opaque");
            assert!(matches!(d.output, OutputKind::Bytes), "{what}");
        }
    }
}
