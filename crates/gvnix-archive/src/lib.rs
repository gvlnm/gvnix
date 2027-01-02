//! Archives: several files in one (docs/04 §1).
//!
//! - [`tar`]: the program behind the `tar` applet.
//! - [`zip`]: the programs behind the `zip` and `unzip` applets.
//!
//! The formats know nothing of files or messages: a reader gives members and remarks, a writer
//! takes them, so the fuzz targets can drive them alone. Unpacking goes through directories
//! that are held open and never follows a link.

pub mod names;
mod place;
pub mod tar;
pub mod zip;
