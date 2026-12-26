//! Row encoders and stream compression for applets that write data (api-0.112; M6-lite:
//! `to`). The encoders are the ones `--emit` uses (`gvnix_formats`), so `… | to csv f.csv`
//! and `… --emit csv > f.csv` write the same bytes.

use std::io::{self, Write};

pub use gvnix_formats::{ENCODERS, Encoder, encoder};

/// A compression for a written stream (`to --compress`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Compress {
    None,
    Zstd,
    Gzip,
}

impl Compress {
    /// `none`, `zstd`, `gzip`.
    pub fn parse(s: &str) -> Result<Self, String> {
        match s {
            "none" => Ok(Self::None),
            "zstd" => Ok(Self::Zstd),
            "gzip" => Ok(Self::Gzip),
            other => Err(format!("unknown compression '{other}' (none, zstd, gzip)")),
        }
    }

    /// The file name suffix the compression is known by (`.zst`, `.gz`), or "".
    pub fn suffix(self) -> &'static str {
        match self {
            Self::None => "",
            Self::Zstd => ".zst",
            Self::Gzip => ".gz",
        }
    }
}

/// A writer whose end must be written explicitly (a compressor's last frame).
pub trait FinishWrite: Write {
    /// Writes what is buffered and the format's end, then flushes the inner writer.
    fn finish(self: Box<Self>) -> io::Result<()>;
}

struct Plain<W: Write>(W);

impl<W: Write> Write for Plain<W> {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.0.write(b)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

impl<W: Write> FinishWrite for Plain<W> {
    fn finish(mut self: Box<Self>) -> io::Result<()> {
        self.0.flush()
    }
}

#[cfg(any(
    target_os = "linux",
    all(any(target_os = "macos", windows), feature = "desktop")
))]
struct Zstd<'a, W: Write>(zstd::stream::write::Encoder<'a, W>);

#[cfg(any(
    target_os = "linux",
    all(any(target_os = "macos", windows), feature = "desktop")
))]
impl<W: Write> Write for Zstd<'_, W> {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.0.write(b)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

#[cfg(any(
    target_os = "linux",
    all(any(target_os = "macos", windows), feature = "desktop")
))]
impl<W: Write> FinishWrite for Zstd<'_, W> {
    fn finish(self: Box<Self>) -> io::Result<()> {
        self.0.finish()?.flush()
    }
}

struct Gzip<W: Write>(flate2::write::GzEncoder<W>);

impl<W: Write> Write for Gzip<W> {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.0.write(b)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

impl<W: Write> FinishWrite for Gzip<W> {
    fn finish(self: Box<Self>) -> io::Result<()> {
        self.0.finish()?.flush()
    }
}

/// `w` with compression `c` in front. Call [`FinishWrite::finish`] at the end: dropping it
/// leaves a compressed stream without its end. `Zstd` is Linux-only for now (an
/// `Unsupported` error elsewhere).
pub fn compress_writer<'a, W: Write + 'a>(
    c: Compress,
    w: W,
) -> io::Result<Box<dyn FinishWrite + 'a>> {
    Ok(match c {
        Compress::None => Box::new(Plain(w)),
        #[cfg(any(
            target_os = "linux",
            all(any(target_os = "macos", windows), feature = "desktop")
        ))]
        Compress::Zstd => Box::new(Zstd(zstd::stream::write::Encoder::new(w, 3)?)),
        // zstd is Linux-only for now (it builds C), as the snapshots' compression
        #[cfg(not(any(
            target_os = "linux",
            all(any(target_os = "macos", windows), feature = "desktop")
        )))]
        Compress::Zstd => {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "zstd compression is not available on this platform yet (gzip is)",
            ));
        }
        Compress::Gzip => Box::new(Gzip(flate2::write::GzEncoder::new(
            w,
            flate2::Compression::default(),
        ))),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    fn round(c: Compress) -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut w = compress_writer(c, &mut out).unwrap();
            w.write_all(b"a,b\n1,2\n").unwrap();
            w.finish().unwrap();
        }
        let mut back = Vec::new();
        match c {
            Compress::None => back = out,
            #[cfg(any(
                target_os = "linux",
                all(any(target_os = "macos", windows), feature = "desktop")
            ))]
            Compress::Zstd => {
                zstd::stream::read::Decoder::new(&out[..])
                    .unwrap()
                    .read_to_end(&mut back)
                    .unwrap();
            }
            #[cfg(not(any(
                target_os = "linux",
                all(any(target_os = "macos", windows), feature = "desktop")
            )))]
            Compress::Zstd => unreachable!(),
            Compress::Gzip => {
                flate2::read::GzDecoder::new(&out[..])
                    .read_to_end(&mut back)
                    .unwrap();
            }
        }
        back
    }

    #[test]
    fn every_compression_round_trips() {
        #[cfg(any(
            target_os = "linux",
            all(any(target_os = "macos", windows), feature = "desktop")
        ))]
        let all = [Compress::None, Compress::Zstd, Compress::Gzip];
        #[cfg(not(any(
            target_os = "linux",
            all(any(target_os = "macos", windows), feature = "desktop")
        )))]
        let all = [Compress::None, Compress::Gzip];
        for c in all {
            assert_eq!(round(c), b"a,b\n1,2\n", "{c:?}");
        }
        assert_eq!(Compress::parse("gzip"), Ok(Compress::Gzip));
        assert!(Compress::parse("lz4").is_err());
    }

    #[test]
    fn the_encoders_are_emits() {
        assert!(ENCODERS.contains(&"jsonl") && ENCODERS.contains(&"csv"));
        let schema = gvnix_core::Schema::text();
        let mut e = encoder("jsonl", &schema).unwrap().expect("jsonl encodes");
        let mut out = Vec::new();
        e.header(&mut out);
        e.row(
            &schema,
            &[
                gvnix_core::Value::Str("hi".into()),
                gvnix_core::Value::U64(1),
            ],
            &mut out,
        );
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "{\"line\":\"hi\",\"lineno\":1}\n"
        );
    }
}
