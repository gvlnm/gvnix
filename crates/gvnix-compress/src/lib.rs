//! What the compression commands share (`gzip`, `gunzip`, `zcat`; docs/04 §1):
//!
//! - [`opts`]: the reference's option loop, replayed in the order the options were typed;
//! - [`frame`]: reading with a byte count, and the output file that is private until it is
//!   complete and removed when it is not;
//! - one module per format ([`gzip`]): its arguments, its codec and its run.
//!
//! An applet is a thin wrapper around one [`gzip::Program`]. The codecs know nothing of files
//! or messages on a stream: they read a [`frame::Source`], write to a [`frame::Target`] and
//! return what they found, so the fuzz targets can drive them alone.

pub mod frame;
pub mod gzip;
pub mod opts;
