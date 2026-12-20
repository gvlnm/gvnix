//! The action manifest and this invocation's actions — the spec card §5 table.

use gvnix_applet_api::prelude::*;

use crate::args::TruncateArgs;

pub static MANIFEST: &[ActionDef] = &[
    ActionDef {
        name: "truncate.write",
        class: ActionClass::Write,
        doc: "create FILE if it is missing (unless `-c`) and set its length: `-s` says how \
              (attr `size`: the mode letter and the length in bytes, as `-s` gave them; with \
              `-o` the number counts I/O blocks), `-r` supplies the base length. Without `-s` \
              the length is the reference's own. A `-c` operand that does not exist is not \
              touched, which `plan` cannot know and so still lists (NOTES.md).",
    },
    ActionDef {
        name: "truncate.read",
        class: ActionClass::Read,
        doc: "stat RFILE for the length its operands are sized from (`--reference`); its bytes \
              are never read.",
    },
];

/// Every name is a path resource, `-` included: to `truncate` a lone dash is a file called
/// `-`, not stdin (measured: `truncate -s 5 -` creates it) — hence [`Action::files`], not
/// [`Action::paths`].
pub fn actions(a: &TruncateArgs, _: &PlanCtx) -> Vec<Action> {
    if a.display.is_some() || a.error.is_some() {
        // `--help`/`--version` touch nothing, and a refused `-s SIZE` ends the run inside the
        // option loop, before a single file is opened.
        return vec![];
    }
    let mut out = Vec::new();
    if let Some(r) = &a.reference {
        out.push(Action::new("truncate.read").files(std::slice::from_ref(r)));
    }
    if !a.operands.is_empty() {
        let mut write = Action::new("truncate.write").files(&a.operands);
        if let Some(z) = a.size {
            // Card §5, row 1: `attrs: size`. The number as `-s` asked for it, with the mode
            // letter in front — `<1024` for `-s <1K` — which is how a policy reads which
            // files may grow and by how much. A bare `size` without the letter would say
            // "5 bytes" for `+5`, `%5`, `/5` and `<5` alike. With `-o` the same number is a
            // count of I/O blocks, which is what the argument itself is.
            write = write.attr("size", format!("{}{}", z.mode.prefix(), z.value));
        }
        out.push(write);
        // No `-s`: the length is the reference's own, a number `plan` cannot know (the read
        // action above names the file it comes from).
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Truncate;

    fn parse(argv: &[&str]) -> TruncateArgs {
        let argv: Vec<OsString> = argv.iter().map(OsString::from).collect();
        let m = crate::args::command()
            .try_get_matches_from(std::iter::once(OsString::from("truncate")).chain(argv.clone()))
            .unwrap_or_else(|e| panic!("{argv:?}: {}", e.render()));
        Truncate::parse(
            &m,
            &ParseCtx {
                prog: "truncate".into(),
                args: argv,
                ..Default::default()
            },
        )
        .unwrap_or_else(|e| panic!("usage error: {}", e.message))
    }

    fn resources(a: &TruncateArgs) -> Vec<(&'static str, Vec<Resource>)> {
        actions(a, &PlanCtx::default())
            .iter()
            .map(|x| (x.name, x.resources.clone()))
            .collect()
    }

    /// The `attrs` of the actions of `argv`, in manifest order.
    fn attrs(a: &TruncateArgs) -> Vec<(&'static str, Vec<Value>)> {
        actions(a, &PlanCtx::default())
            .iter()
            .map(|x| {
                (
                    x.name,
                    x.attrs.iter().map(|(_, v)| v.clone()).collect::<Vec<_>>(),
                )
            })
            .collect()
    }

    #[test]
    fn every_emitted_action_is_in_the_manifest() {
        for (n, _) in resources(&parse(&["-r", "ref", "-s", "+1", "a", "b"])) {
            assert!(MANIFEST.iter().any(|d| d.name == n), "{n}");
        }
    }

    #[test]
    fn the_reference_is_read_and_the_operands_written() {
        assert_eq!(
            resources(&parse(&["-r", "ref", "-s", "+1", "a", "b"])),
            vec![
                ("truncate.read", vec![Resource::Path("ref".into())]),
                (
                    "truncate.write",
                    vec![Resource::Path("a".into()), Resource::Path("b".into())]
                ),
            ]
        );
        assert_eq!(
            resources(&parse(&["-s", "5", "-"])),
            vec![("truncate.write", vec![Resource::Path("-".into())])],
            "a lone '-' is a file, not stdin"
        );
        // `-r` alone still reads the reference; nothing is claimed without operands.
        assert_eq!(
            resources(&parse(&["-r", "ref", "f"])),
            vec![
                ("truncate.read", vec![Resource::Path("ref".into())]),
                ("truncate.write", vec![Resource::Path("f".into())]),
            ]
        );
    }

    /// Card §5 row 1's `attrs: size`: the `-s` value with its mode letter, the units already
    /// expanded; no attr at all when the length comes from `-r` alone.
    #[test]
    fn the_write_action_carries_the_size_it_was_asked_for() {
        for (argv, want) in [
            (vec!["-s", "5", "f"], "5"),
            (vec!["-s", "+5", "f"], "+5"),
            (vec!["-s", "-5", "f"], "-5"),
            (vec!["-s", "<5", "f"], "<5"),
            (vec!["-s", ">5", "f"], ">5"),
            (vec!["-s", "/5", "f"], "/5"),
            (vec!["-s", "%5", "f"], "%5"),
            (vec!["-s", "1K", "f"], "1024"),
            (vec!["-s", "1KB", "f"], "1000"),
            (vec!["-o", "-s", "2", "f"], "2"),
            (vec!["-c", "-s", "<1K", "a", "b"], "<1024"),
            // the last `-s` wins here too, as it does for the run (measured)
            (vec!["-s", "3", "-s", "+5", "f"], "+5"),
        ] {
            assert_eq!(
                attrs(&parse(&argv)),
                vec![("truncate.write", vec![Value::from(want)])],
                "{argv:?}"
            );
        }
        // `-r` without `-s`: the length is the reference's, so there is no size to name.
        assert_eq!(
            attrs(&parse(&["-r", "ref", "f"])),
            vec![("truncate.read", vec![]), ("truncate.write", vec![])]
        );
    }

    #[test]
    fn nothing_is_claimed_for_help_or_a_refused_size() {
        assert!(actions(&parse(&["--version"]), &PlanCtx::default()).is_empty());
        assert!(actions(&parse(&["--help"]), &PlanCtx::default()).is_empty());
        let a = parse(&["-s", "abc", "f"]);
        assert!(
            a.error.is_some(),
            "the size is refused by run, not by parse"
        );
        assert!(actions(&a, &PlanCtx::default()).is_empty());
    }
}
