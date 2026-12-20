use crate::args::SortArgs;
use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5).
pub static MANIFEST: &[ActionDef] = &[
    ActionDef {
        name: "sort.read",
        class: ActionClass::Read,
        doc: "read each operand (and the --files0-from list, the --random-source file)",
    },
    ActionDef {
        name: "sort.write",
        class: ActionClass::Write,
        doc: "-o FILE: write the result to FILE",
    },
    ActionDef {
        name: "sort.tmp",
        class: ActionClass::Write,
        doc: "spill sorted runs to unnamed temporary files in -T DIR (or the run's temporary directory)",
    },
];

/// The actions of this invocation, as the spec card's Actions table maps them. Spilling
/// depends on the input's size, so `sort.tmp` is listed whenever sort may spill (not with
/// `-c`); without `-T` its directory is the run's temporary directory, which plans do not
/// know (attribute `dir = "tmp"`).
pub fn actions(a: &SortArgs, _: &PlanCtx) -> Vec<Action> {
    let mut read = Action::new("sort.read").paths(&a.files);
    for f in [&a.files0_from, &a.random_source].into_iter().flatten() {
        if f != "-" {
            read = read.resource(Resource::Path(PathBuf::from(f)));
        }
    }
    let mut v = vec![read];
    if let Some(o) = &a.outfile {
        v.push(Action::new("sort.write").resource(Resource::Path(PathBuf::from(o))));
    }
    if a.check.is_none() {
        let mut t = Action::new("sort.tmp");
        if a.tmp_dirs.is_empty() {
            t = t.attr("dir", "tmp");
        }
        for d in &a.tmp_dirs {
            t = t.resource(Resource::Path(PathBuf::from(d)));
        }
        v.push(t);
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::tests::p;

    fn acts(argv: &[&str]) -> Vec<Action> {
        actions(&p(argv).unwrap(), &PlanCtx::default())
    }

    #[test]
    fn read_lists_operands_not_stdin() {
        let a = acts(&["a", "-", "b"]);
        assert_eq!(a[0].name, "sort.read");
        assert_eq!(
            a[0].resources,
            vec![Resource::Path("a".into()), Resource::Path("b".into())]
        );
        let a = acts(&["--files0-from=list", "-R", "--random-source=r"]);
        assert_eq!(
            a[0].resources,
            vec![Resource::Path("list".into()), Resource::Path("r".into())]
        );
    }

    #[test]
    fn write_for_output() {
        let a = acts(&["-o", "out", "a"]);
        assert_eq!(a[1].name, "sort.write");
        assert_eq!(a[1].resources, vec![Resource::Path("out".into())]);
        assert!(acts(&["a"]).iter().all(|x| x.name != "sort.write"));
    }

    #[test]
    fn tmp_for_spilling() {
        let a = acts(&["-T", "/t1", "-T", "/t2"]);
        let t = a.iter().find(|x| x.name == "sort.tmp").unwrap();
        assert_eq!(
            t.resources,
            vec![Resource::Path("/t1".into()), Resource::Path("/t2".into())]
        );
        let a = acts(&[]);
        let t = a.iter().find(|x| x.name == "sort.tmp").unwrap();
        assert!(t.resources.is_empty() && !t.attrs.is_empty());
        assert!(acts(&["-c"]).iter().all(|x| x.name != "sort.tmp"));
        for x in acts(&["-o", "o", "-T", "d"]) {
            assert!(MANIFEST.iter().any(|d| d.name == x.name));
        }
    }
}
