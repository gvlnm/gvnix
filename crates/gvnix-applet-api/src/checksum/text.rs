//! GNU's text for the rows of a checksum applet (04 §9; api-0.110: moved here from
//! `sha256sum`, whose renderings are unchanged, and extended to the family).
//!
//! Renderings, chosen by the mode `parse()` settled on:
//!
//! ```text
//! ba7816bf…15ad  a.txt            a digest, the mode marker, the name
//! SHA256 (a.txt) = ba7816bf…15ad  the same with --tag (cksum's default)
//! a.txt: OK                       -c's verdict for the file a line named
//! 1219131554 3 a.txt              cksum's CRC (sysv: `294 1 a.txt`, bsd: `16556     1 a.txt`)
//! ```
//!
//! The bytes come from `output_file` (src/digest.c:1029-1091), `output_crc` (cksum.c) and
//! `output_bsd`/`output_sysv` (sum.c), and from the three prints of `digest_check`
//! (1228-1233, 1261-1269), escaping included: a name that holds `\`, a newline or a carriage
//! return is escaped *and* the whole line starts with `\` — but only when the line ends with
//! a newline, because `-z` "disables file name escaping" (GNU's own wording for `-z`,
//! digest.c:499-502) so that a NUL-terminated list can be read back. The three checksums
//! never escape, and print a name only when the command line named files.
//!
//! `run()` has already put the digest in the row as its text (hex or base64) and the
//! verdict as GNU's word, so nothing here formats either of them: it lays out the line and
//! escapes the name, the same code path whatever `--sql` left of the rows (04 §2.2).

use super::algo::Algo;
use super::args::{ChecksumArgs, Encoding, Mode};
use super::fields;
use super::line::{escape_name, problematic_chars};
use super::report::Verdict;
use crate::prelude::*;
use std::io::{self, Write as _};

pub struct ChecksumText {
    mode: Mode,
    algo: Algo,
    encoding: Encoding,
    /// Operands were given: the three checksums print the name only then (`cksum -` names
    /// `-`, `cksum < f` names nothing).
    named: bool,
}

impl ChecksumText {
    /// `None` for `--help`/`--version`, which write bytes rather than rows.
    pub fn new(a: &ChecksumArgs) -> Option<ChecksumText> {
        match a {
            ChecksumArgs::Display(_) => None,
            ChecksumArgs::Run {
                operands,
                mode,
                algo,
                encoding,
                ..
            } => Some(ChecksumText {
                mode: *mode,
                algo: *algo,
                encoding: *encoding,
                named: !operands.is_empty(),
            }),
        }
    }
}

/// A field of the row as bytes: `Str` for what fits in a string, `Bytes` for a name that
/// does not (02 §2.1 — a path is never lossy-converted).
fn bytes_of<'a>(r: &RowRef<'a>, id: u32) -> Option<&'a [u8]> {
    match r.get(id) {
        Value::Str(s) => Some(s.as_bytes()),
        Value::Bytes(b) => Some(b),
        _ => None,
    }
}

/// The `name: <verdict>` line of `-c`, `print_filename`-escaped when the name needs it
/// (digest.c:1218, 1257-1270).
///
/// Written to the port in pieces rather than built as one buffer: the name is a line of a
/// checksum list, which may be any length, and holding a second copy of it next to the line
/// is what `sha256sum`'s review measured (08 §2, `bounded_memory: true`).
fn verdict_line(w: &mut TextWriter<'_>, name: &[u8], verdict: &[u8]) -> io::Result<()> {
    if problematic_chars(name) {
        // The leading `\` of an escaped line (digest.c:1218).
        w.write_all(b"\\")?;
        write_escaped(w, name)?;
    } else {
        w.write_all(name)?;
    }
    w.write_all(b": ")?;
    w.write_all(verdict)?;
    w.write_all(b"\n")
}

/// `print_filename` with `escape` true (digest.c:914-941), handed to the port a piece at
/// a time: `escape_name` is the port of the escaping and `ESCAPE_PIECE` bounds the buffer
/// it writes into, so a name of any length is escaped without holding a copy of it.
///
/// The buffer is emptied for every piece. `escape_name` *appends* — reusing the buffer is
/// what keeps one name of any length at two copies at most — so a piece escaped after the
/// one before it would be written again and again: measured with a name whose escaped form
/// is 200 025 bytes, GNU printed 200 025 bytes and an earlier version 593 244.
fn write_escaped(w: &mut TextWriter<'_>, name: &[u8]) -> io::Result<()> {
    let mut buf = Vec::new();
    let mut start = 0;
    while start < name.len() {
        let end = (start + ESCAPE_PIECE).min(name.len());
        let piece = &name[start..end];
        buf.clear();
        escape_name(piece, &mut buf);
        w.write_all(&buf)?;
        // The C loop this comes from reads the name as a string: a NUL ends it.
        if piece.contains(&0) {
            break;
        }
        start = end;
    }
    Ok(())
}

/// At most this much of a name is escaped into the buffer at a time. `print_filename`
/// doubles only three bytes, so the buffer stays under twice this however long the name is.
pub const ESCAPE_PIECE: usize = 64 * 1024;

/// Hex digits back to bytes (`--raw`: the row holds the hex text).
fn unhex(h: &[u8]) -> Vec<u8> {
    let v = |c: u8| match c {
        b'0'..=b'9' => c - b'0',
        b'a'..=b'f' => c - b'a' + 10,
        b'A'..=b'F' => c - b'A' + 10,
        _ => 0,
    };
    h.chunks(2)
        .map(|p| (v(p[0]) << 4) | v(*p.get(1).unwrap_or(&b'0')))
        .collect()
}

impl TextFormatter for ChecksumText {
    fn row(&mut self, r: &RowRef<'_>, w: &mut TextWriter<'_>) -> io::Result<()> {
        match self.mode {
            Mode::Compute {
                tagged,
                binary,
                zero,
            } => {
                // `file` is in every mask; a row without one is a `Null`, which GNU has no
                // rendering for, so it writes nothing rather than a line with an empty name.
                let Some(name) = bytes_of(r, fields::FILE) else {
                    return Ok(());
                };
                let hash = bytes_of(r, fields::HASH).unwrap_or_default();
                if self.algo.is_checksum() {
                    let sum: u32 = std::str::from_utf8(hash)
                        .ok()
                        .and_then(|s| s.parse().ok())
                        .unwrap_or(0);
                    if self.encoding == Encoding::Raw {
                        // `--raw`: big-endian, 4 bytes for the CRC, 2 for sysv and bsd
                        return if self.algo == Algo::Crc {
                            w.write_all(&sum.to_be_bytes())
                        } else {
                            w.write_all(&(sum as u16).to_be_bytes())
                        };
                    }
                    let size = match r.get(fields::SIZE) {
                        Value::U64(n) => *n,
                        _ => 0,
                    };
                    let line = match self.algo {
                        Algo::Bsd => format!("{sum:05} {size:5}"),
                        _ => format!("{sum} {size}"),
                    };
                    w.write_all(line.as_bytes())?;
                    if self.named {
                        w.write_all(b" ")?;
                        w.write_all(name)?;
                    }
                    return w.write_all(if zero { b"\x00" } else { b"\n" });
                }
                if self.encoding == Encoding::Raw {
                    return w.write_all(&unhex(hash));
                }
                let esc = !zero && problematic_chars(name);
                if esc {
                    w.write_all(b"\\")?;
                }
                if tagged {
                    w.write_all(self.algo.tag().as_bytes())?;
                    w.write_all(b" (")?;
                    if esc {
                        write_escaped(w, name)?;
                    } else {
                        w.write_all(name)?;
                    }
                    w.write_all(b") = ")?;
                    w.write_all(hash)?;
                } else {
                    w.write_all(hash)?;
                    w.write_all(b" ")?;
                    // `putchar (' '); putchar (binary_file ? '*' : ' ')` (digest.c:1085-1086)
                    w.write_all(if binary { b"*" } else { b" " })?;
                    if esc {
                        write_escaped(w, name)?;
                    } else {
                        w.write_all(name)?;
                    }
                }
                w.write_all(if zero { b"\x00" } else { b"\n" })
            }
            Mode::Check { report, .. } => {
                let Some(status) = bytes_of(r, fields::STATUS) else {
                    return Ok(());
                };
                // A file `--ignore-missing` skipped has no line at all: it never reaches the
                // printing in `digest_check` (digest.c:1228-1233).
                if status == b"missing" {
                    return Ok(());
                }
                let verdict = if status == b"OK" {
                    Verdict::Ok
                } else if status == b"FAILED" {
                    Verdict::Failed
                } else {
                    Verdict::CantOpen
                };
                // `--quiet` drops the `OK` lines, `--status` drops everything, and
                // `FAILED open or read` follows GNU's `if (!status_only)` — upstream's
                // `can_display`, with the one fix in `report.rs`.
                if !report.shows(verdict) {
                    return Ok(());
                }
                let text: &[u8] = match verdict {
                    Verdict::Ok => b"OK",
                    Verdict::Failed => b"FAILED",
                    Verdict::CantOpen => b"FAILED open or read",
                };
                let name = bytes_of(r, fields::FILE).unwrap_or_default();
                verdict_line(w, name, text)
            }
        }
    }
}
