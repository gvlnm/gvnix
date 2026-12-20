//! `gvnix.locate@1` (spec card §4): one row per path plocate's `updatedb` stores. The file
//! holds them in the order plocate stores them (§2); the walk *emits* them in `readdir`'s
//! order, because that is the order `-v` prints them in (`walk.rs`, `text.rs`). All fields are
//! always present (§4.1): the file holds them all, whether or not `-v` prints anything.

use gvnix_applet_api::prelude::*;

define_schema! {
    pub UPDATEDB = "gvnix.locate" @ 1 {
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

pub fn schema() -> Arc<Schema> {
    UPDATEDB.clone()
}

#[cfg(test)]
mod tests {
    use super::*;
    use gvnix_applet_api::snapshot;

    #[test]
    fn the_spec_card_order() {
        let names: Vec<&str> = UPDATEDB.fields.iter().map(|f| &*f.path).collect();
        assert_eq!(
            names,
            [
                "path", "name", "depth", "kind", "size", "mode", "uid", "gid", "mtime", "ctime",
                "inode", "nlink", "target"
            ]
        );
        assert_eq!(UPDATEDB.id.to_string(), "gvnix.locate@1");
    }

    /// Spec card §4: the file's rows are keyed by `path`, which is what the core's
    /// `snapshot::key_for` answers for `gvnix.locate` (`gvnix snapshot diff` depends on it).
    #[test]
    fn the_key_is_path() {
        assert_eq!(snapshot::key_for("gvnix.locate"), Some(&["path"][..]));
    }

    /// §4.1: every field is present, always, so `stored_fields` asks the file for all of
    /// them and a `--sql` query sees them.
    #[test]
    fn all_fields_are_present() {
        let stored = snapshot::stored_fields(&schema());
        assert_eq!(stored.len(), UPDATEDB.fields.len());
        for (i, _, _) in &stored {
            assert!(
                UPDATEDB.is_present(*i),
                "{}",
                UPDATEDB.fields[*i as usize].path
            );
        }
    }
}
