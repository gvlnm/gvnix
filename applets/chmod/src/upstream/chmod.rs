// Code copied from vendor/uutils-coreutils (MIT). See UPSTREAM.md for the per-item
// record: what is verbatim, what was adapted, and why.

// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

use std::ffi::OsString;

// The mode bits gnulib/uucore call `S_*`; the applet names them as GNU's
// `lib/stat-macros.h` does. upstream: src/uucore/src/lib/features/mode.rs (the
// `S_*` constants) — gvnix: declared here because a uucore dependency is forbidden
// (04 §1).
const S_IRGRP: u32 = 0o0040;
const S_IROTH: u32 = 0o0004;
const S_IRUSR: u32 = 0o0400;
const S_ISGID: u32 = 0o2000;
const S_ISUID: u32 = 0o4000;
const S_ISVTX: u32 = 0o1000;
const S_IWGRP: u32 = 0o0020;
const S_IWOTH: u32 = 0o0002;
const S_IWUSR: u32 = 0o0200;
const S_IXGRP: u32 = 0o0010;
const S_IXOTH: u32 = 0o0001;
const S_IXUSR: u32 = 0o0100;

/// The nine permission characters GNU's `strmode` writes for a mode (its `ls -l`
/// string without the file-type column), as GNU's `describe_change` prints them
/// (`src/chmod.c:163-168`: `strmode (ch->new_mode, perms); perms[10] = '\0'`, then
/// `&perms[1]`).
///
/// upstream: src/uucore/src/lib/features/fs.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
/// (`display_permissions_unix`, with `display_file_type == false`), verbatim except for
/// the `S_*` imports above and the `String` → bytes shape: the applet writes bytes,
/// never text (04 §7 forbids lossy conversions of data).
pub fn display_permissions_unix(mode: u32) -> Vec<u8> {
    let mut result = Vec::with_capacity(9);
    result.push(if mode & S_IRUSR != 0 { b'r' } else { b'-' });
    result.push(if mode & S_IWUSR != 0 { b'w' } else { b'-' });
    result.push(if mode & S_ISUID != 0 {
        if mode & S_IXUSR != 0 { b's' } else { b'S' }
    } else if mode & S_IXUSR != 0 {
        b'x'
    } else {
        b'-'
    });

    result.push(if mode & S_IRGRP != 0 { b'r' } else { b'-' });
    result.push(if mode & S_IWGRP != 0 { b'w' } else { b'-' });
    result.push(if mode & S_ISGID != 0 {
        if mode & S_IXGRP != 0 { b's' } else { b'S' }
    } else if mode & S_IXGRP != 0 {
        b'x'
    } else {
        b'-'
    });

    result.push(if mode & S_IROTH != 0 { b'r' } else { b'-' });
    result.push(if mode & S_IWOTH != 0 { b'w' } else { b'-' });
    result.push(if mode & S_ISVTX != 0 {
        if mode & S_IXOTH != 0 { b't' } else { b'T' }
    } else if mode & S_IXOTH != 0 {
        b'x'
    } else {
        b'-'
    });

    result
}

/// What a glibc `getopt_long` walk over the arguments decides. chmod's optstring
/// (`src/chmod.c:392-393`) makes an argument that begins with a mode letter an option
/// whose optional value is the rest of the word, and GNU derives three things from its
/// options: the mode string, the verbosity level, and `preserve_root`.
#[derive(Debug, Default)]
pub struct NegativeModes {
    /// The mode arguments joined with `,`, in order: upstream's return value.
    pub mode: Option<String>,
    /// `Some('c')` / `Some('v')`: the verbosity option GNU honoured, which is the last
    /// one of them (`chmod.c:432-437` writes a single `verbosity` variable).
    pub verbosity: Option<char>,
    /// Which of `--preserve-root` / `--no-preserve-root` was asked for last
    /// (`chmod.c:417-423`), or `None` if neither was.
    pub preserve_root: Option<bool>,
}

/// Extract the mode arguments that GNU's `getopt_long` would collect: every
/// `-`-headed argument whose first cluster character is one of the mode letters of
/// GNU's optstring, joined with `,` in the order they appear
/// (`src/chmod.c:430-451`).
///
/// upstream: src/uu/chmod/src/chmod.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
/// (`extract_negative_modes`).
///
/// gvnix changes, each one measured against the pinned reference (`cargo xtask gnu-run
/// chmod -- …`) and listed in UPSTREAM.md:
/// * the accepted letters are GNU's whole set, `r w x X s t u g o a , + = 0…7`
///   (`chmod.c:392-393`). Upstream's predicate
///   (`chmod.rs:78-87`) omits `a`, `,`, `+` and `=`, so it reads `chmod -a+w f` as an
///   unknown option where glibc makes `-a+w` the mode.
/// * the value of a long option that takes one (`--reference -w f`) is skipped: glibc
///   consumes it as RFILE, upstream treats the `-w` as a mode.
/// * nothing is inserted into the argument list for clap (upstream needs a pseudo MODE
///   because it runs clap itself; here the core does, with one positional), and the
///   argument indices are not needed: the mode text is the whole argument either way.
/// * the walk also records the last `-c`/`-v` and the last `--[no-]preserve-root`,
///   because GNU writes those variables from the options in the order they appear
///   (`chmod.c:417-437`); see [`NegativeModes`].
/// * the mode text is taken lossily and is only *used* if it parses; a mode that is not
///   ASCII is reported from its raw bytes by the caller.
pub fn extract_negative_modes(args: &[OsString]) -> NegativeModes {
    let mut found: Vec<String> = Vec::new();
    let mut verbosity: Option<char> = None;
    let mut preserve_root: Option<bool> = None;
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        i += 1;
        let b = a.as_encoded_bytes();
        if b == b"--" {
            break; // gvnix: glibc ends option processing here; the rest are operands
        }
        if b.starts_with(b"--") {
            // gvnix: skip a long option's separately-written value. Only `--reference`
            // has one, and glibc accepts an abbreviation that names a single option.
            let (name, inline) = match a.to_str() {
                Some(s) => match s[2..].split_once('=') {
                    Some((n, _)) => (n.to_string(), true),
                    None => (s[2..].to_string(), false),
                },
                None => continue, // gvnix: bytes that are not UTF-8 match no long option
            };
            let hits: Vec<(&str, bool)> = crate::args::LONG_OPTIONS
                .iter()
                .filter(|(n, _)| n.starts_with(name.as_str()))
                .map(|(n, v)| (*n, *v))
                .collect();
            if let [(one, takes)] = hits.as_slice() {
                if *takes && !inline {
                    i += 1;
                }
                // gvnix: the settings GNU writes from more than one option
                match *one {
                    "changes" => verbosity = Some('c'),
                    "verbose" => verbosity = Some('v'),
                    "preserve-root" => preserve_root = Some(true),
                    "no-preserve-root" => preserve_root = Some(false),
                    _ => {}
                }
            }
            continue;
        }
        if b.first() != Some(&b'-') || b.len() < 2 {
            continue; // gvnix: an operand, or a lone `-`, which is an operand for glibc
        }
        let Ok(cluster) = std::str::from_utf8(&b[1..]) else {
            continue; // bytes we cannot read hold no option letters
        };
        // gvnix: glibc reads a cluster left to right and stops at the first option whose
        // value is optional — a mode letter. The letters before it are real flags.
        let mut is_mode = false;
        for c in cluster.chars() {
            if crate::args::is_mode_letter(c) {
                is_mode = true;
                break;
            }
            match c {
                'c' => verbosity = Some('c'),
                'v' => verbosity = Some('v'),
                _ => {}
            }
        }
        if is_mode {
            // gvnix: GNU concatenates `argv[optind - 1]` — the whole argument, option
            // letters and value alike (`-Rv755` is one mode, measured).
            found.push(String::from_utf8_lossy(b).into_owned());
        }
    }
    NegativeModes {
        mode: if found.is_empty() {
            None
        } else {
            Some(found.join(","))
        },
        verbosity,
        preserve_root,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn os(v: &[&str]) -> Vec<OsString> {
        v.iter().map(OsString::from).collect()
    }

    fn mode(args: &[OsString]) -> Option<String> {
        extract_negative_modes(args).mode
    }

    /// Upstream's own four cases (`chmod.rs:894-917`, `test_extract_negative_modes`),
    /// kept as they are.
    #[test]
    fn upstream_cases() {
        assert_eq!(mode(&os(&["-w", "-r", "file"])).as_deref(), Some("-w,-r"));
        assert_eq!(mode(&os(&["-w", "file", "-r"])).as_deref(), Some("-w,-r"));
        assert_eq!(mode(&os(&["-w", "--", "-r", "f"])).as_deref(), Some("-w"));
        assert_eq!(mode(&os(&["--", "-r", "file"])), None);
    }

    /// The last-wins settings, in the order the options appear (measured: `-v -c` reports
    /// like `-c`, and `--no-preserve-root --preserve-root` preserves).
    #[test]
    fn the_last_of_a_repeated_setting_wins() {
        assert_eq!(
            extract_negative_modes(&os(&["-v", "-c", "755", "f"])).verbosity,
            Some('c')
        );
        assert_eq!(
            extract_negative_modes(&os(&["-c", "-v", "755", "f"])).verbosity,
            Some('v')
        );
        assert_eq!(
            extract_negative_modes(&os(&["--verbose", "--changes", "755", "f"])).verbosity,
            Some('c')
        );
        // the letters before a mode letter in a cluster are flags as well
        assert_eq!(
            extract_negative_modes(&os(&["-vc755", "f"])).verbosity,
            Some('c')
        );
        assert_eq!(
            extract_negative_modes(&os(&["--no-preserve-root", "755", "/"])).preserve_root,
            Some(false)
        );
        assert_eq!(
            extract_negative_modes(&os(&["--no-p", "--preserve", "755", "/"])).preserve_root,
            Some(true)
        );
        // after `--` nothing is an option
        assert_eq!(
            extract_negative_modes(&os(&["--", "-c", "-v", "f"])).verbosity,
            None
        );
    }

    /// The letters GNU's optstring adds, and the long-option value it must skip.
    #[test]
    fn gnu_option_string() {
        for a in ["-a+w", "-u+x", "-,r", "-+r", "-=r", "-0", "-777"] {
            assert_eq!(mode(&os(&[a, "f"])).as_deref(), Some(a), "{a}");
        }
        // a cluster of flags followed by a mode letter: the whole word is the mode
        assert_eq!(mode(&os(&["-Rv755", "f"])).as_deref(), Some("-Rv755"));
        // `-h`/`-Z` are not in the optstring, so they are options, not modes
        assert_eq!(mode(&os(&["-h", "f"])), None);
        assert_eq!(mode(&os(&["-Z", "f"])), None);
        // `--reference`'s value is consumed by glibc, whatever it looks like
        assert_eq!(mode(&os(&["--reference", "-w", "f"])), None);
        assert_eq!(mode(&os(&["--ref", "-w", "f"])), None);
        assert_eq!(mode(&os(&["--reference=-w", "f"])), None);
        // a bare `-`, and anything after `--`, are operands
        assert_eq!(mode(&os(&["-"])), None);
        assert_eq!(mode(&os(&["--", "-w"])), None);
    }

    /// The nine characters of GNU's `strmode`, `S`/`T` for an unusual bit without the
    /// execute bit of the same triplet (measured: `chmod -v u+s f` prints `rwSrw-r--`).
    #[test]
    fn permissions_text() {
        let t = |m: u32| String::from_utf8(display_permissions_unix(m)).expect("ascii");
        assert_eq!(t(0o0000), "---------");
        assert_eq!(t(0o7777), "rwsrwsrwt");
        assert_eq!(t(0o644), "rw-r--r--");
        assert_eq!(t(0o4664), "rwSrw-r--");
        assert_eq!(t(0o1500), "r-x-----T");
        assert_eq!(t(0o6755), "rwsr-sr-x");
        assert_eq!(t(0o2755), "rwxr-sr-x");
        assert_eq!(t(0o1755), "rwxr-xr-t");
    }
}
