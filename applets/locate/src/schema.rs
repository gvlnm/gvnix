//! The schemas `locate` outputs (spec card §4).
//!
//! `gvnix.locate@1` is `updatedb`'s database schema, redeclared here rather than imported:
//! an applet may not depend on another applet's crate unless its spec card §11 names it,
//! and card §11 names nothing. The two declarations are kept equal by
//! [`the_same_fields_as_updatedbs_database`] below.
//!
//! `-c` outputs one row of `gvnix.locate.count@1` instead (card §4): the number of matches.

use gvnix_applet_api::prelude::*;

define_schema! {
    pub L = "gvnix.locate" @ 1 {
        path   : Path [Free]   "the full path as stored (the `-U` root itself is not a row)",
        name   : Path [Free]   "the last component of `path`",
        depth  : U64  [Free]   "0 for the root's entries, +1 per directory below that",
        kind   : Str  [Free]   "file/dir/symlink/fifo/socket/block/char/other",
        size   : U64  [Stat]   "size in bytes",
        mode   : Mode [Stat]   "the permission bits (st_mode & 07777)" ; platforms = UNIX,
        uid    : U64  [Stat]   "owner id" ; platforms = UNIX,
        gid    : U64  [Stat]   "group id" ; platforms = UNIX,
        mtime  : Time [Stat]   "modification time",
        ctime  : Time [Stat]   "status change time" ; platforms = UNIX,
        inode  : U64  [Stat]   "inode" ; platforms = UNIX,
        nlink  : U64  [Stat]   "hard links" ; platforms = UNIX,
        target : Path [Stat]   "symlink target (Null for non-links)",
    }
}

define_schema! {
    pub C = "gvnix.locate.count" @ 1 {
        count : U64 [Free] "the number of paths that matched",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// §4: the row shape is `updatedb`'s database schema, field for field.
    #[test]
    fn the_same_fields_as_updatedbs_database() {
        assert_eq!(
            L.id.to_string(),
            "gvnix.locate@1",
            "the id updatedb.md §4 gives the database"
        );
        let names: Vec<&str> = L.fields.iter().map(|f| &*f.path).collect();
        assert_eq!(
            names,
            [
                "path", "name", "depth", "kind", "size", "mode", "uid", "gid", "mtime", "ctime",
                "inode", "nlink", "target"
            ]
        );
    }

    /// Card §4.1: every stored field is always present, so `--select`/`--sql` see them all.
    #[test]
    fn all_fields_are_present() {
        for i in 0..L.fields.len() as u32 {
            assert!(L.is_present(i), "{}", L.fields[i as usize].path);
        }
    }

    #[test]
    fn the_count_schema_is_a_single_number() {
        assert_eq!(C.id.to_string(), "gvnix.locate.count@1");
        assert_eq!(C.fields.len(), 1);
        assert_eq!(&*C.fields[C::COUNT as usize].path, "count");
        assert_eq!(C.fields[C::COUNT as usize].ty, LogicalType::U64);
    }

    /// §4: the field ids of both schemas, which `run.rs` and `text.rs` read the rows by.
    #[test]
    fn the_field_ids() {
        assert_eq!(L::PATH, 0);
        assert_eq!(L::NAME, 1);
        assert_eq!(L::DEPTH, 2);
        assert_eq!(L::KIND, 3);
        assert_eq!(L::SIZE, 4);
        assert_eq!(L::MODE, 5);
        assert_eq!(L::UID, 6);
        assert_eq!(L::GID, 7);
        assert_eq!(L::MTIME, 8);
        assert_eq!(L::CTIME, 9);
        assert_eq!(L::INODE, 10);
        assert_eq!(L::NLINK, 11);
        assert_eq!(L::TARGET, 12);
        assert_eq!(C::COUNT, 0);
    }
}
