//! The actions of one run (spec card §5).

use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5): reading the input and reading the
/// random bytes are the same action (`shuf.read`, class Read), and `-o FILE` is the write.
pub static MANIFEST: &[ActionDef] = &[
    ActionDef {
        name: "shuf.read",
        class: ActionClass::Read,
        doc: "read the FILE operand (the stage input with none), and the --random-source=FILE bytes",
    },
    ActionDef {
        name: "shuf.write",
        class: ActionClass::Write,
        doc: "-o FILE: write the permutation to FILE instead of the stage output",
    },
];

/// The actions of this invocation, exactly as the card maps them.
///
/// `shuf.read` is always listed: with no operand the stage input is read (as `cat` and
/// `head` declare). The paths it names are the ones the run can open:
///
/// * the FILE operand — only in the default mode. With `-e` the operands are the input
///   *lines* (data, not paths: `shuf -e /nonexistent` opens nothing, measured), and with
///   `-i` an operand is the reference's `extra operand` error (shuf.c:493-497), never
///   opened;
/// * the `--random-source` file, whenever one is named (`run` opens it unless `-n 0`
///   stopped first, shuf.c:500 vs shuf.c:543-548 — the plan names what *may* be read).
///
/// `-` is the stage input, which is why `Action::paths` skips it.
pub fn actions(a: &crate::args::ShufArgs, _: &PlanCtx) -> Vec<Action> {
    let mut read = Action::new("shuf.read");
    if a.range.is_none() && !a.echo {
        read = read.paths(&a.operands);
    }
    if let Some(rs) = &a.random_source {
        read = read.paths(std::slice::from_ref(rs));
    }
    let mut v = vec![read];
    if let Some(o) = &a.outfile {
        v.push(Action::new("shuf.write").paths(std::slice::from_ref(o)));
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One call of the applet's own path, the way the core runs it: `parse`, then `actions`.
    fn acts(argv: &[&str]) -> Vec<Action> {
        let a = crate::args::tests::p(argv);
        actions(&a, &PlanCtx::default())
    }

    /// §5 row 1, the default form: a FILE operand is a Read path; `-` is not.
    #[test]
    fn read_lists_the_file_operand() {
        let v = acts(&["a.txt"]);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].name, "shuf.read");
        // The class is the manifest's: the applet leaves `Action::class` `None` and the
        // dispatcher fills it from here (gvnix-core/src/action.rs:41-42).
        assert_eq!(MANIFEST[0].class, ActionClass::Read);
        assert_eq!(
            v[0].resources,
            &[Resource::Path(Path::new("a.txt").to_path_buf())]
        );
        assert!(acts(&["-"]).iter().all(|x| x.resources.is_empty()));
        // no operand: the stage input, still a `shuf.read` with no paths
        let v = acts(&[]);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].name, "shuf.read");
        assert!(v[0].resources.is_empty());
    }

    /// §5 row 1 aside: `-e` arguments and `-i` operands name no path at all.
    #[test]
    fn echo_and_input_range_name_no_paths() {
        assert!(
            acts(&["-e", "a.txt", "-"])
                .iter()
                .all(|x| x.resources.is_empty())
        );
        assert!(acts(&["-i", "1-3"]).iter().all(|x| x.resources.is_empty()));
    }

    /// §5 row 2: `--random-source=FILE` is the same action with its path.
    #[test]
    fn read_lists_the_random_source() {
        let v = acts(&["--random-source=rs.bin", "-e", "a"]);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].name, "shuf.read");
        assert_eq!(
            v[0].resources,
            &[Resource::Path(Path::new("rs.bin").to_path_buf())]
        );
        // both at once: the operand and the random bytes, one action
        let v = acts(&["--random-source=rs.bin", "in.txt"]);
        assert_eq!(
            v[0].resources,
            &[
                Resource::Path(Path::new("in.txt").to_path_buf()),
                Resource::Path(Path::new("rs.bin").to_path_buf()),
            ],
        );
    }

    /// §5 row 3: `-o FILE` adds the write action with its path.
    #[test]
    fn write_for_output() {
        let v = acts(&["-o", "out.txt", "in.txt"]);
        assert_eq!(v.len(), 2);
        assert_eq!(v[1].name, "shuf.write");
        assert_eq!(MANIFEST[1].class, ActionClass::Write);
        assert_eq!(
            v[1].resources,
            &[Resource::Path(Path::new("out.txt").to_path_buf())]
        );
        assert!(acts(&["in.txt"]).iter().all(|x| x.name != "shuf.write"));
    }

    /// G8: every action name this applet can return is in `manifest()`.
    #[test]
    fn every_action_is_in_the_manifest() {
        for argv in [
            &["-i", "1-9"][..],
            &["-e", "a", "b"][..],
            &["f"][..],
            &["--random-source=r", "-o", "o", "f"][..],
            &[][..],
        ] {
            for x in acts(argv) {
                assert!(
                    MANIFEST.iter().any(|d| d.name == x.name),
                    "{argv:?}: {}",
                    x.name,
                );
            }
        }
    }
}
