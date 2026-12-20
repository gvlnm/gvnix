//! GNU's text for the rows of `coreutils.factor@1` (04 §9).
//!
//! A row's `line` is already the text GNU prints for one number — `N:` then ` p` per
//! factor, or ` p^e` with `-h`, without the final newline — because `run` builds it once
//! when it emits the row (`run::one_token`, with `upstream::write_result`). What a row
//! cannot carry is the newline that ends each line: that is all [`FactorText`] adds.
//!
//! The core's default row rendering (fields tab-separated, one line per row) is not the
//! text of any `factor` argument vector, which is why the applet supplies its own; the
//! rows route (`GVNIX_TEST_FORCE_ROWS=1`, how G4 and G7 run every case) and the text route
//! are pinned against each other by `run::tests::a_row_carries_the_number_the_factors_and_the_line`.

use crate::schema::FACTOR;
use gvnix_applet_api::prelude::*;
use std::io::{self, Write};

/// The GNU text rendering of `factor`'s rows: each row's `line` plus its newline.
pub struct FactorText;

impl TextFormatter for FactorText {
    fn row(&mut self, r: &RowRef<'_>, w: &mut TextWriter<'_>) -> io::Result<()> {
        let line: &[u8] = r.get(FACTOR::LINE).as_bytes().unwrap_or(b"");
        w.write_all(line)?;
        w.write_all(b"\n")
    }
}
