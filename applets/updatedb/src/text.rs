//! Text rendering (04 §9): what `updatedb`'s rows look like as text.
//!
//! Without `-v` a row is a stored path and plocate's `updatedb` says nothing per stored path,
//! so [`Quiet`] renders nothing at all and the only text the run writes is the database's
//! absence (`text::Quiet` is what keeps `updatedb -U t` silent in both output paths).
//!
//! With `-v` a row renders as its `path` and a newline — the line plocate prints per entry
//! (`updatedb.cpp:654-655`). The applet never writes those lines itself: the walk emits the
//! rows as it reads each directory, in `readdir`'s order, which is the order plocate prints
//! them in (`walk.rs`), so the text fast path and the row path print the same stream and
//! cannot drift (04 §9.1). The database is written in plocate's sorted order regardless;
//! emission order and file order are different things, and `--select`/`--emit` answer with the
//! emission order (put `ORDER BY` in a `--sql` fragment for another one).
//!
use crate::schema::UPDATEDB;
use gvnix_applet_api::prelude::*;
use std::io;

/// The silent formatter: a row is a stored path, and plocate's `updatedb` prints nothing
/// per stored path unless `-v` says otherwise.
pub struct Quiet;

impl TextFormatter for Quiet {
    fn row(&mut self, _r: &RowRef<'_>, _w: &mut TextWriter<'_>) -> io::Result<()> {
        Ok(())
    }
}

/// `-v`: one line per row, the path (already absolute: the `-U` root is resolved before the
/// walk), then a newline.
pub struct Verbose;

impl TextFormatter for Verbose {
    fn row(&mut self, r: &RowRef<'_>, w: &mut TextWriter<'_>) -> io::Result<()> {
        if let Some(p) = r
            .values()
            .get(UPDATEDB::PATH as usize)
            .and_then(Value::as_bytes)
        {
            // plocate's `printf("%s/%s")` with the root `/` itself (`updatedb.cpp:655`): two
            // slashes on this line only, not in the database
            if p.first() == Some(&b'/') && !p[1..].contains(&b'/') {
                w.write_all(b"/")?;
            }
            w.write_all(p)?;
        }
        w.write_all(b"\n")
    }
}

pub fn formatter(verbose: bool) -> Box<dyn TextFormatter> {
    if verbose {
        Box::new(Verbose)
    } else {
        Box::new(Quiet)
    }
}

#[cfg(test)]
mod tests {
    use gvnix_applet_api::testing;

    /// 04 §9.1, in one assertion: `-v` through the row path says what `-v` through the fast
    /// path says, line for line. The tree is a chain of single-entry directories, which is the
    /// shape where `readdir`'s order and the rows' sorted order cannot disagree (the doc
    /// comment above is about where they can).
    #[test]
    fn the_two_paths_print_the_same_verbose_stream() {
        let d = std::env::temp_dir().join(format!("gvnix-updatedb-text-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("t/alpha/beta")).unwrap();
        std::fs::write(d.join("t/alpha/beta/leaf"), b"").unwrap();
        let root = d.join("t").display().to_string();
        let out = d.join("out.db").display().to_string();
        let args = ["-U", &root, "-v", "-o", &out];

        let fast = testing::run_env::<crate::Updatedb>(&args, b"", &[]);
        assert_eq!(fast.code, 0, "{}", String::from_utf8_lossy(&fast.stderr));
        let rows =
            testing::run_env::<crate::Updatedb>(&args, b"", &[("GVNIX_TEST_FORCE_ROWS", "1")]);
        assert_eq!(rows.code, 0, "{}", String::from_utf8_lossy(&rows.stderr));
        assert_eq!(
            fast.stdout,
            rows.stdout,
            "fast:{}\nrows:{}",
            String::from_utf8_lossy(&fast.stdout),
            String::from_utf8_lossy(&rows.stdout)
        );
        // And it really is the path per row, not nothing on either side.
        assert_eq!(
            fast.stdout,
            format!("{root}/alpha\n{root}/alpha/beta\n{root}/alpha/beta/leaf\n").into_bytes()
        );

        // Without -v neither path speaks (§2: the run's text is the database, not a listing).
        let quiet = testing::run_env::<crate::Updatedb>(
            &["-U", &root, "-o", &out],
            b"",
            &[("GVNIX_TEST_FORCE_ROWS", "1")],
        );
        assert_eq!(quiet.code, 0);
        assert!(quiet.stdout.is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }
}
