use crate::encoding::{self, Encoding};
use crate::inode::What;
use crate::look::{Kind, Rules, on_a_large_stack};
use crate::text::{describe, printable, width};
use pure_magic::{MagicDb, MagicSource};
use std::io::Write as _;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

fn rules() -> &'static Rules {
    static R: OnceLock<Rules> = OnceLock::new();
    R.get_or_init(|| {
        let b = gvnix_file_rules::make().unwrap();
        let mut f = tempfile::NamedTempFile::new().unwrap();
        f.write_all(&b).unwrap();
        Rules::load(f.path()).unwrap()
    })
}

fn kind(b: &[u8]) -> Kind {
    on_a_large_stack(|| Ok(rules().kind(What::Bytes(b.to_vec())))).unwrap()
}

/// MIME type, encoding, description; no error.
#[track_caller]
fn is(b: &[u8], mime: &str, encoding: &str, description: &str) {
    let k = kind(b);
    assert_eq!(
        (k.mime.as_str(), k.encoding, k.description.as_str()),
        (mime, encoding, description)
    );
    assert_eq!(k.error, None);
}

/// As file 5.45 says it, but for what is in the guide.
#[test]
fn common_texts() {
    is(b"", "inode/x-empty", "binary", "empty");
    is(
        b"x",
        "application/octet-stream",
        "binary",
        "very short file (no magic)",
    );
    is(b"a\nb\n", "text/plain", "us-ascii", "ASCII text");
    is(
        "é\n".as_bytes(),
        "text/plain",
        "utf-8",
        "Unicode text, UTF-8 text",
    );
    is(
        b"#!/bin/sh\necho\n",
        "text/x-shellscript",
        "us-ascii",
        "POSIX shell script, ASCII text executable",
    );
    for (line, what) in [
        ("#!/usr/bin/env bash", "Bourne-Again shell script"),
        ("#! /opt/x/bin/bash -e", "Bourne-Again shell script"),
        ("#!/usr/bin/perl -w", "Perl script"),
        ("#!/usr/bin/env -S python3 -u", "Python script"),
        ("#!/usr/bin/ruby3.2", "Ruby script"),
        ("#!/usr/bin/env node", "Node.js script"),
    ] {
        // the first line counts, whatever follows
        let k = kind(format!("{line}\n#include <stdio.h>\nimport os\n").as_bytes());
        assert_eq!(
            k.description,
            format!("{what}, ASCII text executable"),
            "{line}"
        );
    }
    is(
        b"{\"a\": [1, 2]}\n",
        "application/json",
        "us-ascii",
        "JSON text data",
    );
    is(
        b"{\"a\":1}\n{\"a\":2}\n",
        "application/x-ndjson",
        "us-ascii",
        "New Line Delimited JSON text data",
    );
    assert_eq!(kind(b"{\"a\": [1, 2}\n").mime, "text/plain");
    is(b"a,b\n1,2\n3,4\n", "text/csv", "us-ascii", "CSV ASCII text");
    is(
        b"\xef\xbb\xbf<?xml version=\"1.0\"?>\n<a/>\n",
        "text/xml",
        "utf-8",
        "XML 1.0 document, Unicode text, UTF-8 (with BOM) text",
    );
    // a comment in a script is no Typst, and letters at the start are no FORTRAN
    is(b"#set -e\nfoo x\n", "text/plain", "us-ascii", "ASCII text");
    is(
        b"a 2 f\nb 3 g\nc 4 h\n",
        "text/plain",
        "us-ascii",
        "ASCII text",
    );
    assert_eq!(kind(b"#set text(size: 9pt)\nHi\n").extensions, ["typ"]);
}

#[test]
fn common_binaries() {
    is(
        b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x40\0\0\0\x30\x08\x02\0\0\0",
        "image/png",
        "binary",
        "PNG image data, 64 x 48, 8-bit/color RGB, non-interlaced",
    );
    assert_eq!(kind(b"\0asm\x01\0\0\0\0\0").mime, "application/wasm");
    assert_eq!(kind(&[0; 600]).description, "data");
    // `%08x`: zeros, not spaces
    let mut swap = vec![0u8; 8192];
    swap[1024] = 1;
    swap[1028..1032].copy_from_slice(&9u32.to_le_bytes());
    swap[1036] = 0xa;
    swap[4086..4096].copy_from_slice(b"SWAPSPACE2");
    let k = kind(&swap);
    assert!(k.description.contains("UUID=0a000000-0000-"), "{k:?}");
}

/// An archive with empty members of these names.
fn zip(names: &[&str]) -> Vec<u8> {
    let (mut out, mut dir) = (Vec::new(), Vec::new());
    for n in names {
        let at = (out.len() as u32).to_le_bytes();
        let len = [n.len() as u8, 0];
        out.extend_from_slice(b"PK\x03\x04\x14\0\0\0\0\0");
        out.extend_from_slice(&[0; 16]);
        out.extend_from_slice(&len);
        out.extend_from_slice(&[0; 2]);
        out.extend_from_slice(n.as_bytes());
        dir.extend_from_slice(b"PK\x01\x02\x14\0\x14\0\0\0\0\0");
        dir.extend_from_slice(&[0; 16]);
        dir.extend_from_slice(&len);
        dir.extend_from_slice(&[0; 12]);
        dir.extend_from_slice(&at);
        dir.extend_from_slice(n.as_bytes());
    }
    let (at, n) = (out.len() as u32, names.len() as u8);
    out.extend_from_slice(&dir);
    out.extend_from_slice(b"PK\x05\x06\0\0\0\0");
    out.extend_from_slice(&[n, 0, n, 0]);
    out.extend_from_slice(&(dir.len() as u32).to_le_bytes());
    out.extend_from_slice(&at.to_le_bytes());
    out.extend_from_slice(&[0; 2]);
    out
}

#[test]
fn archives_by_their_names() {
    let of = |n: &[&str]| kind(&zip(n)).description;
    // in any order, with others before
    let word = [
        "a",
        "b",
        "c",
        "d",
        "word/document.xml",
        "[Content_Types].xml",
    ];
    assert_eq!(of(&word), "Microsoft Word 2007+");
    assert_eq!(
        of(&["[Content_Types].xml", "xl/a"]),
        "Microsoft Excel 2007+"
    );
    assert_eq!(
        of(&["x", "META-INF/MANIFEST.MF"]),
        "Java archive data (JAR)"
    );
    assert_eq!(
        of(&["classes.dex", "AndroidManifest.xml"]),
        "Android package (APK)"
    );
    let k = kind(&zip(&["word/a.txt"]));
    assert!(
        k.mime == "application/zip" && k.description.starts_with("Zip archive"),
        "{k:?}"
    );
    // cut off anywhere
    let b = zip(&word);
    for n in 0..b.len() {
        assert_eq!(kind(&b[..n]).error, None, "{n}");
    }
}

/// A 64-bit program: an interpreter, a dynamic section with these entries.
fn elf(kind: u8, dynamic: &[(u64, u64)]) -> Vec<u8> {
    let mut b = b"\x7fELF\x02\x01\x01\0\0\0\0\0\0\0\0\0".to_vec();
    b.extend_from_slice(&[kind, 0, 62, 0, 1, 0, 0, 0]);
    b.extend_from_slice(&[0; 8]);
    b.extend_from_slice(&64u64.to_le_bytes());
    b.extend_from_slice(&[0; 8]);
    b.extend_from_slice(&[0, 0, 0, 0, 64, 0, 56, 0, 2, 0, 64, 0, 0, 0, 0, 0]);
    let at = 64 + 2 * 56u64;
    let interp = b"/lib/ld.so\0";
    for (ty, at, len) in [
        (3u32, at, interp.len() as u64),
        (2, at + interp.len() as u64, 16 * dynamic.len() as u64),
    ] {
        b.extend_from_slice(&ty.to_le_bytes());
        b.extend_from_slice(&[0; 4]);
        b.extend_from_slice(&at.to_le_bytes());
        b.extend_from_slice(&[0; 16]);
        b.extend_from_slice(&len.to_le_bytes());
        b.extend_from_slice(&[0; 16]);
    }
    b.extend_from_slice(interp);
    for (k, v) in dynamic {
        b.extend_from_slice(&k.to_le_bytes());
        b.extend_from_slice(&v.to_le_bytes());
    }
    b
}

#[test]
fn programs() {
    let pie = [(1, 1), (0x6fff_fffb, 0x0800_0000), (0, 0)];
    is(
        &elf(3, &pie),
        "application/x-pie-executable",
        "binary",
        "ELF 64-bit LSB pie executable, x86-64, version 1 (SYSV), dynamically linked, \
         interpreter /lib/ld.so, no section header",
    );
    let k = kind(&elf(3, &[(1, 1), (14, 1), (0, 0)]));
    assert_eq!(k.mime, "application/x-sharedlib");
    assert_eq!(kind(&elf(2, &[(1, 1)])).mime, "application/x-executable");
    let b = elf(3, &pie);
    for n in 2..b.len() {
        assert_eq!(kind(&b[..n]).error, None, "{n}");
    }
}

#[test]
fn encodings() {
    let of = |b: &[u8]| encoding::of(b).encoding;
    assert_eq!(of(b"a\x1b[1m\x08"), Encoding::Ascii);
    assert_eq!(of(b"a\x0b"), Encoding::Binary);
    assert_eq!(of(b"a\0"), Encoding::Binary);
    assert_eq!(of("é".as_bytes()), Encoding::Utf8);
    assert_eq!(of(b"\xef\xbb\xbfa"), Encoding::Utf8Bom);
    // cut in a character, as the part of a large file is
    assert_eq!(of(b"abc\xc3"), Encoding::Utf8);
    assert_eq!(of(b"\xe9t\xe9"), Encoding::Latin1);
    assert_eq!(of(b"\x93x\x94"), Encoding::Extended);
    assert_eq!(of(b"\xff\xfea\0\n\0"), Encoding::Utf16Le);
    assert_eq!(of(b"\xfe\xff\0a\0\n"), Encoding::Utf16Be);
    assert_eq!(of(b"\xff\xfe\0\0a\0\0\0"), Encoding::Utf32Le);
    assert_eq!(of(b"\xff\xfe\0\xdc"), Encoding::Binary);
    assert_eq!(of(b"\xc8\x05\xd3\xd3\xd6"), Encoding::Ebcdic);
}

#[test]
fn what_is_said_of_a_text() {
    let of = |b: &[u8]| describe("", &encoding::of(b), false);
    assert_eq!(
        of(b"a\r\nb\n"),
        "ASCII text, with CRLF, LF line terminators"
    );
    assert_eq!(of(b"a\rb\r"), "ASCII text, with CR line terminators");
    assert_eq!(of(b"abc"), "ASCII text, with no line terminators");
    assert_eq!(of(b"\x1b[1mx\n"), "ASCII text, with escape sequences");
    assert_eq!(of(b"a\x08a\n"), "ASCII text, with overstriking");
    let long = format!("{}\n", "a".repeat(400));
    assert_eq!(
        of(long.as_bytes()),
        "ASCII text, with very long lines (400)"
    );
}

#[test]
fn names_on_a_terminal() {
    assert_eq!(printable(b"a\nb"), "a\\012b");
    assert_eq!(printable(b"e\x1b[1m"), "e\\033[1m");
    assert_eq!(printable(b"\xff\xc3\xa9"), "\\377é");
    assert_eq!(printable("a\u{202e}b".as_bytes()), "a\\342\\200\\256b");
    assert_eq!(width("日本"), 4);
}

/// Rules that call themselves twice at each byte would run for longer than anyone waits.
#[test]
fn an_end_to_all_work() {
    let text = "0\tname\ttwice\n>0\tbyte\tx\n>>&0\tuse\ttwice\n>>&0\tuse\ttwice\n\
                0\tbyte\tx\n>0\tuse\ttwice\n";
    let mut f = tempfile::NamedTempFile::new().unwrap();
    f.write_all(text.as_bytes()).unwrap();
    let mut db = MagicDb::new();
    db.load(MagicSource::open(f.path()).unwrap());
    let r = Rules::new(db);
    let t = Instant::now();
    let k = on_a_large_stack(|| Ok(r.kind(What::Bytes(vec![1; 40])))).unwrap();
    assert_eq!(k.error.as_deref(), Some("the rules took too long"));
    assert_eq!(k.mime, "application/octet-stream");
    assert!(t.elapsed() < Duration::from_secs(20));
}
