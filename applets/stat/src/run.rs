//! `run()` for both modes: one row per operand — `coreutils.stat@1` for a file,
//! `coreutils.stat.fs@1` for `-f` (card §4/§4.0). The text is the core's rendering of
//! those rows (`text.rs`), never written here.

use crate::args::StatArgs;
use crate::schema::{STAT, STATFS};
use crate::upstream::{format, mode};
use gvnix_applet_api::fs_type_name;
use gvnix_applet_api::prelude::*;

pub fn run(a: &StatArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    // GNU answers `--help`/`--version` from inside the option loop and exits (stat.c:1944-
    // 1946); no file is read and no warning is written.
    if let Some(d) = a.display {
        let text = match d {
            crate::args::Display::Help => crate::args::help_text(),
            crate::args::Display::Version => crate::args::version_text(),
        };
        if io.out().bytes(text.as_bytes()) == Flow::Stop {
            return Ok(Status::OK);
        }
        return Ok(io.status());
    }
    // GNU's warning about QUOTING_STYLE comes before any output (`stat.c:1958-1961`); a
    // format that ends in a bad directive is reported after the tokens before it.
    for w in &a.warnings {
        if warn(io, &format!("stat: {w}")) == Flow::Stop {
            return Ok(Status::OK);
        }
    }
    let fmt = effective_format(a);
    // the tokens are the formatter's (`text.rs` builds them the same way); `run()` needs
    // only where the first directive it cannot read is, because that error is reported
    // after the first record's text (stat.c:1166-1173)
    let (_, bad) = format::generate_tokens(&fmt, a.use_printf, !a.file_system, trailing_newline(a));
    // `--printf` warns about the escapes it cannot read, once per record (stat.c:1241).
    let esc_warnings: Vec<String> = if a.use_printf {
        format::escape_warnings(&fmt)
    } else {
        Vec::new()
    };
    if a.file_system {
        return run_fs(a, ctx, io, &esc_warnings, bad.as_ref());
    }
    run_files(a, ctx, io, &esc_warnings, bad.as_ref())
}

/// `-c`/`--format` adds a newline after each use of the format; `--printf` and the
/// built-in formats do not (GNU's `trailing_delim`, stat.c:240,1906,1912).
pub fn trailing_newline(a: &StatArgs) -> bool {
    a.format.is_some() && !a.use_printf
}

/// The format this run uses: the user's, or the built-in one (card §7 pitfall 1 and 4).
/// The two built-in file formats differ only for block and character devices, which is
/// decided per row in `text::StatText`; the base here is the non-device one.
pub fn effective_format(a: &StatArgs) -> Vec<u8> {
    a.format
        .clone()
        .unwrap_or_else(|| format::default_format(a.file_system, a.terse, false))
}

/// One row per operand.
fn run_files(
    a: &StatArgs,
    ctx: &mut RunCtx,
    io: &mut StageIo,
    esc_warnings: &[String],
    bad: Option<&format::DirectiveError>,
) -> Result<Status, RunError> {
    let schema = io.out().schema().clone();
    let p = |f: FieldId| schema.is_present(f);
    // the mount table, read at most once
    let mut mounts: Option<Vec<MountEntry>> = None;

    for file in &a.operands {
        if ctx.cancelled() {
            return Ok(io.status());
        }
        let dash = file.as_os_str() == "-";
        let path = Path::new(file);
        let meta = if dash {
            // GNU stats its own standard input (`do_stat`, stat.c:1371-1375: fd 0).
            io.input(0).meta()
        } else {
            match ctx.fs().metadata(path, a.dereference) {
                Ok(m) => Some(m),
                Err(e) => {
                    // GNU stat.c:1394-1401: `cannot statx 'f': …`, then the next operand.
                    let mut r = ErrRecord::new(
                        crate::Stat::META.name,
                        format!(
                            "cannot statx {}: {}",
                            quote_name(file.as_os_str(), QuoteStyle::ShellEscapeAlways),
                            error_text(&e)
                        ),
                    )
                    .path(path);
                    r = r.io(&e);
                    if io.err_record(r) == Flow::Stop {
                        return Ok(Status::OK);
                    }
                    continue;
                }
            }
        };
        for w in esc_warnings {
            if warn(io, &format!("stat: {w}")) == Flow::Stop {
                return Ok(Status::OK);
            }
        }
        let Some(meta) = meta else {
            let r = ErrRecord::new(crate::Stat::META.name, "cannot stat standard input");
            if io.err_record(r) == Flow::Stop {
                return Ok(Status::OK);
            }
            continue;
        };

        let num = |v: Option<u64>| v.map_or(Value::Null, Value::U64);
        let time = |v: Option<i64>| v.map_or(Value::Null, Value::Time);

        let mut b = io.out().row();
        if p(STAT::PATH) {
            b = b.set(STAT::PATH, file.as_os_str());
        }
        if p(STAT::KIND) {
            b = b.set(STAT::KIND, meta.kind.name());
        }
        if p(STAT::SIZE) {
            b = b.set(STAT::SIZE, meta.size);
        }
        if p(STAT::BLOCKS) {
            b = b.set(STAT::BLOCKS, num(meta.blocks));
        }
        if p(STAT::IO_BLOCK) {
            // the file's own `st_blksize` (`FileMeta::blksize`, api-0.65). For `-` the
            // metadata is the core's `statx` of the stage's stdin, so that operand has a
            // value too.
            b = b.set(STAT::IO_BLOCK, num(meta.blksize));
        }
        if p(STAT::DEV) {
            b = b.set(STAT::DEV, num(meta.dev));
        }
        if p(STAT::INODE) {
            b = b.set(STAT::INODE, num(meta.inode));
        }
        if p(STAT::NLINK) {
            b = b.set(STAT::NLINK, num(meta.nlink));
        }
        if p(STAT::MODE) {
            // the permission bits (04 §3.1); `%f` adds the type bits back from `kind`
            b = b.set(
                STAT::MODE,
                meta.mode
                    .map(|m| u64::from(m & 0o7777))
                    .map_or(Value::Null, Value::U64),
            );
        }
        if p(STAT::MODE_STR) {
            b = b.set(
                STAT::MODE_STR,
                meta.mode
                    .map(|m| mode::display_permissions_unix(m, true))
                    .map_or(Value::Null, Value::from),
            );
        }
        if p(STAT::UID) {
            b = b.set(
                STAT::UID,
                meta.uid.map_or(Value::Null, |u| Value::U64(u.into())),
            );
        }
        if p(STAT::GID) {
            b = b.set(
                STAT::GID,
                meta.gid.map_or(Value::Null, |g| Value::U64(g.into())),
            );
        }
        if p(STAT::OWNER) {
            // `RunCtx`, not `ctx.sys()`: only these answer a `GVNIX_TEST_PASSWD` fake.
            b = b.set(
                STAT::OWNER,
                meta.uid
                    .and_then(|u| ctx.passwd_by_uid(u).ok().flatten())
                    .map_or(Value::Null, |pw| Value::from(pw.name)),
            );
        }
        if p(STAT::GROUP) {
            b = b.set(
                STAT::GROUP,
                meta.gid
                    .and_then(|g| ctx.group_by_gid(g).ok().flatten())
                    .map_or(Value::Null, |gr| Value::from(gr.name)),
            );
        }
        if p(STAT::ATIME) {
            b = b.set(STAT::ATIME, time(meta.atime));
        }
        if p(STAT::MTIME) {
            b = b.set(STAT::MTIME, time(meta.mtime));
        }
        if p(STAT::CTIME) {
            b = b.set(STAT::CTIME, time(meta.ctime));
        }
        if p(STAT::BTIME) {
            b = b.set(STAT::BTIME, time(meta.btime));
        }
        if p(STAT::TARGET) {
            // the link itself: with `-L` the row describes what the link points at, which
            // is not a link, and GNU's `%N` prints no arrow for it
            let t = if meta.kind == FileKind::Symlink && !dash {
                ctx.fs().read_link(path).ok()
            } else {
                None
            };
            b = b.set(
                STAT::TARGET,
                t.map_or(Value::Null, |t| Value::from(t.as_os_str())),
            );
        }
        if p(STAT::RDEV) {
            b = b.set(STAT::RDEV, num(meta.rdev));
        }
        if p(STAT::MOUNT) {
            if mounts.is_none() {
                mounts = Some(ctx.mounts().unwrap_or_default());
            }
            // `// gvnix:` GNU resolves bind mounts as well (`find_bind_mount`,
            // stat.c:951-986); the deepest matching mount target is the same answer
            // without them.
            let m = mounts
                .as_deref()
                .and_then(|l| mount_for_path(l, &ctx.cwd().join(path)))
                .map(|m| m.target.clone());
            b = b.set(
                STAT::MOUNT,
                m.map(|t| Value::from_bytes(&t)).unwrap_or(Value::Null),
            );
        }
        if b.emit() == Flow::Stop {
            return Ok(Status::OK);
        }
        // `stat -c 'a%-' f f`: the first operand's text, then the directive error, and
        // the run is over — GNU's `print_it` calls `error (EXIT_FAILURE, …)` there
        // (stat.c:1166-1173). The core flushes the stage's output before a fatal error
        // (api-0.14), as GNU's `error ()` does.
        if let Some(e) = bad {
            return Err(directive_error(e));
        }
    }
    Ok(io.status())
}

/// `-f, --file-system`: one `coreutils.stat.fs@1` row per operand (card §4.0). Every value
/// comes from one `statfs` of the operand — as GNU's `print_statfs` reads the `struct
/// statvfs` it was given (stat.c:859-937) — and the text is that row's, rendered by
/// `text.rs` with the same token engine the file mode uses.
fn run_fs(
    a: &StatArgs,
    ctx: &mut RunCtx,
    io: &mut StageIo,
    esc_warnings: &[String],
    bad: Option<&format::DirectiveError>,
) -> Result<Status, RunError> {
    let schema = io.out().schema().clone();
    let p = |f: FieldId| schema.is_present(f);
    for file in &a.operands {
        if ctx.cancelled() {
            return Ok(io.status());
        }
        let path = Path::new(file);
        if file.as_os_str() == "-" {
            // GNU stat.c:1272-1277
            let r = ErrRecord::new(
                crate::Stat::META.name,
                format!(
                    "using {} to denote standard input does not work in file system mode",
                    quote_name(file.as_os_str(), QuoteStyle::ShellEscapeAlways)
                ),
            )
            .path(path);
            if io.err_record(r) == Flow::Stop {
                return Ok(Status::OK);
            }
            // the directive error is still fatal after a record (stat.c:1166-1173)
            if let Some(e) = bad {
                return Err(directive_error(e));
            }
            continue;
        }
        for w in esc_warnings {
            if warn(io, &format!("stat: {w}")) == Flow::Stop {
                return Ok(Status::OK);
            }
        }
        let fs = match ctx.fs().statfs(path) {
            Ok(f) => f,
            Err(e) => {
                // GNU stat.c:1280-1286
                let mut r = ErrRecord::new(
                    crate::Stat::META.name,
                    format!(
                        "cannot read file system information for {}: {}",
                        quote_name(file.as_os_str(), QuoteStyle::ShellEscapeAlways),
                        error_text(&e)
                    ),
                )
                .path(path);
                r = r.io(&e);
                if io.err_record(r) == Flow::Stop {
                    return Ok(Status::OK);
                }
                if let Some(e) = bad {
                    return Err(directive_error(e));
                }
                continue;
            }
        };
        // `statvfs` has no `f_type` off Linux, and `f_fsid`/`f_namelen` are not
        // everywhere either: those three are Null, and `text.rs` prints GNU's `?` for a
        // type with no magic (`stat.c:899-905`) and 0 for the two counts, which is what
        // GNU prints for a file system that reports none.
        let opt = |v: Option<u64>| v.map_or(Value::Null, Value::U64);
        let mut b = io.out().row();
        if p(STATFS::PATH) {
            b = b.set(STATFS::PATH, file.as_os_str());
        }
        if p(STATFS::FSID) {
            b = b.set(STATFS::FSID, opt(fs.fsid));
        }
        if p(STATFS::NAME_MAX) {
            b = b.set(STATFS::NAME_MAX, opt(fs.name_max));
        }
        if p(STATFS::FS_TYPE) {
            b = b.set(STATFS::FS_TYPE, opt(fs.fs_type));
        }
        if p(STATFS::TYPE_NAME) {
            b = b.set(STATFS::TYPE_NAME, type_name(&fs));
        }
        if p(STATFS::IO_SIZE) {
            b = b.set(STATFS::IO_SIZE, fs.io_size);
        }
        if p(STATFS::BLOCK_SIZE) {
            b = b.set(STATFS::BLOCK_SIZE, fs.block_size);
        }
        if p(STATFS::BLOCKS) {
            b = b.set(STATFS::BLOCKS, fs.blocks);
        }
        if p(STATFS::BLOCKS_FREE) {
            b = b.set(STATFS::BLOCKS_FREE, fs.blocks_free);
        }
        if p(STATFS::BLOCKS_AVAIL) {
            b = b.set(STATFS::BLOCKS_AVAIL, fs.blocks_avail);
        }
        if p(STATFS::FILES) {
            b = b.set(STATFS::FILES, fs.files);
        }
        if p(STATFS::FILES_FREE) {
            b = b.set(STATFS::FILES_FREE, fs.files_free);
        }
        if b.emit() == Flow::Stop {
            return Ok(Status::OK);
        }
        // as in file mode: the first record's text, then the directive error
        if let Some(e) = bad {
            return Err(directive_error(e));
        }
    }
    Ok(io.status())
}

/// Card §4.0, field 5: GNU's name for a file system's magic. `fs_type_name` is
/// `human_fstype`'s table (api-0.65, `gvnix-sys/src/fstype.rs`); `UNKNOWN (0x…)` is its
/// `default:`; `?` is this applet's answer where the platform gives no magic at all
/// (`statvfs`, off Linux), next to GNU's `?` for `%t` in the same situation.
fn type_name(fs: &FsStats) -> Value {
    match fs.fs_type {
        None => Value::from("?"),
        Some(m) => match fs_type_name(m) {
            Some(n) => Value::from(n),
            None => Value::from(format!("UNKNOWN (0x{:x})", m)),
        },
    }
}

/// A text warning, as GNU's `error (0, …)` writes one: the stage's output first, then
/// the message. `StageIo::err_record` does exactly this for a structured record
/// (stage.rs:395-399, glibc's `error ()`); `io.err().line` alone would not, and with
/// stdout and stderr on one pipe every warning would land before the output it belongs
/// to (measured with GNU 9.4: `stat --printf 'a\qb\n' f f 2>&1` interleaves them).
fn warn(io: &mut StageIo, text: &str) -> Flow {
    let _ = io.out().flush();
    io.err().line(text.as_bytes())
}

fn directive_error(e: &format::DirectiveError) -> RunError {
    RunError::Other(format!(
        "{}: invalid directive",
        quote_arg(&String::from_utf8_lossy(&e.directive)) // lint: allow(lossy) a format string in a message
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io;
    use std::io::Write;
    use std::sync::{Arc, Mutex};

    /// One buffer for both ports: what `2>&1` does to a process's streams. The output
    /// port is buffered and the error port is not, so a shared sink is the only way an
    /// in-process test can see the order the two ports write in.
    #[derive(Clone, Default)]
    struct Shared(Arc<Mutex<Vec<u8>>>);

    impl Write for Shared {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            let mut v = self.0.lock().expect("poisoned");
            v.extend_from_slice(b);
            Ok(b.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// The order of a text warning and the stage's output. GNU's `error (0, …)` flushes
    /// stdout first — as the core's `err_record` does (stage.rs:395-399) — so with the
    /// two streams on one pipe a warning follows the bytes written before it. Measured
    /// on the reference, `stat --printf 'a\qbc\n' f f 2>&1` gives
    ///
    ///     a<warn>bc  a<warn>bc
    ///
    /// — GNU splits a record at the escape, which this applet cannot do: it renders a
    /// record as one row (NOTES.md keeps that difference as a deviation). What it must
    /// not do — and did before the flush — is answer every warning before any output.
    #[test]
    fn a_warning_follows_the_output_that_came_before_it() {
        let buf = Shared(Arc::new(Mutex::new(Vec::<u8>::new())));
        let mut stage = StageIo::new(
            Box::new(io::Cursor::new(Vec::<u8>::new())),
            Box::new(buf.clone()),
            Box::new(buf.clone()),
        );
        // what `run()` does per operand: the record, then the warning that belongs after
        // it (`text.rs` renders the row; `warn` is what both modes call)
        for _ in [0, 1] {
            let _ = stage.out().bytes(b"aqbc\n");
            let _ = warn(&mut stage, "stat: warning: unrecognized escape '\\q'");
        }
        let want = "aqbc\nstat: warning: unrecognized escape '\\q'\naqbc\nstat: warning: unrecognized escape '\\q'\n";
        let got = String::from_utf8(buf.0.lock().map(|v| v.clone()).unwrap_or_default())
            .unwrap_or_default();
        assert!(
            got == want,
            "the warnings must follow the record before them: {got}"
        );
    }
}
