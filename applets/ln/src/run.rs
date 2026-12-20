//! `run`: the port of GNU `ln`'s `main` and `do_link` (`ln.c:466-681`, `ln.c:177-399`).
//!
//! The shape follows the C, because that is where the behaviour is: which destination name
//! is written (`ln.c:580-678`), the order of the system calls (link first, then the forced
//! replace — the comment at `ln.c:311-326` explains why POSIX allows it), and the message
//! each failure produces. `ctx.fs()` stands for the `*at` calls: joining `dest_base` to the
//! destination directory gives the same path, and the destination directory is never opened
//! by descriptor here (GNU's `openat` only asks whether it *is* a directory, which
//! `open_dir` answers with a `stat`, with the same `ENOTDIR`/`ELOOP`/`ENOENT`).

use crate::args::{Display, LnArgs};
use crate::pathsplit;
use crate::platform;
use crate::schema::LN;
use crate::upstream::relpath::make_path_relative_to;
use gvnix_applet_api::AuthFs;
use gvnix_applet_api::prelude::*;
use std::ffi::{OsStr, OsString};
use std::io;

fn bytes(s: &OsStr) -> &[u8] {
    s.as_encoded_bytes()
}

fn os(b: &[u8]) -> OsString {
    platform::os_from_bytes(b)
}

/// A name as a `&Path`: the API's file-system calls take paths, `ln`'s names are bytes.
fn p(s: &OsStr) -> &Path {
    Path::new(s)
}

/// An empty operand is an empty pathname, which every system call answers with `ENOENT`.
/// Rust's own path conversion answers it with `InvalidArgument` (`EINVAL`) before the call,
/// and `ln` reads the errno both for its messages and for what it does next
/// (`ln.c:606-607`), so the calls go through here: `ln -s a ''` is
/// `failed to create symbolic link '': No such file or directory`, measured.
fn empty(s: &OsStr) -> Option<io::Error> {
    s.is_empty()
        .then(|| io::Error::from_raw_os_error(platform::ENOENT))
}

/// `AuthFs::metadata` with that rule.
fn stat(fs: &AuthFs, s: &OsStr, follow: bool) -> io::Result<FileMeta> {
    match empty(s) {
        Some(e) => Err(e),
        None => fs.metadata(p(s), follow),
    }
}

/// `quoteaf` (`src/system.h:820-826`): `shell-escape-always`, what `ln` uses for the names in
/// most of its messages.
fn quoteaf(s: &OsStr) -> String {
    quote_name(s, QuoteStyle::ShellEscapeAlways)
}

/// `quotef` (`src/system.h:813-816`): `shell-escape`, used only in the two messages that name
/// a file inside a sentence (`ln.c:205, 230`).
fn quotef(s: &OsStr) -> String {
    quote_name(s, QuoteStyle::ShellEscape)
}

/// One link attempt, as `link_errno` models it in `ln.c`: not tried yet (`-1`), done (`0`),
/// done after replacing an existing name (the negative return of `force_linkat`), or failed
/// with an errno (`> 0`).
#[derive(Debug)]
enum Attempt {
    NotTried,
    Created,
    Replaced,
    Failed(io::Error),
}

impl Attempt {
    /// Whether `main` goes on to treat the last operand as a directory:
    /// `link_errno < 0 || errno == EEXIST || errno == ENOTDIR || errno == EINVAL`
    /// (`ln.c:606-607`).
    fn opens_target_dir(&self) -> bool {
        match self {
            Attempt::NotTried => true,
            Attempt::Failed(e) => {
                e.kind() == io::ErrorKind::AlreadyExists
                    || e.raw_os_error() == Some(platform::ENOTDIR)
                    || e.raw_os_error() == Some(platform::EINVAL)
            }
            _ => false,
        }
    }

    /// `if (link_errno)`: the block that sharpens the diagnostics runs for a failed attempt
    /// and for one never attempted (`ln.c:201`).
    fn attempted(&self) -> bool {
        matches!(self, Attempt::Created | Attempt::Replaced)
    }

    /// Takes the errno of a failed attempt, leaving `NotTried` behind to be overwritten.
    fn take_failed(&mut self) -> Option<io::Error> {
        if !matches!(self, Attempt::Failed(_)) {
            return None;
        }
        match std::mem::replace(self, Attempt::NotTried) {
            Attempt::Failed(e) => Some(e),
            _ => None,
        }
    }
}

/// A destination file created by this run: GNU's `F_triple` (`lib/hash-triple.h:31-36`).
/// It keeps them in a hash table (`ln.c:644-663`); the number of operands is small, so the
/// list is scanned instead — no allocation that grows with a number, and the same answers.
struct DestSet {
    entries: Vec<(Vec<u8>, u64, u64)>,
}

/// `same_nameat` with both names read from the working directory (`lib/same.c:69-148`):
/// the same last component (trailing slashes ignored) in the same directory.
/// `CHECK_TRUNCATION` is false in the reference build (`_POSIX_NO_TRUNC` is 1,
/// `lib/same.c:50-54`), so the truncated-name comparison there is never reached.
fn same_name(fs: &AuthFs, a: &OsStr, b: &OsStr) -> bool {
    let (la, lb) = (
        pathsplit::last_component(bytes(a)),
        pathsplit::last_component(bytes(b)),
    );
    let (na, nb) = (pathsplit::base_len(la), pathsplit::base_len(lb));
    if na != nb || la[..na] != lb[..nb] {
        return false;
    }
    let da = os(pathsplit::dir_name(bytes(a)));
    let db = os(pathsplit::dir_name(bytes(b)));
    match (fs.metadata(p(&da), false), fs.metadata(p(&db), false)) {
        // `/* Shouldn't happen. */ error (1, errno, …)`: the C exits with 1 there. It is
        // unreachable for us: the two directories exist, one of them having just been
        // linked into.
        (Ok(x), Ok(y)) => match (x.identity(), y.identity()) {
            (Some(p), Some(q)) => p == q,
            _ => false,
        },
        _ => false,
    }
}

impl DestSet {
    /// `seen_file` (`lib/file-set.c:61-74`) with `triple_compare` (`lib/hash-triple.c:39-44`):
    /// the same inode *and* `same_name`.
    fn seen(&self, fs: &AuthFs, dest: &OsStr, id: (u64, u64)) -> bool {
        self.entries
            .iter()
            .any(|(name, dev, ino)| (*dev, *ino) == id && same_name(fs, &os(name), dest))
    }

    /// `record_file` (`lib/file-set.c:29-56`): an entry that already matches is kept.
    fn record(&mut self, dest: &OsStr, id: (u64, u64)) {
        let name = bytes(dest).to_vec();
        if !self.entries.iter().any(|e| e.0 == name) {
            self.entries.push((name, id.0, id.1));
        }
    }
}

/// The system call `atomic_link` makes (`ln.c:159-168`) — and the one
/// `force_linkat`/`force_symlinkat` makes when no attempt had been made yet.
fn link_once(a: &LnArgs, fs: &AuthFs, src: &OsStr, dst: &OsStr) -> io::Result<()> {
    if let Some(e) = empty(dst).or_else(|| if a.symbolic { None } else { empty(src) }) {
        return Err(e);
    }
    if a.symbolic {
        fs.symlink(p(src), p(dst), platform::symlink_kind(fs, src))
    } else {
        // `-L` (`ln.c:166-167` passes `AT_SYMLINK_FOLLOW`): the hard link goes to the file the
        // name leads to. `AuthFs::hard_link` has no follow flag
        // (CONTRACT_REQUEST.md §1), so the resolution is done here with the core's own
        // canonicalizer; a failure to resolve is reported by the link attempt below, on the
        // name as given.
        if a.logical {
            // `linkat (AT_FDCWD, source, destdir_fd, dest_base, AT_SYMLINK_FOLLOW)`
            // (`ln.c:166-167, 331-332`): the name is followed to the file it leads to. Resolving it
            // here gives the same errno the kernel would answer for the cases that matter —
            // a dangling link `ENOENT`, a cycle `ELOOP` — after which `do_link` reports the
            // source, as GNU does (`ln.c:191-199`); see CONTRACT_REQUEST.md §1.
            //
            // The kernel's follow is bounded (40 hops, then `ELOOP`); the core's
            // canonicalizer reproduces GNU's cycle test, which compares the *remaining text*
            // of every step (`lib/canonicalize.c:344-362`), so a name that expands to
            // itself — `x` a symbolic link to `x/x` — is followed forever, by GNU there too.
            // `ln -L` never reaches that: the flag goes to the kernel. So ask the kernel
            // first: its answer is the errno `linkat` would have given, which `do_link`
            // reports exactly as GNU's `fstatat` does, and a name the kernel does resolve
            // is a chain of at most 40 links, which the canonicalizer walks in finite time.
            stat(fs, src, true)?;
            let resolved = fs.canonicalize(p(src), CanonMode::Existing)?;
            fs.hard_link(resolved.as_path(), p(dst))
        } else {
            fs.hard_link(p(src), p(dst))
        }
    }
}

/// `atomic_link` as an `Attempt` (`ln.c:159-168`): with `-r` a symbolic link is not
/// attempted there at all — `-1`, so the name is only created after the target text has
/// been made relative. `beware_hard_dir_link` is false in the reference build
/// (`ln.c:574-578`, `lib/unlinkdir.c:47`: a non-root user cannot unlink a directory).
fn atomic_link(a: &LnArgs, fs: &AuthFs, src: &OsStr, dst: &OsStr) -> Attempt {
    if a.symbolic && a.relative {
        return Attempt::NotTried;
    }
    match link_once(a, fs, src, dst) {
        Ok(()) => Attempt::Created,
        Err(e) => Attempt::Failed(e),
    }
}

/// `force_linkat`/`force_symlinkat` (`src/force-link.c:94-126` and `:151-184`): attempt the
/// link when it has not been attempted; give back any error that is not `EEXIST`; replace
/// an existing destination *atomically* — create the link under a temporary name in the
/// destination's directory and rename it over the destination, so the name is never free
/// (the comment at `src/force-link.c:20-24`). GNU's pattern is `CuXXXXXX`
/// (`src/force-link.c:38`): two letters and six characters from a 62-character alphabet.
fn force_link(
    a: &LnArgs,
    fs: &AuthFs,
    rng: &Rng,
    src: &OsStr,
    dst: &OsStr,
    force: bool,
    first: Option<io::Error>,
) -> Attempt {
    let err = match first {
        None => match link_once(a, fs, src, dst) {
            Ok(()) => return Attempt::Created,
            Err(e) => e,
        },
        Some(e) => e,
    };
    if !force || err.kind() != io::ErrorKind::AlreadyExists {
        return Attempt::Failed(err);
    }
    let d = bytes(dst);
    let keep = d.len() - pathsplit::last_component(d).len();
    let mut name = d[..keep].to_vec();
    name.extend_from_slice(b"Cu______");
    const ALPHABET: &[u8; 62] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    // `try_tempname_len` tries a fresh name on every collision (`src/force-link.c:112`,
    // lib/tempname.c); 32 tries is what uutils' `replace_link` allows.
    for _ in 0..32 {
        let n = rng.next_u64();
        for (i, slot) in name[keep + 2..].iter_mut().enumerate() {
            let byte = ((n >> (i * 8)) & 0xff) as usize;
            *slot = ALPHABET[byte % ALPHABET.len()];
        }
        let tmp = os(&name);
        match link_once(a, fs, src, tmp.as_os_str()) {
            Ok(()) => {
                // The temporary is unlinked even after a successful rename: when it and the
                // destination were already the same link the rename changed nothing
                // (`src/force-link.c:117-120`).
                let renamed = fs.rename(Path::new(&tmp), p(dst));
                let _ = fs.remove_file(Path::new(&tmp));
                return match renamed {
                    Ok(()) => Attempt::Replaced,
                    Err(e) => Attempt::Failed(e),
                };
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Attempt::Failed(e),
        }
    }
    // `tempname` gives up with `EEXIST` after its tries (`lib/tempname.c`); GNU would have
    // tried far more names, and the difference is only reachable with 62^6 collisions.
    Attempt::Failed(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "no unique temporary name available in the destination directory",
    ))
}

/// `convert_abs_rel` (`ln.c:123-151`): the target text `-r` stores. Both names are
/// canonicalized with `CAN_MISSING`, by the core's canonicalizer (`ln.c:130-131`), and
/// the second is
/// `dir_name (target)`, not the target: "We don't resolve the full TARGET as the last
/// component could be an existing symlink" (`ln.c:126-127`). If either canonicalization
/// fails — a symlink cycle, for instance — or the result does not fit GNU's `PATH_MAX`
/// buffer, GNU falls back to the operand as given (`ln.c:139-143, 150`,
/// `src/relpath.c:129-130`); only the buffer case says so, and it does not change the
/// exit status.
fn convert_abs_rel(l: &mut Links<'_>, src: &OsStr, dest: &OsStr) -> OsString {
    let fs = l.fs;
    let td = os(pathsplit::dir_name(bytes(dest)));
    // `canonicalize_filename_mode (…, CAN_MISSING)` (`ln.c:130-131`): the core's
    // canonicalizer (`AuthFs::canonicalize`, api-0.47 — the port of `canonicalize.c` that
    // `realpath` and `readlink` use), asked in `CAN_MISSING` mode: links followed, a
    // missing last component allowed. A name the walk cannot resolve (a symlink cycle,
    // `ln.c:139-143`) is an error here and takes the C's fallback below.
    let realdest = fs.canonicalize(p(&td), CanonMode::Missing);
    let realfrom = fs.canonicalize(p(src), CanonMode::Missing);
    if let (Ok(d), Ok(f)) = (realdest, realfrom) {
        let rel = make_path_relative_to(&f, &d);
        let r = bytes(rel.as_os_str());
        if r.len() < platform::PATH_MAX {
            return rel.into_os_string();
        }
        // `error (0, ENAMETOOLONG, "%s", _("generating relative path"))`
        // (`src/relpath.c:129-130`). GNU prints the diagnostic and links the operand as
        // given; measured against it, the run still exits 0, so this is a note and not a
        // failed link (`ok` is left alone).
        l.note("generating relative path", platform::ENAMETOOLONG);
        return src.to_owned();
    }
    src.to_owned()
}

/// What one operand's link needs: the arguments, the file system, the ports to report on,
/// and the set of destinations this run has created.
struct Links<'a> {
    a: &'a LnArgs,
    fs: &'a AuthFs,
    rng: Rng,
    io: &'a mut StageIo,
    /// `dest_set` (`ln.c:82-86`), created only when GNU creates it (`ln.c:644-663`).
    dest_set: Option<DestSet>,
    /// The presence mask `describe()` settled on, after pushdown (04 §2.2).
    present: Vec<bool>,
    any_present: bool,
    /// `ok` in `main` (`ln.c:665, 673, 680`).
    ok: bool,
}

impl Links<'_> {
    /// `error (0, …)`: GNU's text, the run continues, the status becomes 1. The record
    /// carries the errno and code when there is an I/O error behind it (04 §8).
    fn report(&mut self, path: &OsStr, message: String, err: Option<&io::Error>) {
        let mut r = ErrRecord::new(crate::Ln::META.name, message).path(Path::new(path));
        if let Some(e) = err {
            r = r.io(e);
        }
        let _ = self.io.err_record(r);
        self.ok = false;
    }

    /// `error (0, errno, "%s", …)`: a diagnostic that does not fail the run. It is *not*
    /// an error record: the core takes the worst status of a run that writes one
    /// (`registry.rs:321`), and GNU leaves the status alone here (measured: rc 0). So this
    /// is the line itself, program name and all, exactly as the text boundary would render
    /// it. See `CONTRACT_REQUEST.md`.
    fn note(&mut self, message: &str, errno: i32) {
        let e = io::Error::from_raw_os_error(errno);
        let line = format!("{}: {message}: {}", crate::Ln::META.name, error_text(&e));
        let _ = self.io.err().line(line.as_bytes());
    }

    /// The `-v` output of one created link, as a row (04 §9): the text is
    /// `text::LnText`'s, `%s %c> %s` with the destination first and `->` for a symbolic
    /// link, `=>` for a hard one (`ln.c:365-367`).
    fn report_link(&mut self, link: &OsStr, target: &OsStr) -> Flow {
        if !self.any_present {
            return Flow::Continue;
        }
        let kind: &'static str = if self.a.symbolic { "symbolic" } else { "hard" };
        let mut b = self.io.out().row();
        if self.present[LN::TARGET as usize] {
            b = b.set(LN::TARGET, target);
        }
        if self.present[LN::LINK as usize] {
            b = b.set(LN::LINK, link);
        }
        if self.present[LN::KIND as usize] {
            b = b.set(LN::KIND, kind);
        }
        b.emit()
    }

    /// `do_link` (`ln.c:177-399`). `dst_path` is the name the link is created under
    /// (the destination directory joined with the stripped `dest_base`); `dst_text` is the
    /// name GNU quotes in its messages (`dest`, `ln.c:669-672` — with the operand's
    /// trailing slashes still in it, which is why `ln -s a b/` says `'b/'`).
    fn do_link(
        &mut self,
        src: &OsStr,
        dst_path: &OsStr,
        dst_text: &OsStr,
        mut attempt: Attempt,
    ) -> Flow {
        let a = self.a;
        let fs = self.fs;
        if matches!(attempt, Attempt::NotTried) {
            attempt = atomic_link(a, fs, src, dst_path);
        }

        // `if ((link_errno || dest_set) && !symbolic_link) fstatat (AT_FDCWD, source,
        //  &source_stats, nofollow_flag)` (`ln.c:191-199`): `-L` follows the source,
        // `-P` does not.
        let mut src_meta: Option<FileMeta> = None;
        if !a.symbolic && (!attempt.attempted() || self.dest_set.is_some()) {
            // an empty source name is `ENOENT` at the system call, not Rust's `EINVAL`
            match stat(fs, src, a.logical) {
                Ok(m) => src_meta = Some(m),
                Err(e) => {
                    // `error (0, errno, _("failed to access %s"), quoteaf (source))`
                    self.report(
                        src,
                        format!("failed to access {}: {}", quoteaf(src), error_text(&e)),
                        Some(&e),
                    );
                    return Flow::Continue;
                }
            }
        }

        // the target text, as `ln.c:210-211` settles it — before the messages that quote it
        let mut src_text = src.to_owned();

        if !attempt.attempted() {
            let first = attempt.take_failed();

            // `ln.c:203-208`: a directory cannot be hard-linked (`-d`, which the pilot
            // refuses, is the C's `hard_dir_link` guard).
            if !a.symbolic && src_meta.as_ref().is_some_and(|m| m.kind == FileKind::Dir) {
                self.report(
                    src,
                    format!("{}: hard link not allowed for directory", quotef(src)),
                    None,
                );
                return Flow::Continue;
            }

            if a.relative {
                src_text = convert_abs_rel(self, src, dst_text);
            }

            // `force = (remove_existing_files || interactive || backup_type != no_backups)`
            // (`ln.c:213-214`); `-f` is the only one of the three in scope.
            let mut force = a.force;
            if force {
                // `fstatat (destdir_fd, dest_base, &dest_stats, AT_SYMLINK_NOFOLLOW)`
                // (`ln.c:218-219`).
                match stat(fs, dst_path, false) {
                    Err(e) if e.kind() == io::ErrorKind::NotFound => force = false,
                    Err(e) => {
                        self.report(
                            dst_text,
                            format!("failed to access {}: {}", quoteaf(dst_text), error_text(&e)),
                            Some(&e),
                        );
                        return Flow::Continue;
                    }
                    Ok(dest_meta) => {
                        if dest_meta.kind == FileKind::Dir {
                            self.report(
                                dst_text,
                                format!("{}: cannot overwrite directory", quotef(dst_text)),
                                None,
                            );
                            return Flow::Continue;
                        }
                        if self.dest_set.as_ref().is_some_and(|s| {
                            dest_meta
                                .identity()
                                .is_some_and(|id| s.seen(fs, dst_text, id))
                        }) {
                            // `ln.c:233-241`: the destination of a link this same command
                            // made is not clobbered a second time.
                            self.report(
                                dst_text,
                                format!(
                                    "will not overwrite just-created {} with {}",
                                    quoteaf(dst_text),
                                    quoteaf(&src_text)
                                ),
                                None,
                            );
                            return Flow::Continue;
                        }
                        // `ln.c:242-271`: removing DEST would also remove SOURCE when the
                        // two are the same directory entry — one link, or the same name in
                        // the same directory. The C re-stats SOURCE with `stat` (following
                        // links) when the earlier `fstatat` did not happen (the symbolic
                        // case) or failed.
                        if a.force {
                            if src_meta.is_none() {
                                src_meta = fs.metadata(p(&src_text), true).ok();
                            }
                            let same = src_meta.as_ref().is_some_and(|m| {
                                match (m.identity(), dest_meta.identity()) {
                                    (Some(x), Some(y)) if x == y => {
                                        m.nlink == Some(1)
                                            || same_name(fs, src_text.as_os_str(), dst_text)
                                    }
                                    _ => false,
                                }
                            });
                            if same {
                                self.report(
                                    dst_text,
                                    format!(
                                        "{} and {} are the same file",
                                        quoteaf(&src_text),
                                        quoteaf(dst_text)
                                    ),
                                    None,
                                );
                                return Flow::Continue;
                            }
                        }
                        // `ln.c:273-307`: `-i` asks, `-b` moves the destination aside.
                        // Both are out of scope for the pilot, so nothing happens here.
                    }
                }
            }

            // `ln.c:327-333`: the second attempt, `force_symlinkat`/`force_linkat`.
            attempt = force_link(
                a,
                fs,
                &self.rng,
                src_text.as_os_str(),
                dst_path,
                force,
                first,
            );
        }

        match attempt {
            Attempt::Created | Attempt::Replaced => {
                // `record_file (dest_set, dest, &source_stats)` (`ln.c:341-344`)
                if !a.symbolic
                    && let (Some(s), Some(id)) = (
                        self.dest_set.as_mut(),
                        src_meta.as_ref().and_then(|m| m.identity()),
                    )
                {
                    s.record(dst_text, id);
                }
                self.report_link(dst_text, src_text.as_os_str())
            }
            Attempt::Failed(e) => {
                // `ln.c:372-383`: the wording depends on the kind of link and the errno.
                let errno = e.raw_os_error().unwrap_or(0);
                let msg = if a.symbolic {
                    if errno != platform::ENAMETOOLONG && !bytes(&src_text).is_empty() {
                        format!(
                            "failed to create symbolic link {}: {}",
                            quoteaf(dst_text),
                            error_text(&e)
                        )
                    } else {
                        format!(
                            "failed to create symbolic link {} -> {}: {}",
                            quoteaf(dst_text),
                            quoteaf(&src_text),
                            error_text(&e)
                        )
                    }
                } else if errno == platform::EMLINK {
                    // `_("failed to create hard link to %.0s%s")`: `%.0s` swallows the
                    // first argument, so only the source is named (`ln.c:378`).
                    format!(
                        "failed to create hard link to {}: {}",
                        quoteaf(&src_text),
                        error_text(&e)
                    )
                } else if errno == platform::EDQUOT
                    || e.kind() == io::ErrorKind::AlreadyExists
                    || errno == platform::ENOSPC
                    || errno == platform::EROFS
                {
                    format!(
                        "failed to create hard link {}: {}",
                        quoteaf(dst_text),
                        error_text(&e)
                    )
                } else {
                    format!(
                        "failed to create hard link {} => {}: {}",
                        quoteaf(dst_text),
                        quoteaf(&src_text),
                        error_text(&e)
                    )
                };
                self.report(dst_text, msg, Some(&e));
                // `ln.c:385-389` moves a backed-up destination back (`cannot un-backup`);
                // `-b` is out of scope, so there is nothing to undo.
                Flow::Continue
            }
            // unreachable: `attempt` is always an outcome by here
            Attempt::NotTried => Flow::Continue,
        }
    }
}

/// `openat (AT_FDCWD, d, O_PATHSEARCH | O_DIRECTORY | (… ? 0 : O_NOFOLLOW))`
/// (`ln.c:609-633`), with the same answers: `ENOENT` when there is nothing there,
/// `ENOTDIR` for a non-directory, and `ELOOP` for a symbolic link under `-n`. The
/// reference build opens with `O_PATH` (`lib/targetdir.c:31`), which needs no read
/// permission on the directory — the same as a `stat`.
fn open_dir(fs: &AuthFs, d: &OsStr, no_follow: bool) -> Result<(), io::Error> {
    let m = stat(fs, d, !no_follow)?;
    if m.kind == FileKind::Dir {
        Ok(())
    } else {
        // With `-n` the open carries `O_NOFOLLOW`, so a symbolic link is opened as itself
        // (`O_PATH`) and `O_DIRECTORY` then fails: `ENOTDIR`, not `ELOOP` — measured with
        // `cargo xtask gnu-run ln -- -n -t dl a`.
        Err(io::Error::from_raw_os_error(platform::ENOTDIR))
    }
}

/// `case 't'` (`ln.c:529-543`): the target directory is checked while the options are
/// still being read — before the operand rules, and before `--help` when it comes first.
fn check_target_dir(fs: &AuthFs, t: &OsStr) -> Result<(), RunError> {
    match stat(fs, t, true) {
        Err(e) => Err(RunError::Other(format!(
            "failed to access {}: {}",
            quoteaf(t),
            error_text(&e)
        ))),
        Ok(m) if m.kind != FileKind::Dir => Err(RunError::Other(format!(
            "target {} is not a directory",
            quoteaf(t)
        ))),
        Ok(_) => Ok(()),
    }
}

/// The core's rendering of a `UsageError`, for the one carried in `Args.post`
/// (`crates/gvnix-applet-api/src/registry.rs:604-620` prints the same bytes for an
/// `Err` from `parse()`, which the reference's post-loop checks are not allowed to
/// return here — see `run`).
fn report_usage(e: UsageError, io: &mut StageIo) -> Result<Status, RunError> {
    // `Ln::META.name`, not `ctx.applet()`: the in-process harness leaves the context's
    // name empty (`ctx.rs:405-411`, `with_applet` is the runner's). `Links::report`
    // and `Links::note` name the program the same way.
    let prog = crate::Ln::META.name;
    let mut parts: Vec<String> = e.messages().map(|m| format!("{prog}: {m}\n")).collect();
    if e.hint {
        parts.push(format!("Try '{prog} --help' for more information.\n"));
    }
    let text = parts.join("");
    if io.err().bytes(text.as_bytes()) == Flow::Stop {
        return Ok(Status::OK);
    }
    Ok(Status::code(e.code.unwrap_or(1)))
}

fn show(d: Display, io: &mut StageIo) -> Flow {
    let text = match d {
        Display::Help => crate::args::help_text(),
        Display::Version => crate::args::version_text(),
    };
    io.out().bytes(text.as_bytes())
}

pub fn run(a: &LnArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    let fs = ctx.fs();
    // A `-t` is checked in the option loop, so it comes before `--help`/`--version` when it
    // was given first; `parse()` keeps it only in that case (`ln --help -t f` prints the
    // help, `ln -t f --help` reports the target — both measured).
    if let Some(t) = &a.target_directory {
        check_target_dir(fs, t)?;
    }
    // `case 't': if (target_directory) error (EXIT_FAILURE, 0, "multiple target directories
    // specified")` (`ln.c:530-531`): the second occurrence is refused where it is read —
    // after the first occurrence's `stat`/`S_ISDIR` (`ln.c:534-541`), the check the line
    // above has just made, and before `--help` (`ln.c:554`) and every rule after the loop.
    // `parse()` carries the fact because it has no file system (04 §3, REVIEW.md round 1
    // item 4); under a cut it answers this one itself, since the run never happens.
    if a.multiple_target_dirs {
        return report_usage(
            UsageError::fatal("multiple target directories specified", 1),
            io,
        );
    }
    if let Some(d) = a.display {
        if show(d, io) == Flow::Stop {
            return Ok(Status::OK);
        }
        return Ok(io.status());
    }

    // The checks the reference makes after its option loop (`ln.c:565-596`) arrive as
    // `a.post`: `parse()` computes them in GNU's order but cannot report them, because
    // `case 't':` (`ln.c:529-543`) inspects the `-t` value inside the loop — before
    // every post-loop check (REVIEW.md round 1, item 4) — and that inspection needs
    // this file system. `check_target_dir` above is that inspection, so the carried
    // error is reported here: the same bytes and status the core's usage path gives
    // (`UsageError`: `<prog>: <message>`, the "Try" line when `hint`, exit `code`).
    if let Some(e) = a.post.clone() {
        return report_usage(e, io);
    }
    let files = &a.files;
    let mut target_dir = a.target_directory.clone();
    let mut sources: &[OsString] = files;
    let mut attempt = Attempt::NotTried;

    // `if (no_target_directory) { … } else if … else …` (`ln.c:580-634`): with `-T` neither
    // branch is taken, so the last operand is never a directory to link into.
    if a.no_target_dir {
        // the operand count was checked in `parse()`
    } else if files.len() < 2 && target_dir.is_none() {
        // the 2nd form: the link goes in the current directory (`ln.c:597-601`), which is
        // why GNU's own message for `ln a` names `./a`
        target_dir = Some(OsString::from("."));
    } else {
        if files.len() == 2 && target_dir.is_none() {
            // the 1st form is attempted before the last operand is examined (`ln.c:604-605`)
            attempt = atomic_link(a, fs, &files[0], &files[1]);
        }
        if attempt.opens_target_dir() {
            let d = match &target_dir {
                Some(d) => d.clone(),
                None => files[files.len() - 1].clone(),
            };
            match open_dir(fs, &d, a.no_dereference) {
                Ok(()) => {
                    if target_dir.is_none() {
                        sources = &files[..files.len() - 1];
                    }
                    target_dir = Some(d);
                }
                Err(e) => {
                    // `else if (! (n_files == 2 && !target_directory)) error (EXIT_FAILURE,
                    //  err, _("target %s"), quoteaf (d));` (`ln.c:631-632`). Otherwise the
                    // failed open is ignored and `do_link` reports the recorded link error.
                    if !(files.len() == 2 && a.target_directory.is_none()) {
                        return Err(RunError::Other(format!(
                            "target {}: {}",
                            quoteaf(&d),
                            error_text(&e)
                        )));
                    }
                }
            }
        }
    }

    // `dest_set` is created only when a just-created link could be clobbered: more than one
    // destination, `-f`, hard links, and not numbered backups (`ln.c:644-663`).
    let dest_set = if target_dir.is_some() && sources.len() >= 2 && a.force && !a.symbolic {
        Some(DestSet {
            entries: Vec::new(),
        })
    } else {
        None
    };

    let present = io.out().schema().present.clone();
    let any_present = present.iter().any(|p| *p);

    let mut l = Links {
        a,
        fs,
        rng: ctx.rng(),
        io,
        dest_set,
        present,
        any_present,
        ok: true,
    };

    let mut flow = Flow::Continue;
    if let Some(dir) = &target_dir {
        for f in sources {
            if ctx.cancelled() {
                return Ok(Status::cancelled());
            }
            // `dest = file_name_concat (target_directory, last_component (file[i]),
            //  &dest_base); strip_trailing_slashes (dest_base);` (`ln.c:669-672`)
            let (dest, at) =
                pathsplit::file_name_concat(bytes(dir), pathsplit::last_component(bytes(f)));
            let mut path = dest[..at].to_vec();
            path.extend_from_slice(pathsplit::strip_trailing_slashes(&dest[at..]));
            flow = l.do_link(
                f.as_os_str(),
                os(&path).as_os_str(),
                os(&dest).as_os_str(),
                Attempt::NotTried,
            );
            if flow == Flow::Stop {
                break;
            }
        }
    } else {
        // `ok = do_link (file[0], AT_FDCWD, file[1], file[1], link_errno);` (`ln.c:678`)
        flow = l.do_link(
            files[0].as_os_str(),
            files[1].as_os_str(),
            files[1].as_os_str(),
            attempt,
        );
    }

    if flow == Flow::Stop {
        return Ok(Status::OK);
    }
    // `main_exit (ok ? EXIT_SUCCESS : EXIT_FAILURE)` (`ln.c:680`); `io.status()` is already
    // 1 after a soft error, so `set_failed` only matters for a run whose errors were all
    // suppressed. The one diagnostic that must *not* reach `io` is the `-r` note (see
    // `Links::note`).
    if !l.ok {
        l.io.set_failed(1);
    }
    Ok(l.io.status())
}

#[cfg(test)]
mod tests {
    use super::*;
    use gvnix_applet_api::testing::{RunOutput, run};
    use std::os::unix::fs::{PermissionsExt, symlink};

    /// One fixture tree per test (`cargo test` runs them in parallel), addressed by
    /// absolute paths: an in-process `testing::run` works in the process's own directory,
    /// so every path used here is absolute and the case does not depend on it. (The
    /// relative forms — `ln a`, `-t d`, the `./a` in a message — are the golden suite's
    /// business: every `tests/golden/*.yaml` case runs in its own case directory.)
    ///
    /// A guard, not just a path: 08 §4 step 9.3 asks that a test which makes files
    /// removes them when it ends, pass or fail (`applets/rm/src/run.rs`'s `Scratch`),
    /// because `xtask` prints `note: tests left N entries in TMPDIR (removed)` for whatever
    /// it had to clean up after a run and names the families — `ln` must not be one of
    /// them (measured below: 42 `gvnix-ln-*` trees before this, 0 after).
    struct T {
        dir: PathBuf,
    }

    impl Drop for T {
        fn drop(&mut self) {
            // `chmod -R u+rwx` first: `permission_errors_keep_their_errno` makes `d`
            // `0o500`, and `remove_dir_all` cannot unlink inside a directory it cannot
            // write to (the same order rm's guard uses).
            chmod_r(&self.dir);
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    /// `chmod -R u+rwx`, parent first, so an unreadable or unwritable directory is opened
    /// up before anything below it is visited.
    fn chmod_r(d: &Path) {
        let mut stack = vec![d.to_path_buf()];
        while let Some(p) = stack.pop() {
            let _ = std::fs::set_permissions(&p, PermissionsExt::from_mode(0o700));
            if let Ok(rd) = std::fs::read_dir(&p) {
                for e in rd.flatten() {
                    let q = e.path();
                    if e.file_type().is_ok_and(|t| t.is_dir()) {
                        stack.push(q);
                    } else {
                        let _ = std::fs::set_permissions(&q, PermissionsExt::from_mode(0o700));
                    }
                }
            }
        }
    }

    fn fixtures(tag: &str) -> PathBuf {
        static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("gvnix-ln-{tag}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("d/e")).expect("mkdir d/e");
        std::fs::create_dir_all(dir.join("sub")).expect("mkdir sub");
        std::fs::write(dir.join("a"), b"x\n").expect("write a");
        std::fs::write(dir.join("b"), b"y\n").expect("write b");
        std::fs::write(dir.join("sub/f"), b"s\n").expect("write sub/f");
        symlink("a", dir.join("link-to-a")).expect("symlink link-to-a");
        symlink("nowhere", dir.join("dangling")).expect("symlink dangling");
        symlink("loop2", dir.join("loop1")).expect("symlink loop1");
        symlink("loop1", dir.join("loop2")).expect("symlink loop2");
        symlink("d", dir.join("dirlink")).expect("symlink dirlink");
        dir
    }

    impl T {
        fn new(tag: &str) -> T {
            T { dir: fixtures(tag) }
        }
        fn at(&self, p: &str) -> String {
            self.dir.join(p).to_string_lossy().into_owned() // lint: allow(lossy) a test path
        }
        /// A file in the fixture tree.
        fn write(&self, name: &str, body: &str) {
            std::fs::write(self.dir.join(name), body).expect("write {name}")
        }
        /// A symbolic link in the fixture tree, to a name that may not be there.
        fn symlink(&self, target: &str, name: &str) {
            std::os::unix::fs::symlink(target, self.dir.join(name)).expect("symlink")
        }

        fn r(&self, args: &[&str]) -> RunOutput {
            run::<crate::Ln>(args, b"")
        }
        /// A run that must succeed and say nothing.
        fn ok(&self, args: &[&str]) {
            let o = self.r(args);
            assert_eq!(
                o.code,
                0,
                "{}: {}",
                args.join(" "),
                String::from_utf8_lossy(&o.stderr)
            );
            assert!(
                o.stderr.is_empty(),
                "{}: {}",
                args.join(" "),
                String::from_utf8_lossy(&o.stderr)
            );
        }
        /// A run that must fail with this exact GNU message and status 1.
        fn err(&self, args: &[&str], message: &str) {
            let o = self.r(args);
            assert_eq!(
                String::from_utf8_lossy(&o.stderr),
                format!("ln: {message}\n"),
                "{}",
                args.join(" ")
            );
            assert_eq!(o.code, 1, "{}", args.join(" "));
        }
        /// stdout of a run that must succeed.
        fn out(&self, args: &[&str]) -> String {
            let o = self.r(args);
            assert_eq!(
                o.code,
                0,
                "{}: {}",
                args.join(" "),
                String::from_utf8_lossy(&o.stderr)
            );
            String::from_utf8(o.stdout).unwrap_or_default()
        }
        fn is_link(&self, p: &str, target: &str) {
            let l = std::fs::read_link(self.dir.join(p)).unwrap_or_default();
            assert_eq!(l.to_string_lossy(), target, "{p} -> {target}");
        }
        fn same_inode(&self, p: &str, other: &str) {
            use std::os::unix::fs::MetadataExt;
            let (x, y) = (
                std::fs::metadata(self.dir.join(p)).expect("stat p"),
                std::fs::metadata(self.dir.join(other)).expect("stat other"),
            );
            assert_eq!((x.dev(), x.ino()), (y.dev(), y.ino()), "{p} and {other}");
        }
        fn exists(&self, p: &str) {
            assert!(
                self.dir.join(p).symlink_metadata().is_ok(),
                "{p} is missing"
            );
        }
    }

    /// The 1st form, both kinds, and the `-v` line each produces (04 §9 renders it from
    /// the row: `'link' -> 'target'` for a symbolic link, `=>` for a hard one).
    #[test]
    fn hard_and_symbolic_links_with_their_reports() {
        let t = T::new("basic");
        let (a, b) = (t.at("a"), t.at("b"));
        t.ok(&["-v", &a, &t.at("h")]);
        t.same_inode("h", "a");
        assert_eq!(
            t.out(&["-v", "-s", &a, &t.at("sl")]),
            format!("'{}' -> '{a}'\n", t.at("sl"))
        );
        t.is_link("sl", &a);
        t.err(
            &[&a, &b],
            &format!("failed to create hard link '{b}': File exists"),
        );
        t.err(
            &["-s", &a, &t.at("sl")],
            &format!(
                "failed to create symbolic link '{}': File exists",
                t.at("sl")
            ),
        );
        t.err(
            &[&t.at("nope"), &t.at("x")],
            &format!(
                "failed to access '{}': No such file or directory",
                t.at("nope")
            ),
        );
        // a source that is missing is reported once, and the run goes on with the rest
        let o = t.r(&["-v", &t.at("nope"), &t.at("x"), &t.at("y")]);
        assert_eq!(o.code, 1);
    }

    /// The 3rd and 4th forms: the name is the directory joined with the operand's last
    /// component (`ln.c:669-672`), including through a trailing slash or a directory in a
    /// directory.
    #[test]
    fn links_inside_a_directory() {
        let t = T::new("indir");
        let (a, b, d) = (t.at("a"), t.at("b"), t.at("d"));
        t.ok(&["-v", "-t", &d, &a, &b]);
        t.same_inode("d/a", "a");
        t.same_inode("d/b", "b");
        assert_eq!(
            t.out(&["-v", &t.at("sub/f"), &format!("{d}/")]),
            format!("'{d}/f' => '{}'\n", t.at("sub/f"))
        );
        t.exists("d/f");
        t.err(&["-t", &a, &b], &format!("target '{a}' is not a directory"));
        t.err(
            &["-t", &t.at("nodir"), &b],
            &format!(
                "failed to access '{}': No such file or directory",
                t.at("nodir")
            ),
        );
        t.err(
            &["-t", &d, "-t", &d, &b],
            "multiple target directories specified",
        );
        t.err(&[&a, &b, &a], &format!("target '{a}': Not a directory"));
    }

    /// `case 't':` inspects the first value (`stat`/`S_ISDIR`, `ln.c:534-541`) while it
    /// reads that occurrence, so a second `-t` reaches its `if (target_directory)`
    /// (`ln.c:530-531`) only after that — a bad first value is what prints, and only a
    /// good one is followed by `multiple target directories specified` (REVIEW.md round 1,
    /// item 4; goldens `ln-order-t-first-value-before-multiple`,
    /// `ln-order-t-first-value-not-a-dir-before-multiple`, both recorded from GNU).
    #[test]
    fn a_second_t_follows_the_first_value_s_check() {
        let t = T::new("tsecond");
        let (a, b, d) = (t.at("a"), t.at("b"), t.at("d"));
        t.err(
            &["-t", &t.at("nodir"), "-t", &d, &b],
            &format!(
                "failed to access '{}': No such file or directory",
                t.at("nodir")
            ),
        );
        t.err(
            &["-t", &a, "-t", &d, &b],
            &format!("target '{a}' is not a directory"),
        );
        t.err(
            &["-t", &t.at("dangling"), "-t", &d, &b],
            &format!(
                "failed to access '{}': No such file or directory",
                t.at("dangling")
            ),
        );
        t.err(
            &["-t", &d, "-t", &d, &b],
            "multiple target directories specified",
        );
    }

    /// `-T` never treats the last operand as a directory (`ln.c:580-596`), and its operand
    /// counts are GNU's messages with the usage footer and status 1.
    #[test]
    fn no_target_directory() {
        let t = T::new("T");
        let (a, d) = (t.at("a"), t.at("d"));
        t.err(
            &["-T", &a, &d],
            &format!("failed to create hard link '{d}': File exists"),
        );
        t.err(
            &["-fT", &a, &d],
            &format!("{}: cannot overwrite directory", d),
        );
        t.err(
            &["-T", "-t", &d, &a, &t.at("b")],
            "cannot combine --target-directory and --no-target-directory",
        );
        let o = t.r(&["-T", &a]);
        assert_eq!(
            String::from_utf8_lossy(&o.stderr),
            format!(
                "ln: missing destination file operand after '{a}'\nTry 'ln --help' for more information.\n"
            )
        );
        assert_eq!(o.code, 1);
        // with `-T` and more than two operands GNU names `file[2]` — the third one,
        // whatever follows it (`ln.c:593`, measured against it for three and four names)
        let o = t.r(&["-T", &a, &t.at("b"), &t.at("c")]);
        assert_eq!(
            String::from_utf8_lossy(&o.stderr),
            format!(
                "ln: extra operand '{}'\nTry 'ln --help' for more information.\n",
                t.at("c")
            )
        );
        assert_eq!(o.code, 1);
        // `-t` is checked inside the option loop, before the operand rules and before
        // `--help`: `ln -t <file>` reports the target, `ln -t <dir>` prints the help.
        t.err(&["-t", &a], &format!("target '{a}' is not a directory"));
        let o = t.r(&["-t", &d, "--help"]);
        assert_eq!(o.code, 0);
        assert!(String::from_utf8_lossy(&o.stdout).contains("Usage: ln"));
    }

    /// `-f`: GNU links a temporary name and renames it over the destination
    /// (`src/force-link.c:94-126`), so a forced link that fails leaves the destination
    /// alone, no temporary survives, and the same-entry test still fires.
    #[test]
    fn force_replaces_without_a_window() {
        let t = T::new("force");
        let (a, b, sl) = (t.at("a"), t.at("b"), t.at("sl"));
        t.ok(&["-sf", &b, &sl]);
        t.is_link("sl", &b);
        t.ok(&["-sf", &a, &sl]);
        t.is_link("sl", &a);
        // a failed forced link keeps the destination (uutils' #14550)
        std::fs::write(t.dir.join("dst"), b"keep\n").expect("write dst");
        t.err(
            &["-f", &t.at("nope"), &t.at("dst")],
            &format!(
                "failed to access '{}': No such file or directory",
                t.at("nope")
            ),
        );
        assert_eq!(std::fs::read(t.dir.join("dst")).unwrap(), b"keep\n");
        // the same entry, by either test (one link, or one name in one directory)
        t.err(
            &["-f", &a, &a],
            &format!("'{a}' and '{a}' are the same file"),
        );
        // a symbolic link is not protected by that test: GNU replaces it with a link to
        // itself (measured), and so do we — the case is asserted in the upstream port
        // (`test_symlink_remove_existing_same_src_and_dest`).
        // a destination that is already a link to the same inode: not "the same file"
        // (two names), and the replace is a no-op
        t.ok(&[&a, &t.at("copy")]);
        t.same_inode("copy", "a");
        t.ok(&["-f", &a, &t.at("copy")]);
        t.same_inode("copy", "a");
        let leftovers: Vec<_> = std::fs::read_dir(&t.dir)
            .expect("read dir")
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.starts_with("Cu"))
            .collect();
        assert!(leftovers.is_empty(), "a temporary survived: {leftovers:?}");
    }

    /// The "just-created" table exists only for `-f` with two destinations
    /// (`ln.c:644-663`); without it the second link is a plain `EEXIST`.
    #[test]
    fn a_destination_made_by_this_run_is_not_clobbered() {
        let t = T::new("seenset");
        std::fs::create_dir_all(t.dir.join("y")).expect("mkdir y");
        std::fs::write(t.dir.join("y/f"), b"2").expect("write y/f");
        let (x, y, c) = (t.at("sub/f"), t.at("y/f"), t.at("d"));
        t.err(
            &["-f", &x, &y, &c],
            &format!("will not overwrite just-created '{c}/f' with '{y}'"),
        );
        t.same_inode("d/f", "sub/f");
        // without `-f` there is no table, and both links are plain `EEXIST`s
        t.err(
            &[&x, &y, &c],
            &format!(
                "failed to create hard link '{c}/f': File exists\nln: failed to create hard link '{c}/f': File exists"
            ),
        );
    }

    /// `-n`: the destination directory is opened with `O_NOFOLLOW`, so a symbolic link to a
    /// directory is `ENOTDIR` there; and a name that is a link stays a name.
    #[test]
    fn no_dereference() {
        let t = T::new("noderef");
        let (a, dl) = (t.at("a"), t.at("dirlink"));
        t.err(
            &["-n", &a, &dl],
            &format!("failed to create hard link '{dl}': File exists"),
        );
        t.ok(&["-n", "-f", &a, &dl]);
        t.same_inode("dirlink", "a");
        let t = T::new("noderef2");
        let (a, dl) = (t.at("a"), t.at("dirlink"));
        t.err(
            &["-sn", &a, &dl],
            &format!("failed to create symbolic link '{dl}': File exists"),
        );
        t.ok(&["-sfn", &a, &dl]);
        t.is_link("dirlink", &a);
        let t = T::new("noderef3");
        let (a, dl) = (t.at("a"), t.at("dirlink"));
        // without `-n`, a symbolic link *is* the destination directory: the link is made
        // inside the directory it points at (`ln.c:611-612`, `dereference_dest_dir_symlinks`)
        t.ok(&["-s", &a, &dl]);
        t.is_link("d/a", &a);
        t.err(
            &["-n", "-t", &dl, &t.at("b")],
            &format!("target '{dl}': Not a directory"),
        );
    }

    /// `-L` follows the source to its file; `-P` (the default) links the link itself; the
    /// last of the two wins, and `-s` ignores both.
    #[test]
    fn logical_and_physical_hard_links() {
        let t = T::new("logical");
        let la = t.at("link-to-a");
        t.ok(&["-L", &la, &t.at("hard")]);
        t.same_inode("hard", "a");
        let t = T::new("physical");
        let la = t.at("link-to-a");
        t.ok(&[&la, &t.at("phys")]);
        t.is_link("phys", "a"); // `-P`: the link itself, with its own target text
        let t = T::new("lp-order");
        let la = t.at("link-to-a");
        t.ok(&["-L", "-P", &la, &t.at("phys")]);
        t.is_link("phys", "a");
        let t = T::new("pl-order");
        let la = t.at("link-to-a");
        t.ok(&["-P", "-L", &la, &t.at("hard")]);
        t.same_inode("hard", "a");
        // a dangling source with `-L`: the `stat` that follows it reports the failure
        t.err(
            &["-L", &t.at("dangling"), &t.at("x")],
            &format!(
                "failed to access '{}': No such file or directory",
                t.at("dangling")
            ),
        );
        // `-L` through a link to a directory: the source is a directory
        let t = T::new("logicaldir");
        let (d, tol) = (t.at("d"), t.at("tol"));
        t.ok(&["-s", &d, &tol]);
        t.err(
            &["-L", &tol, &t.at("h")],
            &format!("{tol}: hard link not allowed for directory"),
        );
        // `-L` of a name that expands to itself (`self` a link to `self/self`): the
        // kernel's answer, `ELOOP`, in GNU's words. The fuzzer found this shape (G9): the
        // link call follows the name, and where the kernel bounds the follow at 40 hops a
        // walk of the same name is unbounded.
        let t = T::new("logicalself");
        let s = t.at("self");
        t.ok(&["-s", "self/self", &s]);
        t.err(
            &["-L", &s, &t.at("h")],
            &format!("failed to access '{s}': Too many levels of symbolic links"),
        );
        let _ = d;
    }

    /// `-r` (spec card §7.2): the target is made relative to the *link's* directory, whose
    /// own text is canonicalized first because the last component may be a live link
    /// (`ln.c:126-131`).
    #[test]
    fn relative_targets() {
        let t = T::new("relative");
        let (a, b) = (t.at("a"), t.at("b"));
        t.ok(&["-sr", &a, &t.at("l")]);
        t.is_link("l", "a"); // the target is already in the link's directory
        t.ok(&["-sr", &a, &t.at("d/l2")]);
        t.is_link("d/l2", "../a");
        assert_eq!(
            t.out(&["-svr", &a, &t.at("d/e/l3")]),
            format!("'{}' -> '../../a'\n", t.at("d/e/l3"))
        );
        t.is_link("d/e/l3", "../../a");
        // the link's directory is resolved through a symbolic link
        t.ok(&["-sr", &b, &t.at("dirlink/l4")]);
        t.is_link("d/l4", "../b");
        // a cycle: the source cannot be canonicalized, but the link's directory can, and
        // the relative text is the name in it (measured against GNU)
        t.ok(&["-sr", &t.at("loop1"), &t.at("rl")]);
        t.is_link("rl", "loop1");
        // a source that is not there is still made relative (CAN_MISSING)
        t.ok(&["-sr", &t.at("nope"), &t.at("d/rl2")]);
        t.is_link("d/rl2", "../nope");
        // REVIEW.md round 1, item 2: `-r` canonicalizes the source, so a symbolic-link
        // source contributes what it points at — with `dang -> nowhere` the link made is
        // `nope -> nowhere`, and a chain of two links gives the file at its end (goldens
        // `ln-sr-dangling-link-source`, `ln-sr-chain-of-two-links`, recorded from GNU).
        t.ok(&["-svr", &t.at("dangling"), &t.at("rl6")]);
        t.is_link("rl6", "nowhere");
        t.write("tgt", "T\n");
        t.symlink("tgt", "mid");
        t.symlink("mid", "two");
        t.ok(&["-svr", &t.at("two"), &t.at("rl7")]);
        t.is_link("rl7", "tgt");
        // `-s` ignores `-L` and `-P` (`ln.c:457`, "Using -s ignores -L and -P"), and the
        // canonicalization follows the source's links either way (golden
        // `ln-sr-L-link-source`, recorded from GNU).
        t.ok(&["-svr", "-L", &t.at("link-to-a"), &t.at("rl8")]);
        t.is_link("rl8", "a");
        // A name that re-embeds itself (`self` a link to `self/self`) is not asserted
        // here, because neither side answers it: the walk `-r` runs is
        // `canonicalize_filename_mode (…, CAN_MISSING)`, whose cycle test compares the
        // pair *(parent directory, remaining text)* (`lib/canonicalize.c:344-362`), and
        // such a name leaves different text at every step, so the walk never ends —
        // measured against the pinned tool (NOTES.md). The applet used to bound it
        // with its own walk (`canon_missing`), which REVIEW.md round 1, item 2
        // replaces with the core's canonicalizer; the open ask stays
        // `CONTRACT_REQUEST.md` §3.
        // the target reached through a link whose own target is not there, and back up with
        // `..`: the unreachable text is kept, the rest resolved — GNU's answer, recorded at
        // `tests/golden/text.yaml:ln-sr-up-through-unresolvable-link`
        t.ok(&["-s", "nowhere", &t.at("chain")]);
        t.ok(&["-sr", &format!("{}/../a", t.at("chain")), &t.at("d/rl5")]);
        t.is_link("d/rl5", "../a");
        t.err(
            &["-r", &a, &t.at("x")],
            "cannot do --relative without --symbolic",
        );
        // `-r` with an empty destination: `dir_name("")` is "."
        t.err(
            &["-sr", &a, ""],
            "failed to create symbolic link '': No such file or directory",
        );
    }

    /// An empty operand is an empty pathname: `ENOENT` from the system call, not the
    /// `EINVAL` Rust's own path conversion answers before making it.
    #[test]
    fn empty_operand_names() {
        let t = T::new("empty");
        let a = t.at("a");
        t.err(
            &["-s", &a, ""],
            "failed to create symbolic link '': No such file or directory",
        );
        t.err(
            &[&a, ""],
            &format!("failed to create hard link '' => '{a}': No such file or directory"),
        );
        t.err(
            &["", &t.at("x")],
            "failed to access '': No such file or directory",
        );
    }

    /// A directory cannot be hard-linked (spec card §7.3), whatever else is asked for; it
    /// can be linked to.
    #[test]
    fn a_directory_cannot_be_hard_linked() {
        let t = T::new("dirlink");
        let d = t.at("d");
        t.err(
            &[&d, &t.at("x")],
            &format!("{d}: hard link not allowed for directory"),
        );
        t.err(
            &["-f", &d, &t.at("x")],
            &format!("{d}: hard link not allowed for directory"),
        );
        t.ok(&["-s", &d, &t.at("sl")]);
        t.is_link("sl", &d);
    }

    /// The errnos reach the messages (and the records): a destination directory that is
    /// not writable is `EACCES`.
    #[test]
    fn permission_errors_keep_their_errno() {
        let t = T::new("eacces");
        std::fs::set_permissions(t.dir.join("d"), PermissionsExt::from_mode(0o500))
            .expect("chmod d");
        t.err(
            &["-s", &t.at("a"), &t.at("d/l")],
            &format!(
                "failed to create symbolic link '{}': Permission denied",
                t.at("d/l")
            ),
        );
    }

    /// `--help`/`--version` print from inside the option loop, but a `-t` that came first
    /// is checked there too (`ln.c:529-543`, measured against GNU).
    #[test]
    fn help_and_version_and_the_t_option() {
        let t = T::new("help");
        let o = t.r(&["--help"]);
        assert_eq!(o.code, 0);
        assert!(o.stderr.is_empty());
        let help = String::from_utf8_lossy(&o.stdout).into_owned();
        for want in [
            "--symbolic",
            "--force",
            "--no-dereference",
            "--relative",
            "--target-directory",
            "--no-target-directory",
            "--verbose",
            "--logical",
            "--physical",
        ] {
            assert!(help.contains(want), "the help lists {want} (G11)");
        }
        let o = t.r(&["--version"]);
        assert_eq!(o.code, 0);
        assert!(
            String::from_utf8_lossy(&o.stdout)
                .starts_with("ln (gvnix, GNU coreutils compatible) 9.4\n")
        );
        let a = t.at("a");
        t.err(
            &["-t", &a, "--help"],
            &format!("target '{a}' is not a directory"),
        );
    }

    /// `-r` with paths so deep that the relative text does not fit GNU's `PATH_MAX`
    /// buffer: `src/relpath.c:129-130` reports it, and the link keeps the operand as
    /// given (`ln.c:150`). The two absolute paths stay inside `PATH_MAX`.
    #[test]
    fn a_relative_target_too_long_for_the_buffer() {
        let t = T::new("deep");
        let mut up = t.dir.clone();
        for i in 0..600 {
            up = up.join(format!("u{i:03}"));
        }
        let mut down = t.dir.clone();
        for i in 0..600 {
            down = down.join(format!("v{i:03}"));
        }
        std::fs::create_dir_all(&up).expect("mkdir -p up");
        std::fs::create_dir_all(&down).expect("mkdir -p down");
        let src = up.join("f");
        std::fs::write(&src, b"x").expect("write f");
        let link = down.join("l");
        let (src, link) = (
            src.to_string_lossy().into_owned(),
            link.to_string_lossy().into_owned(),
        );
        let o = t.r(&["-sr", &src, &link]);
        assert_eq!(o.code, 0, "{}", String::from_utf8_lossy(&o.stderr));
        // GNU prints it as any other diagnostic, with the program name, and exits 0
        assert_eq!(
            String::from_utf8_lossy(&o.stderr),
            "ln: generating relative path: File name too long\n"
        );
        assert_eq!(
            std::fs::read_link(&link)
                .unwrap_or_default()
                .to_string_lossy(),
            src,
            "GNU falls back to the operand as given"
        );
    }

    /// Rows exist only for the fields `describe()` settled on: `-v` makes all three
    /// present, so the text is the `-v` line; without it the stage writes nothing.
    #[test]
    fn verbose_decides_whether_anything_is_written() {
        let t = T::new("quiet");
        let (a, l) = (t.at("a"), t.at("l"));
        assert_eq!(t.out(&["-s", &a, &l]), "", "GNU prints nothing without -v");
        assert_eq!(
            t.out(&["-sv", &a, &t.at("l2")]),
            format!("'{l2}' -> '{a}'\n", l2 = t.at("l2"))
        );
    }
}
