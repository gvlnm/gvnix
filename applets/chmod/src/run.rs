use gvnix_applet_api::prelude::*;
use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};

use crate::args::ChmodArgs;
use crate::schema::CHMOD;

// errno numbers as the pinned reference has them (asm-generic/errno.h on Linux), so that
// `error_text` prints the system's message (04 §7).
const ENOENT: i32 = 2;

// Mode bits, as GNU's `lib/stat-macros.h` names them.
const S_ISUID: u32 = 0o4000;
const S_ISGID: u32 = 0o2000;
const S_ISVTX: u32 = 0o1000;
/// Every bit `chmod` may change (`lib/stat-macros.h:19`, `CHMOD_MODE_BITS`).
const CHMOD_MODE_BITS: u32 = 0o7777;

/// What happened to one file for which a `chmod` was attempted: two of the five values
/// of GNU's `enum` inside `struct change_status` (`src/chmod.c:44-53`). The other three
/// never reach `change()`: `CH_NO_STAT` (the stat failed) and `CH_NOT_APPLIED` (a
/// symbolic link met while walking) are reported by `stat_failed` and `walk_handle` with
/// null mode fields, and `CH_FAILED` (the `chmod(2)` itself failed) is reported straight
/// from the `Err` arm — it is never a value carried into the note, because the surprise
/// diagnosis that also fails a run does so after the note is printed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Change {
    /// `chmod` ran and the bits are what they were.
    NoChangeRequested,
    /// `chmod` ran and the bits changed.
    Succeeded,
}

/// `chmod`: change the mode of each FILE, walking with `-R`, exactly as GNU's
/// `process_file`/`process_files` do (`src/chmod.c:200-380`) with
/// `FTS_COMFOLLOW | FTS_PHYSICAL` (`chmod.c:571-573`):
///
/// * an operand named on the command line is statted **through** a symbolic link, so
///   `chmod 755 l` changes what `l` points at and says so under `l`'s name;
/// * a symbolic link met inside a `-R` tree is left alone (pitfall 2 in the card);
/// * the walk is depth-first in the order the file system lists the entries, and every
///   name is spelled from the operand as the user wrote it, because that is the name
///   GNU's `fts_path` prints.
struct Walker<'a> {
    a: &'a ChmodArgs,
    ctx: &'a mut RunCtx,
    io: &'a mut StageIo,
    /// The run's umask: a mode clause with no `ugoa` is applied through it (card §7.1).
    umask: u32,
    /// `--reference=RFILE`: those bits, instead of a mode specification (`chmod.c:540-544`).
    fmode: Option<u32>,
    /// The `(dev, ino)` of `/`, with `-R --preserve-root` (`lib/root-dev-ino.h`).
    root: Option<(u64, u64)>,
    /// GNU's `ok`: false as soon as one file failed.
    ok: bool,
}

pub fn run(a: &ChmodArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    let umask = ctx.sys().umask();
    let mut w = Walker {
        a,
        ctx,
        io,
        umask,
        fmode: None,
        root: None,
        ok: true,
    };

    // `--reference` is read before anything else (`chmod.c:540-544`): a failure there is
    // `error (EXIT_FAILURE, errno, "failed to get attributes of %s")` — one line, no
    // "Try" line, and no file is touched.
    if let Some(r) = &a.reference {
        let p = Path::new(r);
        match w.ctx.fs().metadata(p, true) {
            // RFILE is always dereferenced (its `--help` says so; measured with a
            // symbolic link: the target's mode is taken).
            Ok(m) => w.fmode = Some(m.mode.unwrap_or(0) & CHMOD_MODE_BITS),
            Err(e) => {
                w.record(p, "failed to get attributes of", Some(&e), true);
                return Ok(Status::code(1));
            }
        }
    }

    // `-R --preserve-root` looks `/` up once (`chmod.c:560-565`).
    if a.recursive && a.preserve_root {
        match w.ctx.fs().metadata(Path::new("/"), true) {
            Ok(m) => w.root = m.identity(),
            Err(e) => {
                w.record(
                    Path::new("/"),
                    "failed to get attributes of",
                    Some(&e),
                    true,
                );
                return Ok(Status::code(1));
            }
        }
    }

    for op in &a.operands {
        if w.ctx.cancelled() {
            return Ok(Status::cancelled());
        }
        // `fts_open` keeps the operand as spelled, except that a run of trailing
        // slashes becomes a single one (measured: `chmod -R -v 755 d//` reports `d/`).
        let name = fts_name(op.as_os_str());
        if op.as_encoded_bytes().is_empty() {
            // `fts_open` answers ENOENT for an empty name (`if ((len = strlen (p)) == 0)
            // { errno = ENOENT; return NULL; })`, and the reference reports
            // `cannot access ’’: No such file or directory` (measured).
            let e = io::Error::from_raw_os_error(ENOENT);
            if w.stat_failed(&name, &e)? == Flow::Stop {
                break;
            }
            continue;
        }
        if w.process(&name, true)? == Flow::Stop {
            break;
        }
    }
    if !w.ok {
        w.io.set_failed(1);
    }
    Ok(w.io.status())
}

impl Walker<'_> {
    /// One file, as `process_file` does it for an `fts` entry: report the stat, refuse
    /// `/`, `chmod`, report, then (with `-R`) walk a directory.
    fn process(&mut self, path: &Path, top: bool) -> Result<Flow, RunError> {
        match self.ctx.fs().metadata(path, top) {
            Ok(m) => {
                if self.is_root(&m) {
                    return Ok(self.refuse_root(path));
                }
                let flow = self.change(path, &m, None)?;
                if flow == Flow::Stop {
                    return Ok(Flow::Stop);
                }
                if self.a.recursive && m.kind == FileKind::Dir {
                    return self.walk(path, top);
                }
                Ok(Flow::Continue)
            }
            Err(e) => self.stat_failed(path, &e),
        }
    }

    /// `FTS_NS` and `FTS_SLNONE` (`chmod.c:222-249`): a symbolic link whose target is
    /// missing has its own message — only when the stat said `ENOENT`, which is how the
    /// reference tells a dangling link from a link loop (measured: `chmod 755 l1` with
    /// `l1 → l2 → l1` is `cannot access 'l1': Too many levels of symbolic links`).
    /// Anything else is the stat's errno. Both end with the `CH_NO_STAT` line under `-v`,
    /// and both fail the run.
    fn stat_failed(&mut self, path: &Path, e: &io::Error) -> Result<Flow, RunError> {
        let dangling = e.raw_os_error() == Some(ENOENT)
            && self
                .ctx
                .fs()
                .metadata(path, false)
                .is_ok_and(|l| l.kind == FileKind::Symlink);
        if dangling {
            // `error (0, 0, …)`: no errno (`chmod.c:247-249`).
            self.record(path, "cannot operate on dangling symlink", None, false);
        } else {
            self.record(path, "cannot access", Some(e), false);
        }
        self.ok = false;
        Ok(self.report(path, None, None, None))
    }

    /// `FTS_DNR`: a directory the walk could not open (`chmod.c:245-249`, the errno
    /// comes from `fts_build`). The directory itself has already been chmodded and
    /// reported, so this is a separate visit of the same name.
    fn dir_unreadable(&mut self, path: &Path, e: &io::Error) -> Flow {
        self.record(path, "cannot read directory", Some(e), false);
        self.ok = false;
        self.report(path, None, None, None)
    }

    /// `chmodat(fts->fts_cwd_fd, file, new_mode)` (`chmod.c:317-326`): always the call,
    /// even when the bits are the same — a call that would do nothing can still fail,
    /// and GNU reports that.
    ///
    /// `at` says how this file is reached. Everything the *walk* found goes through its
    /// parent's handle (`DirHandle::set_mode_at`, api-0.55): the name is resolved relative
    /// to an open descriptor and never through a symbolic link, so a directory renamed and
    /// replaced by a link while the walk runs cannot send a later `chmod` out of the tree.
    /// `None` is an operand named on the command line, and only that one is changed by path,
    /// because `FTS_COMFOLLOW` follows a link there (`chmod-symlink-operand`). `path` is the
    /// display spelling in both cases — the name the reference prints (pitfall 5).
    fn change(
        &mut self,
        path: &Path,
        m: &FileMeta,
        at: Option<(&DirHandle, &OsStr)>,
    ) -> Result<Flow, RunError> {
        let full = m.mode.unwrap_or(0);
        let old = full & CHMOD_MODE_BITS;
        let new = self.requested(full)?;
        let set = match at {
            Some((h, name)) => h.set_mode_at(name, new),
            None => self.ctx.fs().set_mode(path, new, true),
        };
        match set {
            Ok(()) => {
                // GNU's `ok` for this file, until proven otherwise.
                let mut changed = (old ^ new) & CHMOD_MODE_BITS != 0;
                if self.a.verbose || self.a.changes {
                    // `mode_changed` (`chmod.c:120-145`): a new mode with unusual bits
                    // is read back, because the system may have cleared them. The value
                    // printed stays the one that was asked for (`ch->new_mode`); only
                    // the yes/no answer comes from the new stat. And the extra stat is
                    // done only while reporting, so a plain `-R` run costs one per file.
                    if new & (S_ISUID | S_ISGID | S_ISVTX) != 0 {
                        // The same route back: an entry through the handle that listed it,
                        // an operand by path. (`follow == false` is not a difference here:
                        // the walk leaves symbolic links alone, so this name is not one.)
                        let read_back = match at {
                            Some((h, name)) => h.metadata_at(name, false),
                            None => self.ctx.fs().metadata(path, true),
                        };
                        match read_back {
                            Ok(m2) => {
                                let got = m2.mode.unwrap_or(0) & CHMOD_MODE_BITS;
                                changed = (old ^ got) & CHMOD_MODE_BITS != 0;
                            }
                            Err(e) => {
                                self.record(path, "getting new attributes of", Some(&e), false);
                                changed = false;
                            }
                        }
                    }
                }
                let st = if changed {
                    Change::Succeeded
                } else {
                    Change::NoChangeRequested
                };
                // The note comes first, and from *this* status. `process_file` calls
                // `describe_change` (`chmod.c:291-300`) before the surprise diagnosis
                // (`chmod.c:302-324`), and the diagnosis only sets `ch.status = CH_FAILED`
                // afterwards — which changes the run's exit status
                // (`return CH_NOT_APPLIED <= ch.status`, with `CH_FAILED < CH_NOT_APPLIED`
                // in `chmod.c:41-54`), never the line already printed. Doing it the other
                // way round turns `mode of 'f' changed from 0666 … to 0466 …` into
                // `failed to change mode of …`, which is the line for a `chmod(2)` that
                // returned an error.
                let flow = self.report(path, Some(old), Some(new), Some(st == Change::Succeeded));
                // The umask surprise, `chmod.c:302-324`: a mode written as an option
                // (`chmod -w f`) is umask-relative, and GNU says when the umask kept a
                // bit the mode asked to remove. It runs only when the `chmod` succeeded
                // (`CH_NO_CHANGE_REQUESTED <= ch.status`), and it fails the run.
                if (st == Change::Succeeded || st == Change::NoChangeRequested)
                    && self.a.diagnose_surprises
                {
                    let naive = self.requested_at(full, 0)?;
                    if umask_surprise(new, naive) {
                        let msg = new_permissions_message(path, new, naive);
                        self.io
                            .err_record(ErrRecord::new(crate::Chmod::META.name, msg));
                        self.ok = false;
                    }
                }
                Ok(flow)
            }
            Err(e) => {
                self.record(path, "changing permissions of", Some(&e), false);
                self.ok = false;
                Ok(self.report(path, Some(old), Some(new), None))
            }
        }
    }

    /// The mode this invocation asks for, from `--reference` or from the specification
    /// applied to this file's own `st_mode` — its type bits included, because that is
    /// what `X` and the directory setuid rule look at (card §7.3, gnulib
    /// `mode_adjust`).
    fn requested(&self, full_mode: u32) -> Result<u32, RunError> {
        self.requested_at(full_mode, self.umask)
    }

    fn requested_at(&self, full_mode: u32, umask: u32) -> Result<u32, RunError> {
        if let Some(m) = self.fmode {
            return Ok(m);
        }
        let spec = self.a.mode.as_deref().unwrap_or("");
        parse_gnu_mode(spec, full_mode, umask)
            .map(|m| m & CHMOD_MODE_BITS)
            // `parse()` compiled the same specification already; nothing can make it
            // fail here.
            .map_err(|_| {
                RunError::Other(format!(
                    "invalid mode: {}",
                    quote_name(OsStr::new(spec), QuoteStyle::Locale)
                ))
            })
    }

    /// The entries of a directory, in the order the file system returns them: GNU's
    /// `fts` visits them in that order and the reference output depends on it
    /// (measured: `chmod -R -v 755 d` lists `d`'s entries in `readdir` order).
    fn walk(&mut self, dir: &Path, follow: bool) -> Result<Flow, RunError> {
        let h = match self.ctx.fs().open_dir(dir, follow) {
            Ok(h) => h,
            Err(e) => return Ok(self.dir_unreadable(dir, &e)),
        };
        self.walk_handle(&h, dir)
    }

    fn walk_handle(&mut self, h: &DirHandle, dir: &Path) -> Result<Flow, RunError> {
        // The listing, every mode change and the read-back stat all go through this handle:
        // a name is resolved relative to the open descriptor, so the walk cannot be sent out
        // of the tree it entered (`DirHandle::entries` and `set_mode_at`, api-0.55). A walk
        // that chmodded by path was: with `t/a` renamed aside and a link `t/a -> ../victim`
        // put in its place while `chmod -R a+rwx t` ran, 8,362 of the victim's 20,000 files
        // got mode 777 and GNU changed none (the review's `chmod-review/race.sh`; measured
        // again below, at this tip, with `victim files changed 0/20000`). Only an operand is
        // reached by path, because GNU follows the link given on the command line.
        // Listing through the descriptor is also the reference's shape for a directory it may
        // read but not search: the entries are named and only their stat fails, so
        // `chmod -R o=r d` says `cannot access 'd/no-x/y'`, not `cannot read directory
        // 'd/no-x'` (golden `chmod-err-permission`). A directory the run itself has just
        // blinded is a different case, and the reference gets it the same way we do: its
        // descriptor was opened after the `chmod`, so the *open* is what fails, and both
        // print `cannot read directory 'd'` (golden `chmod-err-blinded-directory`, recorded
        // from the reference at this tip).
        let (entries, err) = h.entries();
        if let Some(e) = err {
            // `FTS_ERR` (`chmod.c:239-242`): the name alone with its errno.
            let msg = format!("{}: {}", quote_path(dir), error_text(&e));
            if !self.a.silent {
                self.io.err_record(
                    ErrRecord::new(crate::Chmod::META.name, msg)
                        .path(dir)
                        .io(&e),
                );
            }
            self.ok = false;
        }
        for en in entries {
            if self.ctx.cancelled() {
                return Ok(Flow::Stop);
            }
            let name = en.name;
            let full = dir.join(&name);
            match h.metadata_at(&name, false) {
                Err(e) => {
                    if self.stat_failed(&full, &e)? == Flow::Stop {
                        return Ok(Flow::Stop);
                    }
                }
                // A symbolic link inside the tree is left alone: `chmod(2)` would
                // follow it and its target can be outside the tree (card §7.2).
                Ok(m) if m.kind == FileKind::Symlink => {
                    if self.report(&full, None, None, Some(false)) == Flow::Stop {
                        return Ok(Flow::Stop);
                    }
                }
                Ok(m) => {
                    if self.is_root(&m) {
                        if self.refuse_root(&full) == Flow::Stop {
                            return Ok(Flow::Stop);
                        }
                        continue;
                    }
                    if self.change(&full, &m, Some((h, &name)))? == Flow::Stop {
                        return Ok(Flow::Stop);
                    }
                    if m.kind == FileKind::Dir {
                        // A directory the walk found by itself is a runtime-discovered
                        // path: ask the policy before entering it (04 §4, G8.6). Both
                        // policy mechanisms the API has are prefix tests on a resolved
                        // path (`auth.rs:93-112`) and the walk never follows a symbolic
                        // link, so the resolved path of everything under here starts with
                        // this directory's: if the policy refuses the directory, it refuses
                        // everything below it too, and descending could only add refusals.
                        // Under an allow-all policy — every test here, and the shell — the
                        // answer is yes and nothing changes. In the fuzz sandbox it is what
                        // keeps a fuzzed `chmod -R x /` from walking the whole root
                        // filesystem inside libFuzzer's 5 s per input (G9).
                        if self.ctx.authorize_path(&full, ActionClass::Admin).is_err() {
                            continue;
                        }
                        // The handle never follows a link, so the descent stays in the
                        // directory the listing named (api-0.53).
                        match h.open_dir_at(&name) {
                            Ok(sub) => {
                                if self.walk_handle(&sub, &full)? == Flow::Stop {
                                    return Ok(Flow::Stop);
                                }
                            }
                            Err(e) => {
                                if self.dir_unreadable(&full, &e) == Flow::Stop {
                                    return Ok(Flow::Stop);
                                }
                            }
                        }
                    }
                }
            }
        }
        Ok(Flow::Continue)
    }

    /// Whether this entry is `/` (`ROOT_DEV_INO_CHECK`, `lib/root-dev-ino.h`), by
    /// `(dev, ino)` so that a bind mount of `/` cannot slip past `--preserve-root`.
    fn is_root(&self, m: &FileMeta) -> bool {
        self.root.is_some() && m.identity().is_some() && self.root == m.identity()
    }

    /// `ROOT_DEV_INO_WARN` (`lib/root-dev-ino.h:33-45`): two lines, `FTS_SKIP`, and the
    /// run fails (`chmod.c:300-308`). Only an operand spelled exactly `/` is named plain;
    /// any other spelling is named as the user wrote it and says what it is the same as
    /// (measured: `chmod -R --preserve-root 755 //`).
    fn refuse_root(&mut self, path: &Path) -> Flow {
        let q = quote_name(path.as_os_str(), QuoteStyle::ShellEscapeAlways);
        let same = if path.as_os_str() == "/" {
            String::new()
        } else {
            format!(
                " (same as {})",
                quote_name(OsStr::new("/"), QuoteStyle::ShellEscapeAlways)
            )
        };
        let a = self.io.err_record(ErrRecord::new(
            crate::Chmod::META.name,
            format!("it is dangerous to operate recursively on {q}{same}"),
        ));
        if a == Flow::Stop {
            self.ok = false;
            return Flow::Stop;
        }
        self.io.err_record(ErrRecord::new(
            crate::Chmod::META.name,
            "use --no-preserve-root to override this failsafe".to_string(),
        ));
        self.ok = false;
        Flow::Continue
    }

    /// `error (0, errno, _("<what> %s"), quoteaf (…))`, or the same without an errno;
    /// `error` is silent under `-f`, but the run still fails.
    fn record(&mut self, path: &Path, what: &str, e: Option<&io::Error>, fatal: bool) -> Flow {
        if self.a.silent && !fatal {
            return Flow::Continue;
        }
        let name = quote_name(path.as_os_str(), QuoteStyle::ShellEscapeAlways);
        let msg = match e {
            Some(x) => format!("{what} {name}: {}", error_text(x)),
            // `error (0, 0, …)`: no errno to print (`chmod.c:247-249`).
            None => format!("{what} {name}"),
        };
        let mut r = ErrRecord::new(crate::Chmod::META.name, msg).path(path);
        if let Some(x) = e {
            r = r.io(x);
        }
        self.io.err_record(r)
    }

    /// One row for `-v`/`-c`, in the shape `src/schema.rs` documents. GNU prints for
    /// `-c` only when a change was made (`chmod.c:344-349`).
    fn report(
        &mut self,
        path: &Path,
        old: Option<u32>,
        new: Option<u32>,
        changed: Option<bool>,
    ) -> Flow {
        let wants = self.a.verbose || (self.a.changes && changed == Some(true));
        if !wants {
            return Flow::Continue;
        }
        self.io
            .out()
            .row()
            .set(CHMOD::PATH, path.as_os_str())
            .set(
                CHMOD::OLD_MODE,
                old.map_or(Value::Null, |m| Value::from(u64::from(m))),
            )
            .set(
                CHMOD::NEW_MODE,
                new.map_or(Value::Null, |m| Value::from(u64::from(m))),
            )
            .set(CHMOD::CHANGED, changed.map_or(Value::Null, Value::from))
            .emit()
    }
}

/// The nine permission characters of GNU's `strmode`, as text for the one message that
/// embeds them without an octal value (`chmod.c:361-370`).
fn permissions_text(mode: u32) -> String {
    String::from_utf8(crate::upstream::display_permissions_unix(mode)).unwrap_or_default()
}

/// Whether GNU diagnoses an option-shaped mode whose effect the umask curtailed
/// (`chmod.c:363`: `if (ch.new_mode & ~naively_expected_mode)`). `naively_expected` is
/// the same specification applied with no umask at all.
fn umask_surprise(new: u32, naively_expected: u32) -> bool {
    new & !naively_expected != 0
}

/// That diagnosis, `error (0, 0, _("%s: new permissions are %s, not %s"), quotef (…))`
/// (`chmod.c:364-370`): the name is quoted only when it needs it (`quotef`, unlike the
/// `-v` lines, which always quote).
fn new_permissions_message(path: &Path, new: u32, naively_expected: u32) -> String {
    format!(
        "{}: new permissions are {}, not {}",
        quote_path(path),
        permissions_text(new),
        permissions_text(naively_expected)
    )
}

/// The name `fts` gives an operand: as spelled, with a run of trailing slashes cut to
/// one. Measured against the reference: `chmod -R -v 755 'd//'` reports `mode of 'd/'`
/// and then `d/x`; a bare `//` is kept as `//` (POSIX leaves a leading double slash to
/// the implementation, and the reference prints `//var` for it).
fn fts_name(op: &OsStr) -> PathBuf {
    let b = op.as_encoded_bytes();
    if b == b"//" {
        return PathBuf::from(op);
    }
    let mut end = b.len();
    while end > 0 && b[end - 1] == b'/' {
        end -= 1;
    }
    if end == b.len() {
        return PathBuf::from(op); // no trailing slash: as spelled
    }
    if end == 0 {
        // all slashes: the reference keeps one (`chmod -R -v 755 '///'` reports `/`)
        return PathBuf::from("/");
    }
    // Keep one separator when the name ended with one (`d//` → `d/`).
    crate::platform::path_from_bytes(&b[..end + 1])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    /// A scratch tree of our own, as in `applets/mkdir/src/run.rs:220`, and removed when
    /// the test ends. It is a guard, not a path: this applet's tests set modes like `000`
    /// and `300`, so a plain `remove_dir_all` answers `EACCES` on the directory it cannot
    /// search and the tree stays — the review's `cargo test` left 133 of them in `/tmp`
    /// (18 after a gate run). `Drop` takes the write and search bits back over the tree
    /// first (`chmod -R u+rwx` in shell terms) and then removes it; a removal that still
    /// fails is printed, not ignored. `Drop` runs while a failing test unwinds, which is the
    /// point: an assertion that tripped no longer leaves its tree behind. The name keeps the
    /// pid, so two runs cannot collide (`applets/mkdir/src/run.rs:597-601`).
    struct Scratch(PathBuf);

    impl std::ops::Deref for Scratch {
        type Target = std::path::Path;
        fn deref(&self) -> &std::path::Path {
            &self.0
        }
    }

    fn dir(name: &str) -> Scratch {
        let d =
            std::env::temp_dir().join(format!("gvnix-chmod-unit-{}-{name}", std::process::id()));
        if d.exists() {
            // a run that was killed rather than unwound left one behind
            let _ = make_writable(&d);
            if let Err(e) = std::fs::remove_dir_all(&d) {
                eprintln!("chmod: test: stale scratch {}: {e}", d.display());
            }
        }
        std::fs::create_dir_all(&d).expect("scratch dir");
        Scratch(d)
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            if let Err(e) = make_writable(&self.0) {
                eprintln!("chmod: test: chmod -R u+rwx {}: {e}", self.0.display());
            }
            if let Err(e) = std::fs::remove_dir_all(&self.0) {
                eprintln!("chmod: test: remove {}: {e}", self.0.display());
            }
        }
    }

    /// `chmod -R u+rwx`, bottom up, best effort: what makes a tree removable is the search
    /// bit on each of its directories. Symbolic links are skipped — the mode of a link is
    /// not what `remove_dir_all` needs, and following one could change a file that is not
    /// ours.
    fn make_writable(p: &Path) -> std::io::Result<()> {
        let mut first = Ok(());
        if let Ok(rd) = std::fs::read_dir(p) {
            for e in rd.flatten() {
                let c = e.path();
                let kind = std::fs::symlink_metadata(&c);
                match kind.as_ref().map(|m| m.file_type()) {
                    Ok(t) if t.is_dir() => {
                        if let Err(x) = make_writable(&c) {
                            first = Err(x);
                        }
                    }
                    Ok(t) if t.is_symlink() => continue,
                    _ => {}
                }
                if let Err(x) = std::fs::set_permissions(&c, std::fs::Permissions::from_mode(0o755))
                {
                    first = Err(x);
                }
            }
        }
        std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o755))?;
        first
    }

    fn mode_of(p: &Path) -> u32 {
        std::fs::metadata(p)
            .map(|m| m.permissions().mode() & 0o7777)
            .unwrap_or(0)
    }

    fn run(args: &[&str]) -> gvnix_applet_api::testing::RunOutput {
        gvnix_applet_api::testing::run::<crate::Chmod>(args, b"")
    }

    /// A `StageIo` writer that keeps what it was given, for the tests that build a stage
    /// by hand (`run_authz`).
    #[derive(Clone, Default)]
    struct Sink(Arc<std::sync::Mutex<Vec<u8>>>);
    impl std::io::Write for Sink {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.lock().expect("sink").extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    fn text_of(s: &Sink) -> String {
        String::from_utf8_lossy(&s.0.lock().expect("sink")).into_owned()
    }

    /// An in-process run with a chosen authorization state. `testing::run` cannot be given
    /// one, so this is its body with the context built here — `RunCtx::new`,
    /// `RunCtx::with_authz` and `DynApplet::main` are public for exactly this. Returns the
    /// exit status and stderr.
    fn run_authz(args: &[&str], cwd: &Path, authz: gvnix_applet_api::Authz) -> (u8, String) {
        let applet = gvnix_applet_api::Registration::new::<crate::Chmod>().applet();
        let mut argv: Vec<std::ffi::OsString> = vec!["chmod".into()];
        argv.extend(args.iter().map(std::ffi::OsString::from));
        let err = Sink::default();
        let mut io = StageIo::new(
            Box::new(std::io::Cursor::new(Vec::new())),
            Box::new(Sink::default()),
            Box::new(err.clone()),
        );
        let mut ctx = RunCtx::new(
            cwd.to_path_buf(),
            Default::default(),
            1_767_225_600_000_000_000,
            Default::default(),
        )
        .with_authz(Arc::new(authz));
        let code = applet.main(argv, &mut ctx, &mut io);
        drop(io);
        (code, text_of(&err))
    }

    /// G8.6: a policy that allows part of the tree. The directory outside it is refused the
    /// `chmod` like any file the run cannot change, and the walk does not enter it: the
    /// API's path tests are prefix tests on a resolved path (`auth.rs:93-112`) and the walk
    /// follows no symbolic link, so nothing below a refused directory is allowed either.
    /// Everything inside the allowed path is changed as usual. The sandbox of the fuzz
    /// runner is the same mechanism, and this is what bounds a fuzzed `chmod -R x /`.
    #[test]
    fn a_policy_that_denies_a_subtree_prunes_the_walk() {
        use gvnix_applet_api::Authz;
        let d = dir("scope");
        std::fs::create_dir_all(d.join("in/sub")).expect("mkdir");
        std::fs::create_dir_all(d.join("out/deep")).expect("mkdir");
        for f in ["in/f", "in/sub/g", "out/h", "out/deep/k"] {
            std::fs::write(d.join(f), b"").expect("write");
            std::fs::set_permissions(d.join(f), std::fs::Permissions::from_mode(0o600))
                .expect("chmod");
        }
        // The scope is compared against resolved paths (`auth.rs:scope_path`), so state it
        // resolved.
        let allowed = std::fs::canonicalize(d.join("in")).expect("canonicalize");
        let (code, err) = run_authz(
            &["-R", "755", d.to_str().expect("utf-8")],
            &d,
            Authz::allow_all().confined_to(allowed),
        );
        assert_eq!(code, 1, "{err}");
        for f in ["in/f", "in/sub/g", "in/sub"] {
            assert_eq!(mode_of(&d.join(f)), 0o755, "{f}: {err}");
        }
        for f in ["out/h", "out/deep/k"] {
            assert_eq!(mode_of(&d.join(f)), 0o600, "{f}: {err}");
        }
        // The refused directory is named once; what is under it is never reached, so it is
        // never named either.
        assert!(
            err.contains(&format!(
                "changing permissions of '{}'",
                d.join("out").display()
            )),
            "{err}"
        );
        assert!(!err.contains("out/h"), "{err}");
        assert!(!err.contains("deep/k"), "{err}");
    }

    /// FINDING 1, at the size of the core's own test rather than of `race.sh`: `t/a` holds
    /// N files at 600 and `victim/` the same names at 600; while `chmod -R a+rwx t` runs, a
    /// second thread renames `t/a` aside and puts a link `t/a -> ../victim` in its place. A
    /// walk that sets the modes by path goes through that link: measured at the previous
    /// tip, 8,362 of the victim's 20,000 files got mode 777 and exit 1, where GNU changed
    /// none and exited 0. A walk that sets them through the handle of the directory it
    /// entered stays there: `held/` gets the modes, `victim/` keeps its own, exit 0.
    ///
    /// Not a strict interleaving test — the swap can land outside the window, and then
    /// nothing is asked of it — but it cannot fail while the walk is by handle: every
    /// interleaving leaves `victim/` untouched. The trigger is the entry the walk reaches at
    /// a quarter of the directory: it changes the entries in the order the file system lists
    /// them, so that is the name at that index in a listing taken here, and the thread waits
    /// for its mode.
    #[test]
    fn a_directory_swapped_for_a_link_mid_walk_stays_in_the_tree() {
        const N: usize = 4000;
        let d = dir("swap-race");
        let a = d.join("t/a");
        let held = d.join("held");
        let victim = d.join("victim");
        std::fs::create_dir_all(&a).expect("t/a");
        std::fs::create_dir(&victim).expect("victim");
        for i in 0..N {
            for p in [&a, &victim] {
                let f = p.join(format!("f{i:05}"));
                std::fs::write(&f, b"x").expect("file");
                std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o600))
                    .expect("chmod");
            }
        }
        let order: Vec<std::ffi::OsString> = std::fs::read_dir(&a)
            .expect("listing")
            .map(|e| e.expect("entry").file_name())
            .collect();
        // The file system's own order — the same one the walk lists and changes in, since
        // nothing is created or removed in `a` after this point. Any other order would only
        // move the window the swap aims at.
        let marker = order[N / 4].clone();
        let (a2, held2, victim2, marker2) = (a, held.clone(), victim.clone(), marker);
        let swap = std::thread::spawn(move || {
            let mode = |p: &std::path::Path| {
                std::fs::metadata(p)
                    .map(|m| m.permissions().mode() & 0o777)
                    .unwrap_or(0)
            };
            for _ in 0..20_000 {
                if mode(&a2.join(&marker2)) == 0o777 {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_micros(200));
            }
            if mode(&a2.join(&marker2)) != 0o777 {
                return false; // the walk finished before the swap could be placed
            }
            std::fs::rename(&a2, &held2).is_ok()
                && std::os::unix::fs::symlink(&victim2, &a2).is_ok()
        });
        let (code, err) = run_authz(
            &["-R", "a+rwx", "t"],
            &d,
            gvnix_applet_api::Authz::allow_all(),
        );
        let swapped = swap.join().expect("the swap thread");
        assert_eq!(code, 0, "{err}");
        for i in 0..N {
            assert_eq!(
                mode_of(&victim.join(format!("f{i:05}"))),
                0o600,
                "f{i:05}: a file of the link's target was changed{}",
                if swapped {
                    ""
                } else {
                    " (the swap missed its window; the walk was never redirected)"
                }
            );
        }
        if swapped {
            for i in 0..N {
                assert_eq!(
                    mode_of(&held.join(format!("f{i:05}"))),
                    0o777,
                    "f{i:05}: the directory the walk entered is the one it changed"
                );
            }
        }
    }

    /// The decision and the words of the umask diagnosis, with the bits the reference
    /// produces for `chmod -w f` on 0666 under umask 022 (measured: `chmod: f: new
    /// permissions are r--rw-rw-, not r--r--r--`, exit 1).
    #[test]
    fn the_umask_diagnosis_words() {
        assert!(umask_surprise(0o466, 0o444));
        assert!(!umask_surprise(0o444, 0o444), "nothing the umask kept");
        assert!(!umask_surprise(0o444, 0o466), "a naive mode that is larger");
        assert_eq!(
            new_permissions_message(Path::new("f"), 0o466, 0o444),
            "f: new permissions are r--rw-rw-, not r--r--r--"
        );
        // the name is quoted only when it needs it (`quotef`)
        assert_eq!(
            new_permissions_message(Path::new("a b"), 0o466, 0o444),
            "'a b': new permissions are r--rw-rw-, not r--r--r--"
        );
        // and upstream's own case, `test_chmod_error_permissions`: file at 0777, `-w`,
        // umask 022
        assert_eq!(
            new_permissions_message(Path::new("file"), 0o577, 0o555),
            "file: new permissions are r-xrwxrwx, not r-xr-xr-x"
        );
    }

    /// `fts_name`: the trailing-slash rule of the reference.
    #[test]
    fn fts_names_operands() {
        let n = |s: &str| fts_name(OsStr::new(s)).to_str().map(str::to_string);
        assert_eq!(n("d"), Some("d".to_string()));
        assert_eq!(n("d/"), Some("d/".to_string()));
        assert_eq!(n("d//"), Some("d/".to_string()));
        assert_eq!(n("d///"), Some("d/".to_string()));
        assert_eq!(n("./d//"), Some("./d/".to_string()));
        assert_eq!(n("d//f"), Some("d//f".to_string()));
        assert_eq!(n("//"), Some("//".to_string()));
        assert_eq!(n("///"), Some("/".to_string()));
        assert_eq!(n("/"), Some("/".to_string()));
        assert_eq!(n(""), Some(String::new()));
    }

    /// The whole applet end to end, in-process: a mode is set, nothing is printed
    /// without `-v`, and the exit status is GNU's.
    #[test]
    fn sets_a_mode_and_says_nothing() {
        let d = dir("set");
        let f = d.join("f");
        std::fs::write(&f, b"").expect("write");
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o600)).expect("chmod");
        let o = run(&["755", f.to_str().expect("utf-8")]);
        assert_eq!(o.code, 0, "{}", String::from_utf8_lossy(&o.stderr));
        assert_eq!(o.stdout, b"");
        assert_eq!(mode_of(&f), 0o755);
    }

    /// `-v` on the row path prints the same bytes as the formatter (04 §9), and a file
    /// that does not exist gets both its lines.
    #[test]
    fn verbose_rows_and_a_missing_file() {
        let d = dir("verbose");
        let f = d.join("f");
        std::fs::write(&f, b"").expect("write");
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o644)).expect("chmod");
        let o = run(&[
            "-v",
            "755",
            f.to_str().expect("utf-8"),
            d.join("nope").to_str().expect("utf-8"),
        ]);
        let out = String::from_utf8_lossy(&o.stdout).into_owned();
        let err = String::from_utf8_lossy(&o.stderr).into_owned();
        assert_eq!(o.code, 1, "{err}");
        assert_eq!(
            out,
            format!(
                "mode of '{}' changed from 0644 (rw-r--r--) to 0755 (rwxr-xr-x)\n\
                 '{}' could not be accessed\n",
                f.display(),
                d.join("nope").display()
            )
        );
        assert_eq!(
            err,
            format!(
                "chmod: cannot access '{}': No such file or directory\n",
                d.join("nope").display()
            )
        );
    }

    /// A symbolic link inside a `-R` tree is left alone, and named as one (card §7.2).
    #[test]
    fn a_walk_leaves_symlinks_alone() {
        let d = dir("walk");
        std::fs::create_dir(d.join("t")).expect("dir");
        std::fs::set_permissions(d.join("t"), std::fs::Permissions::from_mode(0o755))
            .expect("chmod");
        let out = d.join("out");
        std::fs::write(&out, b"").expect("write");
        std::fs::set_permissions(&out, std::fs::Permissions::from_mode(0o600)).expect("chmod");
        std::os::unix::fs::symlink(&out, d.join("t/l")).expect("symlink");
        let o = run(&["-Rv", "755", d.join("t").to_str().expect("utf-8")]);
        assert_eq!(o.code, 0, "{}", String::from_utf8_lossy(&o.stderr));
        assert_eq!(
            String::from_utf8_lossy(&o.stdout),
            format!(
                "mode of '{}' retained as 0755 (rwxr-xr-x)\n\
                 neither symbolic link '{}' nor referent has been changed\n",
                d.join("t").display(),
                d.join("t/l").display()
            ),
            "the new directory is already 755 under this umask, so it is `retained`"
        );
        assert_eq!(mode_of(&out), 0o600, "the link's target was not touched");
    }

    /// A dangling symbolic link given as an operand: `cannot operate on dangling
    /// symlink`, and under `-v` the `CH_NO_STAT` line (card: `chmod: cannot operate on
    /// dangling symlink`).
    #[test]
    fn a_dangling_symlink_operand() {
        let d = dir("dangling");
        let l = d.join("l");
        std::os::unix::fs::symlink(d.join("nowhere"), &l).expect("symlink");
        let o = run(&["-v", "755", l.to_str().expect("utf-8")]);
        assert_eq!(o.code, 1);
        assert_eq!(
            String::from_utf8_lossy(&o.stdout),
            format!("'{}' could not be accessed\n", l.display())
        );
        assert_eq!(
            String::from_utf8_lossy(&o.stderr),
            format!(
                "chmod: cannot operate on dangling symlink '{}'\n",
                l.display()
            )
        );
    }

    /// The umask surprise of `chmod -w f` (`chmod.c:355-375`): the mode was written as
    /// an option, so GNU diagnoses a bit the umask kept. After `--` the operand is
    /// unambiguous and GNU stays silent. The words are the run's umask, so they are
    /// pinned by `the_umask_diagnosis_words` instead of by a golden case.
    #[test]
    fn the_umask_surprise() {
        let d = dir("umask");
        let f = d.join("f");
        let path = f.to_str().expect("utf-8");
        for (args, reported) in [
            (&["-w"][..], true),
            (&["-w", "--"][..], true), // a `--` after the mode does not undo it
            (&["--", "-w"][..], false),
        ] {
            let _ = std::fs::remove_file(&f);
            std::fs::write(&f, b"").expect("write");
            std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o666)).expect("chmod");
            let mut v: Vec<&str> = args.to_vec();
            v.push(path);
            let o = run(&v);
            let err = String::from_utf8_lossy(&o.stderr).into_owned();
            if reported {
                assert!(err.contains(": new permissions are "), "{args:?}: {err}");
                assert_eq!(o.code, 1, "{args:?}");
            } else {
                assert_eq!(err, "", "{args:?}");
                assert_eq!(o.code, 0, "{args:?}");
            }
        }
    }

    /// `-R --preserve-root` refuses `/` with its two lines (measured).
    #[test]
    fn preserve_root_refuses_the_root() {
        let o = run(&["-R", "--preserve-root", "755", "/"]);
        assert_eq!(o.code, 1);
        assert_eq!(
            String::from_utf8_lossy(&o.stderr),
            "chmod: it is dangerous to operate recursively on '/'\n\
             chmod: use --no-preserve-root to override this failsafe\n"
        );
        assert_eq!(o.stdout, b"");
    }

    /// A mode specification is compiled before any file is touched: a bad mode changes
    /// nothing.
    #[test]
    fn a_bad_mode_is_a_usage_error() {
        let d = dir("badmode");
        let f = d.join("f");
        std::fs::write(&f, b"").expect("write");
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o600)).expect("chmod");
        let o = run(&["999", f.to_str().expect("utf-8")]);
        assert_eq!(o.code, 1);
        assert_eq!(
            String::from_utf8_lossy(&o.stderr),
            "chmod: invalid mode: ‘999’\nTry 'chmod --help' for more information.\n"
        );
        assert_eq!(mode_of(&f), 0o600);
    }
}
