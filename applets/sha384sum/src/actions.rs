use gvnix_applet_api::prelude::*;

/// Spec card §5, the only row: this applet reads and never writes.
///
/// Checking is the same action as computing — `-c` reads a list and then reads the files it
/// names — so it needs no action of its own: nothing about `-c` lets this stage touch the
/// system more than a digest run does with the same names.
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "sha384sum.read",
    class: ActionClass::Read,
    doc: "read the operands and print their digests; with -c, read the checksum lists and \
          the files they name",
}];

/// The actions of this invocation: one `sha384sum.read`, with a `Resource::Path` per
/// operand (`Action::paths` skips `-`, which is the stage input and has no path).
///
/// The files a `-c` list names are the card's "with -c also every file listed", and they
/// are not known here: they are read while the run is going on, and `run()` opens each of
/// them through `ctx.fs()`, which applies the same `Read` check to each path as it is
/// discovered (04 §4, "runtime-discovered paths").
pub fn actions(a: &crate::args::Sha384sumArgs, _: &PlanCtx) -> Vec<Action> {
    vec![Action::new("sha384sum.read").paths(a.operands())]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::{Sha384sumArgs, parse};

    fn acts(args: &[&str]) -> Vec<Action> {
        let a = parse(&crate::args::matches_for(args), &crate::args::ctx_for(args)).expect("parse");
        actions(&a, &PlanCtx::default())
    }

    fn names(ops: &[&str]) -> Vec<String> {
        let a = Sha384sumArgs::Run {
            operands: ops.iter().map(OsString::from).collect(),
            mode: crate::args::Mode::TEXT,
            algo: gvnix_applet_api::checksum::Algo::Sha384,
            algo_given: false,
            length_given: false,
            encoding: gvnix_applet_api::checksum::Encoding::Hex,
        };
        actions(&a, &PlanCtx::default())
            .first()
            .map(|x| {
                x.resources
                    .iter()
                    .filter_map(|r| match r {
                        Resource::Path(p) => Some(p.display().to_string()),
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The default action: one `sha384sum.read`, no path for the stage input.
    #[test]
    fn no_operand_is_one_read_with_no_path() {
        let v = acts(&[]);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].name, "sha384sum.read");
        assert!(v[0].resources.is_empty());
    }

    /// Each operand becomes a `Resource::Path`, in order; `-` does not (04 §5).
    #[test]
    fn each_operand_is_a_path() {
        assert_eq!(names(&["a", "b c"]), ["a", "b c"]);
        assert_eq!(names(&["-", "a"]), ["a"]);
    }

    /// `-c` changes what the operand is read *for*, not the action: same name, same class,
    /// same paths (spec card §5).
    #[test]
    fn check_mode_uses_the_same_action() {
        let a = acts(&["-c", "sums.txt"]);
        assert_eq!(a.len(), 1);
        assert_eq!(a[0].name, "sha384sum.read");
        assert_eq!(
            a[0].resources,
            vec![Resource::Path(std::path::PathBuf::from("sums.txt"))]
        );
        assert_eq!(acts(&["sums.txt"])[0].name, a[0].name);
    }

    /// Every action name this file can return is in `manifest()` (G8.4).
    #[test]
    fn actions_are_in_the_manifest() {
        for args in [
            &[][..],
            &["-c"][..],
            &["-c", "--strict", "-w", "--ignore-missing", "l"][..],
            &["--tag", "-b", "-z", "a", "b"][..],
            &["--help"][..],
        ] {
            for act in acts(args) {
                assert!(MANIFEST.iter().any(|d| d.name == act.name), "{}", act.name);
            }
        }
    }
}
