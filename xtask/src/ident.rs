//! Who and where a golden case runs, as tokens (docs/12 §2, owner 2026-11-28).
//!
//! A recorded expectation must not depend on the user that recorded it or on the disk it
//! ran on. Expectations and fixture files may say `{uid}` `{gid}` (the running user's ids)
//! and `{dev}` `{devhex}` `{devmaj}` `{devmin}` (the case directory's device, as `stat` prints
//! it: decimal, hex, and major/minor); [`subst`] fills them in before a comparison or when a
//! fixture is written. [`tokenize`] is the inverse at recording time: the recorder's values,
//! as whole words, become tokens. A case that really means one of those numbers says
//! `literal: true` and gets neither.

use std::path::Path;

/// The identity of a run: the user, and the device of the case's directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ident {
    pub uid: u32,
    pub gid: u32,
    /// `st_dev` of the case directory; None where it cannot be read.
    pub dev: Option<u64>,
}

impl Ident {
    /// The running user and the device `dir` is on.
    pub fn of(dir: &Path) -> Ident {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            // SAFETY: getuid/getgid cannot fail and have no side effects.
            let (uid, gid) = unsafe { (libc::getuid(), libc::getgid()) };
            Ident {
                uid,
                gid,
                dev: std::fs::metadata(dir).ok().map(|m| m.dev()),
            }
        }
        #[cfg(not(unix))]
        {
            let _ = dir;
            Ident {
                uid: 0,
                gid: 0,
                dev: None,
            }
        }
    }

    /// The tokens and their values for this run, longest token first.
    fn pairs(&self) -> Vec<(&'static str, String)> {
        let mut v = vec![
            ("{uid}", self.uid.to_string()),
            ("{gid}", self.gid.to_string()),
        ];
        if let Some(d) = self.dev {
            let (maj, min) = (dev_major(d), dev_minor(d));
            v.push(("{devmaj}", maj.to_string()));
            v.push(("{devmin}", min.to_string()));
            v.push(("{devhex}", format!("{d:x}")));
            v.push(("{dev}", d.to_string()));
        }
        v
    }
}

/// glibc's `gnu_dev_major`/`gnu_dev_minor` encoding (what `stat` prints as `maj,min`).
fn dev_major(d: u64) -> u64 {
    ((d >> 32) & 0xffff_f000) | ((d >> 8) & 0x0000_0fff)
}
fn dev_minor(d: u64) -> u64 {
    ((d >> 12) & 0xffff_ff00) | (d & 0x0000_00ff)
}

/// Fills the tokens of `b` with this run's values.
pub fn subst(b: &[u8], id: &Ident) -> Vec<u8> {
    if !b.contains(&b'{') {
        return b.to_vec();
    }
    let mut s = b.to_vec();
    for (tok, val) in id.pairs() {
        s = replace_all(&s, tok.as_bytes(), val.as_bytes());
    }
    s
}

/// [`subst`] for text (a regex, a row's field).
pub fn subst_str(s: &str, id: &Ident) -> String {
    String::from_utf8_lossy(&subst(s.as_bytes(), id)).into_owned()
}

/// The recorder's values in `b`, as whole words, written as tokens. When uid and gid are the
/// same number (1000:1000 on the recording host) a line's occurrences are read as uid, gid, uid, … in
/// order: `ls -n`, `stat -c '%u %g'`, `chown u:g`, find's `%U %G` all print the owner first.
/// A run as a user whose ids differ (the shadow CI) shows a wrong guess as a red case.
pub fn tokenize(b: &[u8], id: &Ident) -> Vec<u8> {
    let mut out = Vec::with_capacity(b.len());
    for line in b.split_inclusive(|&c| c == b'\n') {
        let mut l = line.to_vec();
        if let Some(d) = id.dev {
            let (maj, min) = (dev_major(d), dev_minor(d));
            l = replace_words(&l, format!("{maj},{min}").as_bytes(), b"{devmaj},{devmin}");
            l = replace_words(&l, d.to_string().as_bytes(), b"{dev}");
            l = replace_words(&l, format!("{d:x}").as_bytes(), b"{devhex}");
            l = replace_words(&l, format!("0x{d:x}").as_bytes(), b"0x{devhex}");
        }
        let (u, g) = (id.uid.to_string(), id.gid.to_string());
        if u == g {
            let mut n = 0usize;
            l = replace_words_with(&l, u.as_bytes(), |_| {
                n += 1;
                if n % 2 == 1 {
                    b"{uid}".to_vec()
                } else {
                    b"{gid}".to_vec()
                }
            });
        } else {
            l = replace_words(&l, u.as_bytes(), b"{uid}");
            l = replace_words(&l, g.as_bytes(), b"{gid}");
        }
        out.extend_from_slice(&l);
    }
    out
}

fn replace_all(s: &[u8], from: &[u8], to: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len());
    let mut i = 0;
    while i < s.len() {
        if s[i..].starts_with(from) {
            out.extend_from_slice(to);
            i += from.len();
        } else {
            out.push(s[i]);
            i += 1;
        }
    }
    out
}

/// A whole word: not preceded or followed by a letter, a digit or `_` (so `1000` in `10000`
/// or `x1000` is left alone).
fn is_word(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

fn replace_words(s: &[u8], from: &[u8], to: &[u8]) -> Vec<u8> {
    replace_words_with(s, from, |_| to.to_vec())
}

fn replace_words_with(s: &[u8], from: &[u8], mut to: impl FnMut(usize) -> Vec<u8>) -> Vec<u8> {
    if from.is_empty() {
        return s.to_vec();
    }
    let mut out = Vec::with_capacity(s.len());
    let mut i = 0;
    while i < s.len() {
        let before_ok = i == 0 || !is_word(s[i - 1]);
        let end = i + from.len();
        if before_ok && s[i..].starts_with(from) && (end == s.len() || !is_word(s[end])) {
            out.extend(to(i));
            i = end;
        } else {
            out.push(s[i]);
            i += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recorder() -> Ident {
        // the recording host's user: 1000:1000 in its home (nvme1n1p1 = 259,6 = 66310)
        Ident {
            uid: 1000,
            gid: 1000,
            dev: Some(66310),
        }
    }
    fn ci() -> Ident {
        Ident {
            uid: 995,
            gid: 1002,
            dev: Some(2080),
        }
    }

    #[test]
    fn device_numbers_split_as_stat_prints_them() {
        assert_eq!((dev_major(66310), dev_minor(66310)), (259, 6));
        assert_eq!(format!("{:x}", 66310u64), "10306");
    }

    #[test]
    fn a_recording_becomes_tokens_and_back_for_another_user() {
        let rec =
            b"f 3 81b4 1000 1000 10306 1\n-rw-r--r-- 1 1000 1000 0 x\nDevice: 259,6\tInode: 9\n";
        let t = tokenize(rec, &recorder());
        assert_eq!(
            String::from_utf8_lossy(&t),
            "f 3 81b4 {uid} {gid} {devhex} 1\n-rw-r--r-- 1 {uid} {gid} 0 x\nDevice: {devmaj},{devmin}\tInode: 9\n"
        );
        // the same text for the recorder, the other user's for the shadow
        assert_eq!(subst(&t, &recorder()), rec.to_vec());
        assert_eq!(
            String::from_utf8_lossy(&subst(&t, &ci())),
            "f 3 81b4 995 1002 820 1\n-rw-r--r-- 1 995 1002 0 x\nDevice: 8,32\tInode: 9\n"
        );
    }

    #[test]
    fn only_whole_words_are_tokens() {
        let t = tokenize(b"10000 x1000 1000_ 1000.5 a1000b\n", &recorder());
        assert_eq!(
            String::from_utf8_lossy(&t),
            "10000 x1000 1000_ {uid}.5 a1000b\n"
        );
    }

    #[test]
    fn text_without_tokens_is_unchanged() {
        let s = b"no tokens here {not one}";
        assert_eq!(subst(s, &ci()), s.to_vec());
    }
}
