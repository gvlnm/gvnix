//! `coreutils.df@1` (spec card §4), in the card's field order (append-only).
//!
//! The numeric fields carry what GNU holds before printing, in its own units where that is
//! what the card asks for: `size`, `used` and `avail` are **bytes** (the card's §4 doc for
//! `size`), so the text formatter scales them by the output block size exactly as gnulib's
//! `human_readable` does, and `use_pct`/`iuse_pct` are the percentages GNU computes from
//! the *unscaled* block counts (`df.c:1186-1215`). A value the file system does not report
//! is `Value::Null`, which the formatter prints as GNU's `-` (`df_readable`, `df.c:878-896`).

use gvnix_applet_api::prelude::*;

define_schema! {
    pub DF = "coreutils.df" @ 1 {
        source   : Str  [Stat] "file system source (device name, or '-' when unknown)",
        fstype   : Str  [Stat] "file system type ('-' when unknown)",
        size     : U64  [Stat] "total size in bytes",
        used     : U64  [Stat] "bytes used",
        avail    : U64  [Stat] "bytes available to non-privileged users",
        use_pct  : U64  [Stat] "percentage of the used+avail blocks, rounded up (GNU's Use%)",
        itotal   : U64  [Stat] "total inodes",
        iused    : U64  [Stat] "inodes used",
        iavail   : U64  [Stat] "inodes free",
        iuse_pct : U64  [Stat] "percentage of inodes used, rounded up (GNU's IUse%)",
        target   : Path [Free] "mount point of the file system",
        file     : Path [Free] "the operand whose file system this row reports (Null for '-')",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The card's §4 table, in order: a schema change is append-only, so pin it.
    #[test]
    fn the_spec_card_order() {
        let names: Vec<&str> = DF.fields.iter().map(|f| &*f.path).collect();
        assert_eq!(
            names,
            [
                "source", "fstype", "size", "used", "avail", "use_pct", "itotal", "iused",
                "iavail", "iuse_pct", "target", "file"
            ]
        );
        for f in &DF.fields {
            assert!(!f.doc.is_empty(), "{} has no doc", f.path);
        }
        assert_eq!(DF.id.to_string(), "coreutils.df@1");
        for f in &DF.fields {
            assert!(f.platforms.contains(PlatformSet::LINUX), "{}", f.path);
        }
    }
}
