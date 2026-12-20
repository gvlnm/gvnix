//! GNU's file-name canonicalizer on Unix: a port of gnulib `lib/canonicalize.c`
//! (`canonicalize_filename_mode_stk`, coreutils 9.4 lines 172-448), first written for the
//! `realpath` applet (its review, 2026-11-16) and moved here so `realpath`, `readlink` and
//! `AuthFs::canonicalize` share one answer. Line numbers are coreutils-9.4's.
//!
//! It works on bytes as the C does: `rname` is the result so far (absolute, no trailing
//! `/` except the root) and `rest` what is left of the name (GNU's `start`/`end`).

use crate::{CanonLinks, CanonMode};
use std::collections::HashSet;
use std::ffi::OsStr;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

const SLASH: u8 = b'/';
/// `SYMLINKS_TO_LOOK_FOR_LOOPS` (canonicalize.c:338).
const LOOP_CHECK_AFTER: u32 = 20;
/// The bound GNU lacks (api-0.88, ln's CONTRACT_REQUEST.md §3): a link whose target
/// re-embeds itself (`self -> self/self`) makes new text at every step, so the cycle test
/// never fires and gnulib walks until memory runs out. After this many follows the walk
/// answers as it does for a cycle it can see: `ELOOP`, or the component kept as written
/// for [`CanonMode::Missing`]. The kernel stops at 40 (`MAXSYMLINKS`); a tree that needs
/// more distinct links than this is not one GNU answers either in practice.
const MAX_FOLLOWS: u32 = 128;

fn path(b: &[u8]) -> &Path {
    Path::new(OsStr::from_bytes(b))
}

fn os_err(n: i32) -> io::Error {
    io::Error::from_raw_os_error(n)
}

/// `suffix_requires_dir_check` (canonicalize.c:72-95): a trailing `/`, `/.` or `/./`, or a
/// `/..` anywhere after this component, means it must be a searchable directory.
fn suffix_requires_dir_check(end: &[u8]) -> bool {
    let mut i = 0;
    while i < end.len() && end[i] == SLASH {
        while i < end.len() && end[i] == SLASH {
            i += 1;
        }
        if i >= end.len() {
            return true;
        }
        if end[i] != b'.' {
            return false;
        }
        i += 1;
        if i >= end.len() || (end[i] == b'.' && (i + 1 >= end.len() || end[i + 1] == SLASH)) {
            return true;
        }
    }
    false
}

/// Drops the last component, staying at the root (canonicalize.c:292-295, 409-411).
fn pop_component(rname: &mut Vec<u8>) {
    if rname.len() <= 1 {
        return;
    }
    match rname[..rname.len() - 1].iter().rposition(|&c| c == SLASH) {
        Some(i) => rname.truncate(i + 1),
        None => rname.truncate(1),
    }
}

/// `stat(2)` (`file_accessible`, `dir_check` with a `/` suffix: canonicalize.c:54-117).
fn accessible(b: &[u8]) -> io::Result<()> {
    std::fs::metadata(path(b)).map(|_| ())
}

/// The `else if (! (…))` of canonicalize.c:417-426 after a component that is not a link
/// (or was not looked at under `CAN_NOLINKS`): is it acceptable, and if not, which errno.
fn check_component(
    rname: &[u8],
    end: &[u8],
    mode: CanonMode,
    nolinks: bool,
    readlink_err: Option<io::Error>,
) -> io::Result<()> {
    if mode == CanonMode::Missing {
        return Ok(());
    }
    let mut err = readlink_err;
    let ok = if suffix_requires_dir_check(end) {
        let mut with_slash = rname.to_vec();
        with_slash.push(SLASH);
        accessible(&with_slash).map_err(|e| err = Some(e)).is_ok()
    } else if !nolinks {
        // `errno == EINVAL`: readlink says "not a link", which is fine
        err.as_ref().and_then(io::Error::raw_os_error) == Some(libc::EINVAL)
    } else if !end.is_empty() {
        true
    } else {
        accessible(rname).map_err(|e| err = Some(e)).is_ok()
    };
    if ok {
        return Ok(());
    }
    // the last component may be missing (canonicalize.c:423-425)
    if mode == CanonMode::AllButLast
        && err.as_ref().and_then(io::Error::raw_os_error) == Some(libc::ENOENT)
        && end.iter().all(|&c| c == SLASH)
    {
        return Ok(());
    }
    Err(err.unwrap_or_else(|| os_err(libc::EINVAL)))
}

/// One pass of `canonicalize_filename_mode`; `nolinks` is `CAN_NOLINKS`.
fn canon_once(cwd: &[u8], name: &[u8], mode: CanonMode, nolinks: bool) -> io::Result<Vec<u8>> {
    if name.is_empty() {
        return Err(os_err(libc::ENOENT)); // canonicalize.c:196-200
    }
    let mut rname = if name[0] == SLASH {
        b"/".to_vec()
    } else {
        let mut c = cwd.to_vec();
        while c.len() > 1 && c.ends_with(&[SLASH]) {
            c.pop();
        }
        c
    };
    let mut rest = name.to_vec();
    let mut num_links = 0u32;
    let mut follows = 0u32;
    let mut seen: HashSet<(u64, u64, Vec<u8>)> = HashSet::new();
    loop {
        let start = rest.iter().position(|&c| c != SLASH).unwrap_or(rest.len());
        if start >= rest.len() {
            break;
        }
        let stop = rest[start..]
            .iter()
            .position(|&c| c == SLASH)
            .map_or(rest.len(), |i| start + i);
        let comp = &rest[start..stop];
        let end = rest[stop..].to_vec();
        if comp == b"." {
        } else if comp == b".." {
            pop_component(&mut rname);
        } else {
            if rname.last() != Some(&SLASH) {
                rname.push(SLASH);
            }
            rname.extend_from_slice(comp);
            if nolinks {
                check_component(&rname, &end, mode, true, None)?;
            } else {
                match std::fs::read_link(path(&rname)) {
                    Ok(target) => {
                        let mut keep = false;
                        follows += 1;
                        if follows > MAX_FOLLOWS {
                            if mode == CanonMode::Missing {
                                keep = true;
                            } else {
                                return Err(os_err(libc::ELOOP));
                            }
                        } else if num_links < LOOP_CHECK_AFTER {
                            num_links += 1;
                        } else {
                            // the cycle test: (parent directory, remaining text) seen before
                            // (canonicalize.c:340-364)
                            let parent = &rname[..rname.len() - comp.len()];
                            let st = std::fs::metadata(path(parent))?;
                            let key = (st.dev(), st.ino(), rest[start..].to_vec());
                            if !seen.insert(key) {
                                if mode == CanonMode::Missing {
                                    keep = true;
                                } else {
                                    return Err(os_err(libc::ELOOP));
                                }
                            }
                        }
                        if !keep {
                            let target = target.as_os_str().as_bytes();
                            if target.first() == Some(&SLASH) {
                                rname = b"/".to_vec();
                            } else {
                                pop_component(&mut rname);
                            }
                            let mut spliced = target.to_vec();
                            spliced.extend_from_slice(&end);
                            rest = spliced;
                            continue;
                        }
                    }
                    Err(e) => check_component(&rname, &end, mode, false, Some(e))?,
                }
            }
        }
        rest = end;
    }
    if rname.len() > 1 && rname.ends_with(&[SLASH]) {
        rname.pop();
    }
    Ok(rname)
}

pub fn canonicalize(
    cwd: &Path,
    name: &Path,
    mode: CanonMode,
    links: CanonLinks,
) -> io::Result<PathBuf> {
    let cwd_abs;
    let cwd = if cwd.is_absolute() {
        cwd
    } else {
        cwd_abs = std::fs::canonicalize(cwd)?;
        &cwd_abs
    };
    let cwd = cwd.as_os_str().as_bytes();
    let name = name.as_os_str().as_bytes();
    let out = match links {
        CanonLinks::Follow => canon_once(cwd, name, mode, false)?,
        CanonLinks::Keep => canon_once(cwd, name, mode, true)?,
        // realpath -L (realpath.c:96-108): `..` first, then the links of what is left
        CanonLinks::Logical => {
            let first = canon_once(cwd, name, mode, true)?;
            canon_once(cwd, &first, mode, false)?
        }
    };
    Ok(PathBuf::from(OsStr::from_bytes(&out)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn suffixes_that_need_a_directory() {
        for (end, want) in [
            ("", false),
            ("/", true),
            ("//", true),
            ("/.", true),
            ("/./", true),
            ("/..", true),
            ("/../y", true),
            ("/x", false),
            ("/.x", false),
        ] {
            assert_eq!(suffix_requires_dir_check(end.as_bytes()), want, "{end:?}");
        }
    }

    #[test]
    fn pop_stays_at_the_root() {
        for (a, b) in [("/a/b", "/a/"), ("/a", "/"), ("/", "/"), ("/ab", "/")] {
            let mut v = a.as_bytes().to_vec();
            pop_component(&mut v);
            assert_eq!(v, b.as_bytes(), "{a}");
        }
    }

    /// The cases `AuthFs::canonicalize` got wrong before (realpath's measurements), and the
    /// three link modes.
    #[test]
    fn gnu_answers() {
        let d = tempfile::tempdir().unwrap();
        let r = std::fs::canonicalize(d.path()).unwrap();
        std::fs::create_dir_all(r.join("d/sub")).unwrap();
        std::fs::write(r.join("f"), "").unwrap();
        symlink("f", r.join("l")).unwrap();
        symlink("d/sub", r.join("ls")).unwrap();
        symlink("loop2", r.join("loop1")).unwrap();
        symlink("loop1", r.join("loop2")).unwrap();
        let c = |p: &str, m, l| canonicalize(&r, Path::new(p), m, l);
        use CanonLinks::*;
        use CanonMode::*;
        let errno = |p: &str, m| c(p, m, Follow).unwrap_err().raw_os_error();
        assert_eq!(errno("l/", AllButLast), Some(libc::ENOTDIR));
        assert_eq!(errno("l/..", AllButLast), Some(libc::ENOTDIR));
        assert_eq!(errno("nonexistent/.", AllButLast), Some(libc::ENOENT));
        assert_eq!(errno("loop1", AllButLast), Some(libc::ELOOP));
        assert_eq!(errno("", Missing), Some(libc::ENOENT));
        assert_eq!(c("loop1", Missing, Follow).unwrap(), r.join("loop1"));
        assert_eq!(c("missing", AllButLast, Follow).unwrap(), r.join("missing"));
        assert!(c("missing", Existing, Follow).is_err());
        assert_eq!(c("ls/..", AllButLast, Follow).unwrap(), r.join("d"));
        assert_eq!(c("ls/..", AllButLast, Logical).unwrap(), r.clone());
        assert_eq!(c("ls/../l", AllButLast, Keep).unwrap(), r.join("l"));
        assert_eq!(c("/", Existing, Follow).unwrap(), Path::new("/"));
        assert_eq!(c("//x/../", Missing, Follow).unwrap(), Path::new("/"));
    }

    /// api-0.88: a link that re-embeds itself ends (GNU 9.4 runs until memory is gone),
    /// with the answers of a cycle; a chain of 60 distinct links (past the kernel's 40,
    /// below the bound) still resolves as GNU's does.
    #[test]
    fn a_self_embedding_link_ends() {
        let d = tempfile::tempdir().unwrap();
        let r = std::fs::canonicalize(d.path()).unwrap();
        symlink("self/self", r.join("self")).unwrap();
        std::fs::write(r.join("end"), "").unwrap();
        symlink("end", r.join("c0")).unwrap();
        for i in 1..60 {
            symlink(format!("c{}", i - 1), r.join(format!("c{i}"))).unwrap();
        }
        let c = |p: &str, m| canonicalize(&r, Path::new(p), m, CanonLinks::Follow);
        let t = std::time::Instant::now();
        for m in [CanonMode::Existing, CanonMode::AllButLast] {
            assert_eq!(c("self", m).unwrap_err().raw_os_error(), Some(libc::ELOOP));
            assert_eq!(
                c("self/x", m).unwrap_err().raw_os_error(),
                Some(libc::ELOOP)
            );
        }
        assert!(c("self", CanonMode::Missing).unwrap().starts_with(&r));
        assert!(c("self/x", CanonMode::Missing).unwrap().ends_with("self/x"));
        assert!(
            t.elapsed() < std::time::Duration::from_secs(5),
            "{:?}",
            t.elapsed()
        );
        assert_eq!(c("c59", CanonMode::Existing).unwrap(), r.join("end"));
    }
}
