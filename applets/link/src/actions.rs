//! Spec card §5: `link.create` for every argument vector, class Write, `Path(FILE2)` with
//! the `target` attribute (FILE1).

use crate::args::LinkArgs;
use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table.
pub static MANIFEST: &[ActionDef] = &[ActionDef {
    name: "link.create",
    class: ActionClass::Write,
    doc: "call link(2) to create FILE2 as a hard link to the existing FILE1; FILE2 is the \
          resource, FILE1 travels as the target attribute",
}];

/// The actions of this invocation, exactly as spec card §5 maps them: `link.create` for
/// every argument vector that names a pair, `Path(FILE2)` — the name the call creates —
/// with `target` (FILE1) as the attribute.
///
/// `--help`/`--version` ask for nothing: GNU prints the text and creates no link, so no
/// resource is declared (as `truncate-actions-help` in the errors suite). A vector with
/// fewer than two operands never reaches `run()` — `parse()` refused it — but the empty
/// slice is answered the same way rather than indexing out of bounds.
pub fn actions(a: &LinkArgs, _: &PlanCtx) -> Vec<Action> {
    if a.display.is_some() {
        return Vec::new();
    }
    let [src, dst] = a.operands.as_slice() else {
        return Vec::new();
    };
    vec![
        Action::new("link.create")
            .files(std::slice::from_ref(dst))
            .attr("target", src.as_os_str()),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn acts(args: &[&str]) -> Vec<Action> {
        let m = crate::args::matches_for(args);
        let a = crate::args::parse(&m, &crate::args::ctx_for(args)).expect("parse");
        actions(&a, &PlanCtx::default())
    }

    /// G3 item 2, spec card §5 row 1: `link.create`, always, Write, `Path(FILE2)`, and
    /// the `target` attribute is FILE1.
    #[test]
    fn create_is_always_listed_and_classified() {
        for args in [&["a", "b"][..], &["s t", "u v"][..], &["--", "a", "b"][..]] {
            let v = acts(args);
            assert_eq!(v.len(), 1, "{args:?}");
            assert_eq!(v[0].name, "link.create");
            assert_eq!(v[0].class, None, "the manifest fills the class in");
            assert_eq!(
                v[0].resources,
                vec![Resource::Path(args[args.len() - 1].into())],
                "{args:?}"
            );
            assert_eq!(v[0].attrs.len(), 1, "{args:?}");
            assert_eq!(v[0].attrs[0].0, "target");
        }
        let def = MANIFEST
            .iter()
            .find(|d| d.name == "link.create")
            .expect("in manifest");
        assert_eq!(def.class, ActionClass::Write);
        assert!(!def.doc.is_empty());
    }

    /// The attribute is the source name, kept byte for byte (a non-UTF-8 name stays
    /// bytes, never lossy).
    #[test]
    fn the_target_attribute_is_file1() {
        let v = acts(&["f i r s t", "second"]);
        let (k, val) = &v[0].attrs[0];
        assert_eq!(*k, "target");
        assert_eq!(val, &Value::Str("f i r s t".into()));
        assert_eq!(val.as_bytes(), Some("f i r s t".as_bytes()));
    }

    /// `--help`/`--version` ask for nothing (spec card §5 reads "always" for the pair the
    /// command links; the text-only runs GNU makes no link, so they declare no resource).
    #[test]
    fn help_and_version_ask_for_nothing() {
        assert!(acts(&["--help"]).is_empty());
        assert!(acts(&["a", "b", "--version"]).is_empty());
    }
}
