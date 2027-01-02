//! In which encoding a text is, as `file` decides it (`src/encoding.c` of file 5.45, BSD-2-Clause:
//! the same tables and the same order).

/// How much of a file is looked at.
pub const LOOK: usize = 65536;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Encoding {
    Ascii,
    Utf7,
    Utf8Bom,
    Utf8,
    Utf32Le,
    Utf32Be,
    Utf16Le,
    Utf16Be,
    Latin1,
    Extended,
    Ebcdic,
    EbcdicInternational,
    Binary,
}

/// The encoding, and the characters when it is a text.
pub struct Found {
    pub encoding: Encoding,
    pub chars: Vec<u32>,
}

impl Encoding {
    /// For `charset=`.
    pub fn mime(self) -> &'static str {
        match self {
            Encoding::Ascii => "us-ascii",
            Encoding::Utf7 => "utf-7",
            Encoding::Utf8Bom | Encoding::Utf8 => "utf-8",
            Encoding::Utf32Le => "utf-32le",
            Encoding::Utf32Be => "utf-32be",
            Encoding::Utf16Le => "utf-16le",
            Encoding::Utf16Be => "utf-16be",
            Encoding::Latin1 => "iso-8859-1",
            Encoding::Extended => "unknown-8bit",
            Encoding::Ebcdic => "ebcdic",
            Encoding::EbcdicInternational => "ebcdic",
            Encoding::Binary => "binary",
        }
    }

    /// For the description, before the word `text`.
    pub fn words(self) -> &'static str {
        match self {
            Encoding::Ascii => "ASCII",
            Encoding::Utf7 => "Unicode text, UTF-7",
            Encoding::Utf8Bom => "Unicode text, UTF-8 (with BOM)",
            Encoding::Utf8 => "Unicode text, UTF-8",
            Encoding::Utf32Le => "Unicode text, UTF-32, little-endian",
            Encoding::Utf32Be => "Unicode text, UTF-32, big-endian",
            Encoding::Utf16Le => "Unicode text, UTF-16, little-endian",
            Encoding::Utf16Be => "Unicode text, UTF-16, big-endian",
            Encoding::Latin1 => "ISO-8859",
            Encoding::Extended => "Non-ISO extended-ASCII",
            Encoding::Ebcdic => "EBCDIC",
            Encoding::EbcdicInternational => "International EBCDIC",
            Encoding::Binary => "binary",
        }
    }
}

/// Bytes that a plain text has: BEL BS HT LF FF CR ESC and the printable ones. VT is none.
fn plain(b: u8) -> bool {
    matches!(b, 7..=10 | 12 | 13 | 27 | 0x20..=0x7e)
}

/// The whole of `b` is looked at; the caller gives at most [`LOOK`] bytes.
pub fn of(b: &[u8]) -> Found {
    let each = |encoding| Found {
        encoding,
        chars: b.iter().map(|&c| u32::from(c)).collect(),
    };
    // NEL counts as one of them
    if b.iter().all(|&c| plain(c) || c == 0x85) {
        let utf7 = b.starts_with(b"+/v") && matches!(b.get(3), Some(b'8' | b'9' | b'+' | b'/'));
        return each(if utf7 {
            Encoding::Utf7
        } else {
            Encoding::Ascii
        });
    }
    let (rest, bom) = match b.strip_prefix(b"\xef\xbb\xbf") {
        Some(r) => (r, true),
        None => (b, false),
    };
    if let Some(chars) = utf8(rest, bom) {
        let encoding = if bom {
            Encoding::Utf8Bom
        } else {
            Encoding::Utf8
        };
        return Found { encoding, chars };
    }
    if let Some(f) = utf32(b).or_else(|| utf16(b)) {
        return f;
    }
    if b.iter().all(|&c| plain(c) || c == 0x85 || c >= 0xa0) {
        return each(Encoding::Latin1);
    }
    if b.iter().all(|&c| plain(c) || c >= 0x80) {
        return each(Encoding::Extended);
    }
    let e: Vec<u8> = b.iter().map(|&c| EBCDIC[usize::from(c)]).collect();
    let chars = || e.iter().map(|&c| u32::from(c)).collect();
    if e.iter().all(|&c| plain(c)) {
        return Found {
            encoding: Encoding::Ebcdic,
            chars: chars(),
        };
    }
    if e.iter().all(|&c| plain(c) || c == 0x85 || c >= 0xa0) {
        return Found {
            encoding: Encoding::EbcdicInternational,
            chars: chars(),
        };
    }
    Found {
        encoding: Encoding::Binary,
        chars: Vec::new(),
    }
}

/// The characters of a text in UTF-8: `bom`, or one that is not ASCII, says that it is. The end
/// may be cut off.
fn utf8(b: &[u8], bom: bool) -> Option<Vec<u32>> {
    let (s, whole) = match std::str::from_utf8(b) {
        Ok(s) => (s, true),
        Err(e) if e.error_len().is_none() => {
            (std::str::from_utf8(b.get(..e.valid_up_to())?).ok()?, false)
        }
        Err(_) => return None,
    };
    let mut wide = bom || !whole;
    for c in s.bytes() {
        if c >= 0x80 {
            wide = true;
        } else if !plain(c) {
            return None;
        }
    }
    wide.then(|| s.chars().map(u32::from).collect())
}

fn utf16(b: &[u8]) -> Option<Found> {
    let little = match b {
        [0xff, 0xfe, ..] => true,
        [0xfe, 0xff, ..] => false,
        _ => return None,
    };
    let mut chars = Vec::new();
    let mut high: Option<u32> = None;
    for w in b.get(2..)?.chunks_exact(2) {
        let &[x, y] = w else { return None };
        let u = u32::from(if little {
            u16::from_le_bytes([x, y])
        } else {
            u16::from_be_bytes([x, y])
        });
        let c = match (high.take(), u) {
            (Some(h), 0xdc00..=0xdfff) => 0x10000 + ((h - 0xd800) << 10) + (u - 0xdc00),
            (Some(_), _) | (None, 0xdc00..=0xdfff) => return None,
            (None, 0xd800..=0xdbff) => {
                high = Some(u);
                continue;
            }
            (None, u) => u,
        };
        if c == 0xfffe || (c < 128 && !plain(c as u8)) {
            return None;
        }
        chars.push(c);
    }
    let encoding = if little {
        Encoding::Utf16Le
    } else {
        Encoding::Utf16Be
    };
    (!chars.is_empty()).then_some(Found { encoding, chars })
}

fn utf32(b: &[u8]) -> Option<Found> {
    let little = match b {
        [0xff, 0xfe, 0, 0, ..] => true,
        [0, 0, 0xfe, 0xff, ..] => false,
        _ => return None,
    };
    let mut chars = Vec::new();
    for w in b.get(4..)?.chunks_exact(4) {
        let w: [u8; 4] = w.try_into().ok()?;
        let c = if little {
            u32::from_le_bytes(w)
        } else {
            u32::from_be_bytes(w)
        };
        if c == 0xfffe || char::from_u32(c).is_none() || (c < 128 && !plain(c as u8)) {
            return None;
        }
        chars.push(c);
    }
    let encoding = if little {
        Encoding::Utf32Le
    } else {
        Encoding::Utf32Be
    };
    (!chars.is_empty()).then_some(Found { encoding, chars })
}

/// EBCDIC to Latin-1.
#[rustfmt::skip]
const EBCDIC: [u8; 256] = [
      0,   1,   2,   3, 156,   9, 134, 127, 151, 141, 142,  11,  12,  13,  14,  15,
     16,  17,  18,  19, 157, 133,   8, 135,  24,  25, 146, 143,  28,  29,  30,  31,
    128, 129, 130, 131, 132,  10,  23,  27, 136, 137, 138, 139, 140,   5,   6,   7,
    144, 145,  22, 147, 148, 149, 150,   4, 152, 153, 154, 155,  20,  21, 158,  26,
    b' ',160, 161, 162, 163, 164, 165, 166, 167, 168, 213,b'.',b'<',b'(',b'+',b'|',
    b'&',169, 170, 171, 172, 173, 174, 175, 176, 177,b'!',b'$',b'*',b')',b';',b'~',
    b'-',b'/',178, 179, 180, 181, 182, 183, 184, 185, 203,b',',b'%',b'_',b'>',b'?',
    186, 187, 188, 189, 190, 191, 192, 193, 194,b'`',b':',b'#',b'@',b'\'',b'=',b'"',
    195,b'a',b'b',b'c',b'd',b'e',b'f',b'g',b'h',b'i',196, 197, 198, 199, 200, 201,
    202,b'j',b'k',b'l',b'm',b'n',b'o',b'p',b'q',b'r',b'^',204, 205, 206, 207, 208,
    209, 229,b's',b't',b'u',b'v',b'w',b'x',b'y',b'z',210, 211, 212,b'[',214, 215,
    216, 217, 218, 219, 220, 221, 222, 223, 224, 225, 226, 227, 228,b']',230, 231,
    b'{',b'A',b'B',b'C',b'D',b'E',b'F',b'G',b'H',b'I',232, 233, 234, 235, 236, 237,
    b'}',b'J',b'K',b'L',b'M',b'N',b'O',b'P',b'Q',b'R',238, 239, 240, 241, 242, 243,
    b'\\',159,b'S',b'T',b'U',b'V',b'W',b'X',b'Y',b'Z',244, 245, 246, 247, 248, 249,
    b'0',b'1',b'2',b'3',b'4',b'5',b'6',b'7',b'8',b'9',250, 251, 252, 253, 254, 255,
];
