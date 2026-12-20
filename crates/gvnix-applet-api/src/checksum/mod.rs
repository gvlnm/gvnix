//! The checksum family (api-0.110; owner 2026-12-01): one implementation of GNU's
//! `src/digest.c` (with `cksum.c` and `sum.c`) that `md5sum`, `sha1sum`, `sha224sum` …
//! `sha512sum`, `b2sum` and `cksum` wrap. Moved here from `sha256sum`, whose behaviour is
//! the reference and whose goldens prove the move changed nothing.
//!
//! An applet declares a [`Program`] (name, [`Family`], GNU's `--help` text, its
//! `--version`) and is then a thin wrapper:
//!
//! - `command()` → [`command`], `parse()` → [`parse`] (`type Args = ChecksumArgs`);
//! - `describe()` → its schema with [`present`]'s mask;
//! - `run()` → [`run`]; `text_formatter()` → [`ChecksumText::new`].
//!
//! Its schema must declare, in this order, `file` (Path), `hash` (Str), `algo` (Str),
//! `status` (Str), and for `cksum` `size` (U64): [`fields`] are those positions.

pub mod algo;
pub mod args;
pub mod cli;
pub mod line;
pub mod report;
pub mod run;
pub mod text;

pub use algo::{Algo, Digest, Hasher};
pub use args::{ChecksumArgs, Display, Encoding, Family, Mode, Program, command, parse};
pub use line::{escape_name, problematic_chars};
pub use report::{CheckReport, Verdict};
pub use run::run;
pub use text::{ChecksumText, ESCAPE_PIECE};

/// The field positions every checksum schema has (see the module notes).
pub mod fields {
    use crate::prelude::FieldId;
    pub const FILE: FieldId = 0;
    pub const HASH: FieldId = 1;
    pub const ALGO: FieldId = 2;
    pub const STATUS: FieldId = 3;
    /// `cksum` only: the checksums' size column.
    pub const SIZE: FieldId = 4;
}

/// The fields the arguments make present on their own: `hash` and `algo` for a digest run
/// (and `size` for one of `cksum`'s checksums), `status` for `-c`. `file` is always there.
pub fn shown(a: &ChecksumArgs) -> Vec<&'static str> {
    match a {
        ChecksumArgs::Run {
            mode: Mode::Check { .. },
            ..
        } => vec!["status"],
        ChecksumArgs::Run { algo, .. } if algo.is_checksum() => vec!["hash", "algo", "size"],
        _ => vec!["hash", "algo"],
    }
}

/// The mask `describe()` publishes: `file`, then [`shown`]'s, narrowed by what a query
/// reads (`req.fields`; `None` is "what the arguments make present").
pub fn present(a: &ChecksumArgs, fields: Option<&[String]>) -> Vec<&'static str> {
    let mut names = vec!["file"];
    names.extend(
        shown(a)
            .into_iter()
            .filter(|n| fields.is_none_or(|l| l.iter().any(|f| f == *n))),
    );
    names
}
