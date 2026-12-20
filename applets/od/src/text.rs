//! od's text rendering (04 §9): a row is its `line` field plus a newline.
//!
//! od's text output is exactly the lines it prints, so the rows path and the bytes path
//! agree byte for byte (04 §9.1: what a rows consumer reads must be the same bytes a text
//! consumer gets — G4/G7 check it under `GVNIX_TEST_FORCE_ROWS=1`).

use gvnix_applet_api::prelude::*;
use std::io;

pub struct OdText;

impl TextFormatter for OdText {
    fn row(&mut self, r: &RowRef<'_>, w: &mut TextWriter<'_>) -> io::Result<()> {
        // `line` is present in every mask (§4.1); anything else renders as nothing, as
        // the default rendering does. od's rows are always ASCII (od escapes what is not),
        // so no encoding can fail here.
        if let Some(v) = r.get_named("line")
            && let Some(b) = v.as_bytes()
        {
            w.write_all(b)?;
        }
        w.write_all(b"\n")
    }
}
