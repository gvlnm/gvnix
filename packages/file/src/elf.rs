//! What `file` says about a program besides its rules: how it is linked, its interpreter, its
//! build ID, whether it has its symbols (`src/readelf.c` of file 5.45, BSD-2-Clause, for the order and
//! the words). Every number comes from the file and is checked or limited.

use pure_magic::readers::DataRead;
use std::fmt::Write as _;

const SEGMENTS: u64 = 2048;
const SECTIONS: u64 = 32768;
const NOTES: usize = 256;
/// Of one table or note section.
const PART: u64 = 4 * 1024 * 1024;

const PT_DYNAMIC: u64 = 2;
const PT_INTERP: u64 = 3;
const SHT_SYMTAB: u64 = 2;
const SHT_NOTE: u64 = 7;
const SHT_SYMTAB_SHNDX: u64 = 18;
const DT_NEEDED: u64 = 1;
const DT_SONAME: u64 = 14;
const DT_FLAGS_1: u64 = 0x6fff_fffb;
const DF_1_PIE: u64 = 0x0800_0000;

/// The file's word size and byte order.
#[derive(Clone, Copy)]
struct Form {
    wide: bool,
    little: bool,
}

impl Form {
    fn num(self, b: &[u8], at: usize, n: usize) -> Option<u64> {
        let b = b.get(at..at.checked_add(n)?)?;
        let add = |a: u64, x: &u8| (a << 8) | u64::from(*x);
        Some(if self.little {
            b.iter().rev().fold(0, add)
        } else {
            b.iter().fold(0, add)
        })
    }

    /// A field that is at `a` in the 32-bit form and at `b` in the 64-bit one, as wide as a word.
    fn word(self, t: &[u8], a: usize, b: usize) -> Option<u64> {
        if self.wide {
            self.num(t, b, 8)
        } else {
            self.num(t, a, 4)
        }
    }
}

fn part(r: &mut impl DataRead, at: u64, n: u64) -> Option<Vec<u8>> {
    let end = at.checked_add(n.min(PART))?;
    Some(r.read_range(at..end).ok()?.to_vec())
}

/// The entries of a table of `n` entries with `size` bytes each.
fn table(r: &mut impl DataRead, at: u64, n: u64, size: u64, least: u64) -> Option<Vec<Vec<u8>>> {
    if size < least || size > 4096 {
        return None;
    }
    let b = part(r, at, n.checked_mul(size)?)?;
    Some(b.chunks_exact(size as usize).map(<[u8]>::to_vec).collect())
}

/// Adds what the rules cannot tell to the description `text`.
pub fn improve(r: &mut impl DataRead, text: &mut String, mime: &mut String) {
    let Some(more) = read(r) else { return };
    if more.pie {
        *text = text.replacen("shared object", "pie executable", 1);
        *mime = "application/x-pie-executable".into();
    }
    text.push_str(&more.text);
}

#[derive(Default)]
struct More {
    pie: bool,
    text: String,
}

fn read(r: &mut impl DataRead) -> Option<More> {
    let h = part(r, 0, 64)?;
    let f = Form {
        wide: match h.get(4)? {
            1 => false,
            2 => true,
            _ => return None,
        },
        little: match h.get(5)? {
            1 => true,
            2 => false,
            _ => return None,
        },
    };
    let kind = f.num(&h, 16, 2)?;
    if !(1..=3).contains(&kind) {
        return None;
    }
    let mut m = More::default();
    // e_phentsize, e_phnum, e_shentsize, e_shnum, e_shstrndx
    let at = if f.wide { 54 } else { 42 };
    let count = |i: usize| f.num(&h, at + 2 * i, 2);
    if kind != 1 {
        let segments = f.word(&h, 28, 32)?;
        linked(r, f, segments, count(1)?.min(SEGMENTS), count(0)?, &mut m);
        m.pie &= kind == 3;
    }
    let sections = f.word(&h, 32, 40)?;
    let n = count(3)?;
    if n == 0 {
        m.text.push_str(", no section header");
    } else if sections >= r.data_size() {
        let _ = write!(m.text, ", missing section headers at {sections}");
    } else {
        parts(
            r,
            f,
            sections,
            n.min(SECTIONS),
            count(2)?,
            count(4)?,
            &mut m,
        );
    }
    Some(m)
}

fn linked(r: &mut impl DataRead, f: Form, at: u64, n: u64, size: u64, m: &mut More) {
    let least = if f.wide { 56 } else { 32 };
    let Some(all) = table(r, at, n, size, least) else {
        return;
    };
    let (mut dynamic, mut needs, mut soname) = (false, false, false);
    let (mut pie, mut interpreter) = (None, None);
    for s in &all {
        let place = (f.num(s, 0, 4), f.word(s, 4, 8), f.word(s, 16, 32));
        let (Some(kind), Some(at), Some(len)) = place else {
            continue;
        };
        if kind == PT_INTERP {
            let b = part(r, at, len.min(4096)).unwrap_or_default();
            let b = b.split(|&c| c == 0).next().unwrap_or_default();
            interpreter = Some(crate::text::printable(b));
        } else if kind == PT_DYNAMIC {
            dynamic = true;
            let w = if f.wide { 8 } else { 4 };
            for e in part(r, at, len).unwrap_or_default().chunks_exact(2 * w) {
                match (f.num(e, 0, w), f.num(e, w, w)) {
                    (Some(0), _) => break,
                    (Some(DT_NEEDED), _) => needs = true,
                    (Some(DT_SONAME), _) => soname = true,
                    (Some(DT_FLAGS_1), Some(v)) => pie = Some(v & DF_1_PIE != 0),
                    _ => {}
                }
            }
        }
    }
    // programs from before the flag
    m.pie = pie.unwrap_or(interpreter.is_some() && !soname);
    let how = match dynamic {
        true if m.pie && !needs && interpreter.is_none() => "static-pie",
        true => "dynamically",
        false => "statically",
    };
    let _ = write!(m.text, ", {how} linked");
    if let Some(i) = interpreter {
        let i = if i.is_empty() { "*empty*" } else { &i };
        let _ = write!(m.text, ", interpreter {i}");
    }
}

fn parts(r: &mut impl DataRead, f: Form, at: u64, n: u64, size: u64, names: u64, m: &mut More) {
    let least = if f.wide { 64 } else { 40 };
    let Some(all) = table(r, at, n, size, least) else {
        return;
    };
    let place = |s: &[u8]| Some((f.word(s, 16, 24)?, f.word(s, 20, 32)?));
    let names = all
        .get(names as usize)
        .and_then(|s| place(s))
        .and_then(|(at, len)| part(r, at, len))
        .unwrap_or_default();
    let (mut symbols, mut debug, mut notes) = (false, false, NOTES);
    let mut said = Said::default();
    for s in &all {
        let name = f.num(s, 0, 4).and_then(|i| names.get(i as usize..));
        debug |= name.is_some_and(|n| n.starts_with(b".debug_info\0"));
        match f.num(s, 4, 4) {
            Some(SHT_SYMTAB | SHT_SYMTAB_SHNDX) => symbols = true,
            Some(SHT_NOTE) => {
                let b = place(s).and_then(|(at, len)| part(r, at, len));
                note(
                    f,
                    &b.unwrap_or_default(),
                    &mut notes,
                    &mut said,
                    &mut m.text,
                );
            }
            _ => {}
        }
    }
    m.text.push_str(match (debug, symbols) {
        (true, true) => ", with debug_info, not stripped",
        (true, false) => ", with debug_info, stripped",
        (false, true) => ", not stripped",
        (false, false) => ", stripped",
    });
}

/// Each is said once.
#[derive(Default)]
struct Said {
    id: bool,
    system: bool,
}

fn note(f: Form, b: &[u8], left: &mut usize, said: &mut Said, out: &mut String) {
    let up = |n: u64| n.checked_add(3).map(|n| (n & !3) as usize);
    let mut at = 0usize;
    while *left > 0 {
        *left -= 1;
        let head = (f.num(b, at, 4), f.num(b, at + 4, 4), f.num(b, at + 8, 4));
        let (Some(name_len), Some(len), Some(kind)) = head else {
            return;
        };
        let (Some(n), Some(d)) = (up(name_len), up(len)) else {
            return;
        };
        let start = at + 12 + n;
        let name = b.get(at + 12..).and_then(|b| b.get(..name_len as usize));
        let data = b.get(start..).and_then(|b| b.get(..len as usize));
        let (Some(name), Some(data)) = (name, data) else {
            return;
        };
        match (name, kind) {
            (b"GNU\0", 3) if !said.id && (4..=20).contains(&len) => {
                said.id = true;
                let form = match len {
                    8 => "xxHash",
                    16 => "md5/uuid",
                    20 => "sha1",
                    _ => "unknown",
                };
                let _ = write!(out, ", BuildID[{form}]=");
                for c in data {
                    let _ = write!(out, "{c:02x}");
                }
            }
            (b"GNU\0", 1) if !said.system && len == 16 => {
                said.system = true;
                let v = |i| f.num(data, i, 4).unwrap_or(0);
                let os = match v(0) {
                    0 => "Linux",
                    1 => "Hurd",
                    2 => "Solaris",
                    3 => "kFreeBSD",
                    4 => "kNetBSD",
                    _ => "<unknown>",
                };
                let _ = write!(out, ", for GNU/{os} {}.{}.{}", v(4), v(8), v(12));
            }
            (b"Go\0\0", 4) if !said.id && len < 128 => {
                said.id = true;
                let _ = write!(out, ", Go BuildID={}", crate::text::printable(data));
            }
            _ => {}
        }
        at = start + d;
    }
}
