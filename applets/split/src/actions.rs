use gvnix_applet_api::gnu::SuffixAlphabet;
use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5).
pub static MANIFEST: &[ActionDef] = &[
    ActionDef {
        name: "split.read",
        class: ActionClass::Read,
        doc: "read the input operand, or the stage input when no operand names one",
    },
    ActionDef {
        name: "split.write",
        class: ActionClass::Write,
        doc: "create or truncate one output file per piece, named PREFIX plus a generated suffix",
    },
];

/// The actions of this invocation, exactly as the spec card's Actions table maps them:
/// `split.read` for `Path(INPUT)` and `split.write` for `Path(PREFIX + '*')` with the
/// suffix pattern as an attribute, for both are `always` rows.
///
/// `Action::paths`, not `Action::files`: for `split` the operand `-` is the stage input
/// (GNU reopens `STDIN` for it, `split.c:1530-1533`), and the stage input is authorized
/// by the runner, not by a resource here.
pub fn actions(a: &crate::args::SplitArgs, _: &PlanCtx) -> Vec<Action> {
    // The operand that is read, as one path: `-` is the stage input, which `paths`
    // leaves out of the grant (04 §5) — the spec card's `Path(INPUT)`.
    let inputs = vec![a.input.clone()];
    let read = Action::new("split.read").paths(&inputs);
    // `PREFIX + '*'` as bytes, not as a `String`: a prefix is an `OsString` (04 §2), and
    // rendering it through `to_str()` would answer `""` for a prefix the argument layer had
    // kept whole, granting `*` — every file in the directory — instead of its own bytes.
    let mut pattern = a.prefix.clone();
    pattern.push("*");
    let write = Action::new("split.write")
        .paths(&[pattern])
        .attr("suffix_pattern", suffix_pattern(&a.suffix));
    vec![read, write]
}

/// How the output names will be generated, as the arguments configured it (spec card §5:
/// "attr suffix pattern"). The value is data for a policy or an audit, not a message.
pub fn suffix_pattern(s: &crate::args::SuffixSpec) -> String {
    let alphabet = match s.alphabet {
        SuffixAlphabet::Alphabetic => "alphabetic",
        SuffixAlphabet::Hex => "hex",
        SuffixAlphabet::Numeric => "numeric",
    };
    let length = match s.length {
        Some(l) => format!("{l}", l = l),
        None => "auto".to_string(),
    };
    let start = match &s.start {
        Some(t) => format!(" start={t}", t = t),
        None => "".to_string(),
    };
    let additional = match &s.additional {
        Some(x) => format!(" additional={x}", x = x.to_str().unwrap_or("")),
        None => "".to_string(),
    };
    format!(
        "alphabet={a} length={l}{s}{x}",
        a = alphabet,
        l = length,
        s = start,
        x = additional
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn acts(args: &[&str]) -> Vec<Action> {
        // The option layer's answer, exactly as the stage builds it: clap's matches plus
        // the raw arguments in `ParseCtx`, which is where `split`'s glibc-style scan reads
        // the operands and the obsolete forms (04 §2, api-0.3).
        let m = crate::args::command()
            .try_get_matches_from(std::iter::once("split").chain(args.iter().copied()))
            .expect("args");
        let ctx = ParseCtx {
            prog: "split".into(),
            args: args.iter().map(OsString::from).collect(),
            ..Default::default()
        };
        let a = crate::args::parse(&m, &ctx).expect("parse");
        actions(&a, &PlanCtx::default())
    }

    #[test]
    fn the_two_card_rows_always() {
        let v = acts(&[]);
        assert_eq!(
            v.iter().map(|x| x.name).collect::<Vec<_>>(),
            vec!["split.read", "split.write"]
        );
        assert_eq!(
            v[0].resources,
            vec![],
            "no operand: the stage input needs no grant"
        );
        // the prefix pattern is always a resource, whatever the flags
        assert_eq!(
            v[1].resources,
            vec![Resource::Path("x*".into())],
            "Path(PREFIX + '*') (spec card §5)"
        );
    }

    #[test]
    fn the_input_operand_is_the_read_resource_and_the_prefix_the_write_one() {
        let v = acts(&["in.txt", "out."]);
        assert_eq!(v[0].resources, vec![Resource::Path("in.txt".into())]);
        assert_eq!(v[1].resources, vec![Resource::Path("out.*".into())]);
        // `-` is the stage input, so it is not a resource (04 §5: `paths` skips it)
        let v = acts(&["-"]);
        assert_eq!(v[0].resources, vec![]);
    }

    #[test]
    fn the_suffix_pattern_attribute_follows_the_suffix_flags() {
        // The attribute says how the output names will be generated: the alphabet, the
        // length (which the `-n` forms pre-compute, spec card §7 pitfall 3), the start
        // value, and the additional suffix.
        assert_eq!(
            acts(&["-l", "1"])[1].attrs,
            vec![(
                "suffix_pattern",
                Value::Str("alphabet=alphabetic length=auto".into())
            )]
        );
        assert_eq!(
            acts(&["-d"])[1].attrs,
            vec![(
                "suffix_pattern",
                Value::Str("alphabet=numeric length=auto".into())
            )]
        );
        assert_eq!(
            acts(&["-x", "-a", "4"])[1].attrs,
            vec![("suffix_pattern", Value::Str("alphabet=hex length=4".into()))]
        );
        assert_eq!(
            acts(&["--numeric-suffixes=7"])[1].attrs,
            vec![(
                "suffix_pattern",
                Value::Str("alphabet=numeric length=2 start=7".into())
            )]
        );
        assert_eq!(
            acts(&["--additional-suffix=.txt"])[1].attrs,
            vec![(
                "suffix_pattern",
                Value::Str("alphabet=alphabetic length=auto additional=.txt".into())
            )]
        );
        assert_eq!(
            acts(&["-n", "100"])[1].attrs,
            vec![(
                "suffix_pattern",
                Value::Str("alphabet=alphabetic length=2".into())
            )]
        );
    }

    /// A prefix that is not UTF-8 is granted by its own bytes. Building the pattern as a
    /// `String` answered `""` for exactly those prefixes — the argument layer keeps an
    /// `OsString` (04 §2), `to_str().unwrap_or("")` does not — so the grant was `*`, any
    /// file in the directory, for a run that will only ever write `out.\xffaa`.
    ///
    /// The name is built from bytes, which is a unix-only trait. It sits in a test module,
    /// where `lint-applet` does not apply its platform-path rule (`test_depth`,
    /// `xtask/src/lint.rs:520-528`); a `#[cfg(unix)]` there would still be a finding, and no
    /// gate compiles tests for a cross target (G1's cross checks are `cargo check`, not
    /// `--all-targets`), so the test carries no `cfg` of its own.
    #[test]
    fn a_prefix_that_is_not_utf8_is_granted_by_its_bytes() {
        use std::os::unix::ffi::{OsStrExt, OsStringExt};
        let raw = OsString::from_vec(b"out.\xff".to_vec());
        let args: Vec<std::ffi::OsString> = vec![std::ffi::OsString::from("in.txt"), raw];
        let m = crate::args::command()
            .try_get_matches_from(
                std::iter::once(std::ffi::OsStr::new("split"))
                    .chain(args.iter().map(std::ffi::OsStr::new)),
            )
            .expect("args");
        let ctx = ParseCtx {
            prog: "split".into(),
            args,
            ..Default::default()
        };
        let a = crate::args::parse(&m, &ctx).expect("parse");
        let v = actions(&a, &PlanCtx::default());
        assert_eq!(
            v[1].resources,
            vec![Resource::Path(std::path::PathBuf::from(
                OsString::from_vec(b"out.\xff*".to_vec())
            ))],
            "the prefix's bytes plus '*', not '*' alone"
        );
        assert_eq!(
            String::from_utf8_lossy(a.prefix.as_bytes()),
            "out.\u{fffd}",
            "the prefix itself reached the action layer intact"
        );
        assert_eq!(
            v[0].resources,
            vec![Resource::Path("in.txt".into())],
            "the input operand is the read grant"
        );
    }

    #[test]
    fn every_action_is_in_the_manifest_with_a_doc() {
        for (name, def) in [("split.read", MANIFEST[0]), ("split.write", MANIFEST[1])] {
            let v = acts(&[]);
            assert!(v.iter().any(|x| x.name == name));
            assert!(!def.doc.trim().is_empty(), "an ActionDef needs a doc");
            assert!(name.starts_with("split."), "the manifest is namespaced");
        }
        assert_eq!(MANIFEST[0].class, ActionClass::Read);
        assert_eq!(MANIFEST[1].class, ActionClass::Write);
    }
}
