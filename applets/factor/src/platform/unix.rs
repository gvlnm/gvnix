// 04 §6: the platform's byte spelling of `OsStr` lives here; the applet's run
// works on `OsStr` bytes everywhere else (job 241 moved `run.rs`'s import here).
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;

use gvnix_applet_api::{QuoteStyle, quote_name};

/// Quote the token's raw bytes the way GNU's `quotearg` quotes `input` on this
/// platform (`run.rs`'s `quote_token`). On unix an `OsStr` holds arbitrary
/// bytes, so `OsStr::from_bytes` names them exactly and `quote_name` C-escapes
/// the control and non-text bytes as GNU does.
pub fn quote_token_bytes(tok: &[u8], name: &str) -> String {
    let _ = name; // only the bytes are quoted here
    quote_name(OsStr::from_bytes(tok), QuoteStyle::Locale)
}
