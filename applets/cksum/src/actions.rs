use gvnix_applet_api::prelude::*;

/// Spec card §5, the only row: this applet reads and never writes.
///
/// Checking is the same action as computing — `-c` reads a list and then reads the files it
/// names — so it needs no action of its own: nothing about `-c` lets this stage touch the
/// system more than a digest run does with the same names. `-a` chooses an algorithm, which
/// changes the bytes of the output, not the files this stage may read.
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "cksum.read",
    class: ActionClass::Read,
    doc: "read the operands and print their checksums; with -c, read the checksum lists and \
          the files they name",
}];

/// The actions of this invocation: one `cksum.read`, with a `Resource::Path` per operand
/// (`Action::paths` skips `-`, which is the stage input and has no path).
///
/// The files a `-c` list names are the card's "in `-c`, each listed file", and they are not
/// known here: they are read while the run is going on, and the core's `checksum::run`
/// opens each of them through `ctx.fs()`, which applies the same `Read` check to each path
/// as it is discovered (04 §4, "runtime-discovered paths").
pub fn actions(a: &crate::args::CksumArgs, _: &PlanCtx) -> Vec<Action> {
    vec![Action::new("cksum.read").paths(a.operands())]
}

#[cfg(test)]
mod tests {
    use super::*;
    use gvnix_applet_api::checksum::{Algo, ChecksumArgs, Encoding, Mode};

    fn acts(args: &[&str]) -> Vec<Action> {
        let a = crate::args::parse(&crate::args::matches_for(args), &crate::args::ctx_for(args))
            .expect("parse");
        actions(&a, &PlanCtx::default())
    }

    fn names(ops: &[&str]) -> Vec<String> {
        let a = ChecksumArgs::Run {
            operands: ops.iter().map(OsString::from).collect(),
            mode: Mode::TEXT,
            algo: Algo::Crc,
            algo_given: false,
            length_given: false,
            encoding: Encoding::Hex,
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

    /// The default action: one `cksum.read`, no path for the stage input (spec card §5,
    /// "always").
    #[test]
    fn no_operand_is_one_read_with_no_path() {
        let v = acts(&[]);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].name, "cksum.read");
        // `actions()` leaves the class for the dispatcher to fill from the manifest.
        assert_eq!(v[0].class, None);
        assert_eq!(
            MANIFEST[0].class,
            ActionClass::Read,
            "spec card §5: a Read row"
        );
        assert!(v[0].resources.is_empty());
    }

    /// Each operand becomes a `Resource::Path`, in order; `-` does not (04 §5).
    #[test]
    fn each_operand_is_a_path() {
        assert_eq!(names(&["a", "b c"]), ["a", "b c"]);
        assert_eq!(names(&["-", "a"]), ["a"]);
    }

    /// `-c`, `-a` and the encodings change what is read *for* and how the answer is
    /// written, never the action: same name, same class, same paths (spec card §5).
    #[test]
    fn the_other_options_use_the_same_action() {
        for args in [
            vec!["-c", "sums.txt"],
            vec!["-a", "md5", "sums.txt"],
            vec!["sums.txt"],
            vec!["-c", "--strict", "-w", "--ignore-missing", "l"],
        ] {
            let v = acts(&args);
            assert_eq!(v.len(), 1, "{args:?}");
            assert_eq!(v[0].name, "cksum.read", "{args:?}");
            assert_eq!(
                v[0].resources,
                vec![Resource::Path(std::path::PathBuf::from(
                    args.last().copied().unwrap()
                ))],
                "{args:?}"
            );
        }
        assert_eq!(acts(&["-a", "bsd", "f"])[0].name, acts(&["f"])[0].name);
    }

    /// `--help`/`--version` ask for nothing.
    #[test]
    fn display_reads_nothing() {
        for args in [vec!["--help"], vec!["--version"]] {
            let v = acts(&args);
            assert_eq!(v.len(), 1);
            assert!(v[0].resources.is_empty(), "{args:?}");
        }
    }

    /// Every action name this file can return is in `manifest()` (G8.4).
    #[test]
    fn actions_are_in_the_manifest() {
        for args in [
            &[][..],
            &["-c"][..],
            &["-a", "blake2b", "-l", "256", "f"][..],
            &["--base64", "-a", "sha256", "a", "b"][..],
            &["-c", "--quiet", "l"][..],
            &["--help"][..],
        ] {
            for act in acts(args) {
                assert!(MANIFEST.iter().any(|d| d.name == act.name), "{}", act.name);
            }
        }
    }
}
