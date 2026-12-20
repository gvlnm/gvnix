// linux is unix for this purpose: the same `OsStr` byte spelling (job 241).
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;

use gvnix_applet_api::{QuoteStyle, quote_name};

/// Quote the token's raw bytes the way GNU's `quotearg` quotes `input` on this
/// platform (`run.rs`'s `quote_token`); see `platform/unix.rs`.
pub fn quote_token_bytes(tok: &[u8], name: &str) -> String {
    let _ = name; // only the bytes are quoted here
    quote_name(OsStr::from_bytes(tok), QuoteStyle::Locale)
}
