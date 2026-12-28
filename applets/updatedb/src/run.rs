//! The run: resolve the root, read `/etc/updatedb.conf`, walk, and hand §2's rows to the
//! core's snapshot writer.
//!
//! §2's errors are plocate's, in the shape plocate prints them: the option and config
//! errors of `args`/`conf` (which the core prints for a `UsageError`), the root's
//! `updatedb: <strerror>: invalid value `<arg>' of --database-root` (plocate quotes with a
//! backtick, `conf.cpp:484`), and the `perror`-style
//! `<path>: <strerror>` with no program name in front — the unreadable directory of `-o`
//! before the walk (`output_dir_error`) and the root the walk cannot open.

use std::path::PathBuf;

use gvnix_applet_api::prelude::*;

use crate::args::{Display, UpdatedbArgs};
use crate::conf::Config;
use crate::db::Target;
use crate::prune::Pruner;
use crate::walk::walk;

/// Linux's `EEXIST`, named as `cp` and `mv` name their errnos.
const EEXIST: i32 = 17;

pub fn run(a: &UpdatedbArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    // `-h` and `-V` print and leave, exactly where the option loop left them.
    if let Some(d) = a.display {
        let text = match d {
            Display::Help => crate::args::help_text(),
            Display::Version => crate::args::version_text(),
        };
        io.out().bytes(text.as_bytes());
        return Ok(Status::OK);
    }

    // §2: the image's defaults come from `/etc/updatedb.conf`; a file that is not there
    // says nothing, and a file the reference cannot use stops the run before the walk.
    let mut conf = match Config::read(ctx) {
        Ok(c) => c,
        Err(m) => return Ok(fail(io, &format!("{m}\n"))),
    };
    conf.prepare();

    // `-U PATH`, resolved the way plocate's glibc `realpath` resolves it
    // (`conf.cpp:486-494`): every component must exist, links are expanded.
    let root = match ctx
        .fs()
        .canonicalize(&PathBuf::from(&a.root), CanonMode::Existing)
    {
        Ok(p) => crate::platform::root_bytes(&p),
        Err(e) => {
            return Ok(fail(
                io,
                &format!(
                    "{}: {}: invalid value `{}' of --database-root\n",
                    a.prog,
                    error_text(&e),
                    a.root.to_string_lossy() // lint: allow(lossy) only in a message
                ),
            ));
        }
    };

    // §2: an `-o` whose directory cannot be written to is plocate's `perror` of the failed
    // open of that directory, and it comes before the walk: such a run prints no line at
    // all. The default output is exempt, because gvnix creates its weekly place as needed.
    if let Some(out) = a.output.as_deref().filter(|p| !p.is_empty())
        && let Some(m) = output_dir_error(ctx, out)
    {
        return Ok(fail(io, &format!("{m}\n")));
    }

    // The lists, joined the way plocate joins the file's and the command line's.
    let bind = a
        .prune_bind_mounts
        .unwrap_or_else(|| conf.prune_bind_mounts.unwrap_or(false));
    let prune = Pruner::new(a, &conf, bind, mounts(ctx, bind, a));

    let target = Target::of(a, ctx).map_err(RunError::Other)?;
    // §2: the default name is decided before the walk; a place with no home directory
    // stops the run with plocate's `perror` of the failed `open` of the output file.
    let now = crate::db::now_ns(ctx);

    // The file is opened before the walk, as plocate's `DatabaseBuilder` is: the walk adds a
    // row per path and forgets it, so nothing here grows with the size of the tree (§2's
    // walk, `walk.rs`).
    let mut db = match crate::db::start(a, &target.path, now) {
        Ok(w) => w,
        Err(m) => return Ok(fail(io, &format!("updatedb: {m}\n"))),
    };

    // §5: the rows are the output, and the walk hands them to it as it reads each directory
    // out — `text::Quiet` renders nothing per row, `text::Verbose` renders `-v`'s line. A
    // consumer that stops early ends the run where it stands, with no file written: plocate
    // dies of `SIGPIPE` at the same point and leaves no database either.
    //
    // §9.1 the other way round: when the consumer renders text with our own formatter and
    // that formatter is `Quiet`, the rows would render to no bytes at all, so they are not
    // built (04 §9.1 allows the fast path exactly when the bytes are identical; NOTES keeps
    // it honest). `GVNIX_TEST_FORCE_ROWS=1` makes `renders_text()` false, so G4/G7 still push
    // every case through the row path.
    let wants_rows = a.verbose || !io.out().renders_text();
    let opts = crate::walk::WalkOpts {
        wants_rows,
        // The file `db` is being written, which plocate keeps out of `readdir`'s sight by
        // making it anonymous, and which `-o` inside `-U` would otherwise put in the tree.
        skip_in: crate::db::staged(ctx, &target.path),
    };
    let walked = match walk(ctx, io, &root, &prune, &opts, &mut |e| {
        db.add(&crate::db::values(e))
    }) {
        Ok(w) => w,
        // The one thing `walk` can fail at is `main`'s own `opendir_noatime` of the root
        // (`updatedb.cpp:822-826`), and that answer is `perror(".")` with `exit(1)`: the name
        // in the message is `.`, whatever the root was, with no program name in front of it.
        // A root that is simply not there never reaches this — `realpath` refused it with the
        // `--database-root` message above — so what gets here is a root that is something else
        // (`ENOTDIR` for a file, `EACCES` for a directory the caller cannot read).
        Err(RunError::Io(e)) => {
            let m = format!(".: {}\n", error_text(&e));
            return Ok(fail(io, &m));
        }
        Err(e) => return Err(e),
    };
    // plocate's refusal of a directory it cannot open for want of a file descriptor: the two
    // lines it prints are on `:err` already (`walk::Walk::error`, `walk::hint`), and the run
    // takes its status.
    // The writer goes the way of plocate's builder file, which is never `commit`ted: dropped, and
    // a `-o` that already existed still holds what it held (NOTES.md 14).
    if walked.failed {
        drop(db);
        return Ok(Status::code(1));
    }
    // Either way the walk ended early and the database was never finished: dropping the writer
    // takes its temp file with it (§2: a failed run leaves no file).
    if let Some(m) = walked.store_err {
        drop(db);
        return Ok(fail(io, &format!("updatedb: {m}\n")));
    }
    if walked.stopped {
        drop(db);
        return Ok(Status::OK);
    }
    if let Err(m) = db.finish() {
        return Ok(fail(io, &format!("updatedb: {m}\n")));
    }
    if let Some(dir) = &target.weeks {
        // §2's housekeeping, and §5's `updatedb.prune` action: only a weekly database of
        // the applet's own has a week list to trim. A failing step is a warning: the new
        // database was written, and the exit status does not change (§2).
        if let Err(m) = crate::db::housekeep(ctx.fs(), dir, a.keep, a.plain) {
            io.err()
                .bytes(format!("updatedb: warning: {m}\n").as_bytes());
        }
    }
    Ok(Status::OK)
}

/// The mount table, read only when a prune needs it. `--prunefs` asks for the filesystem
/// types of the directories the walk meets, and plocate reads `/proc/mounts` for that on
/// its own (`updatedb.cpp:162-206`); the bind-mount list comes from the same table.
fn mounts(ctx: &RunCtx, bind: bool, a: &UpdatedbArgs) -> Vec<MountEntry> {
    if !bind && a.prune_fs.is_empty() {
        return Vec::new();
    }
    ctx.mounts().unwrap_or_default()
}

/// plocate's `DatabaseBuilder` constructor, which runs before the walk
/// (`database-builder.cpp:482-497`): `-o` was made absolute against the cwd with no
/// `realpath` (`conf.cpp:579-581`), its directory is cut textually after the last `/`
/// (`.` when the name has none, and the slash stays in the text otherwise), and that
/// directory is opened for writing. A directory that answers carries on; anything else is
/// `perror`'d: the path as plocate has it and the `strerror`, with no program name in front
/// of it, and `exit(1)`. `None` means carry on.
fn output_dir_error(ctx: &RunCtx, out: &std::ffi::OsStr) -> Option<String> {
    let out = std::path::Path::new(out);
    let abs = if out.as_os_str().as_encoded_bytes().starts_with(b"/") {
        out.to_path_buf()
    } else {
        ctx.cwd().join(out)
    };
    // The same textual cut plocate makes, on the raw bytes.
    let bytes = abs.as_os_str().as_encoded_bytes();
    let dir = match bytes.iter().rposition(|b| *b == b'/') {
        Some(i) => crate::platform::os_from_bytes(&bytes[..=i]),
        None => std::ffi::OsString::from("."),
    };
    let dir = PathBuf::from(dir);
    // plocate's open is `O_WRONLY | O_TMPFILE`, which creates an anonymous file in that
    // directory; where the kernel has no `O_TMPFILE` it falls back to `mkstemp` of a name
    // made from the output (`database-builder.cpp:498-505`). Either way what it learns of
    // the directory is what an exclusive create of one name inside it learns — `EACCES` for
    // a directory that is there but will not take writes, `ENOENT`/`ENOTDIR` for one that
    // is not — so that is the question gvnix asks, and `EEXIST` gives the same answer as
    // success. The probe file is taken away again: the database itself goes through
    // `snapshot::Writer`, which makes its own temp file in the same directory, and this
    // probe is the applet's whole say over where that lands.
    let mut name: Vec<u8> = vec![b'.'];
    name.extend_from_slice(
        out.file_name()
            .unwrap_or(OsStr::new("out"))
            .as_encoded_bytes(),
    );
    name.extend_from_slice(b".gvnix-probe");
    let probe = dir.join(crate::platform::os_from_bytes(&name));
    let w = WriteOpts {
        create: true,
        exclusive: true,
        ..WriteOpts::default()
    };
    match ctx.fs().open_write(&probe, w) {
        Ok(f) => {
            drop(f);
            let _ = ctx.fs().remove_file(&probe);
            None
        }
        Err(e) if e.raw_os_error() == Some(EEXIST) => None,
        Err(e) => Some(format!(
            "{}: {}",
            dir.to_string_lossy(), // lint: allow(lossy) plocate's message of a path the caller typed
            error_text(&e)
        )),
    }
}

/// plocate's `perror`-style failure and `exit(EXIT_FAILURE)`.
fn fail(io: &mut StageIo, text: &str) -> Status {
    io.err().bytes(text.as_bytes());
    Status::code(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "gvnix-updatedb-{}-{tag}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&d).unwrap();
        d
    }

    /// Runs the applet in process. The stage's cwd is the test runner's, so every `-o` in
    /// these tests is an absolute path; `cwd` is kept for the trees it names.
    fn run(cwd: &Path, args: &[&str], env: &[(&str, &str)]) -> (u8, String, String) {
        let _ = cwd;
        let out = gvnix_applet_api::testing::run_env::<crate::Updatedb>(args, &[], env);
        (
            out.code,
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    }

    /// A tree with a directory, a file, a link, a dangling link and a name that is not
    /// UTF-8, in the order §2's schema stores them.
    fn tree(d: &Path) {
        fs::create_dir_all(d.join("t/b")).unwrap();
        fs::create_dir_all(d.join("t/a")).unwrap();
        fs::write(d.join("t/b/z"), "hi").unwrap();
        fs::write(d.join("t/y"), "").unwrap();
        std::os::unix::fs::symlink("y", d.join("t/l")).unwrap();
        std::os::unix::fs::symlink("nowhere", d.join("t/d")).unwrap();
        let mut name = format!("{}/t/non-utf8-", d.display()).into_bytes();
        name.push(0xff); // a name that is not UTF-8: the walk keeps bytes, so must this
        fs::write(std::path::Path::new(&os_from_bytes(&name)), "").unwrap();
    }

    fn os_from_bytes(b: &[u8]) -> std::ffi::OsString {
        crate::platform::os_from_bytes(b)
    }

    fn paths(db: &Path) -> Vec<String> {
        let s = gvnix_applet_api::snapshot::read(db).expect("a snapshot");
        s.rows
            .iter()
            .map(|r| match &r[0] {
                gvnix_applet_api::snapshot::Cell::Text(t) => t.clone(),
                gvnix_applet_api::snapshot::Cell::Blob(b) => {
                    String::from_utf8_lossy(b).into_owned()
                }
                c => format!("{c:?}"),
            })
            .collect()
    }

    /// §2's order: the entries of a directory, sorted by name, all of them before anything
    /// below any of them; and `-U PATH` itself is not a row.
    #[test]
    fn the_rows_are_in_plocate_s_order() {
        let d = dir("order");
        tree(&d);
        let db = d.join("out.db");
        let (code, out, err) = run(
            &d,
            &[
                "-U",
                &d.join("t").display().to_string(),
                "-o",
                &db.display().to_string(),
            ],
            &[],
        );
        assert_eq!(code, 0, "stderr: {err}");
        assert_eq!(out, "");
        let got = paths(&db);
        let root = d.join("t");
        let cut = root.as_os_str().as_encoded_bytes().len();
        let rel: Vec<String> = got.iter().map(|p| p[cut..].to_string()).collect();
        assert_eq!(
            rel,
            [
                "/a",
                "/b",
                "/d",
                "/l",
                "/non-utf8-\u{fffd}", // the raw byte 0xff, shown lossily here
                "/y",
                "/b/z",
            ]
        );
        assert_eq!(got[0], format!("{}/a", root.display()));
        let _ = fs::remove_dir_all(&d);
    }

    /// `-v` says every entry once, in the order the rows go in, and nothing else (`text.rs`
    /// is why the order is the rows' and not `readdir`'s: one stream, and 04 §9.1 makes the
    /// text path answer for what the rows print). (the `paths()` helper decodes with the
    /// replacement character, so a `0xff` byte shows up as `\u{fffd}` in these tests — the
    /// file itself holds the raw byte.)
    #[test]
    fn verbose_prints_each_row_once() {
        let d = dir("verbose");
        tree(&d);
        let db = d.join("out.db");
        let (code, out, err) = run(
            &d,
            &[
                "-U",
                &d.join("t").display().to_string(),
                "-o",
                &db.display().to_string(),
                "-v",
            ],
            &[],
        );
        assert_eq!(code, 0, "stderr: {err}");
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), 7, "{lines:?}");
        let want = format!("{}/t/a", d.display());
        assert!(lines.contains(&want.as_str()), "{lines:?}");
        let _ = fs::remove_dir_all(&d);
    }

    /// §2's prune semantics: the pruned directory's own entry is stored by its parent, and
    /// its contents are not; the same for a name.
    #[test]
    fn a_prune_leaves_the_directory_itself_in_and_its_contents_out() {
        for (opt, missing) in [
            (vec!["-e", "SUB"], "/sub/inner"),
            (vec!["-n", "sub"], "/sub/inner"),
        ] {
            let d = dir("prune");
            fs::create_dir_all(d.join("t/sub")).unwrap();
            fs::write(d.join("t/sub/inner"), "").unwrap();
            fs::write(d.join("t/keep"), "").unwrap();
            let mut args: Vec<String> = vec!["-U".to_string(), d.join("t").display().to_string()];
            let sub = d.join("t/sub");
            for (k, v) in opt.iter().enumerate() {
                if *v == "SUB" {
                    args.push(sub.display().to_string());
                } else {
                    args.push((*v).to_string());
                }
                let _ = k;
            }
            let db = d.join("out.db");
            args.extend(["-o".to_string(), db.display().to_string()]);
            let refs: Vec<&str> = args.iter().map(String::as_str).collect();
            let (code, out, err) = run(&d, &refs, &[]);
            assert_eq!(code, 0, "stderr: {err}");
            let root = d.join("t");
            let cut = root.as_os_str().as_encoded_bytes().len();
            let rel: Vec<String> = paths(&db).iter().map(|p| p[cut..].to_string()).collect();
            assert!(rel.contains(&"/sub".to_string()), "{rel:?} {missing}");
            assert!(!rel.contains(&missing.to_string()), "{rel:?}");
            assert!(rel.contains(&"/keep".to_string()));
            let _ = out;
            let _ = fs::remove_dir_all(&d);
        }
    }

    /// §2: a directory the caller cannot read is not entered, and says nothing.
    #[test]
    fn an_unreadable_directory_is_passed_over_in_silence() {
        if !running_as_rootish() {
            return; // the mode below means nothing to root
        }
        let d = dir("noread");
        fs::create_dir_all(d.join("t/secret")).unwrap();
        fs::write(d.join("t/secret/x"), "").unwrap();
        fs::set_permissions(d.join("t/secret"), fs::Permissions::from_mode(0o000)).unwrap();
        let db = d.join("out.db");
        let (code, _out, err) = run(
            &d,
            &[
                "-U",
                &d.join("t").display().to_string(),
                "-o",
                &db.display().to_string(),
            ],
            &[],
        );
        assert_eq!(code, 0, "stderr: {err}");
        assert_eq!(err, "");
        let root = d.join("t");
        let cut = root.as_os_str().as_encoded_bytes().len();
        let rel: Vec<String> = paths(&db).iter().map(|p| p[cut..].to_string()).collect();
        assert!(
            rel.contains(&"/secret".to_string()),
            "the entry itself is stored"
        );
        assert!(!rel.contains(&"/secret/x".to_string()));
        fs::set_permissions(d.join("t/secret"), fs::Permissions::from_mode(0o755)).unwrap();
        let _ = fs::remove_dir_all(&d);
    }

    /// Whether this test process runs with euid 0, read from a file the process itself
    /// makes (a new file's owner is the process's euid on Linux).
    fn running_as_rootish() -> bool {
        // one name per call: tests run in parallel in one process, and a shared name let one
        // remove the file before another's metadata() (2026-12-03)
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let probe =
            std::env::temp_dir().join(format!("gvnix-updatedb-euid-{}-{n}", std::process::id()));
        std::fs::write(&probe, b"").unwrap();
        let uid = std::os::unix::fs::MetadataExt::uid(&std::fs::metadata(&probe).unwrap());
        let _ = std::fs::remove_file(&probe);
        uid == 0
    }

    /// §2's missing root, in plocate's words.
    #[test]
    fn a_root_that_is_not_there_is_an_error() {
        let d = dir("badroot");
        let (code, out, err) = run(&d, &["-U", "/nonexistent-dir", "-o", "out.db"], &[]);
        assert_eq!(code, 1);
        assert_eq!(out, "");
        assert_eq!(
            err,
            "updatedb: No such file or directory: invalid value `/nonexistent-dir' of --database-root\n"
        );
        let _ = fs::remove_dir_all(&d);
    }

    /// A root that is something other than a directory is `main`'s failed `opendir` of it, and
    /// that one answer names `.` instead of the root (`updatedb.cpp:822-826`), with no program
    /// name in front of it and no database behind it.
    #[test]
    fn a_root_that_is_a_file_is_perrored_as_dot() {
        let d = dir("fileroom");
        fs::write(d.join("file"), "").unwrap();
        let out_db = d.join("out.db");
        let (code, out, err) = run(
            &d,
            &[
                "-U",
                &d.join("file").display().to_string(),
                "-o",
                &out_db.display().to_string(),
            ],
            &[],
        );
        assert_eq!(code, 1);
        assert_eq!(out, "");
        assert_eq!(err, ".: Not a directory\n");
        assert!(!out_db.exists(), "a run that never walked writes nothing");
        let _ = fs::remove_dir_all(&d);
    }

    /// §2's default: this week's file in the caller's own place, `0600`.
    #[test]
    fn with_no_output_the_database_is_this_week_s_in_the_user_s_place() {
        let d = dir("weekly");
        fs::create_dir_all(d.join("t")).unwrap();
        fs::write(d.join("t/a"), "").unwrap();
        let home = d.join("home");
        let (code, out, err) = run(
            &d,
            &["-U", &d.join("t").display().to_string()],
            &[("GVNIX_HOME", home.to_str().unwrap())],
        );
        assert_eq!(code, 0, "stderr: {err}");
        assert_eq!(out, "");
        // the harness pins the clock to 2026-01-01, whose ISO week is 2026-W01
        let dir = home.join("locate");
        let made: Vec<String> = std::fs::read_dir(&dir)
            .expect("the week directory")
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(made.len(), 1, "{made:?}");
        assert!(made[0].ends_with(".sqlite"), "{made:?}");
        let db = dir.join(&made[0]);
        assert_eq!(
            fs::metadata(&db).unwrap().permissions().mode() & 0o777,
            0o600,
            "§2: the user's database is 0600"
        );
        let meta = gvnix_applet_api::snapshot::read_meta_only(&db).expect("meta");
        assert_eq!(meta.applet, "updatedb");
        assert_eq!(meta.schema, "gvnix.locate@1");
        assert_eq!(meta.key, vec!["path".to_string()]);
        assert_eq!(meta.rows, 1);
        assert_eq!(made[0], "2026-W01.sqlite");
        let _ = fs::remove_dir_all(&d);
    }

    /// §2's `-o`, from the side plocate decides it on: `main` opens the *directory* of the
    /// output (`database-builder.cpp:482-497`) before it walks anything, so a run whose
    /// output directory is not there ends with plocate's bare `perror` text — the absolute
    /// `-o` cut after the last `/`, the slash kept, no program name — and prints nothing
    /// even with `-v`. Measured with `cargo xtask gnu-run updatedb -- -U t -v -o
    /// nodir/out.db`; gvnix used to create the directory and carry on.
    #[test]
    fn a_missing_output_directory_is_said_before_the_walk() {
        let d = dir("outdir");
        tree(&d);
        let (code, out, err) = run(
            &d,
            &[
                "-U",
                &d.join("t").display().to_string(),
                "-v",
                "-o",
                &d.join("nodir/out.db").display().to_string(),
            ],
            &[],
        );
        assert_eq!(code, 1, "stderr: {err}");
        assert_eq!(out, "", "the walk must not have started");
        assert_eq!(
            err,
            format!("{}/nodir/: No such file or directory\n", d.display())
        );
        assert!(!d.join("nodir").exists(), "and nothing is created");
        let _ = fs::remove_dir_all(&d);
    }

    /// The cut is textual, as plocate's `path.resize(path.find_last_of('/') + 1)` is: the
    /// `..` stays in the words of the message, and an unwritable directory is the same
    /// `perror` with `EACCES` (measured against `-o /root/x.db`).
    #[test]
    fn an_unwritable_output_directory_is_said_the_same_way() {
        if gvnix_test::nix::unistd::getuid().is_root() {
            // root may write anywhere; there would be nothing to refuse
            return;
        }
        let d = dir("operm");
        tree(&d);
        fs::create_dir(d.join("ro")).unwrap();
        fs::set_permissions(d.join("ro"), fs::Permissions::from_mode(0o500)).unwrap();
        let (code, out, err) = run(
            &d,
            &[
                "-U",
                &d.join("t").display().to_string(),
                "-v",
                "-o",
                &d.join("ro/../ro/x.db").display().to_string(),
            ],
            &[],
        );
        let _ = fs::set_permissions(d.join("ro"), fs::Permissions::from_mode(0o700));
        assert_eq!(code, 1, "stderr: {err}");
        assert_eq!(out, "");
        assert_eq!(
            err,
            format!("{}/ro/../ro/: Permission denied\n", d.display())
        );
        let _ = fs::remove_dir_all(&d);
    }

    /// An empty `-o` is plocate's "not given": `conf.cpp:563-565` replaces an empty
    /// `conf_output` with its own default, so this replaces it with §2's.
    #[test]
    fn an_empty_output_name_is_the_weekly_default() {
        let d = dir("emptyo");
        tree(&d);
        let home = d.join("home");
        let (code, _out, err) = run(
            &d,
            &["-U", &d.join("t").display().to_string(), "-o", ""],
            &[("GVNIX_HOME", home.to_str().unwrap())],
        );
        assert_eq!(code, 0, "stderr: {err}");
        assert_eq!(weeks_of(&home.join("locate")), ["2026-W01.sqlite"]);
        let _ = fs::remove_dir_all(&d);
    }

    /// plocate's builder file has no name in any directory, so a
    /// run never meets the database it is writing. `-o` inside `-U` is where that shows, and
    /// this is also the check on `db::staged`'s copy of the core's staging-file name: if the
    /// core ever names it differently, the file appears in these lines and in this count.
    #[test]
    fn the_run_does_not_store_the_database_it_is_writing() {
        let d = dir("self-output");
        let t = d.join("t");
        fs::create_dir_all(t.join("sub")).unwrap();
        fs::write(t.join("a"), "").unwrap();
        fs::write(t.join("sub/b"), "").unwrap();
        let out = t.join("out.db");
        let root = t.display().to_string();
        let db = out.display().to_string();
        let (code, stdout, stderr) = run(&d, &["-U", &root, "-o", &db, "-v"], &[]);
        assert_eq!(code, 0, "{stderr}");
        let mut lines: Vec<String> = stdout.lines().map(str::to_string).collect();
        lines.sort();
        assert_eq!(
            lines,
            vec![
                format!("{root}/a"),
                format!("{root}/sub"),
                format!("{root}/sub/b"),
            ],
            "-v should print the tree, and nothing of the database it is writing"
        );
        let stored = gvnix_applet_api::snapshot::read(&out).expect("a snapshot");
        assert_eq!(stored.rows.len(), 3, "the file rows: a, sub, sub/b");
        let _ = fs::remove_dir_all(&d);
    }

    /// `-U /`: what is stored and compared has one slash, what `-v` prints has two. Every
    /// directory of `/` is left out here, so the run is short; it was not while they were
    /// compared as `//etc`.
    #[test]
    fn the_root_itself_is_indexed_with_one_slash() {
        let d = dir("root");
        let db = d.join("r.sqlite");
        let mut dirs = Vec::new();
        for e in fs::read_dir("/").expect("/").flatten() {
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                dirs.push(e.path().display().to_string());
            }
        }
        let out = db.display().to_string();
        let (code, said, err) = run(
            &d,
            &["-U", "/", "-o", &out, "-v", "--prunepaths", &dirs.join(" ")],
            &[],
        );
        assert_eq!(code, 0, "{err}");
        assert!(said.lines().any(|l| l == "//etc"), "{said}");
        assert!(said.lines().all(|l| l.matches('/').count() == 2), "{said}");
        let stored = gvnix_applet_api::snapshot::read(&db).expect("the database");
        let at = |n: &str| {
            stored
                .fields
                .iter()
                .position(|(f, _)| f == n)
                .expect("field")
        };
        let (path, depth) = (at("path"), at("depth"));
        let etc = stored.rows.iter().find(|r| {
            r[path]
                .display(stored.fields[path].1)
                .as_bytes()
                .unwrap_or_default()
                == b"/etc"
        });
        assert!(etc.is_some(), "no /etc in {} rows", stored.rows.len());
        assert_eq!(format!("{:?}", etc.expect("row")[depth]), "Int(1)");
        let _ = fs::remove_dir_all(&d);
    }

    /// The week list of a place after a run, sorted names.
    fn weeks_of(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(dir)
            .expect("the week directory")
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    }

    /// Seed older weeks so the housekeeping has something to trim. The harness pins the
    /// clock to 2026-01-01, so the run writes `2026-W01.sqlite`.
    fn seed_weeks(dir: &Path, names: &[&str]) {
        fs::create_dir_all(dir).unwrap();
        for w in names {
            let path = dir.join(format!("{w}.sqlite"));
            let db = crate::db::start(&UpdatedbArgs::default(), &path, 0).expect("week");
            db.finish().expect("week");
        }
    }

    /// §2's last sentence: a housekeeping step that fails is a warning, and the exit status
    /// stays 0 because the new database was written. An older week that cannot be read is the
    /// step that fails — with `--plain 1` it is due to be compressed.
    #[test]
    fn a_failing_housekeeping_step_is_a_warning_and_the_run_still_succeeds() {
        if running_as_rootish() {
            return; // a 0000 file opens fine for root, so there is nothing to fail
        }
        let d = dir("housekeep-warns");
        fs::create_dir_all(d.join("t")).unwrap();
        let home = d.join("home");
        let locate = home.join("locate");
        seed_weeks(&locate, &["2020-W01"]);
        fs::set_permissions(
            locate.join("2020-W01.sqlite"),
            fs::Permissions::from_mode(0o000),
        )
        .unwrap();
        let (code, _out, err) = run(
            &d,
            &["-U", &d.join("t").display().to_string(), "--plain", "1"],
            &[("GVNIX_HOME", home.to_str().unwrap())],
        );
        assert_eq!(
            code, 0,
            "the database was written, so the run succeeded: {err}"
        );
        assert!(
            err.starts_with("updatedb: warning: "),
            "the failed compression is a warning, not a refusal: {err}"
        );
        let weeks = weeks_of(&locate);
        assert!(
            weeks.contains(&"2026-W01.sqlite".to_string()),
            "the week's own database is there: {weeks:?}"
        );
        assert!(
            weeks.contains(&"2020-W01.sqlite".to_string()),
            "the week it could not compress is untouched: {weeks:?}"
        );
        let _ = fs::remove_dir_all(&d);
    }

    /// §2's `updatedb-keep`: `--keep 2` with older weeks around leaves two, the oldest
    /// deleted, the newest two plain (`--plain` defaults to 2).
    #[test]
    fn keep_trims_the_week_list() {
        let d = dir("keep");
        fs::create_dir_all(d.join("t")).unwrap();
        let home = d.join("home");
        let locate = home.join("locate");
        seed_weeks(&locate, &["2020-W01", "2020-W02", "2020-W03"]);
        let (code, _out, err) = run(
            &d,
            &[
                "-U",
                &d.join("t").display().to_string(),
                "--keep",
                "2",
                "--plain",
                "2",
            ],
            &[("GVNIX_HOME", home.to_str().unwrap())],
        );
        assert_eq!(code, 0, "stderr: {err}");
        assert_eq!(weeks_of(&locate), ["2020-W03.sqlite", "2026-W01.sqlite"]);
        let _ = fs::remove_dir_all(&d);
    }

    /// §2's `updatedb-compress`: with defaults and three older weeks, the new week and the
    /// newest old one stay plain and the other two become `.sqlite.zst`.
    #[test]
    fn the_older_kept_weeks_are_compressed() {
        let d = dir("compress");
        fs::create_dir_all(d.join("t")).unwrap();
        let home = d.join("home");
        let locate = home.join("locate");
        seed_weeks(&locate, &["2020-W01", "2020-W02", "2020-W03"]);
        let (code, _out, err) = run(
            &d,
            &["-U", &d.join("t").display().to_string()],
            &[("GVNIX_HOME", home.to_str().unwrap())],
        );
        assert_eq!(code, 0, "stderr: {err}");
        assert_eq!(
            weeks_of(&locate),
            [
                "2020-W01.sqlite.zst",
                "2020-W02.sqlite.zst",
                "2020-W03.sqlite",
                "2026-W01.sqlite",
            ]
        );
        let _ = fs::remove_dir_all(&d);
    }

    /// §2's `updatedb-plain`: `--plain 0` compresses every week including the new one;
    /// `--plain 5 --keep 3` keeps three weeks, all plain.
    #[test]
    fn plain_moves_the_line_between_plain_and_compressed() {
        let d = dir("plain0");
        fs::create_dir_all(d.join("t")).unwrap();
        let home = d.join("home");
        let locate = home.join("locate");
        seed_weeks(&locate, &["2020-W01"]);
        let (code, _out, err) = run(
            &d,
            &[
                "-U",
                &d.join("t").display().to_string(),
                "--keep",
                "2",
                "--plain",
                "0",
            ],
            &[("GVNIX_HOME", home.to_str().unwrap())],
        );
        assert_eq!(code, 0, "stderr: {err}");
        assert_eq!(
            weeks_of(&locate),
            ["2020-W01.sqlite.zst", "2026-W01.sqlite.zst"]
        );
        let _ = fs::remove_dir_all(&d);

        let d = dir("plain5");
        fs::create_dir_all(d.join("t")).unwrap();
        let home = d.join("home");
        let locate = home.join("locate");
        seed_weeks(&locate, &["2020-W01", "2020-W02", "2020-W03"]);
        let (code, _out, err) = run(
            &d,
            &[
                "-U",
                &d.join("t").display().to_string(),
                "--keep",
                "3",
                "--plain",
                "5",
            ],
            &[("GVNIX_HOME", home.to_str().unwrap())],
        );
        assert_eq!(code, 0, "stderr: {err}");
        assert_eq!(
            weeks_of(&locate),
            ["2020-W02.sqlite", "2020-W03.sqlite", "2026-W01.sqlite"]
        );
        let _ = fs::remove_dir_all(&d);
    }

    /// §2's "walk as the invoking user": nothing here changed a uid, and the file the run
    /// made belongs to the caller, not to root or to `locate`.
    #[test]
    fn the_run_keeps_the_caller_s_identity() {
        let d = dir("identity");
        fs::create_dir_all(d.join("t")).unwrap();
        let mine = d.join("mine");
        fs::write(&mine, b"").unwrap();
        let db = d.join("out.db");
        let (code, _o, err) = run(
            &d,
            &[
                "-U",
                &d.join("t").display().to_string(),
                "-o",
                &db.display().to_string(),
            ],
            &[],
        );
        assert_eq!(code, 0, "stderr: {err}");
        let owner = |p: &Path| std::os::unix::fs::MetadataExt::uid(&fs::metadata(p).unwrap());
        assert_eq!(owner(&db), owner(&mine), "the file belongs to the caller");
        let _ = fs::remove_dir_all(&d);
    }

    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;
}
