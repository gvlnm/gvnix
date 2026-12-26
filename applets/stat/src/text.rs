//! The text form of `stat`'s rows: GNU's rendering of the format, byte for byte
//! (card §7). Both schemas go through here — `coreutils.stat@1` for a file (§4) and
//! `coreutils.stat.fs@1` for `-f` (§4.0) — with the same token engine, so a query and a
//! format cannot disagree. Everything here reads a row; the only I/O the formatter does
//! is quoting a name, which needs no file system.

use crate::args::{StatArgs, quoted_name};
use crate::schema::{STAT, STATFS};
use crate::upstream::format::{self, Conv, Out, Token};
use crate::upstream::mode;
use gvnix_applet_api::gnu::format_gnu_time;
use gvnix_applet_api::prelude::*;
use gvnix_applet_api::{dev_major, dev_minor};
use std::io;

/// GNU's `human_time` format (`stat.c:660`): `%x %y %z %w`.
const PRETTY_TIME: &str = "%Y-%m-%d %H:%M:%S.%N %z";

pub struct StatText {
    a: StatArgs,
    /// The tokens of a format the user gave, or the two built-in ones: GNU picks the
    /// device variant for a block or character file (`do_stat`, stat.c:1404-1406).
    user: Option<Vec<Token>>,
    plain: Vec<Token>,
    device: Vec<Token>,
}

impl StatText {
    pub fn new(a: &StatArgs) -> StatText {
        let format = crate::run::effective_format(a);
        // the `H`/`L` device-number modifier belongs to the file directives only
        // (`print_it`, stat.c:1160-1189): in `-f` mode `H` is an unknown conversion and
        // prints `?`, exactly as GNU's `print_statfs` `default:` does
        let (tokens, _) = format::generate_tokens(
            &format,
            a.use_printf,
            !a.file_system,
            crate::run::trailing_newline(a),
        );
        match a.format {
            Some(_) => StatText {
                user: Some(tokens),
                plain: Vec::new(),
                device: Vec::new(),
                a: a.clone(),
            },
            None => {
                if a.file_system {
                    // `-f` has one built-in format per `-t`, not two like the file mode
                    StatText {
                        user: None,
                        plain: tokens,
                        device: Vec::new(),
                        a: a.clone(),
                    }
                } else {
                    StatText {
                        user: None,
                        plain: tokens.clone(),
                        device: format::generate_tokens(
                            &format::default_format(false, a.terse, true),
                            false,
                            true,
                            false,
                        )
                        .0,
                        a: a.clone(),
                    }
                }
            }
        }
    }
}

impl StatText {
    /// The value of one `-f` directive, from the row (GNU's `print_statfs`, stat.c:859-937).
    ///
    /// The same letters mean other things in the two modes: here `%i %l %t %T` are the
    /// file system's id, name limit and type, `%b %f %a %c %d` its counters, and `%a`
    /// the blocks available rather than the permission bits.
    fn fs_value(&self, r: &RowRef<'_>, d: u8) -> (Out, Conv) {
        let get = |id: FieldId| r.get(id);
        let num = |id: FieldId| get(id).as_u64().unwrap_or(0);
        let text = |id: FieldId| get(id).as_bytes().map(|b| b.to_vec()).unwrap_or_default();
        // GNU's `%b %f %a %d` go through `out_int` (signed) and `%i %l %s %S %c` through
        // `out_uint`; an unknown letter is `fputc ('?', stdout)`, which `Out::Unknown`
        // is (the `?` is written whatever the width said).
        let i = |v: u64| {
            (
                Out::Integer(i64::try_from(v).unwrap_or(i64::MAX)),
                Conv::Int,
            )
        };
        let u = |v: u64| (Out::Unsigned(v), Conv::UInt);
        match d {
            b'n' => (Out::Bytes(text(STATFS::PATH)), Conv::String),
            b'i' => (Out::UnsignedHex(num(STATFS::FSID)), Conv::Hex),
            b'l' => u(num(STATFS::NAME_MAX)),
            b't' => match get(STATFS::FS_TYPE) {
                Value::U64(m) => (Out::UnsignedHex(*m), Conv::Hex),
                // no magic at all (`statvfs`, off Linux): GNU's `# else fputc ('?', …)`
                Value::Null => (Out::Unknown, Conv::String),
                _ => (Out::UnsignedHex(0), Conv::Hex),
            },
            b'T' => (Out::Bytes(text(STATFS::TYPE_NAME)), Conv::String),
            b's' => u(num(STATFS::IO_SIZE)),
            b'S' => u(num(STATFS::BLOCK_SIZE)),
            b'b' => i(num(STATFS::BLOCKS)),
            b'f' => i(num(STATFS::BLOCKS_FREE)),
            b'a' => i(num(STATFS::BLOCKS_AVAIL)),
            b'c' => u(num(STATFS::FILES)),
            b'd' => i(num(STATFS::FILES_FREE)),
            _ => (Out::Unknown, Conv::String),
        }
    }

    /// The value of one file directive, from the row.
    fn value(&self, r: &RowRef<'_>, d: u8, flag: format::Flags) -> (Out, Conv) {
        let get = |id: FieldId| r.get(id);
        let num = |id: FieldId| get(id).as_u64().unwrap_or(0);
        let text = |id: FieldId| get(id).as_bytes().map(|b| b.to_vec()).unwrap_or_default();
        let at = |id: FieldId| match get(id) {
            Value::Time(ns) => Some(*ns),
            _ => None,
        };
        let unknown = |id: FieldId| matches!(get(id), Value::Absent | Value::Null);

        match d {
            // `out_uint_o (st_mode & CHMOD_MODE_BITS)`
            b'a' => (Out::UnsignedOct(num(STAT::MODE) as u32), Conv::Oct),
            b'A' => (Out::Bytes(text(STAT::MODE_STR)), Conv::String),
            b'b' => (Out::Unsigned(num(STAT::BLOCKS)), Conv::UInt),
            // `out_uint (ST_NBLOCKSIZE)`: always 512 (stat.c:1594-1597)
            b'B' => (Out::Unsigned(512), Conv::UInt),
            b'd' => {
                let dev = num(STAT::DEV);
                // glibc's `gnu_dev_major`/`gnu_dev_minor`, which the `major()` macro GNU
                // calls is (system.h): the core owns the split (api-0.65).
                let v = if flag.major {
                    dev_major(dev).unwrap_or(0)
                } else if flag.minor {
                    dev_minor(dev).unwrap_or(0)
                } else {
                    dev
                };
                (Out::Unsigned(v), Conv::UInt)
            }
            b'D' => (Out::UnsignedHex(num(STAT::DEV)), Conv::Hex),
            b'f' => {
                // the raw mode: the type bits from `kind` and the permission bits from
                // `mode` make the `st_mode` GNU prints
                let raw = mode::type_bits(&self.kind_name(r)) | (num(STAT::MODE) as u32);
                (Out::UnsignedHex(u64::from(raw)), Conv::Hex)
            }
            b'F' => (
                Out::Bytes(
                    mode::file_type_text(&self.kind_name(r), num(STAT::SIZE))
                        .as_bytes()
                        .to_vec(),
                ),
                Conv::String,
            ),
            b'g' => (Out::Unsigned(num(STAT::GID)), Conv::UInt),
            b'G' => (Out::Bytes(group_name(get(STAT::GROUP))), Conv::String),
            b'h' => (Out::Unsigned(num(STAT::NLINK)), Conv::UInt),
            b'i' => (Out::Unsigned(num(STAT::INODE)), Conv::UInt),
            b'm' => (
                Out::Bytes(if unknown(STAT::MOUNT) {
                    b"?".to_vec()
                } else {
                    text(STAT::MOUNT)
                }),
                Conv::String,
            ),
            b'n' => (Out::Bytes(text(STAT::PATH)), Conv::String),
            b'N' => {
                let target = if self.kind_name(r) == "symlink" {
                    match get(STAT::TARGET) {
                        Value::Absent | Value::Null => None,
                        v => v.as_bytes().map(|b| b.to_vec()),
                    }
                } else {
                    None
                };
                let mut v = quoted_name(&self.a, &text(STAT::PATH)).bytes;
                if let Some(t) = target {
                    // GNU: `printf (" -> ")` then the target, quoted the same way
                    // (stat.c:1518-1532)
                    v.extend_from_slice(b" -> ");
                    v.extend(quoted_name(&self.a, &t).bytes);
                }
                (Out::Bytes(v), Conv::String)
            }
            b'o' => (Out::Unsigned(num(STAT::IO_BLOCK)), Conv::UInt),
            b'r' => {
                let rdev = num(STAT::RDEV);
                let v = if flag.major {
                    dev_major(rdev).unwrap_or(0)
                } else if flag.minor {
                    dev_minor(rdev).unwrap_or(0)
                } else {
                    rdev
                };
                (Out::Unsigned(v), Conv::UInt)
            }
            b'R' => (Out::UnsignedHex(num(STAT::RDEV)), Conv::Hex),
            b's' => (Out::Unsigned(num(STAT::SIZE)), Conv::UInt),
            // `%t %T` are the major and minor of `st_rdev` (`%HR`/`%LR` spell them out)
            // `%t %T` are the major and minor numbers of `st_rdev` (`%t/%T` in
            // uutils' format strings, `out_uint_x (major(st_rdev))` in GNU)
            b't' => (
                Out::UnsignedHex(dev_major(num(STAT::RDEV)).unwrap_or(0)),
                Conv::Hex,
            ),
            b'T' => (
                Out::UnsignedHex(dev_minor(num(STAT::RDEV)).unwrap_or(0)),
                Conv::Hex,
            ),
            b'u' => (Out::Unsigned(num(STAT::UID)), Conv::UInt),
            b'U' => (Out::Bytes(user_name(get(STAT::OWNER))), Conv::String),
            b'w' => (
                Out::Bytes(match at(STAT::BTIME) {
                    None => b"-".to_vec(), // GNU: `-` when the file system has no birth time
                    Some(t) => self.human_time(t).into_bytes(),
                }),
                Conv::String,
            ),
            b'W' => (
                Out::Timestamp(
                    at(STAT::BTIME).map_or(0, |t| t.div_euclid(1_000_000_000)),
                    at(STAT::BTIME).map_or(0, |t| t.rem_euclid(1_000_000_000)) as u32,
                ),
                Conv::Sec,
            ),
            b'x' => (
                Out::Bytes(self.human_or_dash(at(STAT::ATIME)).into_bytes()),
                Conv::String,
            ),
            b'X' => (out_time(at(STAT::ATIME)), Conv::Sec),
            b'y' => (
                Out::Bytes(self.human_or_dash(at(STAT::MTIME)).into_bytes()),
                Conv::String,
            ),
            b'Y' => (out_time(at(STAT::MTIME)), Conv::Sec),
            b'z' => (
                Out::Bytes(self.human_or_dash(at(STAT::CTIME)).into_bytes()),
                Conv::String,
            ),
            b'Z' => (out_time(at(STAT::CTIME)), Conv::Sec),
            // `default: fputc ('?', stdout)` (stat.c:1651-1652)
            _ => (Out::Unknown, Conv::String),
        }
    }

    fn kind_name(&self, r: &RowRef<'_>) -> String {
        r.get(STAT::KIND).as_str().unwrap_or("other").to_owned()
    }

    fn human_time(&self, ns: i64) -> String {
        format_gnu_time(PRETTY_TIME, ns, self.a.tz)
    }

    fn human_or_dash(&self, t: Option<i64>) -> String {
        match t {
            Some(t) => self.human_time(t),
            None => String::from("-"),
        }
    }
}

impl TextFormatter for StatText {
    fn shown_fields(&self) -> Vec<&str> {
        // a format of the user's own is as asked for
        if self.user.is_some() || self.a.file_system {
            return Vec::new();
        }
        vec!["uid", "gid"]
    }

    fn row(&mut self, r: &RowRef<'_>, w: &mut TextWriter<'_>) -> io::Result<()> {
        // the device variant is a file-mode choice (stat.c:1404-1406): `-f` never has one
        let device = !self.a.file_system && matches!(self.kind_name(r).as_str(), "block" | "char");
        let tokens: &[Token] = match &self.user {
            Some(t) => t,
            None => {
                if device {
                    &self.device
                } else {
                    &self.plain
                }
            }
        };
        for t in tokens {
            match t {
                Token::Char(b) | Token::Byte(b) => w.write_all(&[*b])?,
                Token::Directive {
                    flag,
                    width,
                    precision,
                    format: d,
                } => {
                    let (v, conv) = if self.a.file_system {
                        self.fs_value(r, *d)
                    } else {
                        self.value(r, *d, *flag)
                    };
                    format::print_out(w, &v, *flag, *width, *precision, conv)?;
                }
            }
        }
        Ok(())
    }
}

/// `out_epoch_sec` of a time: its seconds and nanoseconds, as GNU's `struct timespec`.
fn out_time(t: Option<i64>) -> Out {
    match t {
        Some(ns) => Out::Timestamp(
            ns.div_euclid(1_000_000_000),
            ns.rem_euclid(1_000_000_000) as u32,
        ),
        None => Out::Timestamp(0, 0),
    }
}

/// `%U`: GNU prints `UNKNOWN` when the id has no name (`stat.c:1570-1572`).
fn user_name(v: &Value) -> Vec<u8> {
    match v.as_bytes() {
        Some(b) if !b.is_empty() => b.to_vec(),
        _ => b"UNKNOWN".to_vec(),
    }
}

/// `%G`, the same for a group.
fn group_name(v: &Value) -> Vec<u8> {
    user_name(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `%d %D %Hd %Ld %t %T %r %R %Hr %Lr`: splitting a packed device number is the core's
    /// now (`dev_major`/`dev_minor`, api-0.65 — CONTRACT_REQUEST.md §3 answered), not a
    /// formula of this applet's. The values are what GNU prints on this machine: its root
    /// has `%D 10301` and `%Hd,%Ld 259,1`, and `/dev/null` has `%R 103` and `%t,%T 1,3`
    /// — the same facts the golden cases `stat-directives` and `stat-directives-device`
    /// pin, and that the ported `test_correct_metadata` checks against `std`'s
    /// `MetadataExt` numbers.
    #[test]
    fn the_device_split_is_the_cores() {
        assert_eq!(dev_major(0x0001_0301), Some(259));
        assert_eq!(dev_minor(0x0001_0301), Some(1));
        assert_eq!(dev_major(0x0000_0103), Some(1));
        assert_eq!(dev_minor(0x0000_0103), Some(3));
        // glibc's encoding, past minor 255 and major 4095: the halves interleave
        let big = 0x0000_0001_2345_0000_u64 | 0x0007;
        assert_eq!(
            dev_major(big).unwrap_or(0),
            (big >> 32) & 0xffff_f000 | (big >> 8) & 0x0fff
        );
        assert_eq!(
            dev_minor(big).unwrap_or(0),
            (big >> 12) & 0xffff_ff00 | big & 0x00ff
        );
    }

    #[test]
    fn a_time_splits_like_timespec() {
        assert_eq!(out_time(Some(1_795_180_522_514_017_975)), {
            Out::Timestamp(1_795_180_522, 514_017_975)
        });
        // before the epoch: the nanoseconds stay positive, as `struct timespec` has them
        assert_eq!(
            out_time(Some(-876_543_211)),
            Out::Timestamp(-1, 123_456_789)
        );
        assert_eq!(out_time(None), Out::Timestamp(0, 0));
    }

    #[test]
    fn an_unknown_id_prints_unknown() {
        // GNU: `stat.c:1570-1572`, measured with a file owned by uid 65000
        assert_eq!(user_name(&Value::Null), b"UNKNOWN");
        assert_eq!(user_name(&Value::from("alice")), b"alice");
    }

    /// The built-in formats and their directive order (card §7 pitfalls 1 and 4).
    #[test]
    fn the_builtin_formats_are_gnus() {
        assert_eq!(
            format::default_format(false, true, false),
            b"%n %s %b %f %u %g %D %i %h %t %T %X %Y %Z %W %o\n".to_vec()
        );
        assert_eq!(
            format::default_format(true, true, false),
            b"%n %i %l %t %s %S %b %f %a %c %d\n".to_vec()
        );
        let d = String::from_utf8(format::default_format(false, false, false)).unwrap();
        assert_eq!(
            d,
            concat!(
                "  File: %N\n",
                "  Size: %-10s\tBlocks: %-10b IO Block: %-6o %F\n",
                "Device: %Hd,%Ld\tInode: %-10i  Links: %h\n",
                "Access: (%04a/%10.10A)  Uid: (%5u/%8U)   Gid: (%5g/%8G)\n",
                "Access: %x\nModify: %y\nChange: %z\n Birth: %w\n"
            )
        );
        let dev = String::from_utf8(format::default_format(false, false, true)).unwrap();
        assert!(dev.contains("Links: %-5h Device type: %Hr,%Lr\n"));
    }
}
