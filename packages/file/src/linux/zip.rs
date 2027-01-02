//! What a ZIP archive is used for: the names in its directory say it. The rules guess from the
//! first members, which are in any order.

use pure_magic::readers::DataRead;

/// The end of the directory: its record and the longest comment.
const TAIL: u64 = 22 + 65535;
/// Of the directory.
const PART: u64 = 1024 * 1024;

pub struct Use {
    pub mime: &'static str,
    pub text: &'static str,
    pub extension: &'static str,
}

fn num(b: &[u8], at: usize, n: usize) -> Option<u64> {
    let b = b.get(at..at.checked_add(n)?)?;
    Some(b.iter().rev().fold(0, |a, x| (a << 8) | u64::from(*x)))
}

/// The names in the directory, as far as they fit.
fn directory(r: &mut impl DataRead) -> Option<Vec<u8>> {
    let size = r.data_size();
    let from = size.saturating_sub(TAIL);
    let tail = r.read_range(from..size).ok()?;
    let end = tail.windows(4).rposition(|w| w == b"PK\x05\x06")?;
    let len = num(tail, end + 12, 4)?.min(PART);
    let at = num(tail, end + 16, 4)?;
    let b = r.read_range(at..at.checked_add(len)?).ok()?;
    Some(b.to_vec())
}

/// `None`: an archive like any other, or one whose type is in its first member (`mimetype`).
/// `guess`: the rules took it for a document of Microsoft Office.
pub fn used_as(r: &mut impl DataRead, guess: bool) -> Option<Use> {
    let b = directory(r)?;
    let (mut types, mut jar, mut android, mut code) = (false, false, false, false);
    let mut office = None;
    let mut at = 0;
    while b.get(at..at + 4) == Some(b"PK\x01\x02") {
        let n = num(&b, at + 28, 2)? as usize;
        let Some(name) = b.get(at + 46..at + 46 + n) else {
            break;
        };
        match name {
            b"mimetype" if at == 0 => return None,
            b"[Content_Types].xml" => types = true,
            b"META-INF/MANIFEST.MF" => jar = true,
            b"AndroidManifest.xml" => android = true,
            b"classes.dex" | b"resources.arsc" => code = true,
            _ => {}
        }
        for (i, (folder, _)) in OFFICE.iter().enumerate() {
            if office.is_none() && name.starts_with(folder.as_bytes()) {
                office = Some(i);
            }
        }
        at += 46 + n + (num(&b, at + 30, 2)? + num(&b, at + 32, 2)?) as usize;
    }
    if types && let Some((_, u)) = office.and_then(|i| OFFICE.get(i)) {
        return Some(Use { ..*u });
    }
    if android && code {
        return Some(Use {
            mime: "application/vnd.android.package-archive",
            text: "Android package (APK)",
            extension: "apk",
        });
    }
    if jar {
        return Some(Use {
            mime: "application/java-archive",
            text: "Java archive data (JAR)",
            extension: "jar",
        });
    }
    guess.then_some(Use {
        mime: "application/zip",
        text: if types {
            "Microsoft OOXML"
        } else {
            "Zip archive data"
        },
        extension: "zip",
    })
}

const OFFICE: [(&str, Use); 4] = [
    (
        "word/",
        Use {
            mime: "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
            text: "Microsoft Word 2007+",
            extension: "docx",
        },
    ),
    (
        "xl/",
        Use {
            mime: "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
            text: "Microsoft Excel 2007+",
            extension: "xlsx",
        },
    ),
    (
        "ppt/",
        Use {
            mime: "application/vnd.openxmlformats-officedocument.presentationml.presentation",
            text: "Microsoft PowerPoint 2007+",
            extension: "pptx",
        },
    ),
    (
        "visio/",
        Use {
            mime: "application/vnd.ms-visio.drawing.main+xml",
            text: "Microsoft Visio 2013+",
            extension: "vsdx",
        },
    ),
];
