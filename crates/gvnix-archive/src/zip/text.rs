//! How Info-ZIP shows names, sizes and methods, and how names are read.

use super::format::Method;
use gvnix_applet_api::locale::Codeset;

/// The upper half of code page 437, in which names are stored that say nothing else.
const CP437: &str = "ÇüéâäàåçêëèïîìÄÅÉæÆôöòûùÿÖÜ¢£¥₧ƒáíóúñÑªº¿⌐¬½¼¡«»░▒▓│┤╡╢╖╕╣║╗╝╜╛┐└┴┬├─┼╞╟╚╔╩╦╠═╬╧╨╤╥╙╘╒╓╫╪┘┌█▄▌▐▀αßΓπΣσµτΦΘΩδ∞φε∩≡±≥≤⌠⌡÷≈°∙·√ⁿ²■\u{a0}";

pub fn cp437(b: &[u8]) -> Vec<u8> {
    let high: Vec<char> = CP437.chars().collect();
    b.iter()
        .map(|&c| match c {
            0..=0x7f => c as char,
            c => high.get(usize::from(c - 0x80)).copied().unwrap_or('?'),
        })
        .collect::<String>()
        .into_bytes()
}

/// A name for a list or a message: `^J` for control characters, `?` for what is no character.
pub fn shown(name: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(name.len());
    let utf8 = Codeset::current().is_utf8();
    for chunk in name.utf8_chunks() {
        for c in chunk.valid().chars() {
            match c {
                '\0'..='\x1f' => v.extend_from_slice(&[b'^', c as u8 + 0x40]),
                '\x7f' => v.extend_from_slice(b"^?"),
                ' '..='~' => v.push(c as u8),
                // C1 controls, and characters that turn the direction of the text
                '\u{80}'..='\u{9f}'
                | '\u{200e}'
                | '\u{200f}'
                | '\u{2028}'..='\u{202e}'
                | '\u{2066}'..='\u{2069}' => v.push(b'?'),
                _ if !utf8 => v.push(b'?'),
                c => v.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes()),
            }
        }
        v.extend(std::iter::repeat_n(b'?', chunk.invalid().len()));
    }
    v
}

/// A text with lines (the comment of an archive): their ends stay.
pub fn shown_lines(t: &[u8]) -> Vec<u8> {
    let mut v = Vec::new();
    for l in t.split_inclusive(|b| *b == b'\n') {
        let (l, end) = match l {
            [l @ .., b'\r', b'\n'] | [l @ .., b'\n'] => (l, true),
            l => (l, false),
        };
        for (i, part) in l.split(|b| *b == b'\t').enumerate() {
            if i > 0 {
                v.push(b'\t');
            }
            v.extend_from_slice(&shown(part));
        }
        if end {
            v.push(b'\n');
        }
    }
    v
}

pub fn string(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned() // lint: allow(lossy) shown already
}

/// A name as text for a message.
pub fn name(b: &[u8]) -> String {
    string(&shown(b))
}

/// What a method is called in `unzip -v`.
pub fn coded(method: u16, flags: u16) -> String {
    let level = ['N', 'X', 'F', 'S'][usize::from(flags >> 1 & 3)];
    match method {
        0 => "Stored".into(),
        1 => "Shrunk".into(),
        2..=5 => format!("Reduce{}", method - 1),
        6 => "Implode".into(),
        7 => "Token".into(),
        8 => format!("Defl:{level}"),
        9 => format!("Def64{level}"),
        10 => "ImplDCL".into(),
        12 => "BZip2".into(),
        14 => "LZMA".into(),
        18 => "Terse".into(),
        19 => "IBMLZ77".into(),
        93 => "Zstd".into(),
        95 => "XZ".into(),
        97 => "WavPack".into(),
        98 => "PPMd".into(),
        99 => "AES".into(),
        n => format!("Unk:{n:03}"),
    }
}

/// The same in `unzip -Z`, from what [`coded`] gives.
pub fn short_coded(coded: &str) -> String {
    match coded {
        "Stored" => "stor".into(),
        "Shrunk" => "shrk".into(),
        "Implode" => "impl".into(),
        "Token" => "tokn".into(),
        "ImplDCL" => "dcli".into(),
        "BZip2" => "bzp2".into(),
        "LZMA" => "lzma".into(),
        "Terse" => "ters".into(),
        "IBMLZ77" => "lz77".into(),
        "Zstd" => "zstd".into(),
        "XZ" => "xz  ".into(),
        "WavPack" => "wavp".into(),
        "PPMd" => "ppmd".into(),
        "AES" => "aes ".into(),
        c => {
            let end = c.chars().last().unwrap_or('?');
            if c.starts_with("Defl:") {
                format!("def{end}")
            } else if c.starts_with("Def64") {
                format!("d64{end}")
            } else if c.starts_with("Reduce") {
                format!("re:{end}")
            } else {
                format!("u{}", c.get(4..).unwrap_or("???"))
            }
        }
    }
}

/// The name of a method for people who ask for rows.
pub fn method_name(m: u16) -> String {
    match Method::of(m) {
        Some(m) => m.name().into(),
        None => match m {
            1 => "shrink".into(),
            2..=5 => "reduce".into(),
            6 => "implode".into(),
            9 => "deflate64".into(),
            97 => "wavpack".into(),
            98 => "ppmd".into(),
            99 => "aes".into(),
            n => n.to_string(),
        },
    }
}

/// How much smaller, in tenths of a percent (`ratio` of unzip).
pub fn saved(size: u64, packed: u64) -> i64 {
    if size == 0 {
        return 0;
    }
    let (s, p) = (i128::from(size), i128::from(packed));
    let d = s - p;
    let r = if d >= 0 {
        (1000 * d + s / 2) / s
    } else {
        -((-1000 * d + s / 2) / s)
    };
    i64::try_from(r).unwrap_or(i64::MIN)
}

/// How much smaller in percent, as `zip` rounds it; never less than nothing.
pub fn percent(size: u64, packed: u64) -> u64 {
    if size == 0 || packed >= size {
        return 0;
    }
    let (s, d) = (u128::from(size), u128::from(size - packed));
    (200 * d / s).div_ceil(2) as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_shown_safely() {
        assert_eq!(name(b"a\x1b[31m\n\x7f"), "a^[[31m^J^?");
        assert_eq!(name("ä\u{9b}\u{202e}x".as_bytes()), "ä??x");
        assert_eq!(name(b"a\xff\xfeb"), "a??b");
        assert_eq!(shown_lines(b"a\x1b\tb\r\nc"), b"a^[\tb\nc");
        assert_eq!(cp437(b"a\x81\xff"), "aü\u{a0}".as_bytes());
        assert_eq!(CP437.chars().count(), 128);
    }

    #[test]
    fn methods() {
        assert_eq!(coded(8, 0), "Defl:N");
        assert_eq!(coded(8, 4), "Defl:F");
        assert_eq!(short_coded(&coded(8, 2)), "defX");
        assert_eq!(short_coded(&coded(9, 0)), "d64N");
        assert_eq!(short_coded(&coded(3, 0)), "re:2");
        assert_eq!(short_coded(&coded(55, 0)), "u055");
        for m in [0, 12, 14, 93, 95, 97] {
            assert_eq!(short_coded(&coded(m, 0)).len(), 4);
        }
    }

    #[test]
    fn ratios() {
        assert_eq!(saved(8893, 4200), 528);
        assert_eq!(saved(0, 2), 0);
        assert_eq!(saved(10, 12), -200);
        assert_eq!(percent(8893, 4200), 53);
        assert_eq!(percent(10, 12), 0);
        assert_eq!(percent(u64::MAX, 0), 100);
    }
}
