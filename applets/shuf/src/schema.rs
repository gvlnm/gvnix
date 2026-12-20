//! `coreutils.shuf@1` (spec card §4), and the field activation of §4.1.

use gvnix_applet_api::prelude::*;

define_schema! {
    pub SHUF = "coreutils.shuf" @ 1 {
        line  : Str  [Free] "the line as GNU prints it (with -i: the number in decimal)",
        n     : U64  [Free] "with -i: the number as an integer; NULL otherwise",
        index : U64  [Free] "1-based position of the line in the input (line number, -e argument number, or n - LO + 1 with -i)",
    }
}

/// Spec card §4.1 — the fields the arguments make present.
///
/// `n` is only knowable for `-i`, where the input *is* a range of integers: for input
/// lines and `-e` arguments it would be `line` parsed again, NULL for a line like `a`,
/// and the card's table leaves it out. `line` and `index` are present for every
/// argument vector: a permutation always has a position in the input, and that is what
/// `--sql "WHERE index = 1"` reads.
pub fn activated(a: &crate::args::ShufArgs) -> Vec<&str> {
    match a.range {
        Some(_) => vec!["line", "n", "index"],
        None => vec!["line", "index"],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schema_matches_the_spec_card() {
        let s = SHUF.clone();
        assert_eq!(s.id.to_string(), "coreutils.shuf@1");
        assert_eq!((SHUF::LINE, SHUF::N, SHUF::INDEX), (0_u32, 1_u32, 2_u32));
        assert_eq!(&*s.fields[0].path, "line");
        assert_eq!(&*s.fields[1].path, "n");
        assert_eq!(&*s.fields[2].path, "index");
        assert_eq!(s.fields[0].ty, LogicalType::Str);
        assert_eq!(s.fields[1].ty, LogicalType::U64);
        assert_eq!(s.fields[2].ty, LogicalType::U64);
        for f in s.fields.iter() {
            assert_eq!(f.cost, FieldCost::Free, "{}", f.path);
            assert_eq!(f.platforms, PlatformSet::ALL, "{}", f.path);
            assert!(!f.doc.is_empty(), "{}", f.path);
        }
        assert_eq!(s.field_id("line"), Some(SHUF::LINE));
        assert_eq!(s.field_id("n"), Some(SHUF::N));
        assert_eq!(s.field_id("index"), Some(SHUF::INDEX));
    }

    /// Spec card §4.1: the mask follows the arguments, in the order above.
    #[test]
    fn activation_follows_the_arguments() {
        let with_i = crate::args::tests::p(&["-i", "1-9"]);
        assert_eq!(activated(&with_i), vec!["line", "n", "index"]);
        for argv in [&["-e", "a"][..], &[][..], &["-r", "-i", "3-4"][..]] {
            let a = crate::args::tests::p(argv);
            match a.range {
                Some(_) => {
                    assert_eq!(activated(&a), vec!["line", "n", "index"], "{argv:?}");
                }
                None => {
                    assert_eq!(activated(&a), vec!["line", "index"], "{argv:?}");
                }
            }
        }
    }
}
