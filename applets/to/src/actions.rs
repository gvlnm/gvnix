use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5).
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "to.write",
    class: ActionClass::Write,
    doc: "create (or, with --force, replace) FILE and write the input rows serialized as FORMAT",
}];

/// The actions of this invocation, exactly as the spec card's Actions table maps them:
/// `to.write` always, `Path(FILE)`, and `--force` as an attribute rather than a second
/// action — it changes *which* file may be there, not what is written.
///
/// With no FILE, or `-`, the bytes go to the stage's own output port and there is no path to
/// grant: that is the table's "or the port URI's actions", and the runner authorizes the port
/// itself (04 §5). The temporary file a FILE run writes is not listed: it stands in FILE's
/// directory under a name derived from FILE, so FILE's grant is the one that covers it —
/// `to` never writes a second file (spec card §7.2).
pub fn actions(a: &crate::args::ToArgs, _: &PlanCtx) -> Vec<Action> {
    let mut act = Action::new("to.write");
    if let Some(f) = &a.file {
        act = act.resource(Resource::Path(PathBuf::from(f)));
    }
    if a.force {
        act = act.attr("force", true);
    }
    vec![act]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn acts(args: &[&str]) -> Vec<Action> {
        let m = crate::args::command()
            .try_get_matches_from(std::iter::once("to").chain(args.iter().copied()))
            .expect("args");
        let a = crate::args::parse(&m, &ParseCtx::default()).expect("parse");
        actions(&a, &PlanCtx::default())
    }

    /// Spec card §5: one action, always, whatever the arguments.
    #[test]
    fn one_action_always() {
        for args in [
            vec!["jsonl"],
            vec!["csv", "out.csv"],
            vec!["tsv", "-"],
            vec!["cbor", "d/f.cbor", "--force"],
            vec!["msgpack", "f", "--compress=zstd"],
        ] {
            let v = acts(&args);
            assert_eq!(v.len(), 1, "{args:?}");
            assert_eq!(v[0].name, "to.write", "{args:?}");
        }
        // the class comes from the manifest (the dispatcher fills it in from there)
        let def = MANIFEST
            .iter()
            .find(|d| d.name == "to.write")
            .expect("in manifest");
        assert_eq!(def.class, ActionClass::Write);
    }

    /// Spec card §5: `Path(FILE)` is the resource — and standard output, spelled `-` or not
    /// at all, is not a path.
    #[test]
    fn the_file_is_the_resource_and_stdout_is_not() {
        assert_eq!(
            acts(&["csv", "out.csv"])[0].resources,
            vec![Resource::Path(PathBuf::from("out.csv"))]
        );
        assert_eq!(
            acts(&["csv", "a dir/out.csv"])[0].resources,
            vec![Resource::Path(PathBuf::from("a dir/out.csv"))],
            "an odd name is a resource like any other"
        );
        assert_eq!(acts(&["csv"])[0].resources, vec![]);
        assert_eq!(
            acts(&["csv", "-"])[0].resources,
            vec![],
            "`-` is standard output for `to`, not a file called `-`"
        );
    }

    /// Spec card §5: `--force` is an attribute of the action, not another action.
    #[test]
    fn force_is_an_attribute() {
        assert_eq!(acts(&["csv", "out.csv"])[0].attrs, vec![]);
        assert_eq!(
            acts(&["csv", "out.csv", "--force"])[0].attrs,
            vec![("force", Value::Bool(true))]
        );
    }

    /// What changes how the bytes are encoded is not an action: no format, header or
    /// compression choice adds one, or moves a resource.
    #[test]
    fn the_encoding_choices_are_not_actions() {
        for args in [
            vec!["jsonl"],
            vec!["ljsonl", "f"],
            vec!["csv", "--no-header", "f"],
            vec!["tsv", "--header", "f"],
            vec!["bson", "f", "--compress=gzip"],
        ] {
            let v = acts(&args);
            assert_eq!(v[0].name, "to.write", "{args:?}");
            assert!(v[0].attrs.is_empty(), "{args:?}");
        }
        assert_eq!(
            acts(&["jsonl", "f"])[0].resources,
            acts(&["csv", "f"])[0].resources
        );
    }
}
