// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

// upstream: src/uucore/src/lib/features/fs.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (and src/uucore/src/lib/features/fsext/mod.rs at the same commit)

//! File-mode rendering and the portable mode-bit constants.
//!
//! upstream: vendor/uutils-coreutils/src/uucore/src/lib/features/fs.rs @
//! dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`pub mod mode`, `display_permissions_unix`,
//! `get_file_display`) and `features/fsext/mod.rs` (`pretty_filetype`). GNU's side is
//! gnulib `filemodestring` (used by `human_access`, stat.c 634-640) and `file_type`
//! (stat.c); the two agree, verified with `cargo xtask gnu-run stat -- -c '%A %F' …`.

/// Portable file mode bit constants, equivalent to the POSIX `S_I*` values.
///
/// upstream: `uucore::fs::mode` (fs.rs 512-538) — verbatim.
// File-type mask and values
pub const S_IFMT: u32 = 0o170_000; // bitmask for the file-type field
pub const S_IFSOCK: u32 = 0o140_000; // socket
pub const S_IFLNK: u32 = 0o120_000; // symbolic link
pub const S_IFREG: u32 = 0o100_000; // regular file
pub const S_IFBLK: u32 = 0o060_000; // block device
pub const S_IFDIR: u32 = 0o040_000; // directory
pub const S_IFCHR: u32 = 0o020_000; // character device
pub const S_IFIFO: u32 = 0o010_000; // named pipe (FIFO)

// Permission and special-mode bits
pub const S_ISUID: u32 = 0o4000; // setuid
pub const S_ISGID: u32 = 0o2000; // setgid
pub const S_ISVTX: u32 = 0o1000; // sticky

pub const S_IRUSR: u32 = 0o0400; // owner read
pub const S_IWUSR: u32 = 0o0200; // owner write
pub const S_IXUSR: u32 = 0o0100; // owner execute

pub const S_IRGRP: u32 = 0o0040; // group read
pub const S_IWGRP: u32 = 0o0020; // group write
pub const S_IXGRP: u32 = 0o0010; // group execute

pub const S_IROTH: u32 = 0o0004; // other read
pub const S_IWOTH: u32 = 0o0002; // other write
pub const S_IXOTH: u32 = 0o0001; // other execute

/// upstream: `get_file_display` (fs.rs) — the type letter of a mode.
fn get_file_display(mode: u32) -> char {
    match mode & S_IFMT {
        S_IFSOCK => 's',
        S_IFLNK => 'l',
        S_IFREG => '-',
        S_IFBLK => 'b',
        S_IFDIR => 'd',
        S_IFCHR => 'c',
        S_IFIFO => 'p',
        _ => '?',
    }
}

/// upstream: `display_permissions_unix` (fs.rs 573-617) — verbatim, `String` result.
pub fn display_permissions_unix(mode: u32, display_file_type: bool) -> String {
    let mut result;
    if display_file_type {
        result = String::with_capacity(10);
        result.push(get_file_display(mode));
    } else {
        result = String::with_capacity(9);
    }

    result.push(if mode & S_IRUSR != 0 { 'r' } else { '-' });
    result.push(if mode & S_IWUSR != 0 { 'w' } else { '-' });
    result.push(if mode & S_ISUID != 0 {
        if mode & S_IXUSR != 0 { 's' } else { 'S' }
    } else if mode & S_IXUSR != 0 {
        'x'
    } else {
        '-'
    });

    result.push(if mode & S_IRGRP != 0 { 'r' } else { '-' });
    result.push(if mode & S_IWGRP != 0 { 'w' } else { '-' });
    result.push(if mode & S_ISGID != 0 {
        if mode & S_IXGRP != 0 { 's' } else { 'S' }
    } else if mode & S_IXGRP != 0 {
        'x'
    } else {
        '-'
    });

    result.push(if mode & S_IROTH != 0 { 'r' } else { '-' });
    result.push(if mode & S_IWOTH != 0 { 'w' } else { '-' });
    result.push(if mode & S_ISVTX != 0 {
        if mode & S_IXOTH != 0 { 't' } else { 'T' }
    } else if mode & S_IXOTH != 0 {
        'x'
    } else {
        '-'
    });

    result
}

/// The text of `%F`: GNU's `file_type` (lib/file-type.c) over `c_file_type`
/// (lib/c-file-type.c:28-110). The names are the `kind` field's (04 §3.1).
///
/// upstream: `pretty_filetype` (fsext/mod.rs 769-788) covers the same seven types, but
/// keys them on the mode bits and adds an octal number for the rest
/// (`"weird file ({:07o})"`), where GNU ends the string at `"weird file"`
/// (c-file-type.c:110). `// gvnix:` the `kind` name, since the formatter reads rows, and
/// GNU's answer for anything else (see UPSTREAM.md "Upstream bugs found").
pub fn file_type_text(kind: &str, size: u64) -> &'static str {
    match kind {
        // "Do these three first, as they're the most common." (c-file-type.c:39-47)
        "file" => {
            if size == 0 {
                "regular empty file"
            } else {
                "regular file"
            }
        }
        "dir" => "directory",
        "symlink" => "symbolic link",
        "block" => "block special file",
        "char" => "character special file",
        "fifo" => "fifo",
        "socket" => "socket",
        _ => "weird file",
    }
}

/// The type bits of a `kind` name (04 §3.1), for `%f`'s raw mode: the row keeps the
/// permission bits in `mode`, and the type comes from `kind`.
pub fn type_bits(kind: &str) -> u32 {
    match kind {
        "socket" => S_IFSOCK,
        "symlink" => S_IFLNK,
        "file" => S_IFREG,
        "block" => S_IFBLK,
        "dir" => S_IFDIR,
        "char" => S_IFCHR,
        "fifo" => S_IFIFO,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mode_string() {
        assert_eq!(display_permissions_unix(0o100_664, true), "-rw-rw-r--");
        assert_eq!(display_permissions_unix(0o040_755, true), "drwxr-xr-x");
        assert_eq!(display_permissions_unix(0o104_755, true), "-rwsr-xr-x");
        assert_eq!(display_permissions_unix(0o101_755, true), "-rwxr-xr-t");
        assert_eq!(display_permissions_unix(0o120_777, true), "lrwxrwxrwx");
        assert_eq!(display_permissions_unix(0o020_666, true), "crw-rw-rw-");
    }

    #[test]
    fn file_types() {
        assert_eq!(file_type_text("file", 0), "regular empty file");
        assert_eq!(file_type_text("file", 3), "regular file");
        assert_eq!(file_type_text("dir", 4096), "directory");
        assert_eq!(file_type_text("symlink", 1), "symbolic link");
        assert_eq!(file_type_text("fifo", 0), "fifo");
        assert_eq!(file_type_text("socket", 0), "socket");
        assert_eq!(file_type_text("char", 0), "character special file");
        assert_eq!(file_type_text("block", 0), "block special file");
        assert_eq!(file_type_text("other", 0), "weird file");
    }
}
