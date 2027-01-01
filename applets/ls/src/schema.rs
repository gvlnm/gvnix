//! `coreutils.ls@1` (spec card §4), and the side schema of the directory groups.

use gvnix_applet_api::prelude::*;

define_schema! {
    pub LS = "coreutils.ls" @ 1 {
        name      : Path [Free]   "entry name as listed",
        path      : Path [Free]   "path relative to the operand",
        dir       : Path [Free]   "directory being listed (group key for -R); empty for file operands",
        kind      : Str  [Stat]   "file/dir/symlink/fifo/socket/block/char/other",
        size      : U64  [Stat]   "size in bytes",
        blocks    : U64  [Stat]   "allocated 1K blocks (GNU -s units)",
        mode      : Mode [Stat]   "permission bits",
        mode_str  : Str  [Stat]   "-rw-r--r-- rendering",
        nlink     : U64  [Stat]   "hard links",
        uid       : U64  [Stat]   "owner id" ; platforms = UNIX,
        gid       : U64  [Stat]   "group id" ; platforms = UNIX,
        owner     : Str  [Lookup] "owner name" ; platforms = UNIX,
        group     : Str  [Lookup] "group name" ; platforms = UNIX,
        inode     : U64  [Stat]   "inode",
        mtime     : Time [Stat]   "modification time",
        atime     : Time [Stat]   "access time",
        ctime     : Time [Stat]   "status change time" ; platforms = UNIX,
        btime     : Time [Stat]   "birth time if the file system provides it, else Null",
        target    : Path [Stat]   "symlink target (Null for non-links)",
        indicator : Str  [Stat]   "/, *, @, |, = for -F/-p ('' for none)",
        major     : U64  [Stat]   "device major number (Null unless a block or character device)" ; platforms = UNIX,
        minor     : U64  [Stat]   "device minor number (Null unless a block or character device)" ; platforms = UNIX,
        target_indicator : Str [Stat] "with -l and -F: the indicator of a symlink's target",
        color_key : Str [Stat] "the LS_COLORS key --color uses: di, ln, or, ex, su, tw, …; fi for a plain file",
        target_color_key : Str [Stat] "the same for what a symlink points to (Null for non-links)",
    }
}

// Side rows (`Output::side_row`): where a group of the listing starts and ends. The
// formatter needs them to print headers, `total` lines, empty directories and GNU's blank
// lines from rows alone, and to render a group before an error that follows it (glibc's
// `error()` flushes stdout first).
define_schema! {
    pub GROUP = "coreutils.ls.group" @ 1 {
        event  : Str  [Free] "start or end",
        dir    : Path [Free] "the directory listed; Null for the group of file operands",
        header : Bool [Free] "start: print the `dir:` line (several operands, or -R)",
        more   : Bool [Free] "end of the file operands: directories follow (a blank line)",
        now    : Time [Free] "the time ls started (recent vs old dates in -l)",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_spec_card_order() {
        let names: Vec<&str> = LS.fields.iter().map(|f| &*f.path).collect();
        assert_eq!(
            names,
            [
                "name",
                "path",
                "dir",
                "kind",
                "size",
                "blocks",
                "mode",
                "mode_str",
                "nlink",
                "uid",
                "gid",
                "owner",
                "group",
                "inode",
                "mtime",
                "atime",
                "ctime",
                "btime",
                "target",
                "indicator",
                "major",
                "minor",
                "target_indicator",
                "color_key",
                "target_color_key"
            ]
        );
        assert_eq!(LS.id.to_string(), "coreutils.ls@1");
        assert_eq!(GROUP.id.to_string(), "coreutils.ls.group@1");
        assert!(
            !LS.fields[LS::CTIME as usize]
                .platforms
                .contains(PlatformSet::WINDOWS)
        );
    }
}
