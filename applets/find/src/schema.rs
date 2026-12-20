//! `gvnix.find@1` (spec card §4): one row per entry `-print`/`-print0` prints.

use gvnix_applet_api::prelude::*;

define_schema! {
    pub FIND = "gvnix.find" @ 1 {
        path   : Path [Free]   "the path as printed (start point, then the names under it)",
        name   : Path [Free]   "the base name (`-name` matches it)",
        depth  : U64  [Free]   "levels below the start point (0 for the start point)",
        kind   : Str  [Stat]   "file/dir/symlink/fifo/socket/block/char/other",
        size   : U64  [Stat]   "size in bytes",
        mode   : Mode [Stat]   "permission bits" ; platforms = UNIX,
        uid    : U64  [Stat]   "owner id" ; platforms = UNIX,
        gid    : U64  [Stat]   "group id" ; platforms = UNIX,
        owner  : Str  [Lookup] "owner name (Null when the id has none)",
        group  : Str  [Lookup] "group name (Null when the id has none)" ; platforms = UNIX,
        mtime  : Time [Stat]   "modification time",
        atime  : Time [Stat]   "access time",
        ctime  : Time [Stat]   "status change time" ; platforms = UNIX,
        btime  : Time [Stat]   "birth time if the file system provides it, else Null",
        inode  : U64  [Stat]   "inode" ; platforms = UNIX,
        nlink  : U64  [Stat]   "hard links" ; platforms = UNIX,
        target : Path [Stat]   "symlink target (Null for non-links)",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_spec_card_order() {
        let names: Vec<&str> = FIND.fields.iter().map(|f| &*f.path).collect();
        assert_eq!(
            names,
            [
                "path", "name", "depth", "kind", "size", "mode", "uid", "gid", "owner", "group",
                "mtime", "atime", "ctime", "btime", "inode", "nlink", "target"
            ]
        );
        assert_eq!(FIND.id.to_string(), "gvnix.find@1");
    }
}
