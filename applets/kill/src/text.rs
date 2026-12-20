//! kill's text: procps writes **nothing** on stdout for a signal that went out
//! (`kill.c:156-164` only ever answers on stderr). The rows are still emitted, for `--emit`,
//! `--sql` and the routes (§4), they just have no text. `-l`/`-L`/`-h`/`-V` print bytes, not
//! rows, and those are [crate::run]'s `show`, not this formatter.
//!
//! Without a formatter the core would print each row as a line of fields, which is text
//! `kill` never printed; this one is the way to say "rows, and no text" (as pkill's `-e`-less
//! run does, docs/applets/pkill.md §7).

use std::io;

use gvnix_applet_api::prelude::*;

pub struct KillText;

impl TextFormatter for KillText {
    /// Nothing for any row: `kill`'s only stdout writes are `-l`/`-L`/`-h`/`-V`, and those are
    /// not rows.
    fn row(&mut self, _: &RowRef<'_>, _: &mut TextWriter<'_>) -> io::Result<()> {
        Ok(())
    }

    /// No footer either: with no pid the usage error already ended the run before `run`.
    fn header_without_rows(&self) -> bool {
        false
    }
}
