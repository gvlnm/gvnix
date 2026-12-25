use gvnix_applet_api::WriteHandle;
use gvnix_applet_api::fs::{At, DirHandle, Pinned};
use gvnix_applet_api::prelude::*;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use crate::args::{BackupMethod, InstallArgs};
use crate::schema::{INSTALL, action};

/// The copy buffer: the card header says `bounded_memory: true`, so the copy runs in one
/// fixed-size buffer and nothing else scales with the file.
const COPY_BUF: usize = 64 * 1024;
/// GNU's default mode (card §7 pitfall 1; upstream's `DEFAULT_MODE`).
const DEFAULT_MODE: u32 = 0o755;
/// The mode a new destination is created with (measured: a denied `-o` leaves the
/// destination at 0600, so `-m`'s mode is applied after the copy, as GNU does).
const CREATE_MODE: u32 = 0o600;

pub fn run(a: &InstallArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    let mut r = Runner {
        a,
        ctx,
        io,
        just_created: Vec::new(),
    };
    r.go();
    Ok(r.io.status())
}

struct Runner<'a, 'b, 'c> {
    a: &'a InstallArgs,
    ctx: &'b mut RunCtx,
    io: &'c mut StageIo,
    /// The destinations this invocation has just created, with their identity after the
    /// copy, for GNU's "will not overwrite just-created" guard (measured: `-t dir a a`,
    /// `install a a dir`). GNU records `(name, dev, ino)` of every created destination
    /// (`copy.c::record_file`) and refuses when a later source maps onto the same file;
    /// numbered backups are exempt (each gets its own backup name).
    just_created: Vec<(PathBuf, Option<(u64, u64)>)>,
}

// The test hook of step 7 (G12 round 1 finding 1): with a hook set, it runs right
// before the exclusive open of the destination, after the unlink/backup step —
// exactly the window the install race lives in (a racer plants `dst` there). A real
// run never sets it; the unit test plants a symlink through it to prove the open
// refuses.
#[cfg(test)]
type BeforeDestOpen = std::cell::RefCell<Option<Box<dyn FnMut(&Path)>>>;
#[cfg(test)]
thread_local! {
    static BEFORE_DEST_OPEN: BeforeDestOpen =
        const { std::cell::RefCell::new(None) };
}

/// What a `-s` strip run did.
#[derive(PartialEq, Eq)]
enum StripOutcome {
    /// The strip program ran and exited zero.
    Ok,
    /// The strip program ran but exited nonzero or was signaled; GNU reports only
    /// `strip process terminated abnormally`.
    Abnormal,
    /// The strip program could not be exec'd. GNU's child then exits through `error()`,
    /// which flushes the stdout buffer it inherited from the parent, so the `-v` copy
    /// block appears a second time (measured: `install -v -s src dst` with no `strip` in
    /// `PATH` prints the pair twice; a strip program that runs and fails prints it once).
    SpawnFailed,
}

/// The diagnostics. GNU's `prog_fprintf (stderr, …)` prefixes `install: `, which the core's
/// error record does (04 §8); the quoting differs per message and is measured against the
/// reference: `quoteaf` (shell-escape-**always**, straight quotes) for most diagnostics and
/// all of `-v`, `quote()` (`‘a’`, the locale style) for the mode, the backup-type and the
/// `-d` create/owner errors.
impl Runner<'_, '_, '_> {
    /// `quoteaf`: always quoted, shell-escaped.
    fn q(name: impl AsRef<OsStr>) -> String {
        quote_name(name.as_ref(), QuoteStyle::ShellEscapeAlways)
    }

    /// GNU's `quote()`: the `‘a’` style.
    fn ql(name: impl AsRef<OsStr>) -> String {
        quote_name(name.as_ref(), QuoteStyle::Locale)
    }

    /// GNU's `error (0, …)`: the record and status 1; the run goes on with the next source
    /// (measured: `install -v adir src1 dir/` reports `omitting directory` and still copies
    /// `src1`).
    fn error(&mut self, message: String) {
        self.io
            .err_record(ErrRecord::new(crate::Install::META.name, message));
        self.io.set_failed(1);
    }

    /// The record with the system's text after the name, carrying the errno (04 §8).
    fn fail(&mut self, message: String, path: &Path, e: &io::Error) {
        self.io.err_record(
            ErrRecord::new(
                crate::Install::META.name,
                format!("{message}: {}", error_text(e)),
            )
            .path(path)
            .io(e),
        );
        self.io.set_failed(1);
    }

    /// The reference's stderr `printf` that leaves the status alone (the
    /// `--strip-program`-without-`-s` warning, measured at exit 0).
    fn warn(&mut self, msg: &str) {
        let m = format!("{}: {}\n", crate::Install::META.name, msg);
        self.io.err().bytes(m.as_bytes());
    }

    /// One `-v` row (04 §9: rows are how an applet writes text). `source: None` is a row
    /// with no source name (`mkdir`, `removed`): the contract's answer is `Value::Null`.
    fn row(&mut self, source: Option<&Path>, dest: &Path, what: &str) {
        if !self.a.verbose {
            return;
        }
        let r = self.io.out().row();
        let r = match source {
            Some(s) => r.set(INSTALL::SOURCE, s.as_os_str()),
            None => r.set(INSTALL::SOURCE, Value::Null),
        };
        r.set(INSTALL::DEST, dest.as_os_str())
            .set(INSTALL::ACTION, what)
            .emit();
    }
}

impl Runner<'_, '_, '_> {
    fn go(&mut self) {
        // Measured: the warning goes out even when a later step fails, and never when a
        // parse-time error stopped the run first (`-m 999 --strip-program …` says only
        // `invalid mode`); the status stays 0 (uucore does the same).
        if self.a.strip_program.is_some() && !self.a.strip {
            self.warn("WARNING: ignoring --strip-program option as -s option was not specified");
        }
        // GNU's `-C`-with-non-permission-bits warning (measured: `-C -m 1644 a b` warns
        // and copies anyway); it goes out before any file is touched.
        if self.a.warning_compare_ignored {
            self.warn(
                "the --compare (-C) option is ignored when you specify a mode with non-permission bits",
            );
        }
        // The owner and group are resolved once, before any file is touched (measured:
        // `-o nosuch src dst` says `invalid user 'nosuch'` and copies nothing).
        let uid = match &self.a.owner {
            Some(spec) => match self.resolve_id(spec, true) {
                Some(u) => Some(u),
                None => {
                    self.error(format!("invalid user {}", Self::q(spec)));
                    return;
                }
            },
            None => None,
        };
        let gid = match &self.a.group {
            Some(spec) => match self.resolve_id(spec, false) {
                Some(g) => Some(g),
                None => {
                    self.error(format!("invalid group {}", Self::q(spec)));
                    return;
                }
            },
            None => None,
        };
        if self.a.directory {
            self.do_directories(uid, gid);
        } else {
            self.do_standard(uid, gid);
        }
    }

    /// `-o`/`-g`: a numeric id is the id, a name is looked up (measured: `invalid user` /
    /// `invalid group` for a name that is in neither database).
    fn resolve_id(&self, spec: &OsStr, user: bool) -> Option<u32> {
        let s = spec.to_str()?;
        if let Ok(n) = s.parse::<u32>() {
            return Some(n);
        }
        if user {
            self.ctx.passwd_by_name(s).ok().flatten().map(|p| p.uid)
        } else {
            self.ctx.group_by_name(s).ok().flatten().map(|g| g.gid)
        }
    }

    /// The mode `-m` asks for (or the default 0755), computed with the base that makes `X`
    /// mean `x` for directories. `parse()` has already checked the syntax, so the fallback
    /// is only a safety net.
    fn mode_for(&self, is_dir: bool) -> u32 {
        let base = if is_dir { crate::args::S_IFDIR_BASE } else { 0 };
        match &self.a.mode {
            Some(spec) => parse_gnu_mode(spec, base, 0)
                .map(|m| m & 0o7777)
                .unwrap_or(DEFAULT_MODE),
            None => DEFAULT_MODE,
        }
    }
}

// ------------------------------------------------------------------ -d (directories)

impl Runner<'_, '_, '_> {
    fn do_directories(&mut self, uid: Option<u32>, gid: Option<u32>) {
        let mode = self.mode_for(true);
        for operand in &self.a.operands {
            if self.ctx.cancelled() {
                return;
            }
            // what went wrong is reported; the next operand is tried
            let _ = self.make_dir(Path::new(operand), mode, true, uid, gid);
        }
    }

    /// Create one `-d`/`-D` directory path, all of its components. `finalize` is true for a
    /// `-d` operand (ownership and mode are then applied to it) and false for the `-D`
    /// leading directories (created with the default mode, nothing else — measured).
    /// Returns false when a component is in the way and the operand failed.
    ///
    /// GNU creates the components one at a time and stops at the first one in the way
    /// (measured: `-d newdir/afile/sub` creates `newdir`, then names `afile`). An existing
    /// component is traversed when it resolves to a directory — a symbolic link is
    /// **followed** (stat, not lstat), so a link to a directory is not in the way (GNU's
    /// `mkancesdirs` chdirs through it; measured: `install -D f link/sub/f` with
    /// `link -> target` writes `target/sub/f` and leaves `link` a link). What is there but
    /// not a directory is an error: an ancestor reports the chdir errno (`Not a directory`
    /// for a file), the final component GNU's `make_dir_parents` reports with mkdir's own
    /// EEXIST (`File exists`). A dangling ancestor resolves to ENOENT, which `mkancesdirs`
    /// rewrites to the mkdir EEXIST: `File exists` (measured: `-d dlink/sub` and
    /// `-D f dlink/sub/f` each say one `cannot create directory 'dlink': File exists`).
    fn make_dir(
        &mut self,
        operand: &Path,
        mode: u32,
        finalize: bool,
        uid: Option<u32>,
        gid: Option<u32>,
    ) -> Result<Option<DirHandle>, ()> {
        // GNU's `mkancesdirs` scans the operand's raw text (see `dir_steps`): a `.`
        // component stays in the announced text but is never created on its own, `..` is
        // never created (its parent exists), and the announced text is the raw prefix
        // (measured: `-vd dir4/./cal` says `creating directory 'dir4/./cal'`; `-vd tx/`
        // says `'tx/'`).
        let steps = dir_steps(operand);
        if steps.is_empty() {
            return Ok(None); // the operand was empty: nothing to create
        }
        // Held open: the directory a step is in (`base`) and the step itself (`held`). Each
        // component is made and entered relative to the one before it, so a directory
        // swapped for a link meanwhile redirects nothing.
        let mut base: Option<DirHandle> = None;
        let mut held: Option<DirHandle> = None;
        // the last step, when it was made here
        let mut made: Option<Pinned> = None;
        // The intermediates get the default mode, the target the effective one
        // (measured: `-d -m 700 x/y` leaves `x` at 0755).
        for (i, step) in steps.iter().enumerate() {
            let last = i + 1 == steps.len();
            // a `.` component: the step before, once more
            let same = i > 0 && steps[i - 1].fs == step.fs;
            if same && !(last && finalize) {
                continue;
            }
            if !same {
                base = held.take();
            }
            // GNU's split: the `-d` operand's final component goes through
            // make_dir_parents; every other component — and everything under `-D`,
            // where the whole operand is ancestors of the file — through mkancesdirs.
            let final_parents = last && finalize;
            // GNU quotes the `-d` operand with `quote()` (locale) and the `-D`
            // destination with `quoteaf()` (shell-escape-always), measured.
            let q = |s: &std::ffi::OsStr| {
                if finalize { Self::ql(s) } else { Self::q(s) }
            };
            let m = if last { mode } else { DEFAULT_MODE };
            // held as soon as it is made: from here on nobody else's directory takes its place
            if !same {
                made = None;
            }
            match self
                .ctx
                .fs()
                .at(base.as_ref(), &step.fs)
                .create_dir_pinned(m)
            {
                Ok(p) => {
                    // GNU runs with a umask of 0: the parents are 0755 whatever the caller's
                    // is. The target of `-d` gets its mode below.
                    let umask = self.ctx.sys().umask();
                    if !final_parents
                        && m & umask != 0
                        && let Err(e) = p.set_mode(m)
                    {
                        self.error(format!(
                            "cannot create directory {}: {}",
                            q(&step.msg),
                            error_text(&e)
                        ));
                        return Err(());
                    }
                    made = Some(p);
                    self.row(None, Path::new(&step.msg), action::MKDIR);
                }
                Err(e) => {
                    // Resolve what is in the way: a symbolic link is followed (stat,
                    // not lstat), so a link to a directory is traversed, not reported.
                    match self.ctx.fs().at(base.as_ref(), &step.fs).metadata(true) {
                        // `mkdir` does not say "not found" where a directory is: what is there
                        // took the place of the one just made, and is another user's.
                        Ok(_) if e.kind() == io::ErrorKind::NotFound => {
                            self.error(format!(
                                "cannot create directory {}: {}",
                                q(&step.msg),
                                error_text(&e)
                            ));
                            return Err(());
                        }
                        Ok(meta) if meta.kind == FileKind::Dir => {}
                        Ok(_) => {
                            // Not a directory. make_dir_parents reports its own mkdir
                            // EEXIST (`File exists`); mkancesdirs reports the chdir
                            // errno (`Not a directory`) — measured: `-d afile/sub`
                            // names `afile` with `Not a directory`, `-d exdir/afile`
                            // with `File exists`.
                            let what = if final_parents {
                                "File exists"
                            } else {
                                "Not a directory"
                            };
                            self.error(format!(
                                "cannot create directory {}: {}",
                                q(&step.msg),
                                what
                            ));
                            return Err(());
                        }
                        Err(e2) => {
                            if final_parents {
                                // make_dir_parents: the chmod — and with `-o`/`-g` the
                                // ownership change — fails on the unresolvable path
                                // (measured: `-d dlink` says `cannot change permissions
                                // of 'dlink': No such file or directory`; `-d -o root
                                // dlink2` the same errno under the owner-and message).
                                let owner = uid.is_some() || gid.is_some();
                                self.error(format!(
                                    "cannot change {}permissions of {}: {}",
                                    if owner { "owner and " } else { "" },
                                    q(&step.msg),
                                    error_text(&e2)
                                ));
                            } else {
                                // mkancesdirs: the chdir fails with ENOENT on a
                                // dangling link and the errno is rewritten to the
                                // mkdir's EEXIST (`File exists`); when the mkdir itself
                                // failed (say EACCES on a read-only parent) the chdir's
                                // ENOENT is rewritten to that errno instead (measured:
                                // `-d dlink/sub` → `File exists`).
                                let what = if e2.kind() == io::ErrorKind::NotFound {
                                    if e.kind() == io::ErrorKind::AlreadyExists {
                                        "File exists".to_string()
                                    } else {
                                        error_text(&e)
                                    }
                                } else {
                                    error_text(&e2)
                                };
                                self.error(format!(
                                    "cannot create directory {}: {}",
                                    q(&step.msg),
                                    what
                                ));
                            }
                            return Err(());
                        }
                    }
                }
            }
            // `-d` sets the last one by its parent, below.
            if final_parents {
                break;
            }
            // One made just now is that directory and nothing else. One that was there may be
            // a link (GNU goes through it), or closed to us: then on by path, where every
            // step into it is refused as well.
            let at = self.ctx.fs().at(base.as_ref(), &step.fs);
            let entered = match &made {
                Some(p) => at.enter_dir(false).and_then(|d| p.holds(d)),
                None => at.enter_dir(true),
            };
            held = match entered {
                Ok(d) => Some(d),
                Err(e) if made.is_none() && e.kind() == io::ErrorKind::PermissionDenied => None,
                Err(e) => {
                    self.error(format!(
                        "cannot create directory {}: {}",
                        q(&step.msg),
                        error_text(&e)
                    ));
                    return Err(());
                }
            };
        }
        if !finalize {
            return Ok(held);
        }
        // Ownership before mode; on failure the chmod is skipped (measured: the denied `-d`
        // leaves the directory at its created mode, and GNU's message here names owner and
        // permissions and quotes with `quote()`). `steps` is never empty here: the empty
        // operand returned above, and `dir_steps` never returns an empty vector otherwise.
        let Some(target) = steps.last() else {
            return Ok(held);
        };
        // Both on one directory, the one made here or the one that is there now.
        let to = match made {
            Some(p) => Ok(p),
            None => self.ctx.fs().at(base.as_ref(), &target.fs).pin(),
        };
        let owned = to.as_ref().map_err(again).and_then(|to| {
            if uid.is_some() || gid.is_some() {
                to.set_owner(uid, gid)?;
            }
            Ok(())
        });
        if (uid.is_some() || gid.is_some())
            && let Err(e) = owned
        {
            self.fail(
                format!(
                    "cannot change owner and permissions of {}",
                    Self::ql(&target.msg)
                ),
                &target.fs,
                &e,
            );
            return Err(());
        }
        // An existing directory is set to the effective mode too (measured: `-d` on a
        // directory left at 0700 resets it to 0755).
        if let Err(e) = to.and_then(|to| to.set_mode(mode)) {
            self.fail(
                format!("failed to set mode of {}", Self::q(&target.fs)),
                &target.fs,
                &e,
            );
            return Err(());
        }
        Ok(held)
    }
}

/// The same error once more (`io::Error` cannot be cloned).
fn again(e: &io::Error) -> io::Error {
    match e.raw_os_error() {
        Some(n) => io::Error::from_raw_os_error(n),
        None => io::Error::new(e.kind(), e.to_string()),
    }
}

/// One step of GNU's `mkancesdirs` scan of a `-d`/`-D` operand (see `dir_steps`).
struct DirStep {
    /// The path the filesystem step acts on: `.` components are dropped (the kernel would
    /// resolve them, but `mkdir "x/."` fails with EEXIST even when `x` is a directory),
    /// `..` is kept (GNU chdirs through it; the kernel resolves it in later paths).
    fs: PathBuf,
    /// The text GNU announces or reports the step in.
    msg: std::ffi::OsString,
}

/// Scans the operand the way GNU's `lib/mkancesdirs.c` does: a component ends at a slash
/// that is followed by another character, and everything after the last such slash is the
/// final component. An operand ending in a slash has no final component to create, and
/// its announced text keeps the slash (measured: `-vd tx/` says
/// `creating directory 'tx/'`).
///
/// A `.` component is neither created nor announced on its own but stays in the announced
/// text of the steps around it (measured: `-vd dir4/./cal` says `'dir4/./cal'`);
/// `..` is never created — GNU assumes its parent exists and chdirs through it. The `fs`
/// paths drop the `.` components so `mkdir` never sees a path ending in `.`.
///
/// The scan works on the operand's raw bytes (04 §6: the byte plumbing lives in
/// `platform/`; `as_encoded_bytes` is the platform's own encoding, so the walk is the
/// same everywhere — on a platform whose separators are not `/` the operand is one step,
/// the degraded path the card's platform note allows).
fn dir_steps(operand: &Path) -> Vec<DirStep> {
    let bytes = operand.as_os_str().as_encoded_bytes();
    if bytes.is_empty() {
        return Vec::new();
    }
    let mut steps: Vec<DirStep> = Vec::new();
    let mut fs = PathBuf::new();
    if bytes.first() == Some(&b'/') {
        fs.push("/");
    }
    // The mkancesdirs scan: boundaries only at interior slashes.
    let mut start = usize::from(bytes.first() == Some(&b'/'));
    let mut i = start;
    while i < bytes.len() {
        if bytes[i] == b'/' && i + 1 < bytes.len() {
            push_step(&mut steps, &mut fs, &bytes[start..i], &bytes[..i]);
            start = i + 1;
        }
        i += 1;
    }
    // The final component: everything after the last interior slash. Its announced text
    // is the whole operand, trailing slashes included.
    let tail = &bytes[start..];
    push_step(&mut steps, &mut fs, trim_end_slashes(tail), bytes);
    steps
}

/// Adds one step: `token` is the component text the filesystem path accumulates (`.` is
/// dropped, everything else — including `..` — is kept), `msg` the announced text.
fn push_step(steps: &mut Vec<DirStep>, fs: &mut PathBuf, token: &[u8], msg: &[u8]) {
    if !token.is_empty() && token != b"." {
        fs.push(crate::platform::path_from_bytes(token));
    }
    // An all-dot operand (`.`, `./`) still has to act on something: `.` is the operand.
    if fs.as_os_str().is_empty() {
        fs.push(".");
    }
    steps.push(DirStep {
        fs: fs.clone(),
        msg: crate::platform::os_string_from_bytes(msg),
    });
}

fn trim_end_slashes(b: &[u8]) -> &[u8] {
    let mut n = b.len();
    while n > 0 && b[n - 1] == b'/' {
        n -= 1;
    }
    &b[..n]
}

/// Whether the path text ends in a slash — a raw-text test: `Path::ends_with` compares
/// components, and a trailing slash is not one.
fn ends_with_slash(p: &Path) -> bool {
    p.as_os_str().as_encoded_bytes().last() == Some(&b'/')
}

/// GNU's copy.c reads an empty destination name as `.` (`drelname = *dst_relname ?
/// dst_relname : "."`, copy.c:2217); messages keep quoting the operand itself.
fn empty_as_dot(p: &Path) -> &Path {
    if p.as_os_str().is_empty() {
        Path::new(".")
    } else {
        p
    }
}

// ------------------------------------------------------------------ the copy path

impl Runner<'_, '_, '_> {
    fn do_standard(&mut self, uid: Option<u32>, gid: Option<u32>) {
        // With `-t` every operand is a source and DEST is the `-t` directory; without it
        // the last operand is DEST and the rest are the sources.
        let dest_buf: PathBuf = match &self.a.target_directory {
            Some(t) => PathBuf::from(t),
            None => PathBuf::from(&self.a.operands[self.a.operands.len() - 1]),
        };
        let dest: &Path = dest_buf.as_path();
        let sources: Vec<PathBuf> = if self.a.target_directory.is_some() {
            self.a.operands.iter().map(PathBuf::from).collect()
        } else {
            self.a.operands[..self.a.operands.len() - 1]
                .iter()
                .map(PathBuf::from)
                .collect()
        };
        // `-t DIR`: the directory must exist and be one (measured: `failed to access
        // '<t>': <strerror>` / `Not a directory`, fatal). `-D` tolerates a missing target
        // (measured: `install -D -t nodir src` creates it and exits 0; GNU's check is
        // `target_dirfd_valid || (mkdir_and_install && errno == ENOENT)`).
        if let Some(t) = &self.a.target_directory {
            let t = Path::new(t);
            match self.ctx.fs().metadata(t, true) {
                Err(e) if !(self.a.create_leading && e.kind() == io::ErrorKind::NotFound) => {
                    self.fail(format!("failed to access {}", Self::q(t)), t, &e);
                    return;
                }
                Err(_) => {} // `-D`: `make_dir` below creates it
                Ok(m) if m.kind != FileKind::Dir => {
                    self.error(format!("failed to access {}: Not a directory", Self::q(t)));
                    return;
                }
                Ok(_) => {}
            }
        } else if sources.len() > 1 {
            // Several sources: DEST must exist and be a directory (measured: `target
            // '<dest>': <strerror>` / `Not a directory`, fatal).
            match self.ctx.fs().metadata(dest, true) {
                Err(e) => {
                    self.fail(format!("target {}", Self::q(dest)), dest, &e);
                    return;
                }
                Ok(m) if m.kind != FileKind::Dir => {
                    self.error(format!("target {}: Not a directory", Self::q(dest)));
                    return;
                }
                Ok(_) => {}
            }
        }
        // `-T` with a directory destination (measured: `cannot overwrite directory
        // '<dest>' with non-directory`, fatal). GNU lstats the destination here (its
        // `use_lstat`), so a symlink to a directory is not a directory: it is unlinked
        // and replaced (measured: `install -T src dlink` with `dlink -> realdir` exits 0).
        if self.a.no_target_directory
            && self
                .ctx
                .fs()
                .metadata(dest, false)
                .is_ok_and(|m| m.kind == FileKind::Dir)
        {
            self.error(format!(
                "cannot overwrite directory {} with non-directory",
                Self::q(dest)
            ));
            return;
        }
        // `-D`: create the leading directories. For `-t` that is the target directory
        // itself (measured: `install -D -t dir …` prints `creating directory 'dir'`); for a
        // single source it is DEST's parent (measured: `-D src x/y/z/dst` creates `x`,
        // `x/y`, `x/y/z`). Several sources need no leading directories: DEST exists.
        let mut leading: Option<(PathBuf, DirHandle)> = None;
        if self.a.create_leading {
            let parent = if let Some(t) = &self.a.target_directory {
                Some(Path::new(t))
            } else if sources.len() == 1 {
                dest.parent().filter(|p| !p.as_os_str().is_empty())
            } else {
                None
            };
            let parent = parent.map(Path::to_path_buf);
            // GNU's `install_file_in_file_parents` short-circuits: when the leading
            // directories fail, the copy is not attempted (measured: `-D f dlink/sub/f`
            // prints one `cannot create directory` line and no `cannot create regular
            // file`).
            if let Some(p) = parent {
                match self.make_dir(&p, DEFAULT_MODE, false, uid, gid) {
                    Ok(d) => leading = d.map(|d| (p, d)),
                    Err(()) => return,
                }
            }
        }
        // GNU's copy.c reads an empty destination name as `.` (`drelname = *dst_relname
        // ? dst_relname : "."`, copy.c:2217), so `install a ''` and `install -D a ''` hit
        // the overwrite-directory rule and are refused (measured: `cannot overwrite
        // directory '' with non-directory`, exit 1). The empty name is the DEST itself
        // (never a join), and step 4b answers it.
        let dest_is_dir = if self.a.target_directory.is_some() {
            true
        } else if self.a.no_target_directory {
            false
        } else {
            sources.len() > 1
                || self
                    .ctx
                    .fs()
                    .metadata(empty_as_dot(dest), true)
                    .is_ok_and(|m| m.kind == FileKind::Dir)
        };
        // The directory the files go into, entered once: the one `-D` made or went through, or
        // the one that is there. If it cannot be entered, by path: each file says why.
        let into = match leading {
            Some((p, d)) if !dest_is_dir || p == dest => Some((p, d)),
            above if dest_is_dir => {
                let above = above.as_ref().filter(|(p, _)| dest.parent() == Some(p));
                let at = self.ctx.fs().at(above.map(|(_, d)| d), empty_as_dot(dest));
                match at.enter_dir(true) {
                    Ok(d) => Some((dest.to_path_buf(), d)),
                    Err(e) if e.kind() == io::ErrorKind::PermissionDenied => None,
                    Err(e) => {
                        self.fail(format!("failed to access {}", Self::q(dest)), dest, &e);
                        return;
                    }
                }
            }
            _ => None,
        };
        for src in &sources {
            if self.ctx.cancelled() {
                return;
            }
            // The empty DEST keeps its own text as the destination operand (the
            // messages quote it, `''`); GNU's copy reads it as `.` (drelname, copy.c:2217)
            // for its stat and its join, which step 3 (`dst_l`) and step 4b mirror.
            let dst = if dest_is_dir {
                if dest.as_os_str().is_empty() {
                    dest.to_path_buf()
                } else {
                    match src.file_name() {
                        Some(name) => dest.join(name),
                        None => dest.join(src),
                    }
                }
            } else {
                dest.to_path_buf()
            };
            let dir = into
                .as_ref()
                .filter(|(p, _)| dst.parent() == Some(p.as_path()))
                .map(|(_, d)| d);
            self.copy_one(src, &dst, dir, uid, gid);
        }
    }

    /// One source to one destination. Every per-source error here is GNU's `error (0, …)`:
    /// the record, status 1, and the next source goes on being tried (measured).
    fn copy_one(
        &mut self,
        src: &Path,
        dst: &Path,
        dir: Option<&DirHandle>,
        uid: Option<u32>,
        gid: Option<u32>,
    ) {
        // the destination, through its directory's handle where `-D` left one
        let fs = self.ctx.fs().clone();
        let to = fs.at(dir, dst);
        // 0. GNU's copy.c lstats the destination first (copy.c's `dst_sb`, lstat because
        // install unlinks the destination before opening), and a stat that fails for
        // anything but ENOENT is `cannot stat '<dst>': <strerror>` before any source work
        // (G12 round 1 finding 6: `install a b/` with `b` a regular file — the trailing
        // slash makes the lstat answer ENOTDIR — says `cannot stat 'b/': Not a
        // directory`, measured). An empty destination name is GNU's `drelname = *name
        // ? name : "."` (copy.c): `install a ''` and `install -D a ''` are the
        // overwrite-directory line naming `''` (step 4b answers it once the empty name is
        // read as `.`; measured, both exit 1, nothing installed).
        if ends_with_slash(dst) {
            match to.metadata(false) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => {
                    self.fail(format!("cannot stat {}", Self::q(dst)), dst, &e);
                    return;
                }
                _ => {}
            }
        }
        // 1. The source is stat'ed first (measured: `cannot stat '<src>': <strerror>`, and
        // the run goes on with the next source).
        let src_meta = match self.ctx.fs().metadata(src, true) {
            Ok(m) => m,
            Err(e) => {
                self.fail(format!("cannot stat {}", Self::q(src)), src, &e);
                return;
            }
        };
        // 2. A directory source is omitted (measured: `omitting directory '<src>'`).
        if src_meta.kind == FileKind::Dir {
            self.error(format!("omitting directory {}", Self::q(src)));
            return;
        }
        // 3. Source and destination are the same file (measured: dev+ino; GNU checks this
        // with or without `-b`, unlike uucore, which checks it only with a backup —
        // `UPSTREAM.md`). The destination is compared with the identity GNU's copy.c
        // sees — its `dst_sb` is an **lstat** when the destination is unlinked before
        // opening (`use_lstat`), which a symbolic link destination is (G12 round 1
        // finding 4): a link to the source is not "the same file", it is unlinked and
        // replaced (measured: `a la` exits 0 and leaves `la` a regular file at 0755;
        // `-b` renames the old link to the backup). The followed identity stays the one
        // the `-C`, just-created and directory checks below use.
        // GNU's drelname fallback reads the empty DEST as `.` (copy.c:2217); the
        // messages still quote the operand, `''`.
        let dst_l = if dst.as_os_str().is_empty() {
            Path::new(".")
        } else {
            dst
        };
        let dest_meta = fs.at(dir, dst_l).metadata(true).ok();
        let same_file = src_meta.identity().is_some_and(|id| {
            // A symbolic-link destination is never the same file: its lstat identity
            // (the link's own inode) cannot be a hard link of a regular file, and the
            // kernel's unlink would drop the link anyway.
            let dest_is_link = fs
                .at(dir, dst_l)
                .metadata(false)
                .is_ok_and(|m| m.kind == FileKind::Symlink);
            !dest_is_link
                && dest_meta
                    .as_ref()
                    .and_then(|m| m.identity())
                    .is_some_and(|di| id == di)
        });
        if same_file {
            self.error(format!(
                "{} and {} are the same file",
                Self::q(src),
                Self::q(dst)
            ));
            return;
        }
        // 4. `-C`: an equal destination is left alone entirely (card §7 pitfall 8:
        // nothing written, mtime unchanged, no row).
        if self.a.compare && !self.need_copy(src, &src_meta, to, dest_meta.as_ref()) {
            return;
        }
        // A destination this invocation just created is not overwritten by a later source
        // (measured: `-t dir a a`, `install a a dir`; the file keeps its content). The
        // guard compares the destination's current identity with the recorded one, so a
        // destination that was replaced in between is not guarded; numbered backups are
        // exempt (GNU's comment: "it works fine if you use --backup=numbered").
        if self.a.backup != BackupMethod::Numbered
            && self.just_created.iter().any(|(p, id)| {
                p == dst && dest_meta.as_ref().and_then(|m| m.identity()).as_ref() == id.as_ref()
            })
        {
            self.error(format!(
                "will not overwrite just-created {} with {}",
                Self::q(dst),
                Self::q(src)
            ));
            return;
        }
        // 4b. A directory destination cannot be overwritten by a non-directory source
        // (GNU src/copy.c:2483; measured: `install file d1` with `d1/file` a directory,
        // and with `-C`, `-b`, `--backup=numbered` and `-m`, all give the same line — the
        // check precedes the backup logic. The `-T` check in `do_standard` fires earlier
        // with the same wording). GNU's `dst_sb` is an lstat, so a symlink to a directory
        // does not count here either; it is unlinked and replaced like a dangling link.
        let dest_lstat_dir = if dst.as_os_str().is_empty() {
            // GNU's drelname fallback: the empty name is `.`.
            true
        } else {
            to.metadata(false)
                .ok()
                .is_some_and(|m| m.kind == FileKind::Dir)
        };
        if dest_lstat_dir {
            // The empty DEST is GNU's `drelname` fallback (`.`), which the empty-DEST
            // arm of the copy driver sends here; the line names the operand, `''`.
            let quoted = if dst.as_os_str().is_empty() {
                Self::q(Path::new(""))
            } else {
                Self::q(dst)
            };
            self.error(format!(
                "cannot overwrite directory {} with non-directory",
                quoted
            ));
            return;
        }
        // 5. An existing destination: back it up, or unlink it with a `removed` line
        // (measured: `-v -b` prints only the `(backup: …)` suffix, never `removed`;
        // `-v` without `-b` prints `removed '<dst>'`). GNU stats the destination with
        // lstat, because install unlinks any existing destination before opening it
        // (`unlink_dest_before_opening = true`, src/install.c:264; copy.c's `use_lstat`):
        // a dangling symlink therefore counts as an existing destination and is unlinked
        // like any other (measured: `removed 'c'`, then the copy line, and the symlink is
        // replaced by a regular file). The follow-stat above still drives the same-file
        // and `-C` checks.
        let dest_exists = dest_meta.is_some() || to.metadata(false).is_ok();
        let backup_path = if dest_exists {
            match self.backup_dest(src, dir, to) {
                Ok(p) => p,
                Err(()) => return, // the error was reported by backup_dest
            }
        } else {
            None
        };
        // 6. The `-v` line comes **before** the copy (measured: `install -v a nodir/b`
        // prints the pair and then `cannot create regular file 'b': …`; the denied `-o`
        // reports after it). A backup adds its row before the copy row (the text renderer
        // folds it into the copy line's `(backup: …)` suffix, GNU's shape; the structured
        // view gets both).
        if let Some(bak) = &backup_path {
            self.row(Some(dst), bak, action::BACKUP);
        }
        self.row(Some(src), dst, action::COPY);
        // 7. Create the destination at 0600 and copy into it (measured: the created file
        // is 0600 until `-m`'s mode is applied after the copy). The open is **exclusive**
        // (`O_CREAT|O_EXCL`, GNU's `new_dst`, copy.c): the destination does not exist at
        // this point (step 5 unlinked it or renamed it to the backup), and `O_EXCL` is
        // what makes a symlink planted between step 5 and here fail instead of being
        // written through into the link's target (G12 round 1 finding 1: measured with a
        // 400-run racer, GNU wrote into the victim 0 times, gvnix's plain open 19).
        #[cfg(test)]
        BEFORE_DEST_OPEN.with(|h| {
            if let Some(f) = &mut *h.borrow_mut() {
                f(dst);
            }
        });
        let mut wh = match to.open_write(WriteOpts {
            create: true,
            exclusive: true,
            truncate: true,
            mode: Some(CREATE_MODE),
            ..WriteOpts::default()
        }) {
            Ok(h) => h,
            Err(e) => {
                if e.kind() == io::ErrorKind::AlreadyExists {
                    // GNU's `new_dst` retry: EEXIST on a name that is now a symlink is
                    // `not writing through dangling symlink '<dst>'` (measured); anything
                    // else that is already there keeps GNU's open-side line.
                    let is_link = to
                        .metadata(false)
                        .is_ok_and(|m| m.kind == FileKind::Symlink);
                    if is_link {
                        self.error(format!(
                            "not writing through dangling symlink {}",
                            Self::q(dst)
                        ));
                    } else {
                        self.fail(
                            format!("cannot create regular file {}", Self::q(dst)),
                            dst,
                            &e,
                        );
                    }
                    return;
                }
                // GNU's copy.c improves this diagnostic: the kernel answers EISDIR for a
                // destination that ends in a slash, and copy.c turns that into ENOTDIR
                // before reporting it (copy.c:1493-1496; measured: `-D f missing_dir/`
                // prints `cannot create regular file 'missing_dir/': Not a directory`).
                let e = if ends_with_slash(dst) && e.kind() == io::ErrorKind::IsADirectory {
                    io::Error::new(io::ErrorKind::NotADirectory, "Not a directory")
                } else {
                    e
                };
                self.fail(
                    format!("cannot create regular file {}", Self::q(dst)),
                    dst,
                    &e,
                );
                return;
            }
        };
        // GNU's `--debug` line (`copy.c`'s `emit_debug`, at the end of `copy_reg`) follows
        // the copy pair. Its first value is `unknown` when the source is empty — the
        // `copy_file_range` loop never runs for a zero-length source, so the offload value
        // is never set away from its `unknown` initial — and `yes` otherwise (measured:
        // `--debug` on an empty source says `unknown`, on any non-empty source `yes`). It
        // goes to stdout only when the output is text: `--emit jsonl` and the row path
        // (`GVNIX_TEST_FORCE_ROWS`) have no text stream for it, exactly as the text
        // formatter's own lines are suppressed there.
        if self.a.debug && self.io.out().renders_text() {
            let offload = if src_meta.size == 0 { "unknown" } else { "yes" };
            let line =
                format!("copy offload: {offload}, reflink: unsupported, sparse detection: no\n");
            self.io.out().bytes(line.as_bytes());
        }
        if let Err(e) = self.copy_contents(src, &mut wh) {
            self.fail(
                format!("cannot install {} to {}", Self::q(src), Self::q(dst)),
                dst,
                &e,
            );
            return;
        }
        // GNU records the created destination's identity after the copy (`copy.c`'s
        // `record_file`), and takes it by name; here it is the file that was written. The
        // same goes for the owner, the mode and the times below.
        let created_id = wh.metadata().ok().and_then(|m| m.identity());
        self.just_created.push((dst.to_path_buf(), created_id));
        // 8. Ownership before mode (chown(2) clears setuid/setgid, and a failed chown must
        // not leave a mode carrying them already applied — measured: the denied `-o`
        // leaves the destination at 0600 and the chmod is skipped).
        let mut own_failed = false;
        if (uid.is_some() || gid.is_some())
            && let Err(e) = wh.set_owner(uid, gid)
        {
            self.fail(
                format!("cannot change ownership of {}", Self::q(dst)),
                dst,
                &e,
            );
            own_failed = true;
        }
        if !own_failed {
            let mode = self.mode_for(false);
            if let Err(e) = wh.set_mode(mode) {
                self.fail(
                    format!(
                        "{}: chmod failed with error {}",
                        Self::q(dst),
                        error_text(&e)
                    ),
                    dst,
                    &e,
                );
            }
        }
        // 9. `-p`: the source's timestamps.
        if self.a.preserve_timestamps
            && let Err(e) = wh.set_times(src_meta.atime, src_meta.mtime)
        {
            self.fail(format!("failed to set times of {}", Self::q(dst)), dst, &e);
        }
        drop(wh);
        // 10. `-s`: the strip program, on the installed file. A failure removes the file
        // and the run goes on with the next source (measured). On a spawn failure the
        // copy block is printed a second time — GNU's child flushed the stdout buffer it
        // inherited (see [`StripOutcome::SpawnFailed`]).
        if self.a.strip && self.strip_file(dst) == StripOutcome::SpawnFailed {
            if let Some(bak) = &backup_path {
                self.row(Some(dst), bak, action::BACKUP);
            }
            self.row(Some(src), dst, action::COPY);
        }
    }

    /// The bytes of one file into the writer, in [`COPY_BUF`] chunks.
    fn copy_contents(&mut self, src: &Path, wh: &mut WriteHandle) -> io::Result<()> {
        let mut rh = self.ctx.fs().open_read(src)?;
        let mut buf = vec![0u8; COPY_BUF];
        loop {
            if self.ctx.cancelled() {
                return Err(io::Error::new(io::ErrorKind::Interrupted, "cancelled"));
            }
            let n = rh.read(&mut buf)?;
            if n == 0 {
                break;
            }
            wh.write_all(&buf[..n])?;
        }
        wh.flush()?;
        Ok(())
    }

    /// The backup of an existing destination, or `None` when no backup is made. `Err(())`
    /// when the error was reported (the source is not copied then).
    ///
    /// The methods are uucore's (`backup_control.rs`), with GNU's messages: the simple
    /// backup is `dest + suffix`, the numbered one `dest + ".~1~"`, `.~2~`, … (the first
    /// that does not exist, counted with `symlink_metadata` so a dangling link counts), and
    /// `existing` is numbered when a numbered backup exists, simple otherwise.
    fn backup_dest(
        &mut self,
        src: &Path,
        dir: Option<&DirHandle>,
        to: At<'_>,
    ) -> Result<Option<PathBuf>, ()> {
        let dst = to.path();
        match self.a.backup {
            BackupMethod::None => {
                // No backup: the destination is unlinked, with a `removed` line (measured).
                if self.a.verbose {
                    self.row(None, dst, action::REMOVED);
                }
                if let Err(e) = to.remove_file() {
                    // GNU's wording (src/copy.c: `cannot remove %s` with quoteaf + errno).
                    self.fail(format!("cannot remove {}", Self::q(dst)), dst, &e);
                    return Err(());
                }
                Ok(None)
            }
            method => {
                let Some(bak) = self.backup_path(dir, dst, method) else {
                    return Ok(None);
                };
                // Renaming the destination over the source would leave nothing to install
                // from, so refuse (uucore's `backup_would_destroy_source`, GNU's wording
                // with its two spaces after the semicolon, measured).
                if self.would_destroy_source(src, dir, &bak) {
                    self.error(format!(
                        "backing up {} might destroy source;  {} not copied",
                        Self::q(dst),
                        Self::q(src)
                    ));
                    return Err(());
                }
                if let Err(e) = to.rename_in_place(bak.file_name().unwrap_or_default()) {
                    self.fail(format!("cannot backup {}", Self::q(dst)), dst, &e);
                    return Err(());
                }
                Ok(Some(bak))
            }
        }
    }

    /// The backup path for an existing destination, or `None` when the method makes none
    /// (`BackupMethod::None` never gets here).
    fn backup_path(
        &self,
        dir: Option<&DirHandle>,
        dst: &Path,
        method: BackupMethod,
    ) -> Option<PathBuf> {
        match method {
            BackupMethod::None => None,
            BackupMethod::Simple => Some(self.simple_backup_path(dst)),
            BackupMethod::Numbered => self.numbered_backup_path(dir, dst),
            BackupMethod::Existing => {
                // Numbered if a numbered backup already exists, simple otherwise (uucore's
                // `existing_backup_path`, measured: `-b` on a destination with no backups
                // makes `dst~`).
                let mut name = dst
                    .file_name()
                    .map(|n| n.to_os_string())
                    .unwrap_or_default();
                name.push(".~1~");
                let first = match dst.parent() {
                    Some(p) if !p.as_os_str().is_empty() => p.join(name),
                    _ => PathBuf::from(name),
                };
                if self.ctx.fs().at(dir, &first).metadata(false).is_ok() {
                    self.numbered_backup_path(dir, dst)
                } else {
                    Some(self.simple_backup_path(dst))
                }
            }
        }
    }

    /// `dest + suffix` (uucore's `simple_backup_path`).
    fn simple_backup_path(&self, dst: &Path) -> PathBuf {
        let mut name = dst
            .file_name()
            .map(|n| n.to_os_string())
            .unwrap_or_default();
        name.push(self.a.suffix.as_os_str());
        match dst.parent() {
            Some(p) if !p.as_os_str().is_empty() => p.join(name),
            _ => PathBuf::from(name),
        }
    }

    /// `dest + ".~1~"`, `.~2~`, … — the first that does not exist, counted with
    /// `symlink_metadata` so a dangling link counts as existing (uucore's
    /// `numbered_backup_path`).
    fn numbered_backup_path(&self, dir: Option<&DirHandle>, dst: &Path) -> Option<PathBuf> {
        for i in 1u32.. {
            let mut name = dst
                .file_name()
                .map(|n| n.to_os_string())
                .unwrap_or_default();
            name.push(format!(".~{i}~"));
            let cand = match dst.parent() {
                Some(p) if !p.as_os_str().is_empty() => p.join(name.clone()),
                _ => PathBuf::from(name.clone()),
            };
            if self.ctx.fs().at(dir, &cand).metadata(false).is_err() {
                return Some(cand);
            }
            if i == u32::MAX {
                return None;
            }
        }
        None
    }

    /// uucore's `backup_would_destroy_source` / GNU's `source_is_dst_backup`: the backup
    /// rename would land on the source itself, so refuse. GNU gates on the file names first
    /// (the source's final component must be the destination's final component plus the
    /// suffix — a hard link under an unrelated name is not refused), then compares the
    /// source with the backup path by inode, so `a~`, `./a~` and an absolute spelling are
    /// all recognized. Only the simple and existing methods can (a numbered backup never
    /// reuses an existing name).
    fn would_destroy_source(&self, src: &Path, dir: Option<&DirHandle>, bak: &Path) -> bool {
        if !matches!(self.a.backup, BackupMethod::Simple | BackupMethod::Existing) {
            return false;
        }
        let Some(name) = bak.file_name() else {
            return false;
        };
        let Some(src_name) = src.file_name() else {
            return false;
        };
        // Name gate: the backup name is `dest + suffix`; the source must spell that name.
        if src_name != name {
            return false;
        }
        // Then compare the files themselves rather than how they were spelled. If the
        // backup does not exist yet there is nothing to destroy.
        let Some(src_id) = self
            .ctx
            .fs()
            .metadata(src, true)
            .ok()
            .and_then(|m| m.identity())
        else {
            return false;
        };
        self.ctx
            .fs()
            .at(dir, bak)
            .metadata(true)
            .ok()
            .and_then(|m| m.identity())
            .is_some_and(|id| id == src_id)
    }

    /// uucore's `need_copy` for `-C`: the destination is left alone only when it would not
    /// change at all — same mode (including the special bits), same owner where one was
    /// asked for, same size, same timestamps under `-p`, same contents.
    fn need_copy(
        &self,
        src: &Path,
        src_meta: &FileMeta,
        to: At<'_>,
        dst_meta: Option<&FileMeta>,
    ) -> bool {
        let Some(dm) = dst_meta else {
            return true; // no destination: always copy
        };
        // A symbolic-link destination is always replaced.
        if to
            .metadata(false)
            .is_ok_and(|m| m.kind == FileKind::Symlink)
        {
            return true;
        }
        let extra_mode: u32 = 0o7000;
        let all_modes: u32 = 0o7777;
        let mode = self.mode_for(false);
        let src_mode = src_meta.mode.unwrap_or(0);
        let dst_mode = dm.mode.unwrap_or(0);
        if mode & extra_mode != 0 || src_mode & extra_mode != 0 || dst_mode & extra_mode != 0 {
            return true;
        }
        if mode != dst_mode & all_modes {
            return true;
        }
        if src_meta.kind != FileKind::File || dm.kind != FileKind::File {
            return true;
        }
        if src_meta.size != dm.size {
            return true;
        }
        if self.a.preserve_timestamps && src_meta.mtime != dm.mtime {
            return true;
        }
        // The ownership checks are the privileged ones (uucore gates them on root).
        if self.ctx.process_ids().map(|p| p.euid).unwrap_or(0) == 0 {
            if let (Some(_), _) = (&self.a.owner, &self.a.group) {
                let uid = self.a.owner.as_ref().and_then(|s| self.resolve_id(s, true));
                if uid.is_some_and(|u| u != dm.uid.unwrap_or(u32::MAX)) {
                    return true;
                }
            }
            match &self.a.group {
                Some(g) => {
                    let gid = self.resolve_id(g, false);
                    if gid.is_some_and(|g| g != dm.gid.unwrap_or(u32::MAX)) {
                        return true;
                    }
                }
                None => {
                    // uucore's `needs_copy_for_ownership`: the group the file would get
                    // (the directory's when it is setgid, the process's otherwise).
                    let euid = self.ctx.process_ids().map(|p| p.euid).unwrap_or(0);
                    if dm.uid != Some(euid) {
                        return true;
                    }
                    let expected_gid = to
                        .path()
                        .parent()
                        .and_then(|p| self.ctx.fs().metadata(p, true).ok())
                        .filter(|m| m.mode.is_some_and(|m| m & 0o2000 != 0))
                        .and_then(|m| m.gid)
                        .or_else(|| self.ctx.process_ids().ok().map(|p| p.egid));
                    if let Some(g) = expected_gid
                        && dm.gid != Some(g)
                    {
                        return true;
                    }
                }
            }
        }
        !self.contents_equal(src, to)
    }

    /// Whether two files have the same bytes, in [`COPY_BUF`] chunks.
    fn contents_equal(&self, a: &Path, b: At<'_>) -> bool {
        let mut ra = match self.ctx.fs().open_read(a) {
            Ok(h) => h,
            Err(_) => return false,
        };
        let mut rb = match b.open_read() {
            Ok(h) => h,
            Err(_) => return false,
        };
        let mut ba = vec![0u8; COPY_BUF];
        let mut bb = vec![0u8; COPY_BUF];
        loop {
            let na = match ra.read(&mut ba) {
                Ok(0) => 0,
                Ok(n) => n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => return false,
            };
            let nb = match rb.read(&mut bb) {
                Ok(0) => 0,
                Ok(n) => n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => return false,
            };
            if na != nb || ba[..na] != bb[..nb] {
                return false;
            }
            if na == 0 {
                return true;
            }
        }
    }

    /// `-s`: run the strip program on the installed file. A failure removes the file and
    /// reports GNU's two messages (measured: `cannot run '<prog>': <strerror>` when the
    /// program is not there, then `strip process terminated abnormally` for every failure;
    /// uucore's `- exit code: N` suffix and `strip program failed` wording differ —
    /// `UPSTREAM.md`).
    fn strip_file(&mut self, dst: &Path) -> StripOutcome {
        // A name that starts with a hyphen would be an option to the strip program
        // (uucore's `strip_file`). The test is on the raw bytes: a hyphen is ASCII on
        // every platform's encoding.
        let arg = if dst.as_os_str().as_encoded_bytes().first() == Some(&b'-') {
            let mut p = PathBuf::from(".");
            p.push(dst);
            p
        } else {
            dst.to_path_buf()
        };
        let prog = match &self.a.strip_program {
            Some(p) => p.as_os_str(),
            None => std::ffi::OsStr::new("strip"),
        };
        let cmd: OsString = prog.to_os_string();
        let args = [arg.as_os_str().to_os_string()];
        let spawned = self
            .ctx
            .spawn_external(&cmd, &args, &EnvDelta::default(), self.io);
        let child = match spawned {
            Ok(c) => c,
            Err(e) => {
                let text = match &e {
                    RunError::Io(e) => error_text(e),
                    other => other.to_string(),
                };
                self.error(format!("cannot run {}: {}", Self::q(Path::new(prog)), text));
                let _ = self.ctx.fs().remove_file(dst);
                self.error("strip process terminated abnormally".to_string());
                return StripOutcome::SpawnFailed;
            }
        };
        match child.run_with(self.io, self.ctx) {
            Ok(st) if st.is_ok() => StripOutcome::Ok,
            _ => {
                let _ = self.ctx.fs().remove_file(dst);
                self.error("strip process terminated abnormally".to_string());
                StripOutcome::Abnormal
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gvnix_applet_api::testing::{RunOutput, run, run_env};
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    /// One in-process run (the shape `applets/cp/src/run.rs` uses). What is asserted here
    /// is behaviour the pinned reference was measured doing — `tests/golden/` records GNU's
    /// own bytes for the same arguments and `tests/gnu-diff.yaml` runs the matrix against
    /// it. What these tests add is the part no text comparison can see: the mode, the
    /// times, the inode, the link, and what was *not* created.
    ///
    /// A token starting with `@` is a path under the test's own directory; every other
    /// token is passed through, so flags are written as they are. (`@` is a legal first
    /// character of a file name; it is only a marker inside this module.)
    fn r(d: &Path, args: &[&str]) -> RunOutput {
        // One run at a time, because a run asks for the process umask by setting it: the
        // comment on `crate::TEST_RUNS` has the measurement.
        let _one_run_at_a_time = crate::TEST_RUNS.lock().unwrap_or_else(|e| e.into_inner());
        let v: Vec<String> = args.iter().map(|a| argv(d, a)).collect();
        let v: Vec<&str> = v.iter().map(String::as_str).collect();
        run::<crate::Install>(&v, b"")
    }

    fn argv(d: &Path, a: &str) -> String {
        match a.strip_prefix('@') {
            Some(rest) => d.join(rest).to_str().expect("utf-8 path").to_owned(),
            None => a.to_owned(),
        }
    }

    /// A directory of our own for one test: the operands are absolute, so a run does not
    /// care what the process working directory is, and the name keeps parallel tests apart.
    struct Scratch(PathBuf);

    impl AsRef<Path> for Scratch {
        fn as_ref(&self) -> &Path {
            &self.0
        }
    }

    impl std::ops::Deref for Scratch {
        type Target = Path;
        fn deref(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            // A test may have chmodded a directory (the `-d` resets and the owner-denied
            // case both leave odd modes); open it back up, then remove.
            let _ = chmod_tree(&self.0, 0o700);
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn dir(name: &str) -> Scratch {
        let d = std::env::temp_dir().join(format!("gvnix-install-unit-{name}"));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).expect("scratch dir");
        Scratch(d)
    }

    /// Every directory under `d` to `mode`, shallowest first (the scratch trees here are
    /// flat enough that one pass is enough).
    fn chmod_tree(d: &Path, mode: u32) -> io::Result<()> {
        fn walk(d: &Path, mode: u32) -> io::Result<()> {
            let _ = fs::set_permissions(d, fs::Permissions::from_mode(mode));
            for e in fs::read_dir(d)? {
                let p = e?.path();
                if p.is_dir() {
                    walk(&p, mode)?;
                }
            }
            Ok(())
        }
        walk(d, mode)
    }

    fn write(d: &Path, name: &str, bytes: &[u8]) {
        let path = d.join(name);
        if let Some(p) = path.parent() {
            fs::create_dir_all(p).expect("create parent");
        }
        fs::write(&path, bytes).expect("write");
    }

    fn md(d: &Path, name: &str) -> fs::Metadata {
        fs::symlink_metadata(d.join(name)).unwrap_or_else(|e| panic!("stat {name}: {e}"))
    }

    fn got(d: &Path, name: &str) -> Vec<u8> {
        fs::read(d.join(name)).unwrap_or_else(|e| panic!("reading {name}: {e}"))
    }

    fn mode(d: &Path, name: &str) -> u32 {
        // `PermissionsExt::mode` returns the raw st_mode: the file-type bits are masked
        // off so the assertions read as permission bits.
        md(d, name).permissions().mode() & 0o7777
    }

    fn is_symlink(d: &Path, name: &str) -> bool {
        md(d, name).file_type().is_symlink()
    }

    fn exists(d: &Path, name: &str) -> bool {
        d.join(name).exists()
    }

    fn mtime_of(d: &Path, name: &str) -> SystemTime {
        md(d, name).modified().expect("mtime")
    }

    fn set_mtime(d: &Path, name: &str, secs: i64) {
        let t = UNIX_EPOCH + Duration::from_secs(secs.max(0) as u64);
        let f = fs::OpenOptions::new()
            .write(true)
            .open(d.join(name))
            .expect("open");
        f.set_times(fs::FileTimes::new().set_modified(t))
            .expect("set mtime");
    }

    fn out(o: &RunOutput) -> String {
        String::from_utf8_lossy(&o.stdout).into_owned()
    }

    fn err(o: &RunOutput) -> String {
        String::from_utf8_lossy(&o.stderr).into_owned()
    }

    // ---------------------------------------------------------------- standard copy

    /// Pitfall 1: a source at 0600 installed to a new destination yields 0755 — GNU's
    /// default (`root_perm = 0755`), never the source's mode, never the umask.
    #[test]
    fn a_new_file_is_0755_not_the_sources_mode() {
        let d = dir("new-file-mode");
        write(&d, "a", b"A\n");
        fs::set_permissions(d.join("a"), fs::Permissions::from_mode(0o600)).unwrap();
        let o = r(&d, &["@a", "@b"]);
        assert_eq!(o.code, 0, "{}", err(&o));
        assert_eq!(got(&d, "b"), b"A\n");
        assert_eq!(mode(&d, "b"), 0o755);
    }

    #[test]
    fn m_mode_is_applied_numeric_and_symbolic() {
        let d = dir("m-mode");
        write(&d, "a", b"A\n");
        let o = r(&d, &["-m", "640", "@a", "@b"]);
        assert_eq!(o.code, 0, "{}", err(&o));
        assert_eq!(mode(&d, "b"), 0o640);
        let o = r(&d, &["-m", "4755", "@a", "@c"]);
        assert_eq!(o.code, 0, "{}", err(&o));
        assert_eq!(mode(&d, "c"), 0o4755);
        let o = r(&d, &["-m", "u=rw,go=r", "@a", "@e"]);
        assert_eq!(o.code, 0, "{}", err(&o));
        assert_eq!(mode(&d, "e"), 0o644);
    }

    /// docs/etc/cve1.md CVE-2026-35355: uutils install unlinked the destination and
    /// created it without O_EXCL, so a new file could land at the wrong mode — or be
    /// swapped under between the unlink and the create. The outcome: a new file lands
    /// at exactly the mode `-m` asked for, `0600` here (the mode a secret is installed
    /// with; `m_mode_is_applied_numeric_and_symbolic` covers the other spellings). The
    /// O_EXCL ordering itself is a race and needs the syscall harness
    /// (docs/etc/cve1.md step 2).
    #[test]
    fn cve_2026_35355_a_new_file_lands_at_the_requested_600() {
        let d = dir("cve-35355");
        write(&d, "a", b"A\n");
        let o = r(&d, &["-m", "600", "@a", "@b"]);
        assert_eq!(o.code, 0, "{}", err(&o));
        assert_eq!(mode(&d, "b"), 0o600);
        assert_eq!(got(&d, "b"), b"A\n");
    }

    #[test]
    fn verbose_prints_the_copy_pair() {
        let d = dir("verbose");
        write(&d, "a", b"A\n");
        let o = r(&d, &["-v", "@a", "@b"]);
        assert_eq!(o.code, 0, "{}", err(&o));
        let a = d.join("a").display().to_string();
        let b = d.join("b").display().to_string();
        assert_eq!(out(&o), format!("'{a}' -> '{b}'\n"));
    }

    #[test]
    fn debug_prints_the_copy_pair_and_the_offload_line() {
        let d = dir("debug");
        write(&d, "a", b"A\n");
        let o = r(&d, &["--debug", "@a", "@b"]);
        assert_eq!(o.code, 0, "{}", err(&o));
        assert!(out(&o).contains("-> "), "{}", out(&o));
        assert!(
            out(&o).contains("copy offload: yes, reflink: unsupported, sparse detection: no"),
            "{}",
            out(&o)
        );
        // A 0-byte source never enters the offload loop: GNU reports `unknown` (measured).
        write(&d, "z", b"");
        let o = r(&d, &["--debug", "@z", "@bz"]);
        assert_eq!(o.code, 0, "{}", err(&o));
        assert!(
            out(&o).contains("copy offload: unknown, reflink: unsupported"),
            "{}",
            out(&o)
        );
    }

    #[test]
    fn a_megabyte_come_out_whole() {
        let d = dir("copy-1mib");
        let big: Vec<u8> = (0..1_048_576).map(|i| (i % 251) as u8).collect();
        write(&d, "a", &big);
        let o = r(&d, &["@a", "@b"]);
        assert_eq!(o.code, 0, "{}", err(&o));
        assert_eq!(got(&d, "b"), big);
    }

    // ------------------------------------------------------------------- backups

    #[test]
    fn backup_renames_an_existing_destination_to_a_tilde() {
        let d = dir("backup-simple");
        write(&d, "a", b"NEW\n");
        write(&d, "b", b"OLD\n");
        let o = r(&d, &["-b", "@a", "@b"]);
        assert_eq!(o.code, 0, "{}", err(&o));
        assert_eq!(got(&d, "b"), b"NEW\n");
        assert_eq!(got(&d, "b~"), b"OLD\n");
    }

    #[test]
    fn backup_numbered_and_existing() {
        let d = dir("backup-numbered");
        write(&d, "a", b"NEW\n");
        write(&d, "b", b"OLD\n");
        let o = r(&d, &["--backup=numbered", "@a", "@b"]);
        assert_eq!(o.code, 0, "{}", err(&o));
        assert_eq!(got(&d, "b.~1~"), b"OLD\n");
        // `existing` numbers when `dst.~1~` is already there (GNU's backup-file.c);
        // what it backs up is what `b` holds now — NEW, from the run above.
        write(&d, "b.~1~", b"OLDER\n");
        let o = r(&d, &["-b", "@a", "@b"]);
        assert_eq!(o.code, 0, "{}", err(&o));
        assert_eq!(got(&d, "b.~2~"), b"NEW\n");
    }

    #[test]
    fn suffix_comes_from_s_or_the_environment() {
        let d = dir("backup-suffix");
        write(&d, "a", b"NEW\n");
        write(&d, "b", b"OLD\n");
        let o = r(&d, &["-S", ".bak", "--backup=simple", "@a", "@b"]);
        assert_eq!(o.code, 0, "{}", err(&o));
        assert_eq!(got(&d, "b.bak"), b"OLD\n");
        // G12 round 1 finding 2: `-S` alone implies the backup method in GNU 9.4
        // (measured: `install -S .bak a b` leaves `b.bak`; `-S ''`/`-S a/b` fall back to
        // `~` and still back up).
        write(&d, "c", b"OLD\n");
        let o = r(&d, &["-S", ".bak", "@a", "@c"]);
        assert_eq!(o.code, 0, "{}", err(&o));
        assert_eq!(got(&d, "c.bak"), b"OLD\n");
        // `$SIMPLE_BACKUP_SUFFIX` when `--suffix` is absent — read by `-b` (measured).
        write(&d, "e", b"OLD\n");
        let _lock = crate::TEST_RUNS.lock().unwrap_or_else(|e| e.into_inner());
        let v: Vec<String> = ["-b", "@a", "@e"].iter().map(|a| argv(&d, a)).collect();
        let v: Vec<&str> = v.iter().map(String::as_str).collect();
        let o = run_env::<crate::Install>(&v, b"", &[("SIMPLE_BACKUP_SUFFIX", ".env")]);
        assert_eq!(o.code, 0, "{}", err(&o));
        assert_eq!(got(&d, "e.env"), b"OLD\n");
    }

    /// Pitfall: the backup rename would land on the source itself (GNU's
    /// `source_is_dst_backup`): refused, and the destination is left alone.
    #[test]
    fn backup_would_destroy_source_is_refused() {
        let d = dir("backup-destroy");
        write(&d, "a~", b"SRC\n");
        write(&d, "a", b"DST\n");
        let o = r(&d, &["-b", "@a~", "@a"]);
        assert_eq!(o.code, 1);
        assert!(err(&o).contains("might destroy source"), "{}", err(&o));
        assert_eq!(got(&d, "a"), b"DST\n");
        assert_eq!(got(&d, "a~"), b"SRC\n");
    }

    // -------------------------------------------------------------------- compare

    #[test]
    fn compare_leaves_an_identical_destination_alone() {
        let d = dir("compare-equal");
        write(&d, "a", b"A\n");
        write(&d, "b", b"A\n");
        fs::set_permissions(d.join("b"), fs::Permissions::from_mode(0o755)).unwrap();
        let before = mtime_of(&d, "b");
        let o = r(&d, &["-C", "@a", "@b"]);
        assert_eq!(o.code, 0, "{}", err(&o));
        assert_eq!(out(&o), "");
        assert_eq!(mtime_of(&d, "b"), before);
    }

    #[test]
    fn compare_copies_when_anything_differs() {
        let d = dir("compare-differs");
        write(&d, "a", b"A\n");
        // Different content.
        write(&d, "b", b"B\n");
        fs::set_permissions(d.join("b"), fs::Permissions::from_mode(0o755)).unwrap();
        let o = r(&d, &["-C", "@a", "@b"]);
        assert_eq!(o.code, 0, "{}", err(&o));
        assert_eq!(got(&d, "b"), b"A\n");
        // Same content, different mode: still copied (the mode would change).
        write(&d, "a", b"A\n");
        write(&d, "c", b"A\n");
        fs::set_permissions(d.join("c"), fs::Permissions::from_mode(0o644)).unwrap();
        let o = r(&d, &["-C", "@a", "@c"]);
        assert_eq!(o.code, 0, "{}", err(&o));
        assert_eq!(mode(&d, "c"), 0o755);
        // A symlink destination is always replaced (measured).
        std::os::unix::fs::symlink("/nonexistent/x", d.join("s")).unwrap();
        let o = r(&d, &["-C", "@a", "@s"]);
        assert_eq!(o.code, 0, "{}", err(&o));
        assert!(!is_symlink(&d, "s"));
        assert_eq!(got(&d, "s"), b"A\n");
    }

    // ------------------------------------------------------------------ timestamps

    #[test]
    fn preserve_timestamps_copies_the_times() {
        let d = dir("preserve");
        write(&d, "a", b"A\n");
        set_mtime(&d, "a", 978_307_200); // 2001-01-01, well before the pinned test clock
        let o = r(&d, &["-p", "@a", "@b"]);
        assert_eq!(o.code, 0, "{}", err(&o));
        assert_eq!(mtime_of(&d, "b"), mtime_of(&d, "a"));
    }

    /// `-u` and `-x` are not GNU 9.4 install options (measured: `invalid option -- 'u'`,
    /// `unrecognized option '--update'`); the card's flag table has neither. Both are
    /// refused by the option parser with GNU's getopt text.
    #[test]
    fn update_and_one_file_system_are_not_options() {
        let d = dir("no-update");
        write(&d, "a", b"A\n");
        for flag in ["-u", "--update", "-x", "--one-file-system"] {
            let o = r(&d, &[flag, "@a", "@b"]);
            assert_eq!(o.code, 1, "{flag}: {}", out(&o));
            let want = if flag.starts_with("--") {
                format!("unrecognized option '{flag}'")
            } else {
                format!("invalid option -- '{}'", flag.trim_start_matches('-'))
            };
            assert!(err(&o).contains(&want), "{flag}: {}", err(&o));
            assert!(
                err(&o).contains("Try 'install --help'"),
                "{flag}: {}",
                err(&o)
            );
            assert!(!exists(&d, "b"), "{flag} installed anyway");
        }
    }

    // ------------------------------------------------------- same file, just made

    #[test]
    fn a_source_that_is_its_own_destination_is_refused() {
        let d = dir("same-file");
        write(&d, "a", b"A\n");
        let o = r(&d, &["@a", "@a"]);
        assert_eq!(o.code, 1);
        assert!(err(&o).contains("are the same file"), "{}", err(&o));
    }

    #[test]
    fn a_just_created_destination_is_not_overwritten() {
        let d = dir("just-created");
        write(&d, "a", b"A\n");
        fs::create_dir_all(d.join("tgt")).unwrap();
        let o = r(&d, &["-t", "@tgt", "@a", "@a"]);
        assert_eq!(o.code, 1);
        assert!(
            err(&o).contains("will not overwrite just-created"),
            "{}",
            err(&o)
        );
    }

    // ----------------------------------------------------------------- error paths

    #[test]
    fn a_missing_source_is_reported() {
        let d = dir("missing-src");
        write(&d, "b", b"OLD\n");
        let o = r(&d, &["@nosrc", "@b"]);
        assert_eq!(o.code, 1);
        assert!(err(&o).contains("cannot stat"), "{}", err(&o));
        assert_eq!(got(&d, "b"), b"OLD\n");
    }

    /// Pitfall 3: the destination's directory does not exist.
    #[test]
    fn a_missing_destination_directory_is_reported() {
        let d = dir("missing-parent");
        write(&d, "a", b"A\n");
        let o = r(&d, &["@a", "@nodir/x"]);
        assert_eq!(o.code, 1);
        assert!(
            err(&o).contains("cannot create regular file"),
            "{}",
            err(&o)
        );
        assert!(err(&o).contains("No such file or directory"), "{}", err(&o));
    }

    #[test]
    fn a_directory_source_is_omitted() {
        let d = dir("omitting");
        fs::create_dir_all(d.join("adir")).unwrap();
        write(&d, "b", b"OLD\n");
        let o = r(&d, &["@adir", "@b"]);
        assert_eq!(o.code, 1);
        assert!(err(&o).contains("omitting directory"), "{}", err(&o));
        assert_eq!(got(&d, "b"), b"OLD\n");
    }

    #[test]
    fn owner_and_group_names_are_resolved_or_refused() {
        let d = dir("owner-names");
        write(&d, "a", b"A\n");
        let o = r(&d, &["-o", "nosuchuser", "@a", "@b"]);
        assert_eq!(o.code, 1);
        assert!(err(&o).contains("invalid user"), "{}", err(&o));
        let o = r(&d, &["-g", "nosuchgrp", "@a", "@c"]);
        assert_eq!(o.code, 1);
        assert!(err(&o).contains("invalid group"), "{}", err(&o));
    }

    /// Pitfall 5: `-o root` from an unprivileged run. The copy line comes first (measured),
    /// then the refusal; the destination stays at the create mode and the chmod is skipped.
    #[test]
    fn a_denied_owner_leaves_the_create_mode() {
        let d = dir("owner-denied");
        write(&d, "a", b"A\n");
        let o = r(&d, &["-o", "root", "@a", "@b"]);
        assert_eq!(o.code, 1);
        assert!(
            err(&o).contains("cannot change ownership of"),
            "{}",
            err(&o)
        );
        assert!(exists(&d, "b"));
        assert_eq!(mode(&d, "b"), 0o600);
    }

    // -------------------------------------------------------------------- strip

    #[test]
    fn strip_runs_the_program_and_keeps_the_file() {
        let d = dir("strip-ok");
        write(&d, "a", b"A\n");
        let o = r(&d, &["-s", "--strip-program=/bin/true", "@a", "@b"]);
        assert_eq!(o.code, 0, "{}", err(&o));
        assert_eq!(got(&d, "b"), b"A\n");
    }

    /// Pitfall 7: the strip program cannot be run (ENOENT). The destination is not left
    /// behind (measured: `dst NOT created`).
    #[test]
    fn a_strip_spawn_failure_reports_and_removes() {
        let d = dir("strip-enoent");
        write(&d, "a", b"A\n");
        let o = r(
            &d,
            &["-s", "--strip-program=/nonexistent/strip", "@a", "@b"],
        );
        assert_eq!(o.code, 1);
        assert!(
            err(&o).contains("cannot run '/nonexistent/strip'"),
            "{}",
            err(&o)
        );
        assert!(
            err(&o).contains("strip process terminated abnormally"),
            "{}",
            err(&o)
        );
        assert!(!exists(&d, "b"));
    }

    #[test]
    fn a_strip_exit_failure_removes_the_file() {
        let d = dir("strip-fail");
        write(&d, "a", b"A\n");
        write(&d, "badstrip.sh", b"#!/bin/sh\nexit 1\n");
        fs::set_permissions(d.join("badstrip.sh"), fs::Permissions::from_mode(0o755)).unwrap();
        let prog = d.join("badstrip.sh").display().to_string();
        let o = r(&d, &["-s", &format!("--strip-program={prog}"), "@a", "@b"]);
        assert_eq!(o.code, 1);
        assert!(
            err(&o).contains("strip process terminated abnormally"),
            "{}",
            err(&o)
        );
        assert!(!exists(&d, "b"));
    }

    /// GNU's doubled `-v` pair on a strip *spawn* failure: the child flushed the stdout
    /// buffer it inherited (measured: `-v -b -s` with no strip in PATH).
    #[test]
    fn a_spawn_failure_prints_the_pair_twice() {
        let d = dir("strip-doubled");
        write(&d, "a", b"NEW\n");
        write(&d, "b", b"OLD\n");
        let o = r(
            &d,
            &[
                "-v",
                "-b",
                "-s",
                "--strip-program=/nonexistent/strip",
                "@a",
                "@b",
            ],
        );
        assert_eq!(o.code, 1);
        let a = d.join("a").display().to_string();
        let b = d.join("b").display().to_string();
        let bak = d.join("b~").display().to_string();
        // Both lines carry the annotation: the backup row precedes each copy row, and
        // the reprint after the failed spawn emits the pair again (measured).
        assert_eq!(
            out(&o),
            format!("'{a}' -> '{b}' (backup: '{bak}')\n'{a}' -> '{b}' (backup: '{bak}')\n")
        );
        assert_eq!(got(&d, "b~"), b"OLD\n"); // the backup was made before the strip
        assert!(!exists(&d, "b"));
    }

    #[test]
    fn strip_program_without_s_warns_and_is_ignored() {
        let d = dir("strip-nowarn");
        write(&d, "a", b"A\n");
        let o = r(&d, &["--strip-program=/bin/true", "@a", "@b"]);
        assert_eq!(o.code, 0, "{}", err(&o));
        assert!(
            err(&o).contains("WARNING: ignoring --strip-program option"),
            "{}",
            err(&o)
        );
        assert_eq!(got(&d, "b"), b"A\n");
    }

    // ------------------------------------------------------------- symlink dests

    /// A dangling symlink at the destination is replaced (GNU unlinks before opening,
    /// `src/install.c:264`; measured: `removed 'c'` then the copy, exit 0).
    #[test]
    fn a_dangling_symlink_destination_is_replaced() {
        let d = dir("dangling");
        write(&d, "a", b"A\n");
        std::os::unix::fs::symlink("/nonexistent/x", d.join("c")).unwrap();
        let o = r(&d, &["@a", "@c"]);
        assert_eq!(o.code, 0, "{}", err(&o));
        assert!(!is_symlink(&d, "c"));
        assert_eq!(got(&d, "c"), b"A\n");
    }

    /// A symlink-to-directory at the destination is followed for the copy (the directory
    /// rule uses lstat, but the copy path resolves the link); `-T` replaces it (measured).
    #[test]
    fn a_symlink_to_a_directory_is_followed_unless_t() {
        let d = dir("symlink-dir");
        write(&d, "a", b"A\n");
        fs::create_dir_all(d.join("realdir")).unwrap();
        std::os::unix::fs::symlink("realdir", d.join("dlink")).unwrap();
        let o = r(&d, &["@a", "@dlink"]);
        assert_eq!(o.code, 0, "{}", err(&o));
        assert!(exists(&d, "realdir/a"));
        // `-T`: the link itself is unlinked and replaced (lstat says symlink, not Dir).
        let o = r(&d, &["-T", "@a", "@dlink"]);
        assert_eq!(o.code, 0, "{}", err(&o));
        assert!(!is_symlink(&d, "dlink"));
        assert_eq!(got(&d, "dlink"), b"A\n");
    }

    /// G12 round 1 finding 1 (the install race): a symlink planted at the destination
    /// after the unlink step must never be written through — the victim's bytes must stay
    /// put, and the message must be GNU's (`copy.c`, `new_dst`: `O_CREAT|O_EXCL` fails
    /// with EEXIST on a link, `not writing through dangling symlink`). Measured with
    /// race.sh (a racer keeps planting the link while install runs 400 times): GNU 0 of
    /// 400, gvnix before this fix 19 of 400.
    #[test]
    fn a_planted_symlink_destination_is_never_written_through() {
        let d = dir("race-planted");
        write(&d, "a", b"SRC\n");
        write(&d, "victim", b"VICTIM\n");
        // The racer's move: `dst` does not exist at the "does not exist" check and the
        // unlink step, then a symlink to `victim` appears right before the open (the hook
        // fires between the two). The exclusive open must refuse with GNU's line, the
        // victim must keep its bytes, and the planted link must be left alone.
        let dst = d.join("dst");
        let hook_dst = dst.clone();
        BEFORE_DEST_OPEN.with(|h| {
            *h.borrow_mut() = Some(Box::new(move |p: &Path| {
                if p == hook_dst {
                    let _ = std::os::unix::fs::symlink("victim", p);
                }
            }));
        });
        let o = r(&d, &["@a", "@dst"]);
        BEFORE_DEST_OPEN.with(|h| *h.borrow_mut() = None);
        assert_eq!(o.code, 1, "{}", out(&o));
        assert!(
            err(&o).contains(&format!(
                "not writing through dangling symlink '{}'",
                dst.display()
            )),
            "{}",
            err(&o)
        );
        assert_eq!(
            got(&d, "victim"),
            b"VICTIM\n",
            "the link was written through"
        );
        assert!(is_symlink(&d, "dst"), "the planted link must be left alone");
    }

    /// G12 round 1 finding 4: a destination that is a symlink to the source is not "the
    /// same file" for GNU (copy.c lstats the destination, `use_lstat`): the link is
    /// unlinked and replaced with a regular file at the default mode (measured: `a la`,
    /// `-v a la` printing `removed 'la'`, `-C a la`, `-b a la` backing the link up as
    /// `la~`, `--backup=numbered a la` as `la.~1~` — all exit 0, `la` a regular file at
    /// 0755 afterwards).
    #[test]
    fn a_symlink_to_the_source_is_replaced_not_refused() {
        let d = dir("symlink-to-src");
        write(&d, "a", b"A\n");
        std::os::unix::fs::symlink("a", d.join("la")).unwrap();
        let o = r(&d, &["-v", "@a", "@la"]);
        assert_eq!(o.code, 0, "{}", err(&o));
        assert!(!is_symlink(&d, "la"));
        assert_eq!(got(&d, "la"), b"A\n");
        assert_eq!(mode(&d, "la"), 0o755);
        let la = d.join("la").display().to_string();
        let src = d.join("a").display().to_string();
        assert_eq!(out(&o), format!("removed '{la}'\n'{src}' -> '{la}'\n"));
        // `-b`: the old link goes to the backup (`la~` is the link, not the file it named).
        std::os::unix::fs::symlink("a", d.join("lb")).unwrap();
        let o = r(&d, &["-b", "@a", "@lb"]);
        assert_eq!(o.code, 0, "{}", err(&o));
        assert!(is_symlink(&d, "lb~"), "the backup must be the old link");
        assert_eq!(fs::read_link(d.join("lb~")).unwrap(), Path::new("a"));
        assert_eq!(got(&d, "lb"), b"A\n");
    }

    /// G12 round 1 finding 6: the destination wordings. `install a b/` with `b` a regular
    /// file is GNU's `cannot stat 'b/': Not a directory` (copy.c lstats the destination);
    /// `install a ''` and `install -D a ''` are `cannot overwrite directory '' with
    /// non-directory` (GNU's empty-name-is-the-`.` fallback), both exit 1, nothing
    /// installed.
    #[test]
    fn the_two_destination_wordings() {
        let d = dir("wordings");
        write(&d, "a", b"A\n");
        write(&d, "b", b"B\n");
        let o = r(&d, &["@a", "@b/"]);
        assert_eq!(o.code, 1);
        assert!(
            err(&o).contains(&format!(
                "cannot stat '{}': Not a directory",
                d.join("b/").display()
            )),
            "{}",
            err(&o)
        );
        assert_eq!(got(&d, "b"), b"B\n", "b must be untouched");
        let o = r(&d, &["@a", ""]);
        assert_eq!(o.code, 1);
        assert!(
            err(&o).contains("cannot overwrite directory '' with non-directory"),
            "{}",
            err(&o)
        );
        let o = r(&d, &["-D", "@a", ""]);
        assert_eq!(o.code, 1);
        assert!(
            err(&o).contains("cannot overwrite directory '' with non-directory"),
            "{}",
            err(&o)
        );
    }

    /// `cannot overwrite directory <dst> with non-directory`: lstat says directory, the
    /// source is not (measured, with and without `-T`).
    #[test]
    fn a_real_directory_destination_is_not_overwritten() {
        let d = dir("dir-dest");
        write(&d, "a", b"A\n");
        fs::create_dir_all(d.join("realdir")).unwrap();
        let o = r(&d, &["-T", "@a", "@realdir"]);
        assert_eq!(o.code, 1);
        assert!(
            err(&o).contains("cannot overwrite directory"),
            "{}",
            err(&o)
        );
        // Without `-T` the directory is the destination *directory*: the copy goes inside.
        let o = r(&d, &["@a", "@realdir"]);
        assert_eq!(o.code, 0, "{}", err(&o));
        assert!(exists(&d, "realdir/a"));
    }

    // ----------------------------------------------------------------- directories

    /// Pitfall 2: `-d d1 d2` makes both, both 0755.
    #[test]
    fn d_makes_both_directories_at_0755() {
        let d = dir("d-dirs");
        let o = r(&d, &["-d", "@d1", "@d2"]);
        assert_eq!(o.code, 0, "{}", err(&o));
        assert!(d.join("d1").is_dir() && d.join("d2").is_dir());
        assert_eq!(mode(&d, "d1"), 0o755);
        assert_eq!(mode(&d, "d2"), 0o755);
    }

    /// `-d` on an existing directory chmods it to the effective mode (measured: a 0700
    /// directory comes back 0755); on an existing file it refuses with GNU's locale-quoted
    /// message; on a dangling symlink the chmod of the final component fails (measured).
    #[test]
    fn d_on_existing_paths() {
        let d = dir("d-existing");
        fs::create_dir_all(d.join("exdir")).unwrap();
        fs::set_permissions(d.join("exdir"), fs::Permissions::from_mode(0o700)).unwrap();
        let o = r(&d, &["-d", "@exdir"]);
        assert_eq!(o.code, 0, "{}", err(&o));
        assert_eq!(mode(&d, "exdir"), 0o755);

        write(&d, "exfile", b"x\n");
        let o = r(&d, &["-d", "@exfile"]);
        assert_eq!(o.code, 1);
        assert!(err(&o).contains("cannot create directory"), "{}", err(&o));
        assert!(err(&o).contains("File exists"), "{}", err(&o));

        std::os::unix::fs::symlink("/nonexistent/x", d.join("dl")).unwrap();
        let o = r(&d, &["-d", "@dl"]);
        assert_eq!(o.code, 1);
        assert!(
            err(&o).contains("cannot change permissions of"),
            "{}",
            err(&o)
        );
    }

    /// `-D` creates the destination's leading directories (0755) and installs the file;
    /// `-D -t` creates the target directory itself (measured).
    #[test]
    fn d_leading_dirs_and_target() {
        let d = dir("d-leading");
        write(&d, "a", b"A\n");
        let o = r(&d, &["-D", "@a", "@d1/d2/d3"]);
        assert_eq!(o.code, 0, "{}", err(&o));
        assert!(d.join("d1").is_dir() && d.join("d1/d2").is_dir());
        assert_eq!(mode(&d, "d1"), 0o755);
        assert_eq!(got(&d, "d1/d2/d3"), b"A\n");
        let o = r(&d, &["-D", "-t", "@tgt", "@a"]);
        assert_eq!(o.code, 0, "{}", err(&o));
        assert!(d.join("tgt").is_dir());
        assert_eq!(got(&d, "tgt/a"), b"A\n");
    }

    /// `-vd` announces every component it creates, in GNU's `mkancesdirs.c` shape: `.`
    /// components are dropped from the filesystem path but kept in the announced text,
    /// trailing slashes stay on the final component.
    #[test]
    fn v_d_announces_each_created_component() {
        let d = dir("vd-announce");
        let o = r(&d, &["-vd", "@dir4/./cal"]);
        assert_eq!(o.code, 0, "{}", err(&o));
        let dir4 = d.join("dir4").display().to_string();
        assert_eq!(
            out(&o),
            format!(
                "install: creating directory '{dir4}'\ninstall: creating directory '{dir4}/./cal'\n"
            )
        );
        assert!(d.join("dir4/cal").is_dir() && !d.join("dir4/dir4").exists());
        // with a mode, `.` at the end and `..` in the middle act on the directory meant
        let o = r(&d, &["-d", "-m", "700", "@dir5/sub/.", "@dir5/sub/../sub2"]);
        assert_eq!(o.code, 0, "{}", err(&o));
        assert_eq!(
            (mode(&d, "dir5/sub"), mode(&d, "dir5/sub2")),
            (0o700, 0o700)
        );
        assert!(!d.join("dir5/sub/sub").exists() && !d.join("dir5/sub/dir5").exists());
        let o = r(&d, &["-vd", "@tx/"]);
        assert_eq!(o.code, 0, "{}", err(&o));
        // The announced text keeps the trailing slash (measured: `-vd tx/` -> 'tx/');
        // the filesystem path drops it (the step above).
        assert_eq!(
            out(&o),
            format!(
                "install: creating directory '{}/'\n",
                d.join("tx").display()
            )
        );
        let o = r(&d, &["-vd", "@dir1/."]);
        assert_eq!(o.code, 0, "{}", err(&o));
        assert_eq!(
            out(&o),
            format!(
                "install: creating directory '{}'\n",
                d.join("dir1").display()
            )
        );
    }

    // ------------------------------------------------------------- target dir (-t)

    #[test]
    fn t_installs_into_the_target_directory() {
        let d = dir("t-target");
        write(&d, "a", b"A\n");
        write(&d, "b", b"B\n");
        fs::create_dir_all(d.join("tgt")).unwrap();
        let o = r(&d, &["-t", "@tgt", "@a", "@b"]);
        assert_eq!(o.code, 0, "{}", err(&o));
        assert_eq!(got(&d, "tgt/a"), b"A\n");
        assert_eq!(got(&d, "tgt/b"), b"B\n");
    }

    #[test]
    fn t_needs_an_existing_directory_unless_d() {
        let d = dir("t-missing");
        write(&d, "a", b"A\n");
        let o = r(&d, &["-t", "@nodir", "@a"]);
        assert_eq!(o.code, 1);
        assert!(err(&o).contains("failed to access"), "{}", err(&o));
        let o = r(&d, &["-D", "-t", "@made", "@a"]);
        assert_eq!(o.code, 0, "{}", err(&o));
        assert!(d.join("made").is_dir());
    }

    // ---------------------------------------------------------- dir_steps (pure)

    /// The raw-text walk `make_dir` announces from: `.` components are dropped from the
    /// filesystem path but kept in the announced text; trailing slashes stay on the last
    /// component; an empty operand is no steps.
    #[test]
    fn dir_steps_walks_the_raw_text() {
        let steps = dir_steps(Path::new("a/b/c"));
        assert_eq!(steps.len(), 3);
        assert_eq!(steps[0].fs, Path::new("a"));
        assert_eq!(steps[2].fs, Path::new("a/b/c"));
        let steps = dir_steps(Path::new("/x/y/"));
        assert_eq!(steps.len(), 2);
        assert_eq!(steps[0].fs, Path::new("/x"));
        assert_eq!(steps[1].fs, Path::new("/x/y"));
        // A `.` component is a step of its own: the filesystem path is unchanged (the
        // step's fs stays `.`), the announced text keeps it. `make_dir` skips announcing
        // the steps whose path did not move — measured: `-vd ./dotx` announces one line.
        let steps = dir_steps(Path::new("./dot"));
        assert_eq!(steps.len(), 2);
        assert_eq!(steps[0].fs, Path::new("."));
        assert_eq!(steps[0].msg.to_str(), Some("."));
        assert_eq!(steps[1].fs, Path::new("./dot"));
        assert_eq!(steps[1].msg.to_str(), Some("./dot"));
        assert!(dir_steps(Path::new("")).is_empty());
        let steps = dir_steps(Path::new("."));
        assert_eq!(steps.len(), 1);
        assert_eq!(steps[0].fs, Path::new("."));
    }

    #[test]
    fn slash_helpers() {
        assert!(ends_with_slash(Path::new("a/")));
        assert!(!ends_with_slash(Path::new("a")));
        assert_eq!(trim_end_slashes(b"a/b///"), b"a/b");
        assert_eq!(trim_end_slashes(b"/"), b"");
    }
}
