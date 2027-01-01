//! `--icons`: a character before each name, for the kind of file. gvnix's own option (GNU
//! has none); the groups of endings are those of the `gvnix serve` page.
//!
//! What the entry is comes first (directory, link, device, pipe), then the name's ending,
//! then the executable bit. The file is never opened.

/// Which characters (`GVNIX_ICONS`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Set {
    /// A Nerd Font's (Font Awesome 4.7's range, at the same place in its versions 2 and 3).
    #[default]
    Nerd,
    /// Emoji, only such that every terminal draws two columns wide.
    Emoji,
}

impl Set {
    pub fn parse(v: &str) -> Option<Set> {
        match v {
            "" | "nerd" => Some(Set::Nerd),
            "emoji" => Some(Set::Emoji),
            _ => None,
        }
    }

    /// The columns an icon takes.
    pub fn width(self) -> usize {
        match self {
            Set::Nerd => 1,
            Set::Emoji => 2,
        }
    }
}

/// `(Nerd Font, emoji)` of a group.
type Icon = (&'static str, &'static str);

const FOLDER: Icon = ("\u{f07b}", "📁");
const LINK: Icon = ("\u{f0c1}", "🔗");
const DEVICE: Icon = ("\u{f2db}", "🔌");
const CHANNEL: Icon = ("\u{f1e6}", "📡");
const FILE: Icon = ("\u{f15b}", "📄");
const UNKNOWN: Icon = ("\u{f128}", "❓");
const PROGRAM: Icon = ("\u{f120}", "💻");

const ENDINGS: &[(Icon, &str)] = &[
    // picture
    (
        ("\u{f1c5}", "📷"),
        "jpg jpeg png gif webp svg bmp tif tiff ico heic heif avif psd xcf raw cr2 nef dng",
    ),
    // video
    (
        ("\u{f1c8}", "🎬"),
        "mp4 mkv mov avi webm wmv flv m4v mpg mpeg 3gp ogv",
    ),
    // sound
    (
        ("\u{f1c7}", "🎵"),
        "mp3 flac wav ogg oga opus m4a aac wma aiff aif mid midi",
    ),
    // archive
    (
        ("\u{f1c6}", "📦"),
        "zip tar gz tgz bz2 tbz2 xz txz zst tzst 7z rar lz4 lzma br cpio jar war deb rpm apk whl crate",
    ),
    // document
    (
        ("\u{f1c1}", "📕"),
        "pdf doc docx odt rtf ppt pptx odp epub mobi djvu ps pages",
    ),
    // table
    (
        ("\u{f1c3}", "📊"),
        "csv tsv xls xlsx xlsm ods parquet numbers",
    ),
    // source code
    (
        ("\u{f1c9}", "📜"),
        "rs c h cc cpp cxx hpp hh m mm go py pyi ipynb js mjs cjs jsx ts mts cts tsx java kt kts scala rb pl pm php cs swift lua r jl hs ml ex exs erl clj dart zig asm s sh bash zsh fish ps1 bat cmd sql html htm css scss less vue svelte tf proto cmake mk gradle",
    ),
    // text
    (
        ("\u{f15c}", "📝"),
        "txt md markdown rst adoc tex log json jsonl ndjson json5 yaml yml toml ini cfg conf config properties env xml plist srt vtt diff patch lock service desktop",
    ),
    // database
    (
        ("\u{f1c0}", "💾"),
        "db sqlite sqlite3 db3 mdb accdb dbf frm ibd mdf ldf rdb dump",
    ),
    // key, certificate
    (
        ("\u{f084}", "🔑"),
        "pem key pub crt cer csr der p12 pfx jks keystore gpg asc sig kdbx",
    ),
    // disk image
    (
        ("\u{f0a0}", "💿"),
        "iso img dmg qcow2 vmdk vdi vhd vhdx wim squashfs",
    ),
    (
        PROGRAM,
        "exe msi msix com scr dll so dylib a lib o obj ko sys app appimage bin elf wasm class",
    ),
];

/// The group of a name's ending; `libc.so.6` is a program, `.bashrc` and `a.` have none.
fn by_ending(name: &[u8]) -> Option<Icon> {
    let name = name.rsplit(|&b| b == b'/').next()?;
    let versioned = |rest: &[u8]| {
        rest.split(|&b| b == b'.')
            .all(|n| !n.is_empty() && n.iter().all(u8::is_ascii_digit))
    };
    if name
        .windows(4)
        .enumerate()
        .any(|(i, w)| i > 0 && w.eq_ignore_ascii_case(b".so.") && versioned(&name[i + 4..]))
    {
        return Some(PROGRAM);
    }
    let dot = name.iter().rposition(|&b| b == b'.').filter(|&d| d > 0)?;
    let end = &name[dot + 1..];
    ENDINGS.iter().find_map(|(icon, all)| {
        all.split(' ')
            .any(|e| e.as_bytes().eq_ignore_ascii_case(end))
            .then_some(*icon)
    })
}

/// The icon of an entry: its `kind` field, its mode if known, its name or path.
pub fn icon(set: Set, kind: Option<&str>, mode: Option<u64>, name: &[u8]) -> &'static str {
    let (nerd, emoji) = match kind {
        Some("dir") => FOLDER,
        Some("symlink") => LINK,
        Some("block" | "char") => DEVICE,
        Some("fifo" | "socket") => CHANNEL,
        Some("file") => by_ending(name).unwrap_or(match mode {
            Some(m) if m & 0o111 != 0 => PROGRAM,
            _ => FILE,
        }),
        _ => UNKNOWN,
    };
    match set {
        Set::Nerd => nerd,
        Set::Emoji => emoji,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gvnix_applet_api::gnu::mbswidth;

    #[test]
    fn what_it_is_goes_before_the_ending() {
        let i = |k, m, n: &str| icon(Set::Emoji, Some(k), m, n.as_bytes());
        assert_eq!(i("dir", None, "photos.zip"), "📁");
        assert_eq!(i("symlink", None, "a.png"), "🔗");
        assert_eq!(i("file", None, "photos.ZIP"), "📦");
        assert_eq!(i("file", Some(0o755), "run.sh"), "📜");
        assert_eq!(i("file", Some(0o755), "run"), "💻");
        assert_eq!(i("file", Some(0o644), "run"), "📄");
        assert_eq!(i("file", None, "d.png/plain"), "📄");
        assert_eq!(icon(Set::Emoji, None, None, b"x.png"), "❓");
    }

    #[test]
    fn endings() {
        let e = |n: &str| by_ending(n.as_bytes()).map(|i| i.1);
        assert_eq!(e("libc.so.6"), Some("💻"));
        assert_eq!(e("libx.so.1.2.3"), Some("💻"));
        assert_eq!(e("a.so.old"), None);
        assert_eq!(e(".bashrc"), None);
        assert_eq!(e(".png"), None);
        assert_eq!(e("a."), None);
        assert_eq!(e("a.tar.gz"), Some("📦"));
        assert_eq!(by_ending(b"\xff.png").map(|i| i.1), Some("📷"));
    }

    /// The `gvnix serve` page has the same groups (`fileKind.ts`).
    #[test]
    fn the_page_has_the_same_endings() {
        let ts = include_str!("../../../crates/gvnix-serve/ui/src/fileKind.ts");
        let list = ts.split("const ENDINGS = {").nth(1).unwrap();
        let list = list.split("} as const").next().unwrap();
        let page: Vec<&str> = list.split('"').skip(1).step_by(2).collect();
        let ours: Vec<&str> = ENDINGS.iter().map(|e| e.1).collect();
        assert_eq!(page, ours);
    }

    #[test]
    fn widths_and_no_ending_twice() {
        let all: Vec<Icon> = [FOLDER, LINK, DEVICE, CHANNEL, FILE, UNKNOWN]
            .into_iter()
            .chain(ENDINGS.iter().map(|e| e.0))
            .collect();
        for (n, e) in &all {
            assert_eq!(n.chars().count(), 1);
            assert!(('\u{f000}'..='\u{f2e0}').contains(&n.chars().next().unwrap()));
            assert_eq!(e.chars().count(), 1, "{e}: no variation selector");
            assert_eq!(mbswidth(e.as_bytes()), Set::Emoji.width(), "{e}");
        }
        let mut seen = std::collections::HashSet::new();
        assert!(
            ENDINGS
                .iter()
                .flat_map(|e| e.1.split(' '))
                .all(|e| seen.insert(e))
        );
        for set in [|i: &Icon| i.0, |i: &Icon| i.1] {
            let mut seen = std::collections::HashSet::new();
            assert!(all.iter().map(set).all(|c| seen.insert(c)), "one each");
        }
    }
}
