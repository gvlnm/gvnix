//! `--files0-from=F` (GNU `wc`, `du`, `sort`): NUL-separated file names read from a stream.

use bstr::ByteVec;
use std::ffi::OsString;
use std::fmt;
use std::io::{self, BufRead, BufReader, Read};

/// A problem with one entry of a `--files0-from` list.
#[derive(Debug)]
#[non_exhaustive]
pub enum Files0Error {
    /// An empty name (two NULs in a row, or a leading NUL). GNU reports
    /// `wc: F:N: invalid zero-length file name`, continues with the next name and exits 1.
    ZeroLength {
        /// 1-based position of the entry in the list (the `N` above).
        index: u64,
    },
    /// The name's bytes cannot be represented as an `OsString` on this platform (Windows
    /// requires UTF-8 here). Iteration continues.
    NotRepresentable {
        /// 1-based position of the entry in the list.
        index: u64,
        /// The raw bytes of the name.
        bytes: Vec<u8>,
    },
    /// Reading the list failed; iteration ends after this item.
    Io(io::Error),
}

impl fmt::Display for Files0Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Files0Error::ZeroLength { .. } => f.write_str("invalid zero-length file name"),
            Files0Error::NotRepresentable { .. } => {
                f.write_str("file name is not valid on this platform")
            }
            Files0Error::Io(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for Files0Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Files0Error::Io(e) => Some(e),
            _ => None,
        }
    }
}

/// Iterates over the names in a `--files0-from` list, streaming (one name in memory at a time).
///
/// Names are separated by NUL bytes; a final name without a trailing NUL still counts, and an
/// empty input yields nothing. Zero-length names become [`Files0Error::ZeroLength`] items and
/// iteration continues, as in GNU. Names are converted to `OsString` without loss using
/// `bstr`'s `ByteVec::into_os_string` (always succeeds on Unix; on Windows non-UTF-8 names
/// become [`Files0Error::NotRepresentable`] items) — no `unsafe` and no lossy conversion.
/// Interpreting the name `-` (GNU rejects it when the list itself is stdin) is up to the
/// applet.
pub struct Files0From<R: Read> {
    reader: BufReader<R>,
    index: u64,
    done: bool,
}

impl<R: Read> fmt::Debug for Files0From<R> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Files0From")
            .field("index", &self.index)
            .field("done", &self.done)
            .finish()
    }
}

impl<R: Read> Files0From<R> {
    /// Wraps a reader of the list (a file or stdin).
    pub fn new(reader: R) -> Files0From<R> {
        Files0From {
            reader: BufReader::new(reader),
            index: 0,
            done: false,
        }
    }

    /// Number of entries returned so far (including erroneous ones); after an item this is
    /// that item's 1-based position, as GNU prints it.
    pub fn index(&self) -> u64 {
        self.index
    }
}

impl<R: Read> Iterator for Files0From<R> {
    type Item = Result<OsString, Files0Error>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.done {
            return None;
        }
        let mut buf = Vec::new();
        match self.reader.read_until(0, &mut buf) {
            Ok(0) => {
                self.done = true;
                return None;
            }
            Ok(_) => {}
            Err(e) => {
                self.done = true;
                return Some(Err(Files0Error::Io(e)));
            }
        }
        if buf.last() == Some(&0) {
            buf.pop();
        }
        self.index += 1;
        let index = self.index;
        if buf.is_empty() {
            return Some(Err(Files0Error::ZeroLength { index }));
        }
        Some(match buf.into_os_string() {
            Ok(name) => Ok(name),
            Err(e) => Err(Files0Error::NotRepresentable {
                index,
                bytes: e.into_vec(),
            }),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn collect(input: &[u8]) -> Vec<Result<String, String>> {
        Files0From::new(input)
            .map(|r| match r {
                Ok(s) => Ok(s.into_string().unwrap_or_default()),
                Err(Files0Error::ZeroLength { index }) => Err(format!("{index}: zero")),
                Err(e) => Err(e.to_string()),
            })
            .collect()
    }

    // `printf 'a\0\0b' > l; wc --files0-from=l` → a, "wc: l:2: invalid zero-length file name", b
    #[test]
    fn like_wc() {
        assert_eq!(
            collect(b"a\0\0b"),
            [Ok("a".into()), Err("2: zero".into()), Ok("b".into())]
        );
        assert_eq!(collect(b"a\0b\0"), [Ok("a".into()), Ok("b".into())]);
        assert_eq!(collect(b"\0"), [Err("1: zero".into())]);
        assert_eq!(collect(b""), Vec::<Result<String, String>>::new());
        assert_eq!(
            collect(b"a\0\0\0b\0"),
            [
                Ok("a".into()),
                Err("2: zero".into()),
                Err("3: zero".into()),
                Ok("b".into())
            ]
        );
        assert_eq!(collect(b"-\0"), [Ok("-".into())]);
        assert_eq!(
            collect(b"with space\0new\nline"),
            [Ok("with space".into()), Ok("new\nline".into())]
        );
    }

    #[test]
    fn messages_and_index() {
        let e = Files0Error::ZeroLength { index: 2 };
        assert_eq!(e.to_string(), "invalid zero-length file name");
        let mut it = Files0From::new(&b"x\0y"[..]);
        assert_eq!(it.index(), 0);
        assert!(it.next().is_some_and(|r| r.is_ok()));
        assert_eq!(it.index(), 1);
        assert!(it.next().is_some());
        assert!(it.next().is_none());
        assert!(it.next().is_none());
        assert!(format!("{it:?}").contains("Files0From"));
    }

    // Non-UTF-8 bytes survive unchanged where the platform allows them (Unix); elsewhere they
    // are reported, never mangled.
    #[test]
    fn non_utf8_names() {
        let got: Vec<_> = Files0From::new(&b"a\xff\0b"[..]).collect();
        assert_eq!(got.len(), 2);
        match &got[0] {
            Ok(name) => {
                use bstr::ByteSlice;
                let back = <[u8]>::from_os_str(name);
                assert_eq!(back, Some(&b"a\xff"[..]));
            }
            Err(Files0Error::NotRepresentable { index, bytes }) => {
                assert_eq!((*index, bytes.as_slice()), (1, &b"a\xff"[..]));
            }
            Err(e) => panic!("{e}"),
        }
        assert!(matches!(&got[1], Ok(s) if s == "b"));
    }

    #[test]
    fn long_names_and_utf8() {
        let long = vec![b'n'; 100_000];
        let mut input = long.clone();
        input.push(0);
        input.extend_from_slice("é\0".as_bytes());
        let got: Vec<_> = Files0From::new(&input[..]).collect();
        assert_eq!(got.len(), 2);
        assert!(matches!(&got[0], Ok(s) if s.len() == 100_000));
        assert!(matches!(&got[1], Ok(s) if s == "é"));
    }

    struct Failing;
    impl Read for Failing {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::other("boom"))
        }
    }

    #[test]
    fn io_error_ends_iteration() {
        let mut it = Files0From::new(Failing);
        match it.next() {
            Some(Err(e @ Files0Error::Io(_))) => {
                assert_eq!(e.to_string(), "boom");
                assert!(std::error::Error::source(&e).is_some());
            }
            other => panic!("{other:?}"),
        }
        assert!(it.next().is_none());
    }
}
