//! The text form of `gvnix.find@1` rows: the path and the terminator of the one print
//! action (`-print`: newline, `-print0`: NUL), byte for byte what GNU prints.

use crate::schema::FIND;
use gvnix_applet_api::prelude::*;

pub struct FindText {
    pub term: u8,
}

impl TextFormatter for FindText {
    fn row(&mut self, r: &RowRef<'_>, w: &mut TextWriter<'_>) -> std::io::Result<()> {
        if let Some(p) = r
            .values()
            .get(FIND::PATH as usize)
            .and_then(Value::as_bytes)
        {
            w.write_all(p)?;
        }
        w.write_all(&[self.term])
    }
}
