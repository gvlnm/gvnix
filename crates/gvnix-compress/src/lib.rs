//! What the compression commands share (`gzip`, `bzip2`, `xz`, `zstd` and the names
//! they have for unpacking; docs/04 §1):
//!
//! - [`opts`]: the reference's option loop, replayed in the order the options were typed;
//! - [`frame`]: reading with a byte count, and the output file that is private until it is
//!   complete and removed when it is not;
//! - [`work`]: opening the sources, creating and finishing the outputs, directories;
//! - [`packed`]: the rows of `-l`;
//! - [`stream`]: packing and unpacking on the way, for ports (`compress=`);
//! - one module per format ([`gzip`], [`bzip2`], [`xz`], [`zstd`]): its arguments, its codec and its run.
//!
//! An applet is a thin wrapper around one [`program::Program`]. The codecs know nothing of files
//! or messages on a stream: they read a [`frame::Source`], write to a [`frame::Target`] and
//! return what they found, so the fuzz targets can drive them alone.

pub mod bzip2;
pub mod frame;
pub mod gzip;
pub mod opts;
pub mod packed;
pub mod program;
pub mod stream;
pub mod work;
pub mod xz;
pub mod zstd;
