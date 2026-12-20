use std::cell::RefCell;
use std::io::{self, Write};
use std::rc::Rc;

use crate::args::{Display, ToArgs};
use gvnix_applet_api::formats::{self, FinishWrite};
use gvnix_applet_api::prelude::*;
use gvnix_applet_api::{AuthFs, WriteHandle};

/// `EEXIST`, for the FILE that is already there and was not given `--force` (spec card §2).
const EEXIST: i32 = 17;

/// `EISDIR`, for a FILE that is a directory: `--force` does not replace one, and the errno
/// says what is in the way rather than that something is.
const EISDIR: i32 = 21;

/// How many encoded bytes are handed to the compressor at a time, and so how much of the
/// stream is held at once. One write per batch either way; this is the line the memory of a
/// run of `to` is bounded by (spec card §8's `to-bounded-mem`), so a 64 MiB stream costs
/// 64 KiB of it, not 64 MiB (02 §5.3).
const BATCH_BYTES: usize = 64 * 1024;

/// The characters a temporary file's random suffix is drawn from (`mktemp`'s set).
const SUFFIX: &str = "abcdefghijklmnopqrstuvwxyz0123456789";

/// How many names to try before giving up on a temporary file someone else has made.
const TMP_TRIES: usize = 100;

/// `to`: serialize the rows arriving on `in` into FORMAT, to standard output or to FILE
/// (spec card §1).
///
/// The encoding is the core's, always: `formats::encoder` for the bytes and
/// `formats::compress_writer` for the compression, with nothing of `to`'s own in between
/// (spec card §1.1) — which is what makes `… | to csv out.csv` write what
/// `… --emit csv > out.csv` writes. What `to` owns is the *sink*: where those bytes go, and
/// the safety of a FILE — a temporary file in the target's own directory, renamed only once
/// the output is complete (§7.2), so an error, a cancelled pipeline, a schema change or a
/// full disk never leaves a partial file under FILE's name.
pub fn run(a: &ToArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    // `--help`/`--version` print and end: no file is looked at, no row is read (§2).
    if let Some(d) = a.display {
        let text = match d {
            Display::Help => crate::args::help_text(),
            Display::Version => crate::args::version_text(),
        };
        if io.out().bytes(text.as_bytes()) == Flow::Stop {
            return Ok(Status::OK);
        }
        return Ok(io.status());
    }

    // The rows: the stage's own input, taken as an owned handle so that `io` stays free for
    // the diagnostics of the loop. `to` reads no operand — FILE is only ever written.
    let mut op = match io.open_operands(ctx, &[]).next() {
        Some(Ok(o)) => o,
        Some(Err(e)) => {
            io.soft_error(e.path(), e.io());
            return Ok(io.status());
        }
        // No input at all: there is nothing to serialize.
        None => return Ok(io.status()),
    };

    // Where the bytes go: a FILE under a temporary name in its own directory, renamed at the
    // end, or the stage's own output (no FILE, or `-`).
    let mut out = match a.file.as_ref().map(Path::new) {
        Some(path) => match Out::for_file(ctx, io, path, a.force)? {
            // diagnosed (FILE exists, or the temporary file could not be made): the input
            // was not read and nothing was written under FILE's name (§8 `to-exists`)
            Some(o) => o,
            None => return Ok(io.status()),
        },
        None => Out::for_stdout(),
    };

    // A byte stream is `gvnix.text@1` rows (§7.3); a structured input brings its own schema.
    let mut schema = op.input.schema().unwrap_or_else(Schema::text);
    let mut enc = new_encoder(a.format, &schema)?;

    // The compressor sits on the parking buffer; `Out` carries its answer to the file or to
    // the stage's output.
    let mut z = match formats::compress_writer(a.compress, Parked(out.parked.clone())) {
        Ok(z) => z,
        // zstd is Linux-only for now (spec card §6): this is the answer elsewhere.
        Err(e) => return Err(RunError::Io(e)),
    };

    let mut buf: Vec<u8> = Vec::new();
    // The header line is the one thing that differs between the formats here (csv/tsv, §2):
    // every other encoder's `header` writes nothing, and `parse` refused the flag for them.
    if a.header {
        enc.header(&mut buf);
    }

    let mut rows = op.input.rows();
    let mut lineno: u64 = 0;
    // One batch of rows, then its bytes on their way, until the rows stop or the run ends.
    let mut end = 'run: {
        loop {
            // 04 §4: a run being torn down ends here — the temporary file is removed and FILE is
            // never written. Checked once per batch, not once per row.
            if ctx.cancelled() {
                break 'run End::Cancelled;
            }
            let mut stop: Option<End> = None;
            // One batch: as many rows as it takes to fill `buf`, or until the rows stop.
            loop {
                let row = match rows.next_row() {
                    Some(Ok(r)) => r,
                    // The rows stopped: an upstream read error, or a decoder's bad record. The
                    // stage that hit it says what; this says the rows ended here.
                    Some(Err(e)) => {
                        let _ = io.err_record(ErrRecord::new(
                            crate::To::META.name,
                            format!("read error: {}", error_text(&e)),
                        ));
                        stop = Some(End::Failed);
                        break;
                    }
                    None => {
                        stop = Some(End::Done);
                        break;
                    }
                };
                lineno += 1;
                let s = row.schema().clone();
                if s != schema {
                    // Spec card §7.1: a csv/tsv file has one header line naming its columns for
                    // the whole file, so a second set of fields has nowhere to go. The others
                    // name the fields with every row, so a new schema is just a new encoding,
                    // mid-stream.
                    if matches!(a.format, "csv" | "tsv") {
                        let _ = io.err_record(ErrRecord::new(
                            crate::To::META.name,
                            format!(
                                "the input's fields changed at row {lineno} (csv has one header)"
                            ),
                        ));
                        stop = Some(End::Failed);
                        break;
                    }
                    schema = s;
                    enc = new_encoder(a.format, &schema)?;
                    // `--header` named the old fields and is written already; the new encoder's
                    // `header` adds nothing, since this is not the start of the stream.
                }
                // `take_current`, not a clone: the values are the input's to give (§1.1), and a
                // batch of them is all this loop holds on to.
                let values = rows.take_current();
                enc.row(&schema, &values, &mut buf);
                if buf.len() >= BATCH_BYTES {
                    break;
                }
            }
            // Hand the batch on — including the last one a failure stopped on. The bytes already
            // encoded are not the failing stage's to hold up (04 §4); for a FILE it makes no
            // difference, since the temporary file is removed either way.
            match push(&mut out, &mut *z, io, &mut buf) {
                // The output is gone: a downstream that stopped reading. Quietly (§7.4).
                Ok(false) => break 'run End::Closed,
                Err(e) => {
                    out.failed(io, &e);
                    break 'run End::Failed;
                }
                Ok(true) => {}
            }
            if let Some(e) = stop {
                break 'run e;
            }
        }
    };

    // The row iterator's loan on the input ends here; nothing below reads (04 §6).
    drop(rows);
    drop(op);

    // Spec card §7.2, in this order: the encoder's end, the compressor's `finish()`, the
    // destination, and only then the file's close and rename. `finish` is what writes a
    // compressed stream's trailer; dropping the writer instead leaves a stream without one.
    if matches!(end, End::Done) {
        end = match z.finish() {
            Ok(()) => match out.drain(io) {
                Ok(true) => End::Done,
                Ok(false) => End::Closed,
                Err(e) => {
                    out.failed(io, &e);
                    End::Failed
                }
            },
            Err(e) => {
                out.failed(io, &e);
                End::Failed
            }
        };
    }

    // The file either becomes FILE or goes away. Standard output needs neither: the core
    // flushes it and answers a write error there (`to: write error: …`, 141 for a broken
    // pipe), which is why `to` adds no diagnosis of its own for it (§7.4).
    let file = out.file.take();
    if let Some(t) = file {
        if matches!(end, End::Done) {
            if let Err(e) = t.complete() {
                io.soft_error(out.name(), &e);
            }
        } else {
            t.cancel();
        }
    }
    Ok(match end {
        End::Cancelled => Status::cancelled(),
        // `io.status` already carries the 1 of any diagnosis made above.
        End::Done | End::Closed | End::Failed => io.status(),
    })
}

/// The core's encoder for `format`, whose name `args::parse` has checked against the core's
/// own list.
fn new_encoder(format: &str, schema: &Schema) -> Result<Box<dyn formats::Encoder>, RunError> {
    match formats::encoder(format, schema) {
        Ok(Some(e)) => Ok(e),
        // `format` came from `formats::ENCODERS`, so the core disagrees with its own list.
        Ok(None) | Err(_) => Err(RunError::Other(format!("no encoder for {format}"))),
    }
}

/// Why the row loop ended, and so how the run ends.
enum End {
    /// The rows ran out: finish the stream and, for a FILE, rename it into place.
    Done,
    /// The pipeline cancelled the run (04 §4): exit 130, nothing renamed.
    Cancelled,
    /// The output is gone: end quietly, with no diagnosis of our own (§7.4).
    Closed,
    /// Something failed and has been diagnosed: exit 1, nothing renamed.
    Failed,
}

/// The writer `formats::compress_writer` sits on. It parks the bytes for [`Out`], which is
/// the only thing allowed at the stage's output: the compressor takes a writer it owns, and
/// `io` cannot be borrowed while it holds one — the row loop needs `io` for its diagnostics.
struct Parked(Rc<RefCell<Vec<u8>>>);

impl Write for Parked {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.0.borrow_mut().extend_from_slice(b);
        Ok(b.len())
    }

    /// The parking buffer is not a pipe: there is nothing to push onwards.
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Where the bytes go: a FILE's temporary file, or the stage's own output.
struct Out {
    /// `None` for standard output; `Some` while a temporary file stands ready to become
    /// FILE. Taken at the end of the run, once it has been renamed or removed.
    file: Option<Temp>,
    /// What [`Parked`] fills, and what [`Out::drain`] carries to `file` or the output.
    parked: Rc<RefCell<Vec<u8>>>,
    /// The target as the user wrote it — FILE, or `standard output`: what a diagnosis names.
    name: PathBuf,
}

impl Out {
    fn new(file: Option<Temp>, name: PathBuf) -> Out {
        Out {
            file,
            parked: Rc::new(RefCell::new(Vec::new())),
            name,
        }
    }

    fn for_stdout() -> Out {
        Out::new(None, PathBuf::from("standard output"))
    }

    /// The temporary file for FILE, open and ready; `None` after a diagnosis, which leaves
    /// FILE exactly as it was.
    fn for_file(
        ctx: &mut RunCtx,
        io: &mut StageIo,
        path: &Path,
        force: bool,
    ) -> Result<Option<Out>, RunError> {
        // The write this invocation declares as `to.write` (spec card §5). A policy that
        // forbids it ends the run here with 126 (04 §5), before anything is created. The
        // temporary file needs no check of its own: it is in FILE's directory, where FILE's
        // grant is the one that covers it.
        ctx.authorize_path(path, ActionClass::Write)?;
        if !force {
            match ctx.fs().metadata(path, true) {
                // `to: FILE: File exists`, exit 1, before a single row is read (§2). A
                // directory under that name is answered about what it is: no `--force` would
                // replace one, and `Is a directory` says more than `File exists`.
                Ok(m) if m.kind == FileKind::Dir => {
                    io.soft_error(path, &io::Error::from_raw_os_error(EISDIR));
                }
                Ok(_) => {
                    io.soft_error(path, &io::Error::from_raw_os_error(EEXIST));
                }
                // Not there is the normal case. Anything else (a directory that cannot be
                // searched) is answered about FILE: the temporary file's own error would
                // only say the same thing about a name nobody asked for.
                Err(e) if e.kind() != io::ErrorKind::NotFound => {
                    io.soft_error(path, &e);
                }
                Err(_) => {}
            }
            if !io.status().is_ok() {
                return Ok(None);
            }
        }
        match temp_for(ctx, path) {
            Ok(t) => Ok(Some(Out::new(Some(t), path.to_path_buf()))),
            Err(e) => {
                io.soft_error(path, &e);
                Ok(None)
            }
        }
    }

    /// The bytes the compressor has produced, on their way. `Ok(false)`: the output is gone
    /// (spec card §7.4) and the run ends quietly; `Err`: the file said no.
    fn drain(&mut self, io: &mut StageIo) -> Result<bool, io::Error> {
        let mut b = std::mem::take(&mut *self.parked.borrow_mut());
        if b.is_empty() {
            return Ok(true);
        }
        let r = match &mut self.file {
            Some(t) => t.write(&b).map(|()| true),
            None => Ok(io.out().bytes(&b) != Flow::Stop),
        };
        // Keep the buffer, with what it has already allocated, for the next batch.
        b.clear();
        *self.parked.borrow_mut() = b;
        r
    }

    /// The name a diagnosis about this run's writes is about.
    fn name(&self) -> &Path {
        &self.name
    }

    /// A write that failed: say so about the target, and leave nothing under FILE's name
    /// (§7.2) — the temporary file goes, so FILE keeps what it had.
    fn failed(&mut self, io: &mut StageIo, e: &io::Error) {
        io.soft_error(&self.name, e);
        if let Some(t) = self.file.take() {
            t.cancel();
        }
    }
}

/// The temporary file that is to become FILE. Dropping one removes it, which is what makes
/// "nothing under FILE's name" the answer of every way out of the run — an error, a cancel,
/// a `?` from the middle of the loop.
struct Temp {
    fs: AuthFs,
    tmp: PathBuf,
    file: PathBuf,
    handle: Option<WriteHandle>,
    /// Whether the name is still there: `complete` and `cancel` clear it, so `Drop` does not
    /// ask for a file that has already moved.
    named: bool,
}

impl Temp {
    fn write(&mut self, b: &[u8]) -> io::Result<()> {
        match self.handle.as_mut() {
            Some(h) => h.write_all(b),
            None => Err(io::Error::other("the temporary file was already closed")),
        }
    }

    /// The end of a complete file: close it — a write the file system deferred answers here,
    /// which is when GNU's `close` on the last fd would answer too — and rename it into
    /// place. Spec card §7.2: the rename is the last thing, never before `finish()`.
    fn complete(mut self) -> io::Result<()> {
        if let Some(h) = self.handle.take() {
            h.close()?;
        }
        self.fs.rename(&self.tmp, &self.file)?;
        self.named = false;
        Ok(())
    }

    /// The file is not to be: close it, then remove the name. Neither answer is interesting
    /// — whatever is wrong, FILE is not being replaced.
    fn cancel(mut self) {
        if let Some(h) = self.handle.take() {
            let _ = h.close();
        }
        let _ = self.fs.remove_file(&self.tmp);
        self.named = false;
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        if self.named {
            let _ = self.fs.remove_file(&self.tmp);
        }
    }
}

/// A new, exclusive temporary file for `file`, in `file`'s own directory so that the rename
/// is a rename and not a copy (spec card §2). The name is hidden and random —
/// `.FILE.to-tmp-xxxxxx` — so that it answers neither an `ls` of the moment nor a `*FILE*`
/// glob of a later one; unlike `sort`'s temporary files it is not unlinked up front, since
/// it has to stay findable to be renamed into place.
fn temp_for(ctx: &RunCtx, file: &Path) -> io::Result<Temp> {
    let fs = ctx.fs().clone();
    let dir = file
        .parent()
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
    let rng = ctx.rng();
    let mut last = io::Error::from_raw_os_error(EEXIST);
    for _ in 0..TMP_TRIES {
        let mut name = OsString::from(".");
        match file.file_name() {
            Some(n) => name.push(n),
            None => name.push("to"),
        }
        name.push(".to-tmp-");
        for _ in 0..6 {
            let i = rng.below(SUFFIX.len() as u64) as usize;
            name.push(&SUFFIX[i..i + 1]);
        }
        let tmp = dir.join(name);
        // `mode: None` is `0o666 & ~umask`: the mode of a `> FILE`, the file the user asked
        // for, rather than `sort`'s private 0600. Spec card §7.2: no rename before it exists
        // under this name, and never a write to FILE itself.
        let opts = WriteOpts {
            create: true,
            exclusive: true,
            ..WriteOpts::default()
        };
        match fs.open_write(&tmp, opts) {
            Ok(handle) => {
                return Ok(Temp {
                    fs,
                    tmp,
                    file: file.to_path_buf(),
                    handle: Some(handle),
                    named: true,
                });
            }
            // Someone made that name first: try another one.
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => last = e,
            // The directory is the problem (missing, not searchable, full): say it once,
            // about a name of ours rather than try a hundred times.
            Err(e) => return Err(e),
        }
    }
    Err(last)
}

/// A batch of encoded rows through the compressor and on to where they go. `Ok(false)`: the
/// output is gone (§7.4). `Err`: a write failed, and the caller says where.
fn push(
    out: &mut Out,
    z: &mut dyn FinishWrite,
    io: &mut StageIo,
    buf: &mut Vec<u8>,
) -> Result<bool, io::Error> {
    if !buf.is_empty() {
        z.write_all(buf)?;
        buf.clear();
    }
    out.drain(io)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gvnix_applet_api::define_schema;
    use gvnix_applet_api::testing::{Batch, Feed, RunOutput, run, run_rows};

    define_schema! {
        pub AB = "test.ab" @ 1 {
            a : Str [Free] "the first field",
            b : Str [Free] "the second field",
        }
    }

    define_schema! {
        pub AC = "test.ac" @ 1 {
            a : Str [Free] "the first field",
            c : Str [Free] "a field that replaces b",
        }
    }

    /// A scratch directory of our own, with absolute operands in it, as the other file
    /// applets' unit tests do (another test process must not be deleting this tree).
    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("gvnix-to-unit-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).expect("scratch dir");
        d
    }

    fn t(args: &[&str], stdin: &[u8]) -> RunOutput {
        run::<crate::To>(args, stdin)
    }

    fn err(o: &RunOutput) -> String {
        String::from_utf8_lossy(&o.stderr).into_owned()
    }

    fn out(o: &RunOutput) -> String {
        String::from_utf8_lossy(&o.stdout).into_owned()
    }

    /// The names in `d` other than the ones a test set out to make: a leftover temporary
    /// file is the answer this never wants (spec card §7.2).
    fn leftovers(d: &Path) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(d)
            .expect("read_dir")
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| !n.starts_with("out"))
            .collect();
        v.sort();
        v
    }

    /// Spec card §2, §7.3: with no FILE the bytes go to standard output, and a plain byte
    /// stream is `gvnix.text@1` rows, so this is what `to jsonl` writes.
    #[test]
    fn rows_to_standard_output() {
        let o = t(&["jsonl"], b"one\ntwo\n");
        assert_eq!(o.code, 0, "{}", err(&o));
        assert_eq!(
            out(&o),
            "{\"line\":\"one\",\"lineno\":1}\n{\"line\":\"two\",\"lineno\":2}\n"
        );
        // No trailing newline of `to`'s own: the encoder's bytes, exactly.
        let o = t(&["jsonl"], b"");
        assert_eq!(o.code, 0, "{}", err(&o));
        assert_eq!(out(&o), "");
    }

    /// Spec card §2: `-` is standard output, exactly like no operand at all.
    #[test]
    fn dash_is_standard_output() {
        let o = t(&["jsonl", "-"], b"x\n");
        assert_eq!(o.code, 0, "{}", err(&o));
        assert_eq!(out(&o), "{\"line\":\"x\",\"lineno\":1}\n");
    }

    /// Spec card §2: csv and tsv write a header line of the field names by default, and
    /// `--no-header` leaves it out.
    #[test]
    fn the_header_line_of_csv_and_tsv() {
        assert_eq!(out(&t(&["csv"], b"a\nb\n")), "line,lineno\na,1\nb,2\n");
        assert_eq!(out(&t(&["csv", "--no-header"], b"a\nb\n")), "a,1\nb,2\n");
        assert_eq!(out(&t(&["tsv"], b"a\nb\n")), "line\tlineno\na\t1\nb\t2\n");
        assert_eq!(out(&t(&["tsv", "--no-header"], b"a\n")), "a\t1\n");
    }

    /// Spec card §8 `to-file`: FILE gets the encoder's bytes, with the mode of a `> FILE`,
    /// and nothing else is left in the directory.
    #[test]
    fn a_file_gets_the_bytes() {
        let d = dir("file");
        let f = d.join("out.csv");
        let o = t(&["csv", &f.to_string_lossy()], b"a\n");
        assert_eq!(o.code, 0, "{}", err(&o));
        assert_eq!(
            std::fs::read_to_string(&f).expect("read"),
            "line,lineno\na,1\n"
        );
        let mode = std::fs::metadata(&f).expect("stat").permissions().mode() & 0o777;
        assert_eq!(mode, 0o666 & !umask(), "the mode of `> out.csv`");
        assert_eq!(out(&o), "", "nothing goes to standard output as well");
        assert_eq!(leftovers(&d), Vec::<String>::new());
    }

    /// Spec card §8 `to-exists`, §2: an existing FILE without `--force` is an error *before*
    /// a single row is read, and the file is left exactly as it was.
    #[test]
    fn an_existing_file_is_refused_and_left_alone() {
        let d = dir("exists");
        let f = d.join("out.csv");
        std::fs::write(&f, b"kept\n").expect("write");
        let o = t(&["csv", &f.to_string_lossy()], b"a\n");
        assert_eq!(o.code, 1);
        assert_eq!(err(&o), format!("to: {}: File exists\n", f.display()));
        assert_eq!(std::fs::read(&f).expect("read"), b"kept\n");
        assert_eq!(out(&o), "");
        assert_eq!(leftovers(&d), Vec::<String>::new(), "no temporary file");

        // `--force` replaces it, and nothing of the old file's contents survives (§2).
        let o = t(&["csv", &f.to_string_lossy(), "--force"], b"a\n");
        assert_eq!(o.code, 0, "{}", err(&o));
        assert_eq!(
            std::fs::read_to_string(&f).expect("read"),
            "line,lineno\na,1\n"
        );
        assert_eq!(leftovers(&d), Vec::<String>::new());
    }

    /// Spec card §8 `to-err-missing-file`: the FILE's directory is not there.
    #[test]
    fn a_missing_directory_is_a_soft_error() {
        let d = dir("nodir");
        let f = d.join("nodir/out.jsonl");
        let o = t(&["jsonl", &f.to_string_lossy()], b"a\n");
        assert_eq!(o.code, 1);
        assert_eq!(
            err(&o),
            format!("to: {}: No such file or directory\n", f.display())
        );
        assert_eq!(leftovers(&d), Vec::<String>::new());
    }

    /// Spec card §8 `to-schema-change-csv`, §7.1: the fields change mid-stream, csv stops at
    /// the row that changed, and FILE is not written. The other formats carry the field names
    /// with every row, so the same input is a new encoding, not an error.
    #[test]
    fn a_schema_change_stops_csv_and_continues_the_rest() {
        let feed = || {
            Feed::Rows(vec![
                Batch::new(AB::schema(), vec![vec![Value::from("1"), Value::from("2")]]),
                Batch::new(AC::schema(), vec![vec![Value::from("3"), Value::from("4")]]),
            ])
        };
        let d = dir("change");
        let f = d.join("out.csv");
        let r = run_rows::<crate::To>(&["csv", &f.to_string_lossy()], feed(), &[], None);
        assert_eq!(r.run.code, 1, "{}", err(&r.run));
        assert_eq!(
            err(&r.run),
            "to: the input's fields changed at row 2 (csv has one header)\n"
        );
        assert!(!f.exists(), "the FILE is not written");
        assert_eq!(leftovers(&d), Vec::<String>::new());

        let f = d.join("out.jsonl");
        let r = run_rows::<crate::To>(&["jsonl", &f.to_string_lossy()], feed(), &[], None);
        assert_eq!(r.run.code, 0, "{}", err(&r.run));
        assert_eq!(
            std::fs::read_to_string(&f).expect("read"),
            "{\"a\":\"1\",\"b\":\"2\"}\n{\"a\":\"3\",\"c\":\"4\"}\n"
        );
        assert_eq!(leftovers(&d), Vec::<String>::new());
    }

    /// Spec card §8 `to-compress`, §2, §6: `--compress` is asked for and never taken from the
    /// name; what the file holds is then a compressed stream, not the rows.
    #[test]
    fn compression_is_only_what_is_asked_for() {
        let d = dir("compress");
        let text: String = (0..400).map(|i| format!("line {i}\n")).collect();
        let f = d.join("out.jsonl.gz");
        // A `.gz` name alone compresses nothing (§2): the file is plain jsonl.
        let o = t(&["jsonl", &f.to_string_lossy()], text.as_bytes());
        assert_eq!(o.code, 0, "{}", err(&o));
        let plain = std::fs::read(&f).expect("read");
        assert!(
            plain.starts_with(b"{\"line\":\"line 0\",\"lineno\":1}"),
            "{}",
            String::from_utf8_lossy(&plain[..40.min(plain.len())])
        );

        let o = t(
            &["jsonl", &f.to_string_lossy(), "--force", "--compress=gzip"],
            text.as_bytes(),
        );
        assert_eq!(o.code, 0, "{}", err(&o));
        let gz = std::fs::read(&f).expect("read");
        assert!(
            gz.starts_with(&[0x1f, 0x8b, 8, 0]),
            "not a gzip stream: {:02x?}",
            &gz[..gz.len().min(8)]
        );
        assert!(
            gz.len() * 4 < plain.len(),
            "{} compressed against {} plain",
            gz.len(),
            plain.len()
        );

        #[cfg(target_os = "linux")]
        {
            let f = d.join("out.jsonl");
            let o = t(
                &["jsonl", &f.to_string_lossy(), "--compress=zstd"],
                text.as_bytes(),
            );
            assert_eq!(o.code, 0, "{}", err(&o));
            let z = std::fs::read(&f).expect("read");
            assert!(
                z.starts_with(&[0x28, 0xb5, 0x2f, 0xfd]),
                "not a zstd frame: {:02x?}",
                &z[..z.len().min(8)]
            );
            assert!(z.len() * 4 < plain.len());
        }
        assert_eq!(leftovers(&d), Vec::<String>::new());
    }

    /// Spec card §2: `--help` and `--version` print and exit 0 — without a format, without
    /// reading, and without touching a FILE that `--force` would have replaced.
    #[test]
    fn help_and_version_touch_nothing() {
        let d = dir("help");
        let f = d.join("out.csv");
        std::fs::write(&f, b"kept\n").expect("write");
        let o = t(&["csv", &f.to_string_lossy(), "--force", "--help"], b"a\n");
        assert_eq!(o.code, 0, "{}", err(&o));
        assert!(
            out(&o).starts_with("Usage: to [OPTION]... FORMAT [FILE]"),
            "{}",
            out(&o)
        );
        let o = t(&["--version"], b"");
        assert_eq!(o.code, 0, "{}", err(&o));
        assert!(out(&o).starts_with("to (gvnix) 0.1.0\nCopyright"));
        assert_eq!(std::fs::read(&f).expect("read"), b"kept\n");
        assert_eq!(leftovers(&d), Vec::<String>::new());
    }

    /// Spec card §8 `to-bounded-mem`, as far as an in-process run can show it: the bytes are
    /// handed on in batches, so a stream of more than one batch is written complete anyway.
    #[test]
    fn a_long_stream_is_written_complete() {
        let text: String = (0..20_000)
            .map(|i| format!("line {i} padding padding\n"))
            .collect();
        assert!(text.len() > 4 * BATCH_BYTES);
        let d = dir("long");
        let f = d.join("out.jsonl");
        let o = t(&["jsonl", &f.to_string_lossy()], text.as_bytes());
        assert_eq!(o.code, 0, "{}", err(&o));
        let got = std::fs::read_to_string(&f).expect("read");
        assert_eq!(got.lines().count(), 20_000);
        assert!(got.starts_with("{\"line\":\"line 0 padding padding\",\"lineno\":1}"));
        assert!(
            got.ends_with("\"lineno\":20000}\n"),
            "{}",
            &got[got.len() - 40..]
        );
        assert_eq!(leftovers(&d), Vec::<String>::new());
    }

    /// The umask this process runs under, for the mode of a created file.
    fn umask() -> u32 {
        let m = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(dir("umask").join("probe"))
            .and_then(|f| f.metadata().map(|m| m.permissions().mode() & 0o777));
        match m {
            Ok(m) => 0o666 & !m,
            // The probe could not be made: assume the ordinary 022.
            Err(_) => 0o022,
        }
    }

    use std::os::unix::fs::PermissionsExt;
}
