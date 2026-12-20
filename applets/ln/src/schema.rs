//! `coreutils.ln@1` (spec card §4), in the card's field order (append-only).

use gvnix_applet_api::prelude::*;

define_schema! {
    pub LN = "coreutils.ln" @ 1 {
        target : Path [Free] "what the link stores: the TARGET operand, or the relative text `-r` computed",
        link   : Path [Free] "the name of the link created",
        kind   : Str  [Free] "hard / symbolic",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Spec card §4: the id, the fields in the card's order, their types, costs and
    /// platforms.
    #[test]
    fn the_schema_is_the_card_s() {
        assert_eq!(LN.id.to_string(), "coreutils.ln@1");
        let names: Vec<&str> = LN.fields.iter().map(|f| &*f.path).collect();
        assert_eq!(names, ["target", "link", "kind"]);
        for (i, (ty, name)) in [
            (LogicalType::Path, LN::TARGET),
            (LogicalType::Path, LN::LINK),
            (LogicalType::Str, LN::KIND),
        ]
        .into_iter()
        .enumerate()
        {
            let f = &LN.fields[i];
            assert_eq!(f.ty, ty, "{name}");
            assert_eq!(f.cost, FieldCost::Free, "{name} comes from the arguments");
            assert_eq!(f.platforms, PlatformSet::ALL, "{name} exists everywhere");
            assert!(!f.doc.is_empty(), "{name} needs a doc string (G11)");
        }
    }
}
