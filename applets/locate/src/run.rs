//! The run (§1, §2, §7): open the databases in order, test every stored path against every
//! needle, and hand each match to the output as one row of `gvnix.locate@1` — or, with `-c`,
//! the single row of `gvnix.locate.count@1`.
//!
//! The rows are the whole output; the text a terminal shows is `text.rs` rendering these same
//! rows, so the two cannot drift (04 §9). The order is the file's, as `updatedb`'s §7.1: the
//! streamed read (`read_filtered_each`, api-0.116) hands the rows over in the file's rowid
//! order and this loop never sorts or deduplicates. The scan runs while the rows stream, so
//! the run holds one row at a time, not the database (NOTES.md, Memory).
//!
//! §7.2's errors are plocate's, printed as plocate prints them — a path, a colon, the errno
//! text, and no program name in front. That is why they go to `io.err()` here instead of
//! through an error record, which the core would print as `locate: …`.

use std::cell::RefCell;
use std::ops::ControlFlow;
use std::path::Path;

use gvnix_applet_api::prelude::*;
use gvnix_applet_api::snapshot::{self, Cell, Place};

use crate::args::{Display, LocateArgs};
use crate::needle::Needle;
use crate::schema::L;

/// docs/01 M5.7: a database older than this is read, with one warning naming its age.
const STALE_DAYS: i64 = 8;
const SECS_PER_DAY: i64 = 86_400;

/// Rows between two looks at the cancellation flag: one path test is cheap, and asking an
/// atomic about it every row would cost more than the test does.
const CANCEL_CHECK: usize = 4096;

pub fn run(a: &LocateArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    // `-h`/`-V` print and leave, exactly where plocate's option loop left them (§2).
    if let Some(d) = a.display {
        io.out().bytes(
            match d {
                Display::Help => crate::args::help_text(),
                Display::Version => crate::args::version_text(),
            }
            .as_bytes(),
        );
        return Ok(Status::OK);
    }

    // §7.2: every pattern is built before the first database is opened, so a bad one stops
    // the run having read nothing and printed nothing.
    let mut needles = Vec::with_capacity(a.patterns.len());
    for p in &a.patterns {
        match Needle::build(p, a) {
            Ok(n) => needles.push(n),
            Err(e) => return Ok(say(io, &e.message)),
        }
    }

    // §1: the databases to read, in the order the options named them; with no `-d`, the
    // newest week of the caller's gvnix place, and of that place alone.
    let dbs = match database_list(ctx, a) {
        Ok(v) => v,
        Err(text) => return Ok(say(io, &text)),
    };

    // §7.1: the status says whether anything matched, whatever else the run printed.
    let mut matched: u64 = 0;
    let limit = a.limit.unwrap_or(u64::MAX);

    for db in &dbs {
        if ctx.cancelled() {
            return Ok(Status::cancelled());
        }
        let path = crate::platform::path_from_bytes(db);
        // §6: the core's snapshot reader is the only way in; it answers `Unsupported`
        // anywhere but Linux, and names what it could not read. The read is the streamed
        // one (api-0.116): the file's header goes to `start` — where the schema check and
        // the stale warning happen, before any row is read or printed — and its rows come
        // to `each` one at a time, so the run holds one row at a time, not the database
        // (NOTES.md, Memory: ~134 MiB of rows for 202k paths, ~13 GB for 20.6 M).
        let early = io.early_filter().cloned();
        let files: RefCell<Option<Files>> = RefCell::new(None);
        let units: RefCell<Vec<u32>> = RefCell::new(Vec::new());
        let mut rejected = false;
        let mut stop = Stopped::Nowhere;
        let mut rowno = 0usize;
        // The two closures below borrow `io` and each other's state; `io` goes through the
        // `RefCell` so one closure can hold it while the other is defined, and both drop
        // with the call, so the run uses `io` again afterwards.
        let read = {
            let io_cell = RefCell::new(&mut *io);
            snapshot::read_filtered_each(
                &path,
                &L::schema(),
                early.as_ref(),
                &mut |head: &snapshot::Header| {
                    // §7.2: a snapshot of another applet is not a locate database. Its rows
                    // hold no `path` column, so without this check `-d` at one would search
                    // nothing and exit 0 (measured before this check existed); plocate's
                    // answer to a database that is not its own is the corruption line, which
                    // is what a caller holding someone else's snapshot needs to hear. The
                    // snapshot's schema identifies it; a file that holds a `path` column
                    // under another schema name is still a database.
                    if head.meta.schema != L.id.to_string()
                        && !head.fields.iter().any(|(name, _)| name == "path")
                    {
                        io_cell.borrow_mut().err().bytes(
                            format!("{}\n", database_error(&path, "not a locate database"))
                                .as_bytes(),
                        );
                        rejected = true;
                        return ControlFlow::Break(());
                    }
                    warn_if_stale(
                        &mut io_cell.borrow_mut(),
                        &path,
                        // `Meta::created` is nanoseconds (`gvnix-store`'s own unit, the one
                        // `updatedb` writes); the age is counted in seconds like everything
                        // else of `ctx.now()`.
                        head.meta.created.div_euclid(1_000_000_000),
                        ctx.now().div_euclid(1_000_000_000),
                    );
                    *files.borrow_mut() = Some(Files::new(head));
                    ControlFlow::Continue(())
                },
                &mut |row: Vec<Cell>| {
                    rowno += 1;
                    // Rows between two looks at the cancellation flag: one path test is
                    // cheap, and asking an atomic about it every row would cost more than
                    // the test does.
                    if rowno % CANCEL_CHECK == 0 && ctx.cancelled() {
                        stop = Stopped::Cancelled;
                        return ControlFlow::Break(());
                    }
                    let held = files.borrow();
                    let Some(f) = held.as_ref() else {
                        return ControlFlow::Continue(());
                    };
                    let mut s = Scan {
                        a,
                        needles: &needles,
                        files: f,
                        units: &mut units.borrow_mut(),
                        matched: &mut matched,
                        limit,
                        ctx,
                    };
                    stop = scan_row(&mut io_cell.borrow_mut(), &mut s, row);
                    match stop {
                        Stopped::Nowhere => ControlFlow::Continue(()),
                        _ => ControlFlow::Break(()),
                    }
                },
            )
        };
        match read {
            Ok(_) => {}
            Err(msg) => return Ok(say(io, &format!("{}\n", database_error(&path, &msg)))),
        }
        if rejected {
            return Ok(Status::code(1));
        }
        match stop {
            // The whole file, or a `-l` that filled: the databases after it are read too,
            // until the limit is reached.
            Stopped::Nowhere | Stopped::Limit => {}
            // The consumer closed: what was written is all plocate would have written, and the
            // status is its `return (0)` after the loop.
            Stopped::ConsumerClosed => return Ok(Status::OK),
            Stopped::Cancelled => return Ok(Status::cancelled()),
        }
        if matched >= limit {
            break;
        }
    }

    if a.count && io.out().emit_values(vec![Value::U64(matched)]) == Flow::Stop {
        return Ok(Status::OK);
    }
    if io.out().flush() == Flow::Stop {
        return Ok(Status::OK);
    }
    Ok(if matched > 0 {
        Status::OK
    } else {
        Status::code(1)
    })
}

/// Why a database's scan stopped. `Nowhere` is the whole file (and also "this row did not
/// end the scan", which is what the per-row [`scan_row`] answers back).
enum Stopped {
    Nowhere,
    /// The consumer closed (`Flow::Stop`).
    ConsumerClosed,
    /// `-l` filled.
    Limit,
    Cancelled,
}

/// What one database's scan carries from row to row: the needles, the column layout, and
/// the counters the per-row test reads and writes.
struct Scan<'a> {
    a: &'a LocateArgs,
    needles: &'a [Needle],
    files: &'a Files,
    /// The glob needles' reading of a haystack, one buffer for the whole scan: `Glob::matches`
    /// writes its units into it instead of allocating a `Vec` per row (G10).
    units: &'a mut Vec<u32>,
    matched: &'a mut u64,
    limit: u64,
    ctx: &'a RunCtx,
}

/// One streamed row of one database, tested against the needles: a match goes to the output
/// as it is found, and the answer says whether the scan goes on.
fn scan_row(io: &mut StageIo, s: &mut Scan<'_>, row: Vec<Cell>) -> Stopped {
    // §1: `-b` asks the question of the stored `name`, `-w` and the default of the whole
    // `path`. The row that goes out is the same row either way.
    let hay = if s.a.basename {
        s.files.name(&row)
    } else {
        s.files.path(&row)
    };
    // §2: every pattern must match; plocate ANDs them and has no `-o`.
    if !s.needles.iter().all(|x| x.matches(hay, s.units)) {
        return Stopped::Nowhere;
    }
    // §2 `-e`: plocate `lstat()`s every match and drops the ones that fail
    // (`stat_if_needed`, plocate.cpp:159-170) — `lstat`, so a dangling symlink is
    // still printed, and the dropped row is not counted (`-c` counts the survivors).
    // The stat is the whole stored path, never the `-b` base name. It goes through
    // `ctx.fs()` (the Read class), because applets may not reach for `std::fs`.
    if s.a.existing
        && s.ctx
            .fs()
            .metadata(&crate::platform::path_from_bytes(s.files.path(&row)), false)
            .is_err()
    {
        return Stopped::Nowhere;
    }
    *s.matched += 1;
    // §2: `-c` counts and prints nothing; otherwise the row's projected values go out.
    if !s.a.count && io.out().emit_values(s.files.values(&row)) == Flow::Stop {
        return Stopped::ConsumerClosed;
    }
    if *s.matched >= s.limit {
        return Stopped::Limit;
    }
    Stopped::Nowhere
}

/// §7.2: what plocate prints when a database cannot be used. Its own words are the file,
/// a colon, and `strerror(errno)` — with no program name in front — for a failed open
/// (`/work/db.sqlite: No such file or directory`), `pread: Is a directory` for a directory
/// (the read is what fails there, and that line names no file at all), and
/// `<file>: database is corrupt or not a plocate database; please rebuild it.` for a file
/// that is not a database. All three measured; the core's reader has words of its own, so the
/// reason is worked out from the file here rather than passed through.
fn database_error(path: &Path, msg: &str) -> String {
    let name = path.display().to_string();
    // An open that failed: plocate prints the errno of the open it could not do. The core's
    // reader names the path in front of its message (`snapshot.rs`'s `wrap`), plocate names it
    // once here, so the path is stripped from what the reader said and put back once.
    if msg.contains("unable to open database file") {
        // The probe is a `stat`, not an `open`, because applets may not reach for `std::fs`
        // (`cargo xtask gate`'s lint), and for the three errnos that get here — the missing
        // file, the unreadable one, the path through a file — the two calls answer the same.
        return match path.metadata() {
            Err(e) => format!("{name}: {}", errno(&e)),
            // It is there but the reader could not use it: a directory is the case plocate
            // sees, and there it is the read that fails, so the line has no path in it.
            Ok(m) if m.is_dir() => "pread: Is a directory".to_string(),
            Ok(_) => format!("{name}: {msg}"),
        };
    }
    // The file opened; it is what is inside that the reader refused. A directory is the
    // exception: SQLite answers the read with `disk I/O error`, and plocate — whose own file
    // it is `pread`ing — prints the `perror` of that read, which names no file at all. The
    // path decides, not the wording, because the wording is SQLite's and only we go through it.
    if msg.ends_with(": disk I/O error") && path.is_dir() {
        return "pread: Is a directory".to_string();
    }
    format!("{name}: database is corrupt or not a plocate database; please rebuild it.")
}

/// The C library's name for the errors an `open(2)` runs into. `std` only has the `ErrorKind`
/// and the numeric code, and plocate prints `strerror`'s text.
fn errno(e: &std::io::Error) -> String {
    let kinded = |k: std::io::ErrorKind| e.kind() == k;
    if kinded(std::io::ErrorKind::NotFound) {
        "No such file or directory".to_string()
    } else if kinded(std::io::ErrorKind::PermissionDenied) {
        "Permission denied".to_string()
    } else if kinded(std::io::ErrorKind::IsADirectory) {
        "Is a directory".to_string()
    } else if kinded(std::io::ErrorKind::NotADirectory) {
        "Not a directory".to_string()
    } else {
        // The tail is std's own "(os error N)", which plocate would not print; there is no
        // strerror in std to ask, and this is the last resort for an error no fixture reaches.
        e.to_string()
    }
}

/// docs/01 M5.7: a database older than [`STALE_DAYS`] days is still used, with one warning
/// naming its age. plocate has no such warning (card §1), so this wording is gvnix's own and
/// is listed in NOTES.md as needing the owner's sign-off.
///
/// `created` and `now` are seconds since the epoch; the caller converts the file's
/// nanoseconds (the unit `gvnix-store`'s `Meta::created` is written in).
fn warn_if_stale(io: &mut StageIo, path: &Path, created: i64, now: i64) {
    // A snapshot without a `created` — `Meta::created` is 0, the field's absence — has no
    // age to report: counting from the epoch would call it ~20,000 days old (card §1, quoted
    // on `warn_if_stale`'s caller), which is a measurement of nothing.
    if created <= 0 {
        return;
    }
    let days = (now - created).div_euclid(SECS_PER_DAY);
    if days <= STALE_DAYS {
        return;
    }
    say(
        io,
        &format!(
            "warning: {}: the database is {days} days old\n",
            path.display()
        ),
    );
}

/// §1: which databases the run reads. `-d`, in the order given, already split into lists by
/// `args::parse_dbpaths`; without it, the newest weekly file of the caller's place — and of
/// that place only.
///
/// §1 stops there: "The system's database is served only by the core's root-run query
/// service (later, 01 M5.7 "System `locate`"): until it exists, `locate` uses the user's
/// database and does not read `/var/lib/gvnix/locate`." plocate reads its system database by
/// default, so this is a deliberate difference (NOTES.md): the default below is the user's
/// place alone.
///
/// `LOCATE_PATH` (plocate.cpp:984-987) lists more databases after the `-d`/default ones, as
/// the same `parse_dbpaths` splits it; the entries are appended, so `-d a -d b` with
/// `LOCATE_PATH=c:d` reads a, b, c, d in that order. plocate appends them to its fixed
/// `DBFILE` default even when `-d` was given; the equivalent here is appending to the
/// weekly default, and with no default of their own the `LOCATE_PATH` databases alone are
/// the run's (plocate's `DBFILE` is always there to fail on; gvnix's place need not be).
///
/// The error of a place with no database at all is gvnix's own (§1). The `No such file or
/// directory` of a `-d` element that is not there is §7.2's, and comes from the read.
fn database_list(ctx: &RunCtx, a: &LocateArgs) -> Result<Vec<Vec<u8>>, String> {
    let mut dbs = a.dbpaths.clone();
    if dbs.is_empty() {
        let env = |k: &str| ctx.env(k).map(OsString::from);
        if let Some(dir) = snapshot::locate_dir(Place::User, &env) {
            // `weeks` answers the week label and the file, oldest first; the last is this
            // week's or the newest one there is (§1: "the newest weekly database").
            if let Some((_, newest)) = snapshot::weeks(&dir).pop() {
                dbs.push(newest.as_os_str().as_encoded_bytes().to_vec());
            }
        }
    }
    if let Some(val) = ctx.env("LOCATE_PATH") {
        let mut extra = Vec::new();
        // plocate splits LOCATE_PATH with the same `parse_dbpaths`, and its complaint about
        // a trailing `\` is the same line (measured: `LOCATE_PATH='/a.db\' locate x`).
        if let Err(e) = crate::args::parse_dbpaths(val.as_encoded_bytes(), &mut extra) {
            return Err(e.message);
        }
        dbs.extend(extra);
    }
    if dbs.is_empty() {
        return Err(format!(
            "{}: no database: run 'gvnix updatedb' first\n",
            a.prog
        ));
    }
    Ok(dbs)
}

/// Prints one of §7.2's messages and gives the status the run ends with.
fn say(io: &mut StageIo, text: &str) -> Status {
    io.err().bytes(text.as_bytes());
    Status::code(1)
}

/// One database's column layout, looked up once from the file's header instead of once per
/// path. The rows themselves are not held (api-0.116): [`snapshot::read_filtered_each`]
/// streams them past [`scan_row`], one at a time.
struct Files {
    path: usize,
    name: usize,
    /// For each field of [`L`], the column it is stored in, if the file has it at all.
    columns: Vec<Option<usize>>,
    types: Vec<LogicalType>,
}

impl Files {
    fn new(head: &snapshot::Header) -> Files {
        let column_of = |want: &str| head.fields.iter().position(|(n, _)| n == want);
        let schema = L::schema();
        Files {
            path: column_of("path").unwrap_or(usize::MAX),
            name: column_of("name").unwrap_or(usize::MAX),
            columns: schema
                .fields
                .iter()
                .map(|f| column_of(&f.path))
                .collect::<Vec<_>>(),
            types: schema.fields.iter().map(|f| f.ty).collect(),
        }
    }

    fn bytes<'a>(&self, row: &'a [Cell], at: usize) -> &'a [u8] {
        match row.get(at) {
            Some(Cell::Text(t)) => t.as_bytes(),
            Some(Cell::Blob(b)) => b,
            _ => &[],
        }
    }

    /// The full path as stored (§1: what a wholename needle is tested against).
    fn path<'a>(&self, row: &'a [Cell]) -> &'a [u8] {
        self.bytes(row, self.path)
    }

    /// The last component, as `updatedb` stored it (§1: what a `-b` needle is tested
    /// against — the same bytes plocate's `basename` would have handed the match).
    fn name<'a>(&self, row: &'a [Cell]) -> &'a [u8] {
        self.bytes(row, self.name)
    }

    /// The row as output values, in `gvnix.locate@1`'s order (§4: all thirteen, whatever the
    /// consumer renders).
    fn values(&self, row: &[Cell]) -> Vec<Value> {
        self.columns
            .iter()
            .zip(&self.types)
            .map(|(col, ty)| match col {
                Some(i) => row[*i].value(*ty),
                None => Value::Null,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gvnix_applet_api::{snapshot::Meta, testing};
    use std::fs;
    use std::process;

    /// The clock an in-process run sees (`testing::stage_ctx` pins it to
    /// 2026-01-01T00:00:00Z), in seconds: a fixture's `created` is written against it, so no
    /// test here depends on when it was run.
    const NOW: i64 = 1_767_225_600;

    /// A directory of our own under `temp_dir()`, removed on drop — the shape the other
    /// applets' unit tests use (`applets/grep/src/run.rs`).
    struct Scratch {
        dir: PathBuf,
    }

    impl Scratch {
        fn new(name: &str) -> Scratch {
            let dir =
                std::env::temp_dir().join(format!("gvnix-locate-unit-{}-{name}", process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Scratch { dir }
        }

        fn path(&self) -> &Path {
            &self.dir
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }

    /// A database written by the core's own writer in `gvnix.locate@1`'s shape, for the tests
    /// below. The paths are absolute so a wholename needle has something to anchor on, as in
    /// a real file.
    /// `created` is seconds (against [`NOW`]); the file holds nanoseconds, as `updatedb`
    /// writes them (`Meta::created`).
    fn write_db(dir: &Path, name: &str, created: i64, paths: &[&str]) -> PathBuf {
        let meta = Meta {
            applet: "updatedb".into(),
            schema: "gvnix.locate@1".into(),
            key: vec!["path".into()],
            created: created * 1_000_000_000,
            ..Default::default()
        };
        let p = dir.join(name);
        let mut w =
            snapshot::Writer::create(&p, meta, &snapshot::stored_fields(&L::schema())).unwrap();
        for (i, n) in paths.iter().enumerate() {
            let leaf = n.rsplit('/').next().unwrap_or(n);
            w.add(&[
                Value::Bytes((*n).as_bytes().into()),
                Value::Bytes(leaf.as_bytes().into()),
                Value::U64(1),
                Value::Str("file".into()),
                Value::U64(10 * i as u64),
                Value::U64(0o644),
                Value::U64(1000),
                Value::U64(100),
                Value::Time(NOW * 1_000_000_000),
                Value::Time(NOW * 1_000_000_000),
                Value::U64(10 + i as u64),
                Value::U64(1),
                Value::Null,
            ])
            .unwrap();
        }
        w.finish().unwrap();
        p
    }

    /// `locate -d <the fixture's db.sqlite> <args>`: `-d` is always given, so no test here
    /// depends on the caller's `$GVNIX_HOME`.
    fn in_dir(dir: &Path, args: &[&str]) -> testing::RunOutput {
        let db = dir.join("db.sqlite").display().to_string();
        let mut argv: Vec<&str> = vec!["-d", &db];
        argv.extend(args);
        testing::run::<crate::Locate>(&argv, b"")
    }

    fn lines(out: &[u8]) -> Vec<String> {
        out.split(|&b| b == b'\n')
            .filter(|l| !l.is_empty())
            .map(|l| String::from_utf8_lossy(l).into_owned())
            .collect()
    }

    fn err(out: &testing::RunOutput) -> String {
        String::from_utf8_lossy(&out.stderr).into_owned()
    }

    #[test]
    fn a_substring_match_prints_the_paths_in_file_order() {
        let d = Scratch::new("substr");
        write_db(
            d.path(),
            "db.sqlite",
            NOW,
            &["/w/src/main.rs", "/w/src/lib.rs", "/w/Docs/Readme.md"],
        );
        let out = in_dir(d.path(), &["src"]);
        assert_eq!(out.code, 0, "{}", err(&out));
        assert_eq!(
            lines(&out.stdout),
            ["/w/src/main.rs".to_string(), "/w/src/lib.rs".to_string()]
        );
    }

    #[test]
    fn every_pattern_must_match() {
        let d = Scratch::new("and");
        write_db(
            d.path(),
            "db.sqlite",
            NOW,
            &["/w/src/main.rs", "/w/src/lib.rs"],
        );
        assert_eq!(
            lines(&in_dir(d.path(), &["src", "main"]).stdout),
            ["/w/src/main.rs".to_string()]
        );
        let none = in_dir(d.path(), &["src", "nomatch"]);
        assert_eq!(none.code, 1, "§7.1: nothing matched");
        assert!(none.stdout.is_empty());
    }

    /// Measured against plocate: `locate -b src` printed `link-to-src`, `src` and
    /// `src-in-name` — the names holding `src` — and not `src/main.c`, whose name does not.
    #[test]
    fn basename_and_wholename_use_the_field_they_should() {
        let d = Scratch::new("basename");
        write_db(
            d.path(),
            "db.sqlite",
            NOW,
            &[
                "/w/link-to-src",
                "/w/src-in-name",
                "/w/src/main.rs",
                "/w/src",
            ],
        );
        assert_eq!(
            lines(&in_dir(d.path(), &["-b", "src"]).stdout),
            [
                "/w/link-to-src".to_string(),
                "/w/src-in-name".to_string(),
                "/w/src".to_string(),
            ]
        );
        // Wholename is the whole path instead, so the file under src/ joins too.
        assert_eq!(
            lines(&in_dir(d.path(), &["src"]).stdout).len(),
            4,
            "every path holds the string"
        );
        // §7.4: a `*` is a glob, anchored to the whole path unless `-b` says the name.
        assert_eq!(
            lines(&in_dir(d.path(), &["-b", "*.rs"]).stdout),
            ["/w/src/main.rs".to_string()]
        );
        assert_eq!(
            lines(&in_dir(d.path(), &["*/src/*"]).stdout),
            ["/w/src/main.rs".to_string()]
        );
        // Measured: plocate's `*` crosses a `/`, so a trailing `*` reaches below one level.
        assert_eq!(
            lines(&in_dir(d.path(), &["/w/*"]).stdout).len(),
            4,
            "`*` is not stopped by a separator"
        );
    }

    #[test]
    fn count_prints_one_number_and_no_paths() {
        let d = Scratch::new("count");
        write_db(
            d.path(),
            "db.sqlite",
            NOW,
            &["/w/a.rs", "/w/b.rs", "/w/c.md"],
        );
        let out = in_dir(d.path(), &["-c", "."]);
        assert_eq!(out.code, 0, "{}", err(&out));
        assert_eq!(out.stdout, b"3\n");
        // §7.1, measured: nothing matched, so `0` and status 1.
        let none = in_dir(d.path(), &["-c", "nomatch"]);
        assert_eq!(none.stdout, b"0\n");
        assert_eq!(none.code, 1);
    }

    #[test]
    fn the_limit_stops_where_it_stands() {
        let d = Scratch::new("limit");
        write_db(d.path(), "db.sqlite", NOW, &["/w/a", "/w/b", "/w/c"]);
        assert_eq!(
            lines(&in_dir(d.path(), &["-l", "2", "/w/"]).stdout).len(),
            2
        );
        // §2, measured: `-c -l N` counts N, not all.
        assert_eq!(in_dir(d.path(), &["-c", "-l", "2", "/w/"]).stdout, b"2\n");
    }

    /// api-0.116: `-l` stops the streamed read — the rows past the limit are never read.
    /// The database holds 20 000 rows and its tail is made undecodable on purpose: the
    /// `data` table's root b-tree page (page 6 in a file this writer produces; the test
    /// asserts the type byte rather than trusting it) has its last cell — the leaf holding
    /// the highest rowids — point off the end of the file. A whole-file read, and the full
    /// scan below, both fail on that corruption; `-l 1` fills on the first row, so its
    /// success is the proof the scan stopped before it ever reached the broken rows.
    #[test]
    fn a_limit_stops_the_read_before_the_rows_past_it() {
        let d = Scratch::new("earlystop");
        let paths: Vec<String> = (0..20_000).map(|i| format!("/w/p{i:05}")).collect();
        let refs: Vec<&str> = paths.iter().map(String::as_str).collect();
        let p = write_db(d.path(), "db.sqlite", NOW, &refs);
        use std::io::{Read, Seek, SeekFrom, Write};
        let mut f = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&p)
            .unwrap();
        let mut page = [0u8; 4096];
        f.seek(SeekFrom::Start((5 * 4096) as u64)).unwrap(); // page 6
        f.read_exact(&mut page).unwrap();
        assert_eq!(page[0], 0x05, "the `data` root is an internal b-tree page");
        let ncell = u16::from_be_bytes([page[3], page[4]]) as usize;
        let cptr =
            u16::from_be_bytes([page[12 + 2 * (ncell - 1)], page[13 + 2 * (ncell - 1)]]) as u64;
        f.seek(SeekFrom::Start(5 * 4096 + cptr)).unwrap();
        f.write_all(&9999u32.to_be_bytes()).unwrap(); // that cell's page number: off the file
        drop(f);
        // First row matches, `-l 1` fills at once: exit 0, one line, nothing else read.
        let out = in_dir(d.path(), &["-l", "1", "/w/p00000"]);
        assert_eq!(out.code, 0, "{}", err(&out));
        assert_eq!(lines(&out.stdout), ["/w/p00000".to_string()]);
        // The same database with no limit does meet the corruption — exit 1, §7.2's line.
        let full = in_dir(d.path(), &["/w/p"]);
        assert_eq!(full.code, 1);
        assert!(err(&full).contains("corrupt"), "{}", err(&full));
    }

    #[test]
    fn null_terminates_the_matches() {
        let d = Scratch::new("null");
        write_db(d.path(), "db.sqlite", NOW, &["/w/a", "/w/b"]);
        assert_eq!(in_dir(d.path(), &["-0", "/w/"]).stdout, b"/w/a\0/w/b\0");
        // §7.3, measured: `-0` does not change how the count prints.
        assert_eq!(in_dir(d.path(), &["-0", "-c", "/w/"]).stdout, b"2\n");
    }

    #[test]
    fn regex_patterns() {
        let d = Scratch::new("regex");
        write_db(
            d.path(),
            "db.sqlite",
            NOW,
            &["/w/src/main.rs", "/w/src/Main.RS", "/w/a"],
        );
        assert_eq!(
            lines(&in_dir(d.path(), &["-r", "main.rs$"]).stdout),
            ["/w/src/main.rs".to_string()]
        );
        assert_eq!(
            lines(&in_dir(d.path(), &["--regex", "main|Main"]).stdout).len(),
            2
        );
    }

    /// §7.2: a bad pattern says so, in plocate's words, and reads nothing.
    #[test]
    fn a_bad_pattern_says_so_before_anything_is_read() {
        let d = Scratch::new("badpat");
        write_db(d.path(), "db.sqlite", NOW, &["/w/a"]);
        let db = d.path().join("db.sqlite").display().to_string();
        for (argv, msg) in [
            (
                vec!["-r", "a\\"],
                "Error when compiling regex 'a\\': Trailing backslash\n",
            ),
            (
                vec!["-r", "[a-"],
                "Error when compiling regex '[a-': Unmatched [, [^, [:, [., or [=\n",
            ),
            (vec!["a\\"], "Pattern 'a\\' ended prematurely\n"),
            (vec!["[a"], "Pattern '[a' ended prematurely\n"),
        ] {
            let mut args: Vec<&str> = vec!["-d", &db];
            args.extend(argv.iter().copied());
            let out = testing::run::<crate::Locate>(&args, b"");
            assert_eq!(out.code, 1, "{argv:?}");
            assert_eq!(err(&out), msg, "{argv:?}: plocate's own words");
            assert!(out.stdout.is_empty(), "{argv:?}");
        }
    }

    #[test]
    fn a_missing_database_names_itself_and_fails() {
        let d = Scratch::new("missing");
        let missing = d.path().join("nope.sqlite");
        let out = testing::run::<crate::Locate>(&["-d", &missing.display().to_string(), "x"], b"");
        assert_eq!(out.code, 1);
        assert_eq!(
            err(&out),
            format!("{}: No such file or directory\n", missing.display())
        );
        assert!(out.stdout.is_empty());
    }

    /// §7.2, measured with `-d missing:good`: the databases after one that cannot be opened
    /// are not read.
    #[test]
    fn a_database_that_cannot_be_opened_ends_the_run() {
        let d = Scratch::new("firstfails");
        let db = write_db(d.path(), "db.sqlite", NOW, &["/w/a"]);
        let list = format!(
            "{}:{}",
            d.path().join("nope.sqlite").display(),
            db.display()
        );
        let out = testing::run::<crate::Locate>(&["-d", &list, "a"], b"");
        assert_eq!(out.code, 1);
        assert!(
            out.stdout.is_empty(),
            "the second database was read: {}",
            String::from_utf8_lossy(&out.stdout)
        );
    }

    /// A read that fails for a reason of its own still names the file exactly once.
    #[test]
    fn a_file_that_is_not_a_database_names_it_once() {
        let d = Scratch::new("notdb");
        let p = d.path().join("db.sqlite");
        fs::write(&p, b"not a database at all").unwrap();
        let out = testing::run::<crate::Locate>(&["-d", &p.display().to_string(), "x"], b"");
        assert_eq!(out.code, 1);
        let text = err(&out);
        assert!(text.starts_with(&format!("{}:", p.display())), "{text}");
        assert_eq!(text.matches("db.sqlite").count(), 1, "{text}");
    }

    /// §1: with no `-d`, the newest week of the caller's place is the database.
    #[test]
    fn the_newest_week_of_the_callers_place_is_the_default() {
        let d = Scratch::new("weekly");
        let week = d.path().join("locate");
        fs::create_dir_all(&week).unwrap();
        write_db(&week, "2025-W01.sqlite", NOW, &["/w/old"]);
        write_db(&week, "2026-W01.sqlite", NOW, &["/w/new"]);
        let home = d.path().as_os_str().to_str().unwrap();
        let out = testing::run_env::<crate::Locate>(&["new"], b"", &[("GVNIX_HOME", home)]);
        assert_eq!(out.code, 0, "{}", err(&out));
        assert_eq!(lines(&out.stdout), ["/w/new".to_string()]);
        // The older week is on disk and is not read: one database per run, the newest.
        let old = testing::run_env::<crate::Locate>(&["old"], b"", &[("GVNIX_HOME", home)]);
        assert_eq!(old.code, 1, "{}", err(&old));
        assert!(old.stdout.is_empty());
    }

    /// §1, plocate.cpp:984-987: `LOCATE_PATH` lists databases that come *after* the
    /// `-d`/default ones, split by the same `parse_dbpaths`. With no `-d` and no weekly
    /// database of their own, the `LOCATE_PATH` databases alone are the run's.
    #[test]
    fn locate_path_appends_after_the_default_and_stands_alone() {
        let d = Scratch::new("locpath");
        let home = d.path().join("home");
        let week = home.join("locate");
        fs::create_dir_all(&week).unwrap();
        write_db(&week, "2026-W01.sqlite", NOW, &["/w/default"]);
        write_db(d.path(), "one.sqlite", NOW, &["/w/one"]);
        write_db(d.path(), "two.sqlite", NOW, &["/w/two"]);
        let home_s = home.as_os_str().to_str().unwrap();
        let list = format!(
            "{}:{}",
            d.path().join("one.sqlite").display(),
            d.path().join("two.sqlite").display()
        );
        // No `-d`: the weekly default first, then the two LOCATE_PATH databases, in order.
        let out = testing::run_env::<crate::Locate>(
            &["/w/"],
            b"",
            &[("GVNIX_HOME", home_s), ("LOCATE_PATH", &list)],
        );
        assert_eq!(out.code, 0, "{}", err(&out));
        assert_eq!(
            lines(&out.stdout),
            [
                "/w/default".to_string(),
                "/w/one".to_string(),
                "/w/two".to_string()
            ]
        );
        // `-d` given: the default is not read, and LOCATE_PATH still appends after it.
        // (The list holds `one` alone here; `two` is the `-d`, so the order is visible.)
        let two = d.path().join("two.sqlite").display().to_string();
        let out = testing::run_env::<crate::Locate>(
            &["-d", &two, "/w/"],
            b"",
            &[
                ("GVNIX_HOME", home_s),
                (
                    "LOCATE_PATH",
                    d.path().join("one.sqlite").display().to_string().as_str(),
                ),
            ],
        );
        assert_eq!(out.code, 0, "{}", err(&out));
        assert_eq!(
            lines(&out.stdout),
            ["/w/two".to_string(), "/w/one".to_string()]
        );
        // Alone: no weekly database at all, and LOCATE_PATH is the whole run.
        let empty = d.path().join("empty-home");
        fs::create_dir_all(&empty).unwrap();
        let out = testing::run_env::<crate::Locate>(
            &["/w/"],
            b"",
            &[
                ("GVNIX_HOME", empty.as_os_str().to_str().unwrap()),
                ("LOCATE_PATH", &list),
            ],
        );
        assert_eq!(out.code, 0, "{}", err(&out));
        assert_eq!(
            lines(&out.stdout),
            ["/w/one".to_string(), "/w/two".to_string()]
        );
        // A trailing `\` is plocate's parse_dbpaths complaint, the same line `-d` gets.
        let out = testing::run_env::<crate::Locate>(
            &["x"],
            b"",
            &[("GVNIX_HOME", home_s), ("LOCATE_PATH", "/a.db\\")],
        );
        assert_eq!(out.code, 1);
        assert_eq!(err(&out), "ERROR: Escape character at the end of string\n");
    }

    /// §1: no database anywhere is gvnix's own message, and not plocate's.
    #[test]
    fn no_database_at_all() {
        let d = Scratch::new("nodb");
        let out = testing::run_env::<crate::Locate>(
            &["x"],
            b"",
            &[("GVNIX_HOME", d.path().as_os_str().to_str().unwrap())],
        );
        assert_eq!(out.code, 1);
        assert_eq!(
            err(&out),
            "locate: no database: run 'gvnix updatedb' first\n"
        );
    }

    /// docs/01 M5.7: an old database is used, with one warning naming its age.
    #[test]
    fn an_old_database_warns_once_and_is_still_used() {
        let d = Scratch::new("stale");
        write_db(d.path(), "db.sqlite", NOW - 20 * SECS_PER_DAY, &["/w/a"]);
        let out = in_dir(d.path(), &["a"]);
        assert_eq!(out.code, 0, "{}", err(&out));
        assert_eq!(lines(&out.stdout), ["/w/a".to_string()]);
        let warn = err(&out);
        assert_eq!(warn.matches("days old").count(), 1, "{warn}");
        assert!(warn.contains("20 days old"), "{warn}");
    }

    /// A database inside the age says nothing.
    #[test]
    fn a_fresh_database_says_nothing() {
        let d = Scratch::new("fresh");
        write_db(d.path(), "db.sqlite", NOW, &["/w/a"]);
        let out = in_dir(d.path(), &["a"]);
        assert!(out.stderr.is_empty(), "{}", err(&out));
    }

    /// `-b` reads the stored `name` column, not a basename taken from `path`: the two are the
    /// same in a file `updatedb` wrote, and the field is what §1 promises.
    #[test]
    fn basename_reads_the_stored_name_field() {
        let d = Scratch::new("namefield");
        write_named_db(d.path(), "db.sqlite");
        let db = d.path().join("db.sqlite").display().to_string();
        let out = testing::run::<crate::Locate>(&["-d", &db, "-b", "OTHER"], b"");
        assert_eq!(lines(&out.stdout), ["/w/deep/leaf".to_string()]);
        let out = testing::run::<crate::Locate>(&["-d", &db, "-b", "leaf"], b"");
        assert_eq!(out.code, 1, "the path's own tail is not what -b reads");
    }

    /// A database whose `name` is not the tail of its `path`, which no `updatedb` walk writes.
    fn write_named_db(dir: &Path, name: &str) {
        let meta = Meta {
            applet: "updatedb".into(),
            schema: "gvnix.locate@1".into(),
            key: vec!["path".into()],
            created: NOW * 1_000_000_000,
            ..Default::default()
        };
        let p = dir.join(name);
        let mut w =
            snapshot::Writer::create(&p, meta, &snapshot::stored_fields(&L::schema())).unwrap();
        w.add(&[
            Value::Bytes(b"/w/deep/leaf".to_vec().into()),
            Value::Bytes(b"OTHER".to_vec().into()),
            Value::U64(1),
            Value::Str("file".into()),
            Value::U64(0),
            Value::U64(0o644),
            Value::U64(0),
            Value::U64(0),
            Value::Time(NOW * 1_000_000_000),
            Value::Time(NOW * 1_000_000_000),
            Value::U64(7),
            Value::U64(1),
            Value::Null,
        ])
        .unwrap();
        w.finish().unwrap();
    }

    /// §2 `-e` (`stat_if_needed`, plocate.cpp:159-170): plocate `lstat()`s each match and
    /// drops the ones that fail. `lstat`, so a dangling symlink — the link itself is there —
    /// is still printed, and a path deleted after `updatedb` ran is not, and not counted.
    #[test]
    fn existing_lstats_each_match_and_drops_the_gone() {
        let d = Scratch::new("existing");
        let kept = format!("{}/kept.txt", d.path().display());
        let removed = format!("{}/removed.txt", d.path().display());
        let dangling = format!("{}/dangling", d.path().display());
        write_db(d.path(), "db.sqlite", NOW, &[&kept, &removed, &dangling]);
        fs::write(&kept, b"x").unwrap();
        std::os::unix::fs::symlink("nowhere", &dangling).unwrap();
        // The indexed path was deleted after the database was built: nothing, exit 1.
        let out = in_dir(d.path(), &["-e", "removed"]);
        assert_eq!(out.code, 1, "{}", err(&out));
        assert!(out.stdout.is_empty());
        // A dangling symlink is printed: `lstat` succeeds on the link itself.
        let out = in_dir(d.path(), &["-e", "dangling"]);
        assert_eq!(out.code, 0, "{}", err(&out));
        assert_eq!(lines(&out.stdout), vec![dangling]);
        // Without `-e` the database alone is the answer: all three.
        let out = in_dir(d.path(), &[""]);
        assert_eq!(lines(&out.stdout).len(), 3);
        // `-c` counts the survivors only.
        let out = in_dir(d.path(), &["-e", "-c", ""]);
        assert_eq!(out.stdout, b"2\n");
        assert_eq!(in_dir(d.path(), &["-c", ""]).stdout, b"3\n");
    }

    /// Writes `tests/fixtures/locate/db/exists.sqlite`, the golden fixture for `-e`: three
    /// rows whose stored paths are *case-relative* (`e/kept.txt`, `e/removed.txt`,
    /// `e/dangling`), because a golden case's work directory is a fresh scratch directory
    /// whose absolute path no committed file can name — and `-e` `lstat()`s the stored bytes,
    /// so a relative path resolves against the case's own directory and the case can decide
    /// what is there: `e/kept.txt` is materialised as a file, `e/dangling` as a symlink to a
    /// name that does not exist, and `e/removed.txt` is left out (deleted after the
    /// database was built). A real `updatedb` only ever writes absolute paths; this file
    /// exists so the two `-e` goldens are hermetic. Rebuild with
    /// `cargo test -p applet-locate write_the_existing_fixture -- --ignored`.
    #[test]
    #[ignore]
    fn write_the_existing_fixture() {
        let meta = Meta {
            applet: "updatedb".into(),
            schema: "gvnix.locate@1".into(),
            key: vec!["path".into()],
            created: NOW * 1_000_000_000,
            ..Default::default()
        };
        let p =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/locate/db/exists.sqlite");
        let _ = fs::remove_file(&p);
        let mut w =
            snapshot::Writer::create(&p, meta, &snapshot::stored_fields(&L::schema())).unwrap();
        // One stored row: path, name, kind, and the symlink's target when there is one.
        type Row<'a> = (&'a [u8], &'a [u8], &'a [u8], Option<&'a [u8]>);
        let rows: [Row; 3] = [
            (b"e/kept.txt", b"kept.txt", b"file", None),
            (b"e/removed.txt", b"removed.txt", b"file", None),
            (b"e/dangling", b"dangling", b"symlink", Some(b"e/nowhere")),
        ];
        for (i, (path, name, kind, target)) in rows.iter().enumerate() {
            w.add(&[
                Value::Bytes((*path).to_vec().into()),
                Value::Bytes((*name).to_vec().into()),
                Value::U64(1),
                Value::Str(String::from_utf8_lossy(kind).into_owned().into()),
                Value::U64(10 * i as u64),
                Value::U64(0o644),
                Value::U64(1000),
                Value::U64(100),
                Value::Time(NOW * 1_000_000_000),
                Value::Time(NOW * 1_000_000_000),
                Value::U64(10 + i as u64),
                Value::U64(1),
                match target {
                    Some(t) => Value::Bytes((*t).to_vec().into()),
                    None => Value::Null,
                },
            ])
            .unwrap();
        }
        w.finish().unwrap();
    }

    /// §7.2: a snapshot of another applet is not a locate database. Its rows hold no `path`
    /// column, so `-d` at one answers plocate's corruption line and exit 1 — not an empty
    /// search and exit 0, which is what reading it with empty paths would give.
    #[test]
    fn a_foreign_snapshot_is_the_corruption_line() {
        let d = Scratch::new("foreign");
        let meta = Meta {
            applet: "df".into(),
            schema: "coreutils.df@1".into(),
            key: vec!["target".into()],
            created: NOW * 1_000_000_000,
            ..Default::default()
        };
        let p = d.path().join("db.sqlite");
        let fields = vec![
            (0u32, "source".to_string(), LogicalType::Str),
            (1, "target".to_string(), LogicalType::Path),
        ];
        let mut w = snapshot::Writer::create(&p, meta, &fields).unwrap();
        w.add(&[
            Value::Str("/dev/vda1".into()),
            Value::Bytes(b"/".to_vec().into()),
        ])
        .unwrap();
        w.finish().unwrap();
        let out = in_dir(d.path(), &[""]);
        assert_eq!(out.code, 1);
        assert!(out.stdout.is_empty());
        // `in_dir` names the database by its absolute path; the line is the corruption one.
        assert!(
            err(&out)
                .ends_with(": database is corrupt or not a plocate database; please rebuild it.\n"),
            "{}",
            err(&out)
        );
    }

    /// §1: a snapshot without a `created` — `Meta::created` is 0, the field's absence — is
    /// still searched, and is not warned about as ~20,000 days old (card §1: counting from
    /// the epoch is a measurement of nothing).
    #[test]
    fn a_database_without_created_is_not_aged() {
        let d = Scratch::new("nocreated");
        write_db(d.path(), "db.sqlite", 0, &["/w/a"]);
        let out = in_dir(d.path(), &["a"]);
        assert_eq!(out.code, 0, "{}", err(&out));
        assert_eq!(lines(&out.stdout), vec!["/w/a".to_string()]);
        assert!(
            !String::from_utf8_lossy(&out.stderr).contains("warning"),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    /// Writes `tests/fixtures/locate/junk/wrongschema.sqlite`: a well-formed gvnix snapshot
    /// of *another* applet — `coreutils.df@1`, two of its fields and one row — so the golden
    /// `locate-err-db-wrong-schema` can pin what `-d` at someone else's snapshot answers.
    /// Rebuild with `cargo test -p applet-locate write_the_wrongschema_fixture -- --ignored`.
    #[test]
    #[ignore]
    fn write_the_wrongschema_fixture() {
        let meta = Meta {
            applet: "df".into(),
            schema: "coreutils.df@1".into(),
            key: vec!["target".into()],
            created: NOW * 1_000_000_000,
            ..Default::default()
        };
        let p = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/locate/junk/wrongschema.sqlite");
        let _ = fs::remove_file(&p);
        let fields = vec![
            (0u32, "source".to_string(), LogicalType::Str),
            (1, "target".to_string(), LogicalType::Path),
        ];
        let mut w = snapshot::Writer::create(&p, meta, &fields).unwrap();
        w.add(&[
            Value::Str("/dev/vda1".into()),
            Value::Bytes(b"/".to_vec().into()),
        ])
        .unwrap();
        w.finish().unwrap();
    }

    /// §7.2, measured: the three shapes plocate's database complaints take, from the words the
    /// core's reader hands over.
    #[test]
    fn error_text_is_plocate_s() {
        let d = Scratch::new("errtext");
        let missing = d.path().join("nope.sqlite");
        assert_eq!(
            database_error(
                &missing,
                &format!("{}: unable to open database file", missing.display())
            ),
            format!("{}: No such file or directory", missing.display())
        );
        // A directory: measured against plocate (`tests/locatediff.yaml`'s `err-dir`), and the
        // message under it is what SQLite answers with, which is why the path decides.
        let dir = d.path();
        assert_eq!(
            database_error(dir, &format!("{}: disk I/O error", dir.display())),
            "pread: Is a directory"
        );
        assert_eq!(
            database_error(
                dir,
                &format!("{}: unable to open database file", dir.display())
            ),
            "pread: Is a directory"
        );
        let junk = d.path().join("junk.sqlite");
        fs::write(&junk, b"not a database").unwrap();
        assert_eq!(
            database_error(
                &junk,
                &format!("{}: file is not a database", junk.display())
            ),
            format!(
                "{}: database is corrupt or not a plocate database; please rebuild it.",
                junk.display()
            )
        );
    }
}
