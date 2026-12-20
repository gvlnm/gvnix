// Code copied from vendor/uutils-* goes in this directory (08 §1.1): keep the MIT
// header and add `// upstream: <path>@<commit>` markers to every copied item.
//
// upstream: vendor/uutils-coreutils/src/uu/pathchk/src/pathchk.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
//! The checks of `pathchk`, adapted from upstream (08 §1.1). The operating mode and
//! the check functions keep upstream's names and shapes; the bodies follow GNU 9.4's
//! order, which upstream does not match in five places (each marked `// gvnix:`, all
//! listed in `UPSTREAM.md`):
//!
//!   1. the empty-name refusal comes first (as upstream's `check_path` has it),
//!   2. `-P`'s leading-`-` check comes before the file-system check (upstream ran
//!      `check_default` first; measured: `pathchk -P /etc/passwd/-x` reports the `-`),
//!   3. `-p`'s character check comes before any length check, over all components
//!      (upstream checked lengths per component first; measured: `-p 15a/é` reports
//!      `é`),
//!   4. the `-p` name limit is 255, not upstream's 256 (measured: a 256-character
//!      name is `limit 255 exceeded by length 256`),
//!   5. without `-p`, the limits are checked only for a name that does not exist, and
//!      never when it exists (measured, and spec card §7 pitfall 3); upstream checked
//!      lengths before the lookup and also ran the lookup in `-p` mode.
//!
//! The messages are GNU's wording (measured, `cargo xtask gnu-run pathchk -- …`), the
//! quoting GNU's (`quotef` for the file-system errors — quoted only when needed; the
//! other messages' names `quoteaf`, `''`; characters `‘‘`, spec card §7), and every
//! diagnostic is an error record on `:err` (04 §8).

use gvnix_applet_api::AuthFs;
use gvnix_applet_api::prelude::*;
use std::ffi::OsStr;
use std::io::ErrorKind;
use std::path::Path;

// operating mode
// upstream: enum Mode { Default, Basic, Extra, Both }
/// The operating mode, from the three flags (spec card §2): upstream's `uumain`
/// mapping. `Copy`: `run.rs` checks every operand with the same mode.
#[derive(Clone, Copy, Debug)]
pub enum Mode {
    /// use filesystem to determine information and limits
    Default,
    /// check basic compatibility with POSIX (`-p`)
    Basic,
    /// check for leading dashes and empty names (`-P`)
    Extra,
    /// a combination of `Basic` and `Extra` (`--portability`)
    Both,
}

impl Mode {
    /// upstream: the mapping in `uumain` (`is_posix`, `is_posix_special`,
    /// `is_portability`).
    pub fn from_flags(posix: bool, posix_special: bool, portability: bool) -> Mode {
        if (posix && posix_special) || portability {
            Mode::Both
        } else if posix {
            Mode::Basic
        } else if posix_special {
            Mode::Extra
        } else {
            Mode::Default
        }
    }

    /// Whether this mode consults the file system at all. `--portability` implies
    /// `-p`, and `-p` touches nothing (spec card §1, §2; measured:
    /// `-p /etc/passwd/x` exits 0).
    pub fn uses_fs(&self) -> bool {
        !matches!(self, Mode::Basic | Mode::Both)
    }
}

// a few global constants as used in the GNU implementation
// upstream: const POSIX_PATH_MAX: usize = 256;
// gvnix: fix — GNU's limit is 255: a 256-character name is refused with
// `limit 255 exceeded by length 256` (measured). Upstream's 256 let a 256-character
// name through and printed `limit 256 exceeded by length 257`.
const POSIX_PATH_MAX: usize = 255;
// upstream: const POSIX_NAME_MAX: usize = 14;
const POSIX_NAME_MAX: usize = 14;

/// One NAME, checked as GNU's `validate_file_name` does, in order (spec card §7): the
/// first check that fails is the name's only message. Every message is an error
/// record on `:err` (04 §8), which sets the status to 1.
///
/// `name` is the operand as typed; `fs` is the run's [`AuthFs`] (never `std::fs`),
/// and only the modes that consult the file system (spec card §5: without `-p`) reach
/// it.
pub fn check_path(
    name: &OsStr,
    mode: Mode,
    fs: &AuthFs,
    limits: &mut FsLimits,
    io: &mut StageIo,
    prog: &str,
) -> bool {
    let bytes = name.as_encoded_bytes();

    // 1. An empty name is refused in any portability mode, before anything else
    //    (upstream: `check_path`'s first check; measured: `-p ''`, `-P ''`,
    //    `--portability ''` are all `empty file name`, and no lookup happens).
    if !matches!(mode, Mode::Default) && bytes.is_empty() {
        emit(io, prog, name, "empty file name", None);
        return false;
    }

    // 2. `-P` (or `--portability`): a leading `-` in any component. The message names
    //    the whole file name, quoted (measured: `a/-b` reports `'a/-b'`, not `'-b'`;
    //    upstream quoted the component). One message per name: the first component
    //    wins (measured: `-P -- -x/-y` reports `-x/-y` once).
    if matches!(mode, Mode::Extra | Mode::Both) && first_dashed_component(bytes).is_some() {
        emit(
            io,
            prog,
            name,
            &format!("leading '-' in a component of file name {}", quoteaf(name)),
            None,
        );
        return false;
    }

    // 3. `-p` (or `--portability`): the first non-portable character, over all
    //    components, before any length check (measured: `-p 15a/é` reports `é`, not
    //    the 15-character component; `-p <255 a's + é>` reports `é`, not the length).
    if matches!(mode, Mode::Basic | Mode::Both)
        && let Some(bad) = first_unportable(bytes)
    {
        emit(
            io,
            prog,
            name,
            &format!(
                "non-portable character {} in file name {}",
                quote_char(bytes, bad),
                quoteaf(name)
            ),
            None,
        );
        return false;
    }

    // 4a. `-p` lengths, with the POSIX minimums and no file-system access at all
    //     (spec card §2: component 14, name 255). The whole name first, then the
    //     components (measured: `-p <20 a's>/236 a's>` reports the name limit even
    //     though the component is over 14 too).
    if matches!(mode, Mode::Basic | Mode::Both) {
        return check_posix_lengths(name, bytes, io, prog);
    }

    // 4b. Without `-p`: the file system (spec card §1, §6, §7 pitfall 3).
    check_with_fs(name, bytes, fs, limits, io, prog)
}

/// The `statfs` name limits of the directories above the operands, cached for the run
/// (05 §G10): a `statfs` per name was over 2x GNU's whole run on the bench (pathchk-2,
/// job 217), because GNU asks the file system once per limit and keeps the answer.
/// The cache is bounded by the distinct directories among the operands, so the memory
/// stays with the data (card: `bounded_memory`).
pub struct FsLimits {
    entries: Vec<(std::path::PathBuf, Option<usize>)>,
}

impl FsLimits {
    /// upstream: fresh — upstream had no cache (one `statfs` per name, like ours did).
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    /// The `name_max` of the deepest existing directory above `name`: the cached
    /// answer when this run has already asked about that directory, `fs.statfs`
    /// otherwise. `None` when no directory above can be asked (unsupported platform
    /// or nothing above resolves).
    fn name_max(&mut self, name: &OsStr, fs: &AuthFs) -> Option<usize> {
        let dir = match Path::new(name).parent() {
            Some(d) => d.to_path_buf(),
            None => return None,
        };
        if let Some((_, m)) = self.entries.iter().find(|(d, _)| *d == dir) {
            return *m;
        }
        let m = deepest_dir_name_max(name, fs);
        self.entries.push((dir, m));
        m
    }
}

/// The whole name over 255, or a component over 14 (spec card §7 pitfall 4): the name
/// first, quoted `''` (GNU's `quoteaf`); the component quoted `‘‘` (GNU's `quote()`,
/// spec card §7: "the component quoted ‘’").
fn check_posix_lengths(name: &OsStr, bytes: &[u8], io: &mut StageIo, prog: &str) -> bool {
    let total = bytes.len();
    if total > POSIX_PATH_MAX {
        emit(
            io,
            prog,
            name,
            &format!(
                "limit {POSIX_PATH_MAX} exceeded by length {total} of file name {}",
                quoteaf(name)
            ),
            None,
        );
        return false;
    }
    for (start, end) in components(bytes) {
        let len = end - start;
        if len > POSIX_NAME_MAX {
            emit(
                io,
                prog,
                name,
                &format!(
                    "limit {POSIX_NAME_MAX} exceeded by length {len} of file name component {}",
                    quote_name(&os_at(bytes, start, end), QuoteStyle::Locale)
                ),
                None,
            );
            return false;
        }
    }
    true
}

/// Without `-p` (spec card §7 pitfall 3): the name is looked up (`lstat`). Found: no
/// length checks. Not found (`ENOENT`): the length checks with the file system's
/// limits (§6), the empty name quoted — the one exception. Any other error is the
/// message with the name quoted GNU's `quotef` (only when needed; the empty name's
/// `''`).
fn check_with_fs(
    name: &OsStr,
    bytes: &[u8],
    fs: &AuthFs,
    limits: &mut FsLimits,
    io: &mut StageIo,
    prog: &str,
) -> bool {
    match fs.metadata(Path::new(name), false) {
        // Found: no length checks (spec card §7 pitfall 3).
        Ok(_) => true,
        Err(e) if e.kind() == ErrorKind::NotFound => {
            if bytes.is_empty() {
                // `pathchk: '': No such file or directory` (measured; the empty name
                // is the one quoted file-system message, pitfall 3).
                emit(
                    io,
                    prog,
                    name,
                    &format!("{}: {}", quoteaf(name), error_text(&e)),
                    Some(&e),
                );
                return false;
            }
            check_fs_lengths(name, bytes, fs, limits, io, prog)
        }
        Err(e) => {
            // GNU's `quotef` (quote only when needed), measured (job 222):
            // `pathchk '/etc/passwd/a b'` → `pathchk: '/etc/passwd/a b': Not a
            // directory`, `"/etc/passwd/it's"` in double quotes, `'/root/a b/c'`
            // Permission denied. The core's `quote_name` in the `ShellEscape` style is
            // `quotef`, and it gives the empty name's `''` too, so no branch is needed.
            emit(
                io,
                prog,
                name,
                &format!(
                    "{}: {}",
                    quote_name(name, QuoteStyle::ShellEscape),
                    error_text(&e)
                ),
                Some(&e),
            );
            false
        }
    }
}

/// The length checks of a name that does not exist (spec card §6): the whole name
/// over the platform's `PATH_MAX`, then a component over the `statfs` `name_max` of
/// the deepest existing directory above it. Both messages are GNU's (measured:
/// `limit 255 exceeded by length 256 of file name component '…'`).
fn check_fs_lengths(
    name: &OsStr,
    bytes: &[u8],
    fs: &AuthFs,
    limits: &mut FsLimits,
    io: &mut StageIo,
    prog: &str,
) -> bool {
    let total = bytes.len();
    // gvnix: `Option` — an unsupported platform has no constant to check against, and
    // the check is skipped rather than guessed at.
    if let Some(max) = crate::platform::path_max()
        && let Some((limit, len)) = path_max_refusal(total, max)
    {
        emit(
            io,
            prog,
            name,
            &format!(
                "limit {limit} exceeded by length {len} of file name {}",
                quoteaf(name)
            ),
            None,
        );
        return false;
    }
    if let Some(name_max) = limits.name_max(name, fs) {
        for (start, end) in components(bytes) {
            let len = end - start;
            if len > name_max {
                emit(
                    io,
                    prog,
                    name,
                    &format!(
                        "limit {name_max} exceeded by length {len} of file name component {}",
                        quote_name(&os_at(bytes, start, end), QuoteStyle::Locale)
                    ),
                    None,
                );
                return false;
            }
        }
    }
    true
}

/// GNU's whole-name refusal against the platform's `PATH_MAX`, in GNU's own terms
/// (coreutils `pathchk.c` checks `len >= path_max` and prints `path_max - 1`, so a
/// 4096-byte name on Linux reports `limit 4095 exceeded by length 4096`). Unit test
/// only: on Linux the kernel's `lstat` answers `ENAMETOOLONG` for any name this long
/// before the check is reached. `None` when the name fits, or there is no limit.
fn path_max_refusal(total: usize, path_max: usize) -> Option<(usize, usize)> {
    if path_max > 0 && total >= path_max {
        Some((path_max - 1, total))
    } else {
        None
    }
}

/// The `statfs(dir).name_max` of the deepest existing directory above `name` (spec
/// card §6: GNU's `pathconf(_PC_NAME_MAX)`). The walk goes up from the name's parent;
/// an empty directory path (a relative name whose first component does not exist)
/// means the working directory, `.`. `None` when no directory above can be asked:
/// the component check is then skipped rather than guessed at.
fn deepest_dir_name_max(name: &OsStr, fs: &AuthFs) -> Option<usize> {
    let mut dir = Path::new(name).parent();
    loop {
        let d = dir?;
        // GNU asks the directory itself; an empty path is the working directory.
        let probe = if d.as_os_str().is_empty() {
            Path::new(".")
        } else {
            d
        };
        if let Ok(st) = fs.statfs(probe) {
            return st
                .name_max
                .map(|n| usize::try_from(n).unwrap_or(usize::MAX));
        }
        dir = d.parent();
    }
}

/// The index of the first byte of a component that starts with `-`, or `None`. An
/// empty component (from a doubled slash) is not one (spec card §7 pitfall 5:
/// `-P a//b` passes); only the whole name can be empty, and that was checked first.
fn first_dashed_component(bytes: &[u8]) -> Option<usize> {
    for (start, end) in components(bytes) {
        if end > start && bytes[start] == b'-' {
            return Some(start);
        }
    }
    None
}

/// GNU's portable character set (spec card §2): `A-Z a-z 0-9 . _ -`.
const VALID_CHARS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789._-";

/// The index of the first byte that is not portable, or `None`. The check runs per
/// component: the `/` separators are not part of any name and are never checked
/// (measured: `pathchk -p a/b/c` is silent). A multibyte character is walked byte by
/// byte; every byte of a non-ASCII character is outside the set, so the first byte of
/// the first non-portable character is what is found (the character itself is kept
/// whole for the message, spec card §7 pitfall 2).
fn first_unportable(bytes: &[u8]) -> Option<usize> {
    for (start, end) in components(bytes) {
        if let Some(off) = bytes[start..end]
            .iter()
            .position(|b| !VALID_CHARS.contains(b))
        {
            return Some(start + off);
        }
    }
    None
}

/// The character at `bytes[i..]` as GNU quotes it: `‘c’` (`quote()`, spec card §7
/// pitfall 2: the character quoted `‘‘`). A multibyte character stays whole. When the
/// bytes are not valid UTF-8 GNU decodes one character with `mbrtowc`, which fails, and
/// quotes the single byte as `\ooo`: `pathchk -p $'a\377'` reports `‘\377’` (measured,
/// job 222; `xtask` itself cannot carry the byte — it takes UTF-8 arguments only — so
/// the byte is pinned by the unit test and the `OsString` test in `tests/uutils.rs`).
/// A character that decodes fully stays whole even when a later byte does not.
fn quote_char(bytes: &[u8], i: usize) -> String {
    let rest = &bytes[i..];
    // GNU's `mbrtowc` reads one character: the whole first character when the bytes
    // start with one (the decode error, if any, is after it), otherwise the single
    // byte itself — which is what gets the `\ooo` quoting.
    let decoded = match std::str::from_utf8(rest) {
        Ok(s) => Some(s),
        Err(e) => std::str::from_utf8(&rest[..e.valid_up_to()]).ok(),
    };
    match decoded.and_then(|s| s.chars().next()) {
        Some(c) => quote_arg(&c.to_string()),
        // the byte itself, through GNU's `quote()`, which escapes an unprintable
        // byte as `\377` itself (as `date`'s `invalid date ‘\377’` does); a pre-
        // escaped string would be escaped a second time
        None => quote_name(&os_at(bytes, i, i + 1), QuoteStyle::Locale),
    }
}

/// The byte ranges of the components of `bytes`, split on `/`. Doubled slashes give
/// empty ranges (spec card §7 pitfall 5); the trailing slash of `a/` gives one empty
/// range at the end.
fn components(bytes: &[u8]) -> impl Iterator<Item = (usize, usize)> + '_ {
    let mut start = 0;
    std::iter::from_fn(move || {
        if start > bytes.len() {
            return None;
        }
        let end = bytes[start..].iter().position(|&b| b == b'/');
        let (s, e) = (start, start + end.unwrap_or(bytes.len() - start));
        start = e + 1;
        Some((s, e))
    })
}

/// `bytes[start..end]` as an `OsStr`, for quoting a component: the platform helper
/// behind it (04 §6), exact where the encoded bytes are the OS bytes, lossy elsewhere
/// (the same reading the file-system message above uses).
fn os_at(bytes: &[u8], start: usize, end: usize) -> std::ffi::OsString {
    crate::platform::os_from_bytes(&bytes[start..end])
}

/// One diagnostic: an error record on `:err` (04 §8), rendered `<prog>: <message>` in
/// text mode, with the errno and code when it came from a file-system call. The status
/// becomes 1 ([`StageIo::err_record`]).
fn emit(io: &mut StageIo, prog: &str, name: &OsStr, message: &str, e: Option<&std::io::Error>) {
    // the record carries the checked name (04 §8, as mkfifo's records do): the
    // message already holds it, `path` is for routing and for the JSONL form.
    let rec = match e {
        Some(e) => ErrRecord::new(prog, message).path(Path::new(name)).io(e),
        None => ErrRecord::new(prog, message).path(Path::new(name)),
    };
    let _ = io.err_record(rec);
}

/// GNU's `quoteaf` (spec card §7: the name quoted `''`): shell-escape, always quoted,
/// control bytes as `$'\n'` (as `applets/mkfifo/src/run.rs` uses it).
fn quoteaf(name: &OsStr) -> String {
    quote_name(name, QuoteStyle::ShellEscapeAlways)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A name's bytes and the components GNU's checks would see, as ranges.
    type Case<'a> = (&'a [u8], Vec<(usize, usize)>);

    /// The component split, including the empty ranges of doubled and trailing
    /// slashes (spec card §7 pitfall 5).
    #[test]
    fn components_split_on_slashes() {
        let cases: &[Case] = &[
            (b"a/b/c", vec![(0, 1), (2, 3), (4, 5)]),
            (b"a//b", vec![(0, 1), (2, 2), (3, 4)]),
            (b"a/", vec![(0, 1), (2, 2)]),
            (b"", vec![(0, 0)]),
            (b"/", vec![(0, 0), (1, 1)]),
        ];
        for (bytes, want) in cases {
            let got: Vec<(usize, usize)> = components(bytes).collect();
            assert_eq!(&got, want, "{bytes:?}");
        }
        // the ranges name the components back
        let bytes = b"a//b".as_slice();
        let parts: Vec<&[u8]> = components(bytes).map(|(s, e)| &bytes[s..e]).collect();
        assert_eq!(parts, vec![&b"a"[..], &b""[..], &b"b"[..]]);
    }

    /// GNU's portable set (spec card §2): the first non-portable byte, per component
    /// — the `/` separators are never checked (measured: `-p a/b/c` is silent).
    #[test]
    fn first_unportable_finds_the_first_bad_byte() {
        assert_eq!(first_unportable(b"good_name-1.2"), None);
        assert_eq!(first_unportable(b"a/b/c"), None);
        assert_eq!(first_unportable(b"//"), None);
        assert_eq!(first_unportable(b"a b"), Some(1));
        assert_eq!(first_unportable("aé".as_bytes()), Some(1)); // the é starts at byte 1 (UTF-8 C3 A9)
        assert_eq!(first_unportable(b"a/b c"), Some(3));
        assert_eq!(first_unportable(b"/a b"), Some(2));
        assert_eq!(first_unportable(b""), None);
    }

    /// A leading `-` in a component (spec card §7 pitfall 1); an empty component is
    /// not one (pitfall 5).
    #[test]
    fn dashed_components() {
        assert_eq!(first_dashed_component(b"-x"), Some(0));
        assert_eq!(first_dashed_component(b"a/-b"), Some(2));
        assert_eq!(first_dashed_component(b"a//b"), None);
        assert_eq!(first_dashed_component(b"-"), Some(0));
        assert_eq!(first_dashed_component(b""), None);
    }

    /// The mode mapping (upstream's `uumain`) and the file-system use of each mode.
    #[test]
    fn mode_mapping() {
        let disc = |m: Mode| std::mem::discriminant(&m);
        assert_eq!(
            disc(Mode::from_flags(false, false, false)),
            disc(Mode::Default)
        );
        assert_eq!(
            disc(Mode::from_flags(true, false, false)),
            disc(Mode::Basic)
        );
        assert_eq!(
            disc(Mode::from_flags(false, true, false)),
            disc(Mode::Extra)
        );
        assert_eq!(disc(Mode::from_flags(true, true, false)), disc(Mode::Both));
        assert_eq!(disc(Mode::from_flags(false, false, true)), disc(Mode::Both));
        assert!(!Mode::Basic.uses_fs() && !Mode::Both.uses_fs());
        assert!(Mode::Default.uses_fs() && Mode::Extra.uses_fs());
    }

    /// The POSIX limits are GNU's: name 255, component 14 (spec card §7 pitfall 4,
    /// measured).
    #[test]
    fn the_posix_limits_are_gnus() {
        assert_eq!(POSIX_PATH_MAX, 255);
        assert_eq!(POSIX_NAME_MAX, 14);
    }

    /// The character quoting of spec card §7 pitfall 2: `‘é’`, `‘ ’`, and a whole
    /// multibyte character; an invalid byte is GNU's own: the single byte as `\ooo`
    /// (`‘\377’`, measured, job 222), not the replacement character.
    #[test]
    fn chars_are_quoted_as_gnu_quotes_them() {
        use gvnix_applet_api::locale::{Codeset, CodesetScope};
        let _utf8 = CodesetScope::set(Codeset::Utf8);
        assert_eq!(quote_char("é".as_bytes(), 0), "\u{2018}é\u{2019}");
        assert_eq!(quote_char(b" ", 0), "\u{2018} \u{2019}");
        assert_eq!(quote_char("aé".as_bytes(), 1), "\u{2018}é\u{2019}");
        // the invalid byte itself, quoted `\ooo` (GNU: `pathchk -p $'a\377'`)
        assert_eq!(quote_char(b"a\xff", 1), "\u{2018}\\377\u{2019}");
        // a whole character stays whole when a later byte is invalid
        assert_eq!(quote_char(b"\xc3\xa9\xff", 0), "\u{2018}é\u{2019}");
        // and the escaped byte's octal is three digits, GNU's own width
        assert_eq!(quote_char(b"\x80", 0), "\u{2018}\\200\u{2019}");
    }

    /// GNU's whole-name refusal: `len >= PATH_MAX` is refused, reporting
    /// `limit PATH_MAX-1` (job 222, review; coreutils `pathchk.c`). The old `> max`
    /// let a 4096-byte name through and reported `4096`.
    #[test]
    fn the_path_max_refusal_is_gnus() {
        assert_eq!(path_max_refusal(4096, 4096), Some((4095, 4096)));
        assert_eq!(path_max_refusal(5000, 4096), Some((4095, 5000)));
        assert_eq!(path_max_refusal(4095, 4096), None);
        assert_eq!(path_max_refusal(0, 4096), None);
        // no `PATH_MAX` to check against: never refuses, never underflows
        assert_eq!(path_max_refusal(5000, 0), None);
    }
}
