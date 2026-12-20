//! The two shapes `stat` answers with (spec card §4 and §4.0).
//!
//! `coreutils.stat@1`: one row per operand, exactly the card's 21 fields in its order.
//! Rows 20-21, `rdev` (`%t %T %r %R`, and the `Device type:` line of the default format)
//! and `mount` (`%m`), are in the card now: they were this branch's CONTRACT_REQUEST
//! §3/§6 question and review round 1 accepted them into the table. Nothing here is
//! appended past the card.
//!
//! `coreutils.stat.fs@1`: what a row looks like with `-f` — the card's §4.0 rows, every
//! value from one `statfs` of the operand. Which of the two a run describes is
//! `plan::describe`'s decision; both are rendered by the same token engine.
//!
//! The reasoning for the fields, and the one name this file cannot spell, are in
//! `CONTRACT_REQUEST.md`.

use gvnix_applet_api::prelude::*;

define_schema! {
    pub STAT = "coreutils.stat" @ 1 {
        path     : Path  [Free]   "the operand as given",
        kind     : Str   [Stat]   "file/dir/symlink/fifo/socket/block/char/other",
        size     : U64   [Stat]   "size in bytes",
        blocks   : U64   [Stat]   "allocated blocks, in 512-byte units (st_blocks)" ; platforms = UNIX,
        io_block : U64   [Stat]   "optimal I/O transfer size (st_blksize)" ; platforms = UNIX,
        dev      : U64   [Stat]   "device number (st_dev)" ; platforms = UNIX,
        inode    : U64   [Stat]   "inode number" ; platforms = UNIX,
        nlink    : U64   [Stat]   "number of hard links" ; platforms = UNIX,
        mode     : Mode  [Stat]   "permission bits" ; platforms = UNIX,
        mode_str : Str   [Stat]   "`-rw-r--r--` rendering: the file type letter and the bits",
        uid      : U64   [Stat]   "owner user id" ; platforms = UNIX,
        gid      : U64   [Stat]   "owner group id" ; platforms = UNIX,
        owner    : Str   [Lookup] "owner user name (Null when the id has none)",
        group    : Str   [Lookup] "owner group name (Null when the id has none)" ; platforms = UNIX,
        atime    : Time  [Stat]   "time of last access",
        mtime    : Time  [Stat]   "time of last data modification",
        ctime    : Time  [Stat]   "time of last status change" ; platforms = UNIX,
        btime    : Time  [Stat]   "time of file birth; Null when the file system has none",
        target   : Path  [Stat]   "symlink target (Null for anything else)",
        rdev     : U64   [Stat]   "the device the file stands for (st_rdev); Null unless it is a block or character device" ; platforms = UNIX,
        mount    : Path  [Lookup] "the mount point the file lives on (`%m`)",
    }
}

// Card §4.0. Field 4 is named `fs_type` where the card writes `type`: a `define_schema!`
// field path is parsed as a Rust identifier (`crates/gvnix-macros/src/lib.rs:29-40`,
// `let first: Ident = input.parse()?`), and `type` is a keyword — this toolchain rejects
// it in both spellings (`rustc`: "expected identifier, found keyword `type`"; a backtick
// raw identifier is "unknown start of token"). The request is CONTRACT_REQUEST.md §7.
// `fs_type` is the API's own name for the value (`FsStats::fs_type`), so `--sql "SELECT
// fs_type, type_name"` says the same thing either way.
define_schema! {
    pub STATFS = "coreutils.stat.fs" @ 1 {
        path        : Path [Free] "the operand, as given (`%n`)",
        fsid        : U64 [Stat] "file system id (GNU prints `%i` in hex)" ; platforms = UNIX,
        name_max    : U64 [Stat] "longest file name on this file system (`%l`, `f_namelen`)" ; platforms = UNIX,
        fs_type     : U64 [Stat] "the file system type's magic (`%t`, `f_type`); Null where `statvfs` has no `f_type` (off Linux)" ; platforms = UNIX,
        type_name   : Str [Stat] "GNU's name for that magic (`%T`); `UNKNOWN (0x…)` for a magic its table does not know" ; platforms = UNIX,
        io_size     : U64 [Stat] "optimal transfer size of the file system (`%s`, `f_bsize`)" ; platforms = UNIX,
        block_size  : U64 [Stat] "fundamental block size (`%S`, `f_frsize`, or `f_bsize` when that is 0)" ; platforms = UNIX,
        blocks      : U64 [Stat] "total allocated blocks (`%b`, `f_blocks`)" ; platforms = UNIX,
        blocks_free : U64 [Stat] "free blocks (`%f`, `f_bfree`)" ; platforms = UNIX,
        blocks_avail: U64 [Stat] "blocks available to an unprivileged user (`%a`, `f_bavail`)" ; platforms = UNIX,
        files       : U64 [Stat] "total inodes/file entries (`%c`, `f_files`)" ; platforms = UNIX,
        files_free  : U64 [Stat] "free inodes (`%d`, `f_ffree`)" ; platforms = UNIX,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The card's §4 order, field for field (G11 checks the card parses; this checks the
    /// schema against it, so a card row added without a field here fails the gate).
    #[test]
    fn the_spec_card_order() {
        let names: Vec<&str> = STAT.fields.iter().map(|f| &*f.path).collect();
        assert_eq!(
            names,
            [
                "path", "kind", "size", "blocks", "io_block", "dev", "inode", "nlink", "mode",
                "mode_str", "uid", "gid", "owner", "group", "atime", "mtime", "ctime", "btime",
                "target", "rdev", "mount"
            ]
        );
        assert_eq!(STAT.id.to_string(), "coreutils.stat@1");
    }

    /// Card §4.0's order and id, and that it is a schema of its own (§6: `-f` answers
    /// with these rows).
    #[test]
    fn the_fs_card_order() {
        let names: Vec<&str> = STATFS.fields.iter().map(|f| &*f.path).collect();
        assert_eq!(
            names,
            [
                "path",
                "fsid",
                "name_max",
                "fs_type",
                "type_name",
                "io_size",
                "block_size",
                "blocks",
                "blocks_free",
                "blocks_avail",
                "files",
                "files_free",
            ]
        );
        assert_eq!(STATFS.id.to_string(), "coreutils.stat.fs@1");
        assert_ne!(STATFS.id, STAT.id);
        assert_eq!(
            (
                STATFS::PATH,
                STATFS::FSID,
                STATFS::TYPE_NAME,
                STATFS::FILES_FREE
            ),
            (0u32, 1u32, 4u32, 11u32)
        );
        // every field of the card's §4.0 row has a doc, as the table gives one
        for f in STATFS.fields.iter() {
            assert!(!f.doc.is_empty(), "{}", &*f.path);
        }
    }

    #[test]
    fn the_unix_only_fields() {
        for f in [
            "blocks", "io_block", "dev", "inode", "nlink", "mode", "uid", "gid", "group", "ctime",
            "rdev",
        ] {
            let i = STAT.field_id(f).unwrap_or_else(|| panic!("{f}"));
            assert!(
                !STAT.fields[i as usize]
                    .platforms
                    .contains(PlatformSet::WINDOWS),
                "{f} is not a Windows field"
            );
        }
    }

    /// §6: `statfs` is a UNIX call (card §6: "Linux only in the pilot"), so `-f`'s
    /// statfs fields are not Windows fields either; only the operand is.
    #[test]
    fn the_fs_statfs_fields_are_unix_only() {
        assert!(
            STATFS.fields[0].platforms.contains(PlatformSet::WINDOWS),
            "`path` is always the operand"
        );
        for (i, f) in STATFS.fields.iter().enumerate().skip(1) {
            assert!(
                !f.platforms.contains(PlatformSet::WINDOWS),
                "fs field {i} is not a Windows field: {}",
                &*f.path,
            );
        }
    }
}
