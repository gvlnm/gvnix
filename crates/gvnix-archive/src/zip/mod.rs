//! `zip` and `unzip` (Info-ZIP's zip 3.0 and unzip 6.0).
//!
//! The crate `zip` is not used: it finds members by name, so of two with one name only the
//! last is there, it does not see members that lie in each other, and it has its own
//! unpacking. The codecs are the crates that the other commands use.

pub mod data;
pub mod format;
mod list;
mod options;
mod pack;
mod pack_args;
mod text;
mod unpack;
mod unpack_args;
mod work;

pub use list::{ZIP, describe, formatter};
pub use pack::run as zip;
pub use pack_args::{Filter, Mode, ZipArgs, command as zip_command, parse as parse_zip};
pub use unpack::run as unzip;
pub use unpack_args::{
    Action, Info, Old, Opened, UnzipArgs, command as unzip_command, parse as parse_unzip,
};
