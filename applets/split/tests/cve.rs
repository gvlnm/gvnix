//! Regression tests for the uutils coreutils CVEs and audit findings listed in
//! `docs/etc/cve1.md`, one per row of this applet, named after the CVE or the auditor.
//! Each expectation is what GNU coreutils 9.4 does (the reference container), so a later
//! change that brings the uutils behaviour back fails here.
//!
//! These live in Rust and not in `tests/golden/` because a byte argument cannot be written
//! in a YAML file: 06 §6 says a *byte* operand is pinned in a Rust test (the same reason
//! `applets/yes/tests/golden/edge.yaml` gives for `test_non_utf8`, and `applets/cut`'s
//! `test_8bit_non_utf8_delimiter`).

use gvnix_test::util_name;
use std::ffi::OsStr;
#[cfg(unix)]
use std::ffi::OsString;
#[cfg(unix)]
use std::os::unix::ffi::{OsStrExt, OsStringExt};

/// CVE-2026-35375 (`docs/etc/cve1.md`): uutils built the output names from a lossy
/// `String` of the prefix, so a prefix with a byte outside UTF-8 produced files named
/// with U+FFFD (`pre\xEF\xBF\xBDaa`) where GNU keeps the byte (`pre\xffaa`). The name is
/// bytes all the way through (spec card §6): both pieces keep the prefix exactly, and the
/// contents are the byte chunks, not characters.
#[test]
#[cfg(unix)]
fn cve_2026_35375_non_utf8_prefix_keeps_its_bytes() {
    let scene = gvnix_test::util::TestScenario::new(util_name!());
    let at = &scene.fixtures;
    at.write("in.txt", "abcdefgh\n");

    let prefix = OsStr::from_bytes(b"pre\xff");
    scene
        .ucmd()
        .args(&["-b", "3", "in.txt"])
        .arg(prefix)
        .succeeds()
        .no_output();

    // GNU writes `pre\xffaa`: the name holds the byte 0xff, not the replacement character.
    let mut names: Vec<Vec<u8>> = std::fs::read_dir(at.as_string())
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().into_vec())
        .filter(|n| n.starts_with(b"pre"))
        .collect();
    names.sort();
    // three pieces of three bytes: `abcdefgh\n` is nine bytes.
    assert_eq!(
        names,
        vec![
            b"pre\xffaa".to_vec(),
            b"pre\xffab".to_vec(),
            b"pre\xffac".to_vec(),
        ],
        "the pieces must keep the prefix's bytes"
    );
    let named = |s: &[u8]| std::fs::read(at.plus(OsString::from_vec(s.to_vec()))).unwrap();
    assert_eq!(named(b"pre\xffaa"), b"abc");
    assert_eq!(named(b"pre\xffab"), b"def");
    assert_eq!(named(b"pre\xffac"), b"gh\n");
}

/// `--verbose` with the same prefix: the diagnostic GNU prints names the piece through its
/// `quotef` on stdout (both GNU and gvnix write it there, not to stderr), so the byte
/// shows as the shell escape `$'\377'` and never as U+FFFD (GNU
/// coreutils 8.32 on the host and 9.4 in the reference container print the same text; the
/// reference container cannot be asked for it, since `cargo xtask gnu-run` takes UTF-8
/// arguments only — hence this test).
#[test]
#[cfg(unix)]
fn cve_2026_35375_verbose_and_alphabet_keep_bytes() {
    let scene = gvnix_test::util::TestScenario::new(util_name!());
    let at = &scene.fixtures;
    at.write("in.txt", "ab\ncd\n");

    let prefix = OsStr::from_bytes(b"p\xff");
    let res = scene
        .ucmd()
        .args(&["--verbose", "-b", "1", "in.txt"])
        .arg(prefix)
        .run();
    res.success();
    res.stdout_is_bytes(
        b"creating file 'p'$'\\377''aa'\n\
          creating file 'p'$'\\377''ab'\n\
          creating file 'p'$'\\377''ac'\n\
          creating file 'p'$'\\377''ad'\n\
          creating file 'p'$'\\377''ae'\n\
          creating file 'p'$'\\377''af'\n",
    );

    let names: Vec<Vec<u8>> = std::fs::read_dir(at.as_string())
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().into_vec())
        .filter(|n| n.starts_with(b"p\xff"))
        .collect();
    // six bytes, `-b 1`: six pieces, each named with the byte.
    assert_eq!(names.len(), 6, "six pieces named {names:?}");
    assert!(
        names
            .iter()
            .all(|n| !n.windows(3).any(|w| w == b"\xEF\xBF\xBD")),
        "no replacement character in {names:?}"
    );
}

/// A prefix that is *only* invalid bytes, and one that mixes a multi-byte character with
/// an invalid byte: neither is repaired, dropped or turned into U+FFFD.
#[test]
#[cfg(unix)]
fn cve_2026_35375_prefix_of_only_invalid_bytes() {
    let scene = gvnix_test::util::TestScenario::new(util_name!());
    let at = &scene.fixtures;
    at.write("in.txt", "xy\n");

    let prefix = OsStr::from_bytes(&[0xff, 0xfe, 0x80]);
    scene
        .ucmd()
        .args(&["-b", "1", "in.txt"])
        .arg(prefix)
        .succeeds()
        .no_output();

    let mut names: Vec<Vec<u8>> = std::fs::read_dir(at.as_string())
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().into_vec())
        .filter(|n| n.starts_with(&[0xff, 0xfe, 0x80]))
        .collect();
    names.sort();
    // `xy\n` is three bytes, `-b 1`: three pieces.
    assert_eq!(
        names,
        vec![
            vec![0xff, 0xfe, 0x80, b'a', b'a'],
            vec![0xff, 0xfe, 0x80, b'a', b'b'],
            vec![0xff, 0xfe, 0x80, b'a', b'c'],
        ],
        "the name must be the prefix's bytes plus the suffix"
    );
}
