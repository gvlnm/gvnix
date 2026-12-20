use gvnix_applet_api::prelude::*;

/// Output schema, presence mask, and plan lowering (spec card §4). Pure: no I/O.
///
/// `env` is a source (§2 `Input: None`), and nothing about it maps onto a plan operation
/// (§4.2 `opaque`): which entries exist, and in what order, is an arithmetic of `-i`, `-u`
/// and the `NAME=VALUE` operands, not a limit or a filter of an input. Nothing is pushed
/// down (§4.3): the one field is the text of an entry, and `run()` has it all or nothing.
///
/// The mask is §4.1: without a COMMAND the stage produces `line`, the `NAME=VALUE` of each
/// entry. `lineno` stays absent — the entries are not lines of any input, and GNU numbers
/// nothing here.
///
/// With a COMMAND, or for `--help`/`--version`, the stage's bytes are not `env`'s rows at
/// all: an external command's stdout is copied through, and `RunCtx::run_applet` writes the
/// nested applet's own rows, so the stage announces `Bytes` and lets that output through
/// (as `uname` does for its help text, 04 §9).
pub fn describe(
    a: &crate::args::EnvArgs,
    _: &[Arc<Schema>],
    _: &Requirements,
    _: &PlanCtx,
) -> Result<Described, PlanError> {
    if a.display.is_some() || !a.command.is_empty() {
        return Ok(Described {
            schema: crate::schema::schema(),
            lowering: PlanFragment::opaque(),
            supports: Supports::default(),
            output: OutputKind::Bytes,
        });
    }
    Ok(Described {
        schema: crate::schema::entries()?,
        lowering: PlanFragment::opaque(),
        supports: Supports::default(),
        output: OutputKind::Rows,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::parse_of;

    fn d(argv: &[&str]) -> Described {
        let a = parse_of(argv).expect("parse");
        describe(&a, &[], &Requirements::default(), &PlanCtx::default()).expect("describe")
    }

    fn present(argv: &[&str]) -> Vec<String> {
        d(argv)
            .schema
            .present_names()
            .into_iter()
            .map(str::to_string)
            .collect()
    }

    /// Spec card §4.1: printing the environment produces `line`, and only `line`.
    #[test]
    fn printing_the_environment_presents_line() {
        for argv in [
            vec!["env"],
            vec!["env", "-i"],
            vec!["env", "-"],
            vec!["env", "-i", "A=1", "B=2"],
            vec!["env", "-u", "A"],
            vec!["env", "-0"],
        ] {
            let x = d(&argv);
            assert_eq!(x.schema.id.to_string(), "gvnix.text@1", "{argv:?}");
            assert_eq!(present(&argv), ["line"], "{argv:?}");
            assert_eq!(x.output, OutputKind::Rows, "{argv:?}");
        }
    }

    /// The whole schema is published even when the mask is one field wide (04 §3).
    #[test]
    fn the_text_schema_keeps_both_fields() {
        let x = d(&["env", "-i"]);
        let names: Vec<String> = x.schema.fields.iter().map(|f| f.path.to_string()).collect();
        assert_eq!(names, ["line", "lineno"]);
    }

    /// With a COMMAND the output belongs to the command, not to `env` (spec card §4.1 has
    /// no row for it): bytes through, whatever the command writes.
    #[test]
    fn a_command_passes_its_own_output_through() {
        for argv in [
            vec!["env", "-i", "true"],
            vec!["env", "-i", "printenv", "A"],
            vec!["env", "-S", "echo a b"],
            vec!["env", "-C", "/tmp", "pwd"],
        ] {
            let x = d(&argv);
            assert_eq!(x.output, OutputKind::Bytes, "{argv:?}");
            assert_eq!(x.lowering, PlanFragment::Opaque, "{argv:?}");
        }
    }

    /// `--help`/`--version`: GNU's text, not rows.
    #[test]
    fn help_and_version_describe_as_text() {
        for argv in [vec!["env", "--help"], vec!["env", "--version"]] {
            let x = d(&argv);
            assert_eq!(x.schema.id.applet, "gvnix.text", "{argv:?}");
            assert_eq!(x.output, OutputKind::Bytes, "{argv:?}");
        }
    }

    /// Spec card §4.2, §4.3: no plan operation, and neither pushdown.
    #[test]
    fn lowering_is_opaque_and_nothing_is_pushed_down() {
        for argv in [vec!["env"], vec!["env", "-i", "A=1"], vec!["env", "-0"]] {
            let x = d(&argv);
            assert_eq!(x.lowering, PlanFragment::Opaque, "{argv:?}");
            assert_eq!(x.supports, Supports::default(), "{argv:?}");
        }
    }

    /// A source: an announced upstream schema changes nothing, and a projection request
    /// cannot widen `line` (§4.3 "None"), so `req.fields` is not read.
    #[test]
    fn ignores_input_schemas_and_requirements() {
        let a = parse_of(&["env", "-i", "A=1"]).expect("parse");
        for input in [vec![], vec![Schema::text()], vec![Schema::err()]] {
            for fields in [
                None,
                Some(vec!["line".to_string()]),
                Some(vec!["lineno".to_string()]),
                Some(vec!["nope".to_string()]),
            ] {
                let req = Requirements {
                    fields: fields.clone(),
                    ..Default::default()
                };
                let x = describe(&a, &input, &req, &PlanCtx::default()).expect("describe");
                assert_eq!(x.schema.present_names(), ["line"], "{fields:?}");
                assert_eq!(x.output, OutputKind::Rows);
            }
        }
    }
}
