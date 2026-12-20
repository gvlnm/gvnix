//! pgrep's text: procps's `output_numlist` and `output_strlist` (pgrep.c:566-588) and the
//! `-c` count (`num` printed by `main`, pgrep.c:1192-1196).
//!
//! `-a` prints procps's `CMDLINE` string, which is built in two steps and both show: the
//! read ([`read_cmdline`], `read_unvectored`) turns a newline inside an argument into a
//! space, and the escape ([`escape_str`], `escape_str`/`esc_ctl`) turns every other control
//! character, a DEL and an invalid UTF-8 byte into `?`.

use std::io;

use gvnix_applet_api::prelude::*;
use gvnix_applet_api::render_value;

/// What a row prints: the pid alone, or with the process name (`-l`) or its command line
/// (`-a`); `-c` prints the count of rows instead.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Count,
    Pids,
    Name,
    Full,
}

/// The rows are separated by `delimiter` (`-d`; procps's default is a newline, pgrep.c:130)
/// and the last one is followed by a newline — which is why `-d ','` gives `1,2,3\n` and
/// the default gives one pid per line.
pub struct PgText {
    kind: Kind,
    delimiter: Vec<u8>,
    /// Whether a row has been written: the delimiter goes between rows, not before the first.
    seen: bool,
    n: u64,
}

impl PgText {
    pub fn new(kind: Kind, delimiter: &[u8]) -> PgText {
        PgText {
            kind,
            delimiter: delimiter.to_vec(),
            seen: false,
            n: 0,
        }
    }
}

impl TextFormatter for PgText {
    /// With `-c` the stage runs its header and footer even with no rows, so the count `0`
    /// is printed (`pgrep -c nosuch` prints `0` and exits 1). The other modes print
    /// nothing at all (api-0.84).
    fn header_without_rows(&self) -> bool {
        self.kind == Kind::Count
    }

    fn row(&mut self, r: &RowRef<'_>, w: &mut TextWriter<'_>) -> io::Result<()> {
        if self.kind == Kind::Count {
            self.n += 1;
            return Ok(());
        }
        if self.seen {
            w.write_all(&self.delimiter)?;
        }
        self.seen = true;
        // `output_numlist`: `printf("%lu%s", list[i].num, delim)`.
        write_value(r.get_named("pid"), w)?;
        // `output_strlist`: `printf("%lu %s%s", num, str, delim)` — the name after a space.
        match self.kind {
            Kind::Name => {
                w.write_all(b" ")?;
                // `COMM` is printed as readproc read it, without `escape_str`.
                write_value(r.get_named("comm"), w)?;
            }
            Kind::Full => {
                w.write_all(b" ")?;
                w.write_all(&cmdline_bytes(
                    r.get_named("args"),
                    r.get_named("comm"),
                    r.get_named("state"),
                ))?;
            }
            _ => {}
        }
        Ok(())
    }

    fn footer(&mut self, w: &mut TextWriter<'_>) -> io::Result<()> {
        match self.kind {
            Kind::Count => w.write_all(format!("{}\n", self.n).as_bytes()),
            // the newline after the last pid (pgrep.c:574, 586)
            _ if self.seen => w.write_all(b"\n"),
            _ => Ok(()),
        }
    }
}

/// A field of the row, raw: `pid` in decimal, names and arguments as their bytes. The mask
/// (`plan::present_fields`) guarantees every field read here is present; a null or absent
/// one writes nothing, as the core's own renderer does.
fn write_value(v: Option<&Value>, w: &mut TextWriter<'_>) -> io::Result<()> {
    let mut buf = Vec::new();
    if let Some(v) = v {
        render_value(v, &mut buf);
    }
    w.write_all(&buf)
}

/// procps's `CMDLINE` string of a process (`fill_cmdline_cvt`, library/readproc.c:1263-1270):
/// the command line as `read_unvectored` read it ([`read_cmdline`]) with `escape_str` over
/// it; when the file is empty — a kernel thread, a zombie — `escape_command` gives the
/// bracketed name instead, and ` <defunct>` after it for a zombie (`ESC_BRACKETS |
/// ESC_DEFUNCT`, library/escape.c:130-157). `matcher::search_key` builds the unescaped
/// string, which is what procps matches with.
fn cmdline_bytes(args: Option<&Value>, comm: Option<&Value>, state: Option<&Value>) -> Vec<u8> {
    let mut out = Vec::new();
    if let Some(Value::List(l)) = args
        && !l.is_empty()
    {
        out.extend(escape_str(&read_cmdline(l)));
        return out;
    }
    out.push(b'[');
    if let Some(c) = comm {
        out.extend(escape_str(&raw(c)));
    }
    out.push(b']');
    if matches!(state, Some(Value::Str(s)) if &**s == "Z") {
        out.extend(b" <defunct>");
    }
    out
}

/// The command line as `read_unvectored(fd, &p->cmdline, ' ')` reads it (library/readproc.c:
/// 1076-1104, called at 1267): every newline and every NUL in the file becomes the
/// separator — a space — and the trailing one is cut. A newline inside an argument is
/// therefore gone before anything is escaped: `pgrep -a` prints it as a space and a tab as
/// `?` (review 0.1.1, finding 3; measured with `pgrep -o -a sh` on a `bash -c` running a
/// two-line script). The core has already split the arguments, so the NULs are the spaces
/// that join them here and there is no trailing separator to cut.
fn read_cmdline(args: &[Value]) -> Vec<u8> {
    let mut out = Vec::new();
    for (i, a) in args.iter().enumerate() {
        if i > 0 {
            out.push(b' ');
        }
        out.extend(
            raw(a)
                .into_iter()
                .map(|b| if b == b'\n' { b' ' } else { b }),
        );
    }
    out
}

/// A value's bytes as the core's renderer writes them: numbers in decimal, text and bytes
/// as they are, nothing for a null.
fn raw(v: &Value) -> Vec<u8> {
    let mut buf = Vec::new();
    render_value(v, &mut buf);
    buf
}

/// `escape_str` → `esc_ctl` (library/escape.c:78-127 and 44-76) in a UTF-8 locale: a C0
/// control, a DEL, a byte that is no valid UTF-8 lead, and a C1 control written in UTF-8
/// all print as `?`; every other byte prints itself.
///
/// A C1 control (`U+0080` … `U+009F`, the two-byte `0xc2 0x80` … `0xc2 0x9f`) prints as TWO
/// `?`: `esc_ctl` writes one and returns 1 for it (escape.c:68-73) instead of the length of
/// the sequence, so the caller reads its continuation byte next as a lone one, which is `?`
/// as well. Procps' own quirk, kept because it is what the tool prints.
fn escape_str(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let ch = bytes[i];
        if ch < 0x20 || ch == 0x7f {
            out.push(b'?'); // esc_ctl's first case: `default` of the switch, one byte
            i += 1;
            continue;
        }
        if ch < 0x80 {
            out.push(ch);
            i += 1;
            continue;
        }
        // >= 0x80: the length its lead byte promises. 0x80..=0xbf is a continuation, and
        // 0xc0/0xc1 (overlong) and 0xf5..=0xff (out of Unicode) are no leads at all: `?`.
        let len = match ch {
            0xc2..=0xdf => 2,
            0xe0..=0xef => 3,
            0xf0..=0xf4 => 4,
            _ => 0,
        };
        if len == 0 || bytes.len() - i < len || !is_continuation(&bytes[i + 1..i + len]) {
            out.push(b'?');
            i += 1;
            continue;
        }
        if ch == 0xc2 && bytes[i + 1] < 0xa0 {
            // a C1 control: two `?`, one for the lead and one for the byte esc_ctl's
            // short return exposed to the next round (see above)
            out.extend_from_slice(b"??");
            i += 2;
            continue;
        }
        out.extend_from_slice(&bytes[i..i + len]);
        i += len;
    }
    out
}

/// Whether every byte is a UTF-8 continuation — the range `g_utf8_skip` steps over.
fn is_continuation(bytes: &[u8]) -> bool {
    bytes.iter().all(|&b| b & 0xc0 == 0x80)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &str) -> Value {
        Value::Str(v.into())
    }

    #[test]
    fn the_command_line_is_the_arguments_with_spaces() {
        let args = Value::List(vec![s("/usr/lib/worker"), s("--threads"), s("4")]);
        assert_eq!(
            cmdline_bytes(Some(&args), Some(&s("worker")), Some(&s("S"))),
            b"/usr/lib/worker --threads 4"
        );
    }

    #[test]
    fn a_kernel_thread_is_the_bracketed_name() {
        let empty = Value::List(Vec::new());
        assert_eq!(
            cmdline_bytes(Some(&empty), Some(&s("kthreadd")), None),
            b"[kthreadd]"
        );
        assert_eq!(
            cmdline_bytes(None, Some(&s("kthreadd")), None),
            b"[kthreadd]"
        );
        // a zombie's is `[name] <defunct>` (escape_command's ESC_DEFUNCT, escape.c:136)
        assert_eq!(
            cmdline_bytes(Some(&empty), Some(&s("sleep")), Some(&s("Z"))),
            b"[sleep] <defunct>"
        );
        // with no name to fall back on: the empty brackets, not a panic
        assert_eq!(cmdline_bytes(Some(&empty), None, None), b"[]");
    }

    #[test]
    fn control_characters_and_invalid_utf8_in_an_argument_are_a_question() {
        // 0xff is no UTF-8 lead, so procps prints `?` for it (esc_ctl's `default`); a valid
        // sequence prints its own bytes.
        let args = Value::List(vec![Value::Bytes(vec![0xff, b'-', b'x'].into())]);
        assert_eq!(cmdline_bytes(Some(&args), None, None), b"?-x");
        let args = Value::List(vec![Value::Bytes("caf\u{e9}".as_bytes().to_vec().into())]);
        assert_eq!(cmdline_bytes(Some(&args), None, None), b"caf\xc3\xa9");
        let args = Value::List(vec![s("a\tb\u{7f}c")]);
        assert_eq!(cmdline_bytes(Some(&args), None, None), b"a?b?c");
    }

    /// `escape_str` byte by byte (library/escape.c:44-76).
    fn esc(b: &[u8]) -> Vec<u8> {
        escape_str(b)
    }

    #[test]
    fn every_c0_control_and_del_is_a_question() {
        assert_eq!(esc(b"a\tb"), b"a?b"); // HT: the read step leaves it alone
        assert_eq!(esc(b"\r\x08\x1b"), b"???"); // CR, BS, ESC
        assert_eq!(esc("a\u{7f}b".as_bytes()), b"a?b"); // DEL
        assert_eq!(esc(b" \x7e"), b" ~"); // the printable neighbours of both
    }

    #[test]
    fn a_newline_reaches_the_text_only_as_a_space() {
        // read_unvectored (library/readproc.c:1089) replaced it before any escaping: a
        // `bash -c` running a two-line script shows it in `pgrep -o -a sh`.
        let args = Value::List(vec![s("sh"), s("-c"), s("true\nfalse")]);
        assert_eq!(cmdline_bytes(Some(&args), None, None), b"sh -c true false");
        assert_eq!(esc(b"a\nb"), b"a?b"); // what the read step exists to prevent
    }

    #[test]
    fn utf8_that_is_no_control_prints_itself_and_a_c1_control_is_two_questions() {
        assert_eq!(
            esc("\u{a0}\u{ff}\u{20ac}".as_bytes()),
            "\u{a0}\u{ff}\u{20ac}".as_bytes()
        );
        // U+0085 (NEL): esc_ctl writes one `?` and advances one byte, so its continuation
        // is read next as a lone continuation byte — procps prints two `?` (escape.c:68-73)
        assert_eq!(esc("\u{85}".as_bytes()), b"??");
        assert_eq!(esc(&[0xc2, 0xa0]), "\u{a0}".as_bytes()); // just outside the C1 range
    }

    #[test]
    fn a_truncated_or_overlong_sequence_is_a_question_per_byte() {
        assert_eq!(esc(&[0x80, b'x']), b"?x"); // a lone continuation byte
        assert_eq!(esc(&[0xc0, 0x80]), b"??"); // overlong: 0xc0 leads nothing
        assert_eq!(esc(&[0xe2, 0x82]), b"??"); // a 3-byte sequence cut short
        assert_eq!(esc(&[0xf5, 0x80]), b"??"); // 0xf5 is past U+10FFFF, so is no lead
    }

    #[test]
    fn a_fallback_name_is_escaped_as_well_but_keeps_no_read_step() {
        // `escape_command` escapes pp->comm with escape_str too, and a name is not read by
        // read_unvectored, so its newline is a `?` where an argument's is a space.
        assert_eq!(cmdline_bytes(None, Some(&s("na\nme")), None), b"[na?me]");
    }
}
