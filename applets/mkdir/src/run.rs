use gvnix_applet_api::prelude::*;
use std::io;
use std::path::Path;

use crate::args::{DIR_BASE, MkdirArgs};
use crate::upstream::ancestor_prefixes;

// Mode bits (the names GNU's `mkdir.c`, `mkdir-p.c` and `modechange.c` use).
const S_ISUID: u32 = 0o4000;
const S_ISGID: u32 = 0o2000;
const S_ISVTX: u32 = 0o1000;
const S_IWGRP: u32 = 0o0020;
const S_IWOTH: u32 = 0o0002;
const S_IRWXU: u32 = 0o0700;
const S_IRWXG: u32 = 0o0070;
const S_IRWXO: u32 = 0o0007;
/// `S_IRWXUGO` in C: the permission bits only, never the special ones (gnulib
/// `sys-stat.h`; `src/mkdir.c:292` passes it to `mode_adjust` as the starting mode).
const S_IRWXUGO: u32 = S_IRWXU | S_IRWXG | S_IRWXO;
/// Every bit `chmod` may change (`lib/stat-macros.h:19`, `CHMOD_MODE_BITS`).
const CHMOD_MODE_BITS: u32 = 0o7777;
/// `u+wx`: what `mkdir -p` keeps for the ancestors it makes — GNU sets the umask to
/// `umask_value & ~(S_IWUSR | S_IXUSR)` around `make_ancestor` (src/mkdir.c:284, 134-136),
/// so a parent is always enterable and writable by its owner (spec card §7 pitfall 1).
const U_WX: u32 = 0o300;

// errno numbers as the pinned reference has them (asm-generic/errno.h on Linux), so that
// `error_text` prints the system's message and `ErrRecordExt::io` carries the name
// (04 §8). `applets/find/src/run.rs:979` does the same for ENOENT.
const ENOENT: i32 = 2;
const EACCES: i32 = 13;
const EEXIST: i32 = 17;
const ENOTDIR: i32 = 20;

fn errno(code: i32) -> io::Error {
    io::Error::from_raw_os_error(code)
}

/// `mkdir`: make each DIRECTORY, with its ancestors when `-p`, in the order GNU's
/// `make_dir_parents` does.
///
/// The shape is GNU's, not upstream's (see `UPSTREAM.md`): one `mkdir(2)` per path
/// component-prefix, the target last, each failure named by the *prefix* that failed and
/// quoted the way that message quotes it.
struct Maker<'a> {
    a: &'a MkdirArgs,
    ctx: &'a mut RunCtx,
    io: &'a mut StageIo,
    /// The run's umask: what `mkdir(2)` will remove from the mode it is given.
    umask: u32,
}

pub fn run(a: &MkdirArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    let umask = ctx.sys().umask();
    let mut m = Maker { a, ctx, io, umask };
    for op in &a.operands {
        if m.ctx.cancelled() {
            return Ok(Status::cancelled());
        }
        if m.make_one(Path::new(op)) == Flow::Stop {
            break;
        }
    }
    Ok(m.io.status())
}

impl Maker<'_> {
    /// One operand. `Flow::Stop` means the stage's output went away; an error on this
    /// operand is reported and the next one goes on being made, as GNU's option loop does
    /// (`ok = false`, one `error()` per failure, exit status 1).
    fn make_one(&mut self, operand: &Path) -> Flow {
        let b = operand.as_os_str().as_encoded_bytes();
        if b.is_empty() {
            // `mkdir ""` reaches mkdir(2) with an empty name: ENOENT, and the message
            // names the empty operand, with `-p` as well
            // (measured: `mkdir: cannot create directory ‘’: No such file or directory`).
            self.fail(operand, &errno(ENOENT));
            return Flow::Continue;
        }
        if self.a.parents {
            for n in ancestor_prefixes(b, is_sep) {
                let p = crate::platform::path_prefix(operand, n);
                match self.ctx.fs().create_dir(&p, None, false) {
                    Ok(()) => {
                        self.parent_mode(&p);
                        if self.announce(&p) == Flow::Stop {
                            return Flow::Stop;
                        }
                    }
                    // An ancestor that exists is not an error; GNU then enters it, and a
                    // directory it cannot enter ends the operand there.
                    Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                        if let Some(e) = self.ancestor_exists(&p) {
                            self.fail(&p, &e);
                            return Flow::Continue;
                        }
                    }
                    Err(e) => {
                        self.fail(&p, &e);
                        return Flow::Continue;
                    }
                }
            }
        }
        self.make_target(operand)
    }

    /// The target itself: `make_dir_parents`'s `mkdir (dir + prefix_len, mkdir_mode)`
    /// (lib/mkdir-p.c:130), then the announce (line 136) and the mode fix-up (lines
    /// 167-196) in that order.
    fn make_target(&mut self, operand: &Path) -> Flow {
        let lm = self
            .a
            .mode
            .as_deref()
            .and_then(|spec| leaf_mode(spec, self.umask));
        let created = self
            .ctx
            .fs()
            .create_dir(operand, lm.map(|m| m.create), false);
        match created {
            Ok(()) => {
                if self.announce(operand) == Flow::Stop {
                    return Flow::Stop;
                }
                if let Some(m) = lm
                    && let Some(e) = self.set_leaf_mode(operand, m)
                {
                    self.change_perms_fail(operand, &e);
                }
                Flow::Continue
            }
            // `-p`: an existing directory is not an error, and its mode is left alone
            // (lib/mkdir-p.c:147-166; measured: `mkdir -p -m 700 ex` keeps `ex` as it was,
            // and `-p -v` prints nothing for it).
            Err(e) if self.a.parents && e.kind() == io::ErrorKind::AlreadyExists => {
                match self.ctx.fs().metadata(operand, true) {
                    Ok(m) if m.kind == FileKind::Dir => {}
                    // mkdir-p.c:159-164: only a stat that fails for another reason is
                    // reported as such; ENOENT (a dangling symlink) and ENOTDIR fall
                    // through to the mkdir's own EEXIST. `error (0, errno, …)` prints
                    // the strerror after the name, as every other diagnostic here does:
                    // `mkdir -p loop1` with loop1 → loop2 → loop1 is
                    // `mkdir: cannot stat ‘loop1’: Too many levels of symbolic links`
                    // (golden `mkdir-p-err-stat-loop`, measured).
                    Err(e2)
                        if !matches!(
                            e2.kind(),
                            io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
                        ) =>
                    {
                        self.io.err_record(
                            ErrRecord::new(
                                crate::Mkdir::META.name,
                                format!(
                                    "cannot stat {}: {}",
                                    quote_name(operand.as_os_str(), QuoteStyle::Locale),
                                    error_text(&e2)
                                ),
                            )
                            .path(operand)
                            .io(&e2),
                        );
                    }
                    _ => self.fail(operand, &errno(EEXIST)),
                }
                Flow::Continue
            }
            Err(e) => {
                self.fail(operand, &e);
                Flow::Continue
            }
        }
    }

    /// An ancestor that already exists (its `mkdir(2)` said EEXIST). Returns the error to
    /// report, or `None` to go on. GNU `chdir`s into every ancestor it did not make
    /// (lib/mkancesdirs.c:121-134), so a name that is not a directory, or a directory the
    /// real user cannot enter, fails *at that prefix*; a dangling symlink keeps the
    /// `EEXIST` of the failed mkdir (lines 131-133).
    fn ancestor_exists(&mut self, p: &Path) -> Option<io::Error> {
        match self.ctx.fs().metadata(p, true) {
            Ok(m) if m.kind == FileKind::Dir => {
                if self.ctx.fs().access(p, Access::Exec) {
                    None
                } else {
                    Some(errno(EACCES))
                }
            }
            Ok(_) => Some(errno(ENOTDIR)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Some(errno(EEXIST)),
            Err(e) => Some(e),
        }
    }

    /// `u+wx` for an ancestor (spec card §7 pitfall 1). Creating with the default
    /// `a=rwx` under the run's umask gives GNU's result whenever the umask does not touch
    /// the owner's write or execute bit; when it does, GNU's shaped umask lets those bits
    /// through anyway, so they are put back — and only those, so that a mode the platform
    /// gave the new directory itself (an inherited setgid, a default ACL) stays as it is.
    fn parent_mode(&mut self, p: &Path) {
        let add = self.umask & U_WX;
        if add == 0 {
            return;
        }
        if let Some(cur) = self.ctx.fs().metadata(p, true).ok().and_then(|m| m.mode)
            && cur & add != add
        {
            let _ = self.ctx.fs().set_mode(p, cur | add, true);
        }
    }

    /// The `chmod` that follows the `mkdir(2)` of a target made with `-m`:
    /// `make_dir_parents`'s `else` branch (lib/mkdir-p.c:167-196) calling `dirchownmod`
    /// (lib/dirchownmod.c:66, 115-124). Returns the error to report when the change
    /// itself failed; `final_mode` says when GNU would make no change at all.
    fn set_leaf_mode(&mut self, p: &Path, m: LeafMode) -> Option<io::Error> {
        // `dirchownmod.c:66`: GNU stats the directory it just made; a failure there is
        // reported as its "cannot change permissions" error (mkdir-p.c:179-193).
        let st = match self.ctx.fs().metadata(p, true) {
            Ok(st) => st,
            Err(e) => return Some(e),
        };
        // `FileMeta::mode` is `st_mode`, file type bits included; the mode bits only are
        // GNU's business here (`mode_adjust`'s result and `*pmode_bits` "contain only
        // file mode bits", lib/modechange.c:333-335).
        let Some(observed) = st.mode.map(|x| x & CHMOD_MODE_BITS) else {
            // No mode on this platform (04 §6): nothing to compare, nothing to set.
            return None;
        };
        let want = final_mode(&m, observed, self.umask);
        if want == observed {
            return None;
        }
        self.ctx.fs().set_mode(p, want, true).err()
    }

    /// The `-v` line: a row whose only field is the directory made, rendered by
    /// `text::MkdirText` (04 §9). With no `-v` the schema has no field present and nothing
    /// is emitted (spec card §4.1).
    fn announce(&mut self, p: &Path) -> Flow {
        if !self.a.verbose {
            return Flow::Continue;
        }
        self.io
            .out()
            .row()
            .set(crate::schema::MKDIR::PATH, p.as_os_str())
            .emit()
    }

    /// `mkdir: cannot change permissions of ‘x’: <strerror>` (lib/mkdir-p.c:188-193):
    /// the directory exists and was announced; the mode could not be set. Like every
    /// `error (0, errno, …)` of `mkdir-p.c`, it ends with the strerror.
    fn change_perms_fail(&mut self, p: &Path, e: &io::Error) {
        let _ = self.io.err_record(
            ErrRecord::new(
                crate::Mkdir::META.name,
                format!(
                    "cannot change permissions of {}: {}",
                    quote_name(p.as_os_str(), QuoteStyle::Locale),
                    error_text(e)
                ),
            )
            .path(p)
            .io(e),
        );
    }

    /// `mkdir: cannot create directory ‘x’: <strerror>` — GNU's wording and quoting
    /// (lib/mkdir-p.c:200 uses `quote()`, the `‘x’` style; the `-v` line uses `quoteaf`,
    /// which is always-quoted; both measured). It flushes the stage's output first and is
    /// an error record on `:err` with the errno and code (04 §8, api-0.32), and it sets
    /// the status to 1.
    fn fail(&mut self, p: &Path, e: &io::Error) {
        let _ = self.io.err_record(
            ErrRecord::new(
                crate::Mkdir::META.name,
                format!(
                    "cannot create directory {}: {}",
                    quote_name(p.as_os_str(), QuoteStyle::Locale),
                    error_text(e)
                ),
            )
            .path(p)
            .io(e),
        );
    }
}

/// A `/` (or, on Windows, a `\`): the same test GNU's `ISSLASH` makes.
/// `std::path::is_separator` is platform-aware without a `cfg` (04 §6).
fn is_sep(b: u8) -> bool {
    b == b'/' || std::path::is_separator(char::from(b))
}

/// What `-m SPEC` computes before any directory is touched: GNU's `options.mode` and
/// `options.mode_bits` (`src/mkdir.c:292`) and the `mkdir_mode` of the restricted
/// creation (`lib/mkdir-p.c:124-128`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct LeafMode {
    /// `mkdir_mode`: the mode to hand `mkdir(2)` (lib/mkdir-p.c:124-128).
    create: u32,
    /// `mode`: the mode the specification asks for (src/mkdir.c:292).
    mode: u32,
    /// `mode_bits`: the bits the specification *changes* — gnulib `mode_adjust`'s
    /// `*pmode_bits`, which the core has returned as `GnuMode::mode_bits` since api-0.48.
    mode_bits: u32,
    /// `keep_special_mode_bits` (lib/mkdir-p.c:122-123): when it is false the creation
    /// is restricted, and the mode may have to be fixed up afterwards.
    keep_special: bool,
}

/// GNU computes the mode with `mode_adjust (S_IRWXUGO, true, umask_value, change,
/// &options.mode_bits)` (src/mkdir.c:292): from `a=rwx` on a directory, the specification
/// applied with the umask deciding only what an omitted `who` may change. That is exactly
/// `parse_gnu_mode_bits(SPEC, S_IFDIR|0777, umask)` — verified bit for bit, the mode and
/// the mask, by `mode_matrix_is_the_reference` and the `mode_bits` rows below.
///
/// The two things that stand between that mode and what the directory ends with are both
/// GNU's, and both are `mode_bits`' business:
///
/// 1. The creation is restricted to `mode & ~(S_IWGRP | S_IWOTH)` whenever the
///    specification changes a setuid/setgid bit *or* the mode has the sticky bit
///    (lib/mkdir-p.c:121-128). So `-m u+s` and `-m g-s` are created restricted too, not
///    only `-m +t` — the earlier reading of these lines (and of the measurements) was
///    wrong. What decides the result is the `chmod` that follows, which runs only if the
///    created directory differs from `mode` in a bit of the mask, and then changes only
///    the bits of the mask (lib/dirchownmod.c:115-118). Measured, umask 022: `-m +t` →
///    `1755` (the `chmod` changes only `o+t`, so the write bits stay off), `-m 'a=rwx,+t'`
///    → `1777` (the mask has the write bits, so they go back), `-m g-s` under a `2775`
///    parent → `777` (the mask has `g+s`, so the inherited bit is taken away).
/// 2. GNU shapes the umask around the creation, to `umask_value & ~mode`
///    (src/mkdir.c:294, 303), so the umask removes nothing the mode asks for. An applet
///    may not change process-global state (04 §7), so `final_mode` puts those bits back.
fn leaf_mode(spec: &str, umask: u32) -> Option<LeafMode> {
    let g = parse_gnu_mode_bits(spec, DIR_BASE, umask).ok()?;
    // lib/mkdir-p.c:122-123, with `keep_owner` true: `mkdir` has no `-o`/`-g`, and
    // `process_dir` passes `(uid_t) -1, (gid_t) -1` (src/mkdir.c:167-169).
    let keep_special = ((g.mode_bits & (S_ISUID | S_ISGID)) | (g.mode & S_ISVTX)) == 0;
    // lib/mkdir-p.c:124-128 (the `else if (! keep_special_mode_bits)` branch).
    let create = if keep_special {
        g.mode
    } else {
        g.mode & !(S_IWGRP | S_IWOTH)
    };
    Some(LeafMode {
        create,
        mode: g.mode,
        mode_bits: g.mode_bits,
        keep_special,
    })
}

/// The mode the directory ends with, from the mode it has now (`observed`, as `stat`
/// reports it). The inputs are exactly `dirchownmod`'s — `mode`, `mode_bits`, and the
/// `dir_mode` it stats for itself (lib/dirchownmod.c:66, 70) — so this is
/// lib/mkdir-p.c:134-138 and lib/dirchownmod.c:115-118 line for line.
fn final_mode(m: &LeafMode, observed: u32, umask: u32) -> u32 {
    // `dirchownmod.c:70` takes `dir_mode` from the fresh directory. GNU's `mkdir(2)` runs
    // under `umask (umask_value & ~mode)` (src/mkdir.c:294, 303), which removes nothing
    // from `mkdir_mode`; ours runs under the run's umask, so the bits that umask took from
    // `mkdir_mode` are put back to get the same number. Everything else the platform did
    // of its own — a setgid inherited from the parent, a setgid the creation dropped under
    // a plain one (measured: `mkdir(2, 02755)` gives `0755` unless the parent is setgid),
    // a default ACL's mask — is left as `stat` saw it, because that is what GNU compares.
    let dir_mode = observed | (m.create & S_IRWXUGO & umask);
    // lib/mkdir-p.c:134-138: `preserve_existing = keep_owner & keep_special_mode_bits &
    // umask_must_be_ok` — leave the created directory alone when the specification asks
    // for no permission bit that anything could have blocked.
    let preserve = m.keep_special && (m.mode & m.mode_bits & S_IRWXUGO) == 0;
    // lib/dirchownmod.c:115: no `chmod` unless the directory differs from `mode` in a bit
    // the specification changes; :117-118: and when it does, only those bits are set.
    // (`indeterminate`, :109, is always 0 here: `mkdir` never chowns.)
    if !preserve && ((dir_mode ^ m.mode) & m.mode_bits) != 0 {
        m.mode | (dir_mode & CHMOD_MODE_BITS & !m.mode_bits)
    } else {
        dir_mode
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The mode `mkdir -m SPEC d` ends with in the reference (umask 022, no default ACL,
    /// an ordinary parent), and the mode GNU *computes* for it. Every row measured:
    ///
    /// ```text
    /// cd <scratch> && docker run --rm -i --network none --user $(id -u):$(id -g) \
    ///   -v "$PWD":/work gvnix-gnu-ref:02f2fcaa4b95 \
    ///   sh -c 'umask 022; while IFS= read -r m; do mkdir -m "$m" d && stat -c "%a $m" d; done < specs'
    /// ```
    ///
    /// The same for the eight `umask` × three parent combinations of the review's
    /// differential (a script, 1200 cases, not shipped); the
    /// `g-s`/`u-s`/`-s`/`a-st`/`g-s,+t` rows are the ones that failed there at 0.1.0.
    const MODE_ROWS: &[(&str, u32, u32)] = &[
        ("700", 0o0700, 0o0700),
        ("755", 0o0755, 0o0755),
        ("777", 0o0777, 0o0777),
        ("0", 0o0000, 0o0000),
        ("2", 0o0002, 0o0002),
        ("0700", 0o0700, 0o0700),
        ("00755", 0o0755, 0o0755),
        ("2755", 0o2755, 0o2755),
        ("4755", 0o4755, 0o4755),
        ("1777", 0o1777, 0o1777),
        ("1755", 0o1755, 0o1755),
        ("u=rwx,go=", 0o0700, 0o0700),
        ("u=rx", 0o0577, 0o0577),
        ("u=s", 0o4077, 0o4077),
        ("u=s,g=s,o=s", 0o6000, 0o6000),
        ("a+r", 0o0777, 0o0777),
        ("a=rwx,+t", 0o1777, 0o1777),
        ("a+t", 0o1777, 0o1755),
        ("a=rx", 0o0555, 0o0555),
        ("a+x", 0o0777, 0o0777),
        ("+t", 0o1777, 0o1755),
        ("+s", 0o6777, 0o6777),
        ("+r", 0o0777, 0o0777),
        ("-w", 0o0577, 0o0577),
        ("=r", 0o0444, 0o0444),
        ("=+x", 0o0111, 0o0111),
        ("g+w", 0o0777, 0o0777),
        ("g+w,o+t", 0o1777, 0o1777),
        ("g+s", 0o2777, 0o2777),
        ("g+s,+t", 0o3777, 0o3777),
        ("o+t", 0o1777, 0o1755),
        ("o+t,o+w", 0o1777, 0o1777),
        ("o=rwx,+t", 0o1777, 0o1777),
        ("u=rwx,g=rx,o=r,+t", 0o1754, 0o1754),
        ("u+w,o=w", 0o0772, 0o0772),
        ("o-w", 0o0775, 0o0775),
        // the four the review named, plus their combination: they change a special bit and
        // nothing else, so the restricted creation stands and no `chmod` follows
        ("g-s", 0o0777, 0o0755),
        ("u-s", 0o0777, 0o0755),
        ("-s", 0o0777, 0o0755),
        ("a-st", 0o0777, 0o0755),
        ("g-s,+t", 0o1777, 0o1755),
    ];

    /// gnulib `mode_adjust`'s second output (`*pmode_bits`, `src/mkdir.c:292`) for the
    /// rows above — the mask `leaf_mode`/`final_mode` now act on. Recorded from the real
    /// thing, not from a reading of it: coreutils-9.4's `lib/modechange.c` compiled as it
    /// is and called as `mkdir` calls it (`mode_adjust (S_IRWXUGO, true, 022, change,
    /// &bits)`, src/mkdir.c:292).
    const MODE_BITS_ROWS: &[(&str, u32)] = &[
        ("700", 0o1777),
        ("00755", 0o7777), // 5 digits name the special bits, 4 digits do not
        ("2755", 0o3777),
        ("4755", 0o5777),
        ("u=rwx,go=", 0o1777),
        ("u=rx", 0o0700),
        ("u=s", 0o4700),
        ("u=s,g=s,o=s", 0o7777),
        ("a+r", 0o0444),
        ("a=rwx,+t", 0o1777),
        ("a+t", 0o1000),
        ("a=rx", 0o1777),
        ("+t", 0o1000),
        ("+s", 0o6000),
        ("-w", 0o0200), // the umask limits even a removal
        ("=r", 0o1777),
        ("g+w,o+t", 0o1020),
        ("g+s", 0o2000),
        ("g+s,+t", 0o3000),
        ("g-s", 0o2000),
        ("u-s", 0o4000),
        ("-s", 0o6000),
        ("a-st", 0o7000),
        ("g-s,+t", 0o3000),
        ("o+t", 0o1000),
        ("o=rwx,+t", 0o1007),
        ("u+w,o=w", 0o1207),
        ("o-w", 0o0002),
    ];

    /// Specifications GNU rejects with `mkdir: invalid mode ‘…’`, exit 1 (measured the same
    /// way, with `cargo xtask gnu-run mkdir -- -m SPEC d`).
    const BAD_MODES: &[&str] = &[
        "", "X", "a+rwx,t", "u+rw?x", "u+x,", ",u+x", "9", "0758", "17777", "a+q",
    ];

    /// What the reference's `mkdir(2)` leaves the new directory with, before any `chmod`,
    /// under a parent of mode `parent`. Measured on the host the differential runs on
    /// (`python3 -c 'os.mkdir (p, m)'` over every parent × mode-argument × umask
    /// combination of `modes.sh`): the umask removes permission bits, a sticky bit in the
    /// argument is taken, a setuid or setgid in the argument is *dropped*, and a setgid is
    /// inherited from a setgid parent. That is why `-m g+s` needs GNU's `chmod` under an
    /// ordinary parent and does not under a `2775` one, while `-m +t` needs no `chmod`.
    /// The applet never assumes this — `set_leaf_mode` asks `stat` — but a unit test
    /// needs the number the reference's `stat` gave.
    fn created_under(create: u32, umask: u32, parent: u32) -> u32 {
        (create & !umask & S_IRWXUGO) | (create & S_ISVTX) | (parent & S_ISGID)
    }

    /// The mode GNU *computes* for `mkdir -m SPEC d`, the mask it computes with it, and
    /// the mode the directory *ends with*, for each row. Column 3 is the measurement;
    /// column 2 is what the reference's `stat` shows when the two differ (the `+t` rows:
    /// `leaf_mode`'s comment says why).
    #[test]
    fn mode_matrix_is_the_reference() {
        for (spec, parsed, _) in MODE_ROWS {
            let g = parse_gnu_mode_bits(spec, DIR_BASE, 0o022).expect("valid");
            assert_eq!(g.mode, *parsed, "-m {spec:?} computed mode");
            assert_eq!(
                Ok(g.mode),
                parse_gnu_mode(spec, DIR_BASE, 0o022),
                "{spec:?}"
            );
        }
        for (spec, bits) in MODE_BITS_ROWS {
            let g = parse_gnu_mode_bits(spec, DIR_BASE, 0o022).expect("valid");
            assert_eq!(g.mode_bits, *bits, "-m {spec:?} mode_bits (gnulib's)");
        }
        for spec in BAD_MODES {
            assert!(
                parse_gnu_mode(spec, DIR_BASE, 0o022).is_err(),
                "-m {spec:?}"
            );
        }
    }

    /// `leaf_mode` + `final_mode` end at the measured mode for every row: the same
    /// decision GNU makes, from the mode its `mkdir(2)` would have left behind.
    #[test]
    fn applied_mode_is_the_reference() {
        for (spec, _, applied) in MODE_ROWS {
            let m = leaf_mode(spec, 0o022).expect("mode");
            let observed = created_under(m.create, 0o022, 0);
            assert_eq!(
                final_mode(&m, observed, 0o022),
                *applied,
                "-m {spec:?}: mkdir(2) {:o}, stat of the new directory {observed:o}",
                m.create
            );
        }
    }

    /// docs/etc/cve1.md CVE-2026-35353: `mkdir -m 700 d` ends with exactly 0700 under
    /// **any** umask — uutils created at the umask's mode and then chmoded by path
    /// (create-then-chmod). The same decision the run makes (`leaf_mode` + `final_mode`,
    /// as `applied_mode_is_the_reference` does at umask 022) at the two umasks the row
    /// names, and at 022 as the control. The race itself needs the syscall harness.
    #[test]
    fn mode_700_is_exact_under_umask_0_and_077() {
        for umask in [0u32, 0o022, 0o077] {
            let m = leaf_mode("700", umask).expect("mode");
            let observed = created_under(m.create, umask, 0);
            assert_eq!(
                final_mode(&m, observed, umask),
                0o0700,
                "umask {umask:o}: mkdir(2) {:o}, stat of the new directory {observed:o}",
                m.create
            );
        }
    }

    /// A parent with setgid passes the bit to the child; a specification that does not
    /// change it keeps it, a 5-digit octal clears it, and one that does change it is
    /// `chmod`ed. Measured under a `2775` parent, umask 022 — the `parent=sgid` column of
    /// `modes.sh`, the same numbers with `cargo xtask gnu-run mkdir -- -m SPEC d` there:
    /// `755` → 2755, `00755` → 0755, `a=rx` → 2555, `u=rwx,go=` → 2700, `+t` → 3755,
    /// `g+s` → 2755 (the bit is already there, and `755 ^ 2777 & 2000` is 0, so GNU does
    /// not `chmod`), `g-s` → 777 (the mask has `g+s`, so the inherited bit is taken).
    #[test]
    fn a_setgid_parent_passes_its_bit_and_the_mask_decides() {
        for (spec, want) in [
            ("755", 0o2755u32),
            ("00755", 0o0755),
            ("a=rx", 0o2555),
            ("u=rwx,go=", 0o2700),
            ("+t", 0o3755),
            ("g+s", 0o2755),
            ("g-s", 0o0777),
            ("0", 0o2000),
            ("777", 0o2777),
        ] {
            let m = leaf_mode(spec, 0o022).expect("mode");
            let observed = created_under(m.create, 0o022, 0o2775);
            assert_eq!(
                final_mode(&m, observed, 0o022),
                want,
                "-m {spec:?} under a 2775 parent: mkdir(2) {:o}, created {observed:o}",
                m.create
            );
        }
    }

    /// `-p` parents: `a=rwx` minus the umask, plus `u+wx` (spec card §7 pitfall 1, and
    /// coreutils' own tests/mkdir/perm.sh: umask 160 → parent 717, child 617).
    #[test]
    fn parent_mode_keeps_u_wx() {
        for (umask, want) in [
            (0o022u32, 0o755u32),
            (0o027, 0o750),
            (0o160, 0o717),
            (0o050, 0o727),
            (0o000, 0o777),
            (0o300, 0o777),
        ] {
            let add = umask & U_WX;
            let base = 0o777 & !umask;
            assert_eq!(base | add, want, "umask {umask:o}");
        }
    }

    /// A scratch directory of our own, so the operands are absolute (as in
    /// `applets/tee/src/run.rs:193`), named with the process id like
    /// `applets/realpath/src/run.rs:220`: another test process (a second CI job for this
    /// branch, `cargo test` running alongside a coverage run) must not delete or re-make
    /// this tree while we are measuring it — the red CI at `3eef4ba` was the modes test
    /// comparing a plain directory some other process had just made, under its umask.
    fn dir(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("gvnix-mkdir-run-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).expect("scratch dir");
        d
    }

    fn r(args: &[&str]) -> gvnix_applet_api::testing::RunOutput {
        gvnix_applet_api::testing::run::<crate::Mkdir>(args, b"")
    }

    fn err(o: &gvnix_applet_api::testing::RunOutput) -> String {
        String::from_utf8_lossy(&o.stderr).into_owned()
    }

    /// Every I/O error carries its errno and code (04 §8), so `--err_E="errno = …"` can
    /// route it; the text is GNU's.
    #[test]
    fn an_error_record_carries_the_errno() {
        let d = dir("errno");
        let t = d.join("a/b/c");
        let t = t.to_str().expect("utf-8 path").to_owned();
        assert_eq!(r(&["-p", &t]).code, 0);
        // with `-p` an existing directory is not an error and is not reported, even with -v
        let out = r(&["-p", "-v", &t]);
        assert_eq!(out.code, 0, "{}", err(&out));
        assert_eq!(out.stdout, b"");
        // without it, EEXIST
        let out = r(&[&t[..]]);
        assert_eq!(out.code, 1);
        assert_eq!(
            err(&out),
            format!("mkdir: cannot create directory ‘{t}’: File exists\n")
        );
    }

    /// Spec card §7 pitfall 3: an existing *file* is an error with `-p` too (measured).
    #[test]
    fn a_file_is_an_error_even_with_p() {
        let d = dir("file");
        std::fs::write(d.join("f"), b"x").expect("write");
        let f = d.join("f");
        let f = f.to_str().expect("utf-8 path").to_owned();
        for args in [vec!["-p", &f], vec![&f[..]]] {
            let out = r(&args);
            assert_eq!(out.code, 1, "{args:?}");
            assert_eq!(
                err(&out),
                format!("mkdir: cannot create directory ‘{f}’: File exists\n")
            );
        }
        // and a file where a parent should be names the parent (measured)
        let out = r(&["-p", &format!("{f}/g")]);
        assert_eq!(out.code, 1);
        assert_eq!(
            err(&out),
            format!("mkdir: cannot create directory ‘{f}’: Not a directory\n")
        );
    }

    /// `-m` applies to the last component only; the ancestors keep the default mode with
    /// `u+wx` forced back on (spec card §7 pitfalls 1 and 2): with `-p -m 700 a/b/c` the
    /// last component takes 700 and the parents are what a plain run makes them.
    ///
    /// The expectation is an invariant against a plain directory made in the same test,
    /// not fixed bits: apart from `u+w`/`u+x` the parents must be exactly what the
    /// platform gives a plain `mkdir` (its umask, and any default ACL). What makes the
    /// comparison mean something is that both trees are made under the *same* umask, and
    /// two things can break that in a test process: another process using the same
    /// scratch tree (so `dir` above names it by pid), and `Sys::umask`, which probes by
    /// setting the process umask to 022 for a moment
    /// (`crates/gvnix-sys/src/unix.rs:657-668`) — a parallel thread's probe can cover one
    /// of these creates and not the other. Both were red in CI at `3eef4ba`. So this test
    /// sets the process umask itself (a *test* may; an applet may not, 04 §7), which
    /// makes that probe a no-op here, and repeats the measurement three times to cover a
    /// thread restoring a value it read before this set. A real difference between the two
    /// trees fails every attempt: nothing is weakened.
    #[test]
    fn p_parents_keep_the_default_mode_and_m_is_the_last_only() {
        #[cfg(unix)]
        {
            use gvnix_test::nix::sys::stat::{Mode, umask};
            use std::os::unix::fs::PermissionsExt;
            let mode_of = |p: &std::path::Path| -> u32 {
                std::fs::metadata(p).expect("stat").permissions().mode() & 0o7777
            };
            let d = dir("modes");
            for attempt in 0..3 {
                umask(Mode::from_bits_truncate(0o022));
                let plain_path = d.join(format!("plain{attempt}"));
                std::fs::create_dir(&plain_path).expect("plain dir");
                let plain = mode_of(&plain_path) & 0o777;

                let t = d.join(format!("a{attempt}/b/c"));
                let out = r(&["-p", "-m", "700", t.to_str().expect("utf-8 path")]);
                assert_eq!(out.code, 0, "{}", err(&out));
                assert_eq!(mode_of(&t) & 0o777, 0o700, "-m is the last component only");
                let mut disagree = Vec::new();
                for p in [
                    d.join(format!("a{attempt}")),
                    d.join(format!("a{attempt}/b")),
                ] {
                    let got = mode_of(&p) & 0o777;
                    assert_eq!(got & U_WX, U_WX, "{}: parents keep u+wx", p.display());
                    if got & !U_WX != plain & !U_WX {
                        disagree.push(format!(
                            "{}: {got:o}, the plain run's {plain:o}",
                            p.display()
                        ));
                    }
                }
                if disagree.is_empty() {
                    return;
                }
                if attempt == 2 {
                    panic!(
                        "the parents of `-p -m 700` are not what a plain run gives: {}",
                        disagree.join("; ")
                    );
                }
            }
        }
    }
}
