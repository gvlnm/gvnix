//! The walk and the rows.
//!
//! One traversal per operand, depth first, printing each directory after its contents
//! (pitfall 1) — the order GNU's `fts` gives and `du.c:500-656` accumulates. The walk is
//! iterative with one open directory per level, as `fts` keeps one `DIR` per level: memory
//! is bounded by the tree's depth and by one directory, never by the tree, and a path
//! deeper than the call stack is still read. What a level keeps is its own *name*, never
//! the path to it: [`entry_path`] joins the names into a path for the row or message that
//! asks and lets it go, as `rm` 0.1.1 does; `fts` keeps the same bound by sharing one
//! path buffer.
//!
//! The parts of GNU's algorithm reproduced exactly:
//!
//! * the walk goes by **handle, not by path**: one open directory per level, and every
//!   entry stat, every descent and every listing taken relative to it
//!   ([`gvnix_applet_api::DirHandle`], api-0.53/api-0.56) — which is how `fts` walks too
//!   (`fts.c:919`, `1306`, and the `openat`/`fstatat` calls its `FTS_CWDFD` mode makes).
//!   The two consequences the review measured: a directory swapped for a link partway
//!   through the walk cannot send us into a tree outside it, and a path longer than
//!   `PATH_MAX` is still walked (`race.sh`, `deep.sh`);
//! * a directory's own size and identity come from the **fstat of its handle**, not from
//!   the stat taken before opening it: with `FTS_TIGHT_CYCLE_CHECK` (which `du` sets,
//!   `du.c:1056`) fts "stat[s] each directory only right after opening it"
//!   (`fts.c:1316-1331`), and `du.c:585`/`602` then measure and print that stat;
//! * an entry is stat'ed *after* the exclusion test that needs no stat (`du.c:508-536`:
//!   `excluded_file_name` first, then the lazy `FTS_AGAIN` stat, then the `-x` and
//!   hard-link tests, then the descent);
//! * a directory's own size joins its parent when the directory is *left* (`du.c:614-646`),
//!   so with `-S` a subdirectory contributes nothing to its parent's row — while the `-c`
//!   grand total is the sum of every counted entry's own size whatever the flags say
//!   (`du.c:646`);
//! * hard links are counted once, and only entries that could be repeated are remembered
//!   (`du.c:527-535`, `1043`, `1048`) — pitfall 2, and the reason memory stays small;
//! * `--exclude` applies to an operand too, and an excluded directory is not printed, not
//!   counted and not entered (`du.c:536-547`);
//! * an operand's trailing slashes are trimmed to one before anything is done with it
//!   (`fts.c:471-477`), while interior slashes stay;
//! * an operand is always printed, even a plain file, even with `-d 0`
//!   (`du.c:648-650`, `|| level == 0`).

use crate::args::{Deref, DuArgs, Step, TimeField};
use crate::exclude::Exclude;
use crate::schema::{DU, kind_name};
use crate::text;
use gvnix_applet_api::fs::ReadHandle;
use gvnix_applet_api::gnu::{Files0Error, Files0From};
use gvnix_applet_api::prelude::*;
use gvnix_applet_api::{DirEntry, DirHandle};
use std::collections::HashSet;
use std::io::{BufRead as _, BufReader, Read};

/// `hash_all` (`du.c:1043`, `1048`): more than one operand, `-L`, or a name list. Then
/// even a file with one link can be reached twice, so every entry is remembered.
fn hash_all(a: &DuArgs) -> bool {
    a.files0_from.is_some() || a.operands.len() > 1 || a.deref == Deref::All
}

/// `struct duinfo` (`du.c:76-117`): what `du` carries up the tree.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Info {
    /// Device usage in bytes: `ST_NBLOCKS (*sb) * ST_NBLOCKSIZE` (`du.c:596`).
    disk: u64,
    /// Apparent size in bytes: `usable_st_size (sb) ? MAX (0, sb->st_size) : 0`
    /// (`du.c:594-595`, `system.h:731-736`: a directory's `st_size` is not usable).
    apparent: u64,
    inodes: u64,
    /// The latest `--time` value in the subtree (`du.c:88`, `110-117`).
    tmax: Option<i64>,
}

impl Info {
    /// `duinfo_add`: the sizes saturate instead of wrapping, and `print_only_size` turns a
    /// saturated value into `Infinity` (`du.c:101-107`, `du.c:420`).
    fn add(&mut self, o: &Info) {
        self.disk = self.disk.saturating_add(o.disk);
        self.apparent = self.apparent.saturating_add(o.apparent);
        self.inodes = self.inodes.saturating_add(o.inodes);
        self.tmax = match (self.tmax, o.tmax) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, None) => a,
            (None, b) => b,
        };
    }

    /// `duinfo_set`: one entry of its own (`du.c:602`).
    fn one(disk: u64, apparent: u64, tmax: Option<i64>) -> Info {
        Info {
            disk,
            apparent,
            inodes: 1,
            tmax,
        }
    }

    /// The value `print_size` shows: `opt_inodes ? inodes : size` (`du.c:651`).
    fn shown(&self, a: &DuArgs) -> u64 {
        if a.inodes {
            self.inodes
        } else if a.apparent_size {
            self.apparent
        } else {
            self.disk
        }
    }
}

/// How a directory's visit ended: a normal postorder, a directory that could not be opened
/// (`FTS_DNR`), or a `readdir` failure (`FTS_ERR`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Visit {
    Postorder,
    Unreadable,
    ReadError,
}

/// One directory being read, as `fts` keeps one per level: an open handle plus the listing
/// it has just read. `fts` reads a whole directory before descending into it too
/// (`fts.c:1306` then the `readdir` loop at `1470+`), so what is held per level is one
/// file descriptor, one `Vec` of `{name, d_type, d_ino}` and the one [`name`] that led
/// there — see NOTES.md.
struct Frame {
    /// This directory's own name as the listing above it called it, or at depth 0 the
    /// operand's spelling (`fts_open`'s argument, its trailing slashes trimmed by
    /// `fts.c:471-477`). A *path* here would make the walk cost `sum(path length)` — the
    /// depth squared, measured at 2.2 GiB against GNU's 14 MiB on the 32 768-level tree
    /// `rm`'s ported upstream test builds. The path is joined by [`entry_path`] instead.
    name: Vec<u8>,
    /// The open directory: its fstat, its entries, and the descriptor the names in it are
    /// resolved against.
    h: DirHandle,
    /// The directory's own entry, from the handle's fstat.
    own: Info,
    own_meta: FileMeta,
    /// `dulvl[level].ent`: what the entries directly here add.
    ent: Info,
    /// `dulvl[level].subdir`: what the subdirectories' contents add.
    sub: Info,
    depth: usize,
    entries: Vec<DirEntry>,
    next: usize,
    /// The error that ended the listing, if one did (`FTS_ERR`, `fts.c:1449-1460`).
    list_err: Option<std::io::Error>,
    read_error: bool,
}

/// `join (dir, name)`: appends a name to the spelling of its directory with one `/`,
/// unless that spelling already ends with one — so an operand with a trailing `/` keeps it
/// (`du d/` lists `d/x`), and `fts.c:471-477`'s one remaining slash keeps working two
/// levels down (`du t//` lists `t/s`).
fn join(dir: &mut Vec<u8>, name: &[u8]) {
    dir.extend_from_slice(gvnix_applet_api::joint(dir).as_bytes());
    dir.extend_from_slice(name);
}

/// The spelling a row or a message prints for one directory: the operand as it was given,
/// then every name below it, joined by [`join`]. `above` is the chain of directories
/// open above it, outermost first — the walk's `stack` at that moment — and `name` is
/// its own name: one component below an operand, or the whole (trimmed) spelling at depth
/// 0, where `above` is empty and the name is the answer.
///
/// Built where it is printed and never kept on the [`Frame`]: a path per level costs
/// `sum(path length)`, the depth squared. `fts` pays the same thing once by sharing one
/// `path` buffer through `set_ftp`/`ftp_len` (`fts.c:1341-1360`); joining the names on
/// demand needs no buffer to unwind and no index to keep in step with the walk.
fn entry_path(above: &[Frame], name: &[u8]) -> Vec<u8> {
    if above.is_empty() {
        return name.to_vec();
    }
    let mut v = above[0].name.to_vec();
    for f in &above[1..] {
        join(&mut v, &f.name);
    }
    join(&mut v, name);
    v
}

/// `ENOENT`, for the error `fts` chooses when a directory it followed is not the one it
/// stat'ed (`fts.c:2100-2102`: "The best we can do is to choose `ENOENT` (a
/// disinformation)"). The core's error surface turns it into GNU's wording.
const ENOENT: i32 = 2;

/// `fts_open` trims an argument's trailing slashes to one before anything else is done
/// with it — so `du t//` prints `t/`, and `t//s//` prints `t//s/` (`fts.c:471-477`:
/// "If there are two or more trailing slashes, trim all but one, but don't change `//` to
/// `/`, and do map `///` to `/`"). Interior slashes are left alone, and a path of two or
/// more slashes that is *only* slashes keeps one.
fn trim_trailing_slashes(p: &[u8]) -> Vec<u8> {
    let mut v = p.to_vec();
    let n = v.len();
    if n > 2 && v[n - 1] == b'/' {
        let mut len = n;
        while len > 1 && v[len - 2] == b'/' {
            len -= 1;
        }
        v.truncate(len);
    }
    v
}

/// Paths are bytes end to end: a name is never re-encoded (04 §7).
fn pb(p: &[u8]) -> PathBuf {
    PathBuf::from(crate::platform::os_from_bytes(p.to_vec()))
}

/// GNU's `quoteaf`: shell-escape-always, so a plain name prints as `'name'`. `du.c` uses
/// it for every path in a diagnostic except the `--files0-from` list's name.
fn quoteaf(p: &[u8]) -> String {
    // `os_from_bytes` is the inverse of `as_encoded_bytes` on unix; on Windows a byte
    // string can only come back through UTF-8 (platform/windows.rs).
    quote_name(
        crate::platform::os_from_bytes(p.to_vec()).as_os_str(),
        QuoteStyle::ShellEscapeAlways,
    )
}

/// GNU's `quotef`: quote only where it is needed (`du.c` uses this for `files_from`:
/// `du.c:1075`, `1094`).
fn quotef(p: &[u8]) -> String {
    quote_name(
        crate::platform::os_from_bytes(p.to_vec()).as_os_str(),
        QuoteStyle::ShellEscape,
    )
}

/// `du.c:449`: the `-c` row's printed name (`_("total")` in the C locale).
const TOTAL: &str = "total";

struct Walker<'a> {
    a: &'a DuArgs,
    ctx: &'a RunCtx,
    io: &'a mut StageIo,
    schema: Arc<Schema>,
    ex: Exclude,
    /// `(dev, inode)` of counted entries — filled only when something can repeat (GNU's
    /// `di_files`, `du.c:66`, `461-470`).
    seen: HashSet<(u64, u64)>,
    hash_all: bool,
    /// `(dev, inode)` of the directories on the current path: `FTS_TIGHT_CYCLE_CHECK`.
    ancestors: Vec<(u64, u64)>,
    /// `fts->fts_dev`, the device of the operand being walked (`-x`).
    root_dev: Option<u64>,
    /// `tot_dui`, the grand total `du.c:646` accumulates for `-c`.
    tot: Info,
    stopped: bool,
}

impl<'a> Walker<'a> {
    fn meta(&self, p: &[u8], follow: bool) -> std::io::Result<FileMeta> {
        self.ctx.fs().metadata(&pb(p), follow)
    }

    fn is_link(&self, p: &[u8]) -> bool {
        matches!(self.meta(p, false), Ok(m) if m.kind == FileKind::Symlink)
    }

    /// A diagnostic on `:err` with GNU's exact text (the record renders as
    /// `du: <text>`, which is what glibc's `error()` writes).
    fn say(&mut self, msg: &str) {
        let _ = self.io.err_record(ErrRecord::new("du", msg.to_string()));
    }

    /// `error (0, ent->fts_errno, _("cannot access %s"), quoteaf (file))` (`du.c:517`).
    /// `fts` leaves `fts_errno` unset for a dangling symbolic link, and then the message
    /// has no strerror part (measured: `du -L d/link-to-missing` → `cannot access '…'`,
    /// while a link loop gives `: Too many levels of symbolic links`).
    fn cannot_access(&mut self, p: &[u8], e: &std::io::Error, from_link: bool) {
        let bare = from_link && e.kind() == std::io::ErrorKind::NotFound;
        let msg = if bare {
            format!("cannot access {}", quoteaf(p))
        } else {
            format!("cannot access {}: {}", quoteaf(p), error_text(e))
        };
        let r = ErrRecord::new("du", msg).path(&pb(p)).io(e);
        let _ = self.io.err_record(r);
    }

    /// `cannot read directory %s` (`FTS_DNR`, `du.c:505-508`): reported, and the entry is
    /// still counted and printed.
    fn cannot_read_directory(&mut self, p: &[u8], e: &std::io::Error) {
        let msg = format!("cannot read directory {}: {}", quoteaf(p), error_text(e));
        let r = ErrRecord::new("du", msg).path(&pb(p)).io(e);
        let _ = self.io.err_record(r);
    }

    /// `error (0, ent->fts_errno, "%s", quotef (file))` for a `readdir` failure
    /// (`FTS_ERR`, `du.c:571`): the path and nothing else.
    fn read_directory_failed(&mut self, p: &[u8], e: &std::io::Error) {
        let r = ErrRecord::new("du", quoteaf(p)).path(&pb(p)).io(e);
        let _ = self.io.err_record(r);
    }

    /// `emit_cycle_warning` (`du.c:580`, `system.h:753-763`).
    fn cycle_warning(&mut self, p: &[u8]) {
        self.say(&format!(
            "WARNING: Circular directory structure.\n\
             This almost certainly means that you have a corrupted file system.\n\
             NOTIFY YOUR SYSTEM MANAGER.\n\
             The following directory is part of the cycle:\n  {}",
            quoteaf(p)
        ));
    }

    /// `du.c:1057-1062` for a name list: an empty name and, when the list is stdin, a
    /// name of `-`.
    fn name_error(&mut self, msg: String) {
        self.say(&msg);
    }

    /// `du.c:1055-1062`, `1069-1082`: a name read from a list. `-` is refused when the
    /// list itself is stdin, and an empty name is diagnosed and skipped.
    fn walk_list_name(&mut self, name: &OsStr) {
        if self.a.files0_from.as_deref() == Some(OsStr::new("-")) && name == "-" {
            self.name_error(format!(
                "when reading file names from stdin, no file name of {} allowed",
                quoteaf(name.as_encoded_bytes())
            ));
            return;
        }
        self.walk_operand(name.as_encoded_bytes());
    }

    /// `error (0, 0, "%s:%td: %s", quotef (files_from), file_number, _("invalid
    /// zero-length file name"))` (`du.c:1073-1080`).
    fn zero_length(&mut self, index: u64) {
        let f = self
            .a
            .files0_from
            .clone()
            .unwrap_or_default()
            .as_encoded_bytes()
            .to_vec();
        self.name_error(format!(
            "{}:{index}: invalid zero-length file name",
            quotef(&f)
        ));
    }

    /// `error (0, errno, _("%s: read error"), quotef (files_from))` (`du.c:1093-1096`).
    fn list_read_error(&mut self, e: &std::io::Error) {
        let f = self
            .a
            .files0_from
            .clone()
            .unwrap_or_default()
            .as_encoded_bytes()
            .to_vec();
        self.name_error(format!("{}: read error: {}", quotef(&f), error_text(e)));
    }

    /// Whether a link at `depth` is followed (`FTS_LOGICAL`, `FTS_COMFOLLOW`).
    fn follows(&self, depth: usize) -> bool {
        match self.a.deref {
            Deref::All => true,
            Deref::Args => depth == 0,
            Deref::Never => false,
        }
    }

    /// `cycle_warning_required` (`lib/xfts.c:55-64`): with `-L` a cycle is ordinary, and
    /// with `-H` only below the operand.
    fn cycle_warning_required(&self, depth: usize) -> bool {
        match self.a.deref {
            Deref::Never => true,
            Deref::Args => depth > 0,
            Deref::All => false,
        }
    }

    /// `(! opt_count_all && (hash_all || (! S_ISDIR (sb->st_mode) && 1 < sb->st_nlink)) &&
    /// ! hash_ins (…))` (`du.c:527-535`): the first look at a repeated entry counts it,
    /// the later ones are ignored. `nlink` is unknown only where the platform has no such
    /// thing, and then nothing is deduplicated.
    fn already_counted(&mut self, m: &FileMeta) -> bool {
        if self.a.count_links {
            return false;
        }
        let dir = m.kind == FileKind::Dir;
        if !(self.hash_all || (!dir && m.nlink.is_some_and(|n| n > 1))) {
            return false;
        }
        let Some(id) = m.identity() else {
            return false;
        };
        !self.seen.insert(id)
    }

    /// `if (opt_count_all || ! hash_all) bit_flags |= FTS_TIGHT_CYCLE_CHECK` (`du.c:1060`).
    fn tight_cycles(&self) -> bool {
        self.a.count_links || !self.hash_all
    }

    /// `(IS_DIR_TYPE (info) && level <= max_depth) || (opt_all && level <= max_depth)
    /// || level == 0` (`du.c:648-650`).
    fn prints(&self, depth: usize, is_dir: bool) -> bool {
        depth == 0 || (depth <= self.a.max_depth.unwrap_or(usize::MAX) && (is_dir || self.a.all))
    }

    /// The `--threshold` gate, compared against the byte (or inode) count before any
    /// scaling, so `-t 10K` ignores `-B`/`-k` (`du.c:651-656`).
    fn keeps(&self, v: u64) -> bool {
        match self.a.threshold {
            None => true,
            Some(t) if t < 0 => i128::from(v) <= i128::from(-t),
            Some(t) => i128::from(v) >= i128::from(t),
        }
    }

    /// The time `--time` reports for one entry (`du.c:597-600`).
    fn time_of(&self, m: &FileMeta) -> Option<i64> {
        match self.a.time {
            None => None,
            Some(TimeField::Mtime) => m.mtime,
            Some(TimeField::Atime) => m.atime,
            Some(TimeField::Ctime) => m.ctime,
        }
    }

    /// One entry's `Info` from its stat.
    fn info_of(&self, m: &FileMeta) -> Info {
        // `usable_st_size` holds for regular files and links only (`system.h:731-736`),
        // which is why `du --apparent-size` counts a directory as 0 (measured).
        let apparent = match m.kind {
            FileKind::File | FileKind::Symlink => m.size,
            _ => 0,
        };
        // `st_blocks` counts 512-byte units (api-0.23). Where the platform reports no
        // block count there is nothing to add — see NOTES.md.
        let disk = m.blocks.map_or(0, |b| b.saturating_mul(512));
        Info::one(disk, apparent, self.time_of(m))
    }

    /// The birth time to put in the row. A descriptor cannot carry one: `DirFd::stat` and
    /// `DirFd::stat_at` use `libc::fstat`/`libc::fstatat` (`gvnix-sys/src/unix.rs:1242`,
    /// `1252`), whose `struct stat` has no birth time on Linux, while a path stat builds its
    /// `FileMeta` from `std::fs::Metadata` and does have one (`gvnix-sys/src/unix.rs:42-43`).
    /// `btime` is the field no argument activates — it is present only because a downstream
    /// consumer reads it (schema.rs, §4.1) — so where it is asked for and the stat that
    /// measured the entry has none, that one field is looked up by path, and only for a row
    /// that is being emitted. CONTRACT_REQUEST §2 asks the core to carry it through `statx`
    /// like the path stat does, after which this falls out.
    fn birth_time(&self, path: &[u8], depth: usize, m: &FileMeta) -> Option<i64> {
        m.btime.or_else(|| {
            self.meta(path, self.follows(depth))
                .ok()
                .and_then(|p| p.btime)
        })
    }

    /// The row for one entry; `text.rs` renders the same values as GNU's text.
    fn emit(
        &mut self,
        path: &[u8],
        shown: &Info,
        own_meta: &FileMeta,
        depth: usize,
        dir: bool,
    ) -> Flow {
        let s = self.schema.clone();
        let p = move |f: FieldId| s.is_present(f);
        let size = if self.a.apparent_size {
            shown.apparent
        } else {
            shown.disk
        };
        // asked before the row builder, which holds `self.io` for the rest of the function
        let btime = if p(DU::BTIME) {
            self.birth_time(path, depth, own_meta)
        } else {
            None
        };
        let mut b = self.io.out().row();
        if p(DU::PATH) {
            b = b.set(DU::PATH, Value::from_bytes(path));
        }
        if p(DU::SIZE) {
            b = b.set(DU::SIZE, size);
        }
        if p(DU::APPARENT_SIZE) {
            b = b.set(DU::APPARENT_SIZE, shown.apparent);
        }
        if p(DU::BLOCKS) {
            b = b.set(DU::BLOCKS, text::scaled(&self.a.fmt, size));
        }
        if p(DU::INODES) {
            b = b.set(DU::INODES, shown.inodes);
        }
        if p(DU::DEPTH) {
            b = b.set(DU::DEPTH, depth as u64);
        }
        if p(DU::KIND) {
            b = b.set(DU::KIND, kind_name(dir));
        }
        if p(DU::MTIME) {
            b = b.set(DU::MTIME, shown.tmax.map_or(Value::Null, Value::Time));
        }
        if p(DU::BTIME) {
            b = b.set(DU::BTIME, btime.map_or(Value::Null, Value::Time));
        }
        if p(DU::IS_TOTAL) {
            b = b.set(DU::IS_TOTAL, false);
        }
        b.emit()
    }

    /// The `-c` row (`du.c:1132`): the grand total, whose printed name is `total`. It
    /// belongs to no path and no level, so `depth`, `kind` and `btime` are null for it.
    fn emit_total(&mut self) -> Flow {
        let s = self.schema.clone();
        let p = move |f: FieldId| s.is_present(f);
        let size = if self.a.apparent_size {
            self.tot.apparent
        } else {
            self.tot.disk
        };
        let mut b = self.io.out().row();
        if p(DU::PATH) {
            b = b.set(DU::PATH, TOTAL);
        }
        if p(DU::SIZE) {
            b = b.set(DU::SIZE, size);
        }
        if p(DU::APPARENT_SIZE) {
            b = b.set(DU::APPARENT_SIZE, self.tot.apparent);
        }
        if p(DU::BLOCKS) {
            b = b.set(DU::BLOCKS, text::scaled(&self.a.fmt, size));
        }
        if p(DU::INODES) {
            b = b.set(DU::INODES, self.tot.inodes);
        }
        if p(DU::DEPTH) {
            b = b.set(DU::DEPTH, Value::Null);
        }
        if p(DU::KIND) {
            b = b.set(DU::KIND, Value::Null);
        }
        if p(DU::MTIME) {
            b = b.set(DU::MTIME, self.tot.tmax.map_or(Value::Null, Value::Time));
        }
        if p(DU::BTIME) {
            b = b.set(DU::BTIME, Value::Null);
        }
        if p(DU::IS_TOTAL) {
            b = b.set(DU::IS_TOTAL, true);
        }
        b.emit()
    }

    /// One operand: one `fts` hierarchy (`du.c:662-697`). Its trailing slashes go first:
    /// `fts_open` trims them to one before it stats or prints anything (`fts.c:471-477`),
    /// which is why `du t//` prints `t/` and not `t//`.
    fn walk_operand(&mut self, path: &[u8]) {
        let trimmed = trim_trailing_slashes(path);
        let path = trimmed.as_slice();
        if path.is_empty() {
            // `du.c:1069-1082`: `fts` cannot take an empty name, so du diagnoses it
            self.name_error("invalid zero-length file name".to_string());
            return;
        }
        // `du.c:1094-1101`: an operand is matched against the exclusion patterns too.
        if !self.ex.empty() && self.ex.excludes(path) {
            return;
        }
        let follow = self.follows(0);
        // The operand is the one path the walk stats by name: `fts.c:491` stats each
        // argument, because there is no descriptor below it to ask instead.
        let m = match self.meta(path, follow) {
            Ok(m) => m,
            Err(e) => {
                let link = follow && self.is_link(path);
                self.cannot_access(path, &e, link);
                return;
            }
        };
        self.root_dev = m.dev;
        // `du.c:547` asks `hash_ins` for every entry it reaches, including a file given
        // twice over. (`-r` does not save the second one either: `fts_read` fails with
        // ENOENT on the same path, and that is not an error `fts` retries — GNU too.)
        if self.already_counted(&m) {
            return;
        }
        let own = self.info_of(&m);
        if m.kind != FileKind::Dir {
            self.tot.add(&own);
            // an operand prints whatever `-a` and `-d` say (`|| level == 0`)
            if self.keeps(own.shown(self.a)) && self.emit(path, &own, &m, 0, false) == Flow::Stop {
                self.stopped = true;
            }
            return;
        }
        // A directory is opened, and everything below it is reached through that handle
        // (`fts.c:1306`).
        let mut stack: Vec<Frame> = Vec::new();
        match self.ctx.fs().open_dir(&pb(path), follow) {
            Ok(h) => {
                if self.enter(&mut stack, path, &m, h, 0) {
                    self.walk_dir(&mut stack);
                }
            }
            Err(e) => {
                // `FTS_DNR`: "An error occurred, but the size is known, so count it"
                // (`du.c:509-512`). The size it knows is the stat taken before the open.
                self.cannot_read_directory(path, &e);
                self.tot.add(&own);
                self.finish(
                    &stack,
                    path,
                    &own,
                    &m,
                    &Info::default(),
                    &Info::default(),
                    0,
                    Visit::Unreadable,
                );
            }
        }
    }

    /// Read one directory to its end, and then the subdirectories opened from it. The stack
    /// holds one [`Frame`] per level of *depth*, never one per entry, which is what keeps
    /// the memory bounded (NOTES.md). `fts` works the same way: `fts.c:1306` opens a
    /// directory, the `readdir` loop after it walks its list, and the level is left when the
    /// list runs out.
    fn walk_dir(&mut self, stack: &mut Vec<Frame>) {
        while !self.stopped {
            if self.ctx.cancelled() {
                self.stopped = true;
                break;
            }
            // the next entry of the directory being read, or the end of its list. Only the
            // name comes out of the listing here; the path a row or a message needs is
            // joined from the frames when something asks for it ([`entry_path`]).
            let (entry, list_err) = {
                let top = match stack.last_mut() {
                    Some(t) => t,
                    None => return,
                };
                let depth = top.depth + 1;
                let mut entry = None;
                while top.next < top.entries.len() {
                    let e = &top.entries[top.next];
                    top.next += 1;
                    if e.name == "." || e.name == ".." {
                        continue;
                    }
                    entry = Some((e.name.clone(), e.kind, depth));
                    break;
                }
                let err = if entry.is_none() {
                    top.list_err.take()
                } else {
                    None
                };
                (entry, err)
            };
            if let Some((name, kind, depth)) = entry {
                self.visit_entry(&name, kind, depth, stack);
                continue;
            }
            if let Some(err) = list_err {
                // The list ended before the directory did: `FTS_ERR`. `du.c:568-572` prints
                // the bare name, keeps counting the size it knows, and leaves the directory.
                let p = match stack.last() {
                    Some(f) => entry_path(&stack[..stack.len() - 1], &f.name),
                    None => return,
                };
                self.read_directory_failed(&p, &err);
                if let Some(f) = stack.last_mut() {
                    f.read_error = true;
                }
            }
            // every entry read: leave this directory (`du.c:614-646`)
            let f = match stack.pop() {
                Some(f) => f,
                None => return,
            };
            if self.tight_cycles() && f.own_meta.identity().is_some() {
                self.ancestors.pop();
            }
            self.finish(
                stack,
                &f.name,
                &f.own,
                &f.own_meta,
                &f.ent,
                &f.sub,
                f.depth,
                if f.read_error {
                    Visit::ReadError
                } else {
                    Visit::Postorder
                },
            );
            if let Some(parent) = stack.last_mut() {
                let mut up = f.ent;
                up.add(&f.sub);
                parent.sub.add(&up);
                if !self.a.separate_dirs {
                    parent.ent.add(&f.own);
                }
            }
        }
    }

    /// Enters a directory that has just been opened. `fts_build` re-stats a directory right
    /// after opening it when the caller asked for an exact cycle check, which `du` always
    /// does (`du.c:1056`, `fts.c:1316-1331`); that fstat, not the stat taken from the
    /// directory above, is the entry `du` measures, prints and tracks (`du.c:585`, `602`;
    /// `fts.c:1345` `enter_dir`). Returns false when the directory is not entered, having
    /// said why.
    /// `name` is what the directory above called this one, or the operand's own spelling
    /// at depth 0; `stack` is the chain of directories open above it, which is all
    /// [`entry_path`] needs for the paths the messages below print.
    fn enter(
        &mut self,
        stack: &mut Vec<Frame>,
        name: &[u8],
        pre: &FileMeta,
        h: DirHandle,
        depth: usize,
    ) -> bool {
        let m = match h.metadata() {
            Ok(m) => m,
            Err(e) => {
                // `fts.c:1331-1340`: the entry becomes `FTS_NS` with the fstat's errno, and
                // `du.c:531-534` reports it and counts nothing.
                self.cannot_access(&entry_path(&stack[..], name), &e, false);
                return false;
            }
        };
        if depth == 0 {
            // `fts.c:1021-1027`: what `-x` compares every descendant's device with.
            self.root_dev = m.dev;
        }
        // A directory that is not the one the listing described. Where the traversal *followed*
        // a link to get here, `fts_safe_changedir` compares the fstat with the recorded stat
        // and refuses the mismatch with `ENOENT` ("disinformation", `fts.c:2089-2103`): that
        // is how `du -L` declines to walk a tree a swapped link moved out from under it.
        // Where nothing was followed, the `O_NOFOLLOW` open refused the link already, and
        // there is nothing to compare — the descriptor is what it is, and `du` measures it.
        if self.follows(depth) && m.identity() != pre.identity() {
            let e = std::io::Error::from_raw_os_error(ENOENT);
            self.cannot_read_directory(&entry_path(&stack[..], name), &e);
            let own = self.info_of(pre);
            self.tot.add(&own);
            self.finish(
                stack,
                name,
                &own,
                pre,
                &Info::default(),
                &Info::default(),
                depth,
                Visit::Unreadable,
            );
            return false;
        }
        if self.tight_cycles() {
            match m.identity() {
                Some(id) => {
                    if self.ancestors.contains(&id) {
                        // `FTS_DC` (`du.c:555-564`, `fts.c:1345`), and the entry is not
                        // counted at all: `du.c:580` returns before `duinfo_set`.
                        // `mount_point_in_fts_cycle` is not reproduced — see NOTES.md.
                        if self.cycle_warning_required(depth) {
                            self.cycle_warning(&entry_path(&stack[..], name));
                        }
                        return false;
                    }
                    self.ancestors.push(id);
                }
                // without `(dev, inode)` nothing can be shown to loop; GNU would have
                // found no identity to compare either
                None => {
                    if self.cycle_warning_required(depth) {
                        self.cycle_warning(&entry_path(&stack[..], name));
                        return false;
                    }
                }
            }
        }
        let own = self.info_of(&m);
        // every counted entry adds its own size to the grand total (`du.c:646`)
        self.tot.add(&own);
        let (entries, list_err) = h.entries();
        stack.push(Frame {
            name: name.to_vec(),
            h,
            own,
            own_meta: m,
            ent: Info::default(),
            sub: Info::default(),
            depth,
            entries,
            next: 0,
            list_err,
            read_error: false,
        });
        true
    }

    /// One entry inside the directory being read, reached through that directory's handle:
    /// `fts_build`' `readdir` loop, then `du.c:521-527`'s `FTS_AGAIN` request for the stat
    /// the listing could not give. `dirent` is used the way `fts.c:1527-1541` uses `d_type`:
    /// to know what a name is without an extra call where nothing else needs one.
    fn visit_entry(
        &mut self,
        name: &OsStr,
        dirent: Option<FileKind>,
        depth: usize,
        stack: &mut Vec<Frame>,
    ) {
        // `excluded_file_name` comes first, before any stat (`du.c:517`). The spelling it
        // matches is joined from the frames ([`entry_path`]) only where a pattern exists.
        if !self.ex.empty()
            && self
                .ex
                .excludes(&entry_path(stack, name.as_encoded_bytes()))
        {
            return;
        }
        // `fts_set (fts, ent, FTS_AGAIN)` then `fts_read`: the stat is taken when the entry
        // is reached, against the descriptor of the directory we are in (`du.c:521-527`,
        // `fts.c:1013-1017`). Nothing below an operand is addressed by path, so a hierarchy
        // deeper than `PATH_MAX` is measured like a shallow one.
        let follow = self.follows(depth);
        let mut link = dirent == Some(FileKind::Symlink);
        let m = match stack.last().map(|f| f.h.metadata_at(name, follow)) {
            Some(Ok(m)) => m,
            Some(Err(e)) => {
                if follow && !link {
                    // `fts` has already lstat'ed the entry; ask the same descriptor whether
                    // it was a link
                    link = stack.last().is_some_and(|f| {
                        f.h.metadata_at(name, false)
                            .is_ok_and(|l| l.kind == FileKind::Symlink)
                    });
                }
                self.cannot_access(
                    &entry_path(stack, name.as_encoded_bytes()),
                    &e,
                    follow && link,
                );
                return;
            }
            // `walk_dir` calls this only while a directory is being read
            None => return,
        };
        if self.a.one_file_system && depth > 0 && m.dev != self.root_dev {
            // `-x` excludes nothing at the operand itself (`du.c:524-536`)
            return;
        }
        if self.already_counted(&m) {
            return;
        }
        let own = self.info_of(&m);
        if m.kind != FileKind::Dir {
            self.tot.add(&own);
            // `du.c:604-608`: every counted entry adds its own size to the directory holding
            // it, whether or not the entry itself is printed.
            if let Some(top) = stack.last_mut() {
                top.ent.add(&own);
            }
            if self.prints(depth, false)
                && self.keeps(own.shown(self.a))
                && self.emit(
                    &entry_path(stack, name.as_encoded_bytes()),
                    &own,
                    &m,
                    depth,
                    false,
                ) == Flow::Stop
            {
                self.stopped = true;
            }
            return;
        }
        // A subdirectory is entered through the descriptor of the directory we are in, with
        // `O_NOFOLLOW` unless this traversal follows links at this depth (api-0.53;
        // `fts.c:919`, `2104-2110`). If the name stopped being a directory in between, the
        // open is what says so — and it cannot lead into a tree outside the one listed.
        let opened = match stack.last() {
            Some(top) if follow => top.h.open_dir_at_following(name),
            Some(top) => top.h.open_dir_at(name),
            None => return,
        };
        match opened {
            Ok(h) => {
                self.enter(stack, name.as_encoded_bytes(), &m, h, depth);
            }
            Err(e) => {
                // `fts.c:919-930`: `FTS_DNR`. `du.c:509-512` counts the size it already has
                // and does not enter; `du.c:649` still gives that size to the directory above,
                // since the listing did call it a directory.
                self.cannot_read_directory(&entry_path(stack, name.as_encoded_bytes()), &e);
                self.tot.add(&own);
                if let (false, Some(top)) = (self.a.separate_dirs, stack.last_mut()) {
                    top.ent.add(&own);
                }
                self.finish(
                    stack,
                    name.as_encoded_bytes(),
                    &own,
                    &m,
                    &Info::default(),
                    &Info::default(),
                    depth,
                    Visit::Unreadable,
                );
            }
        }
    }

    /// The end of a directory: `dui_to_print` (`du.c:614-629`) is its own entry plus what
    /// its children add, less the subdirectories with `-S`. The seven values are the parts
    /// of a frame as `fts` keeps them; the unreadable-directory call has no frame, so it
    /// passes empty parts.
    #[allow(clippy::too_many_arguments)] // one call has no frame to borrow
    fn finish(
        &mut self,
        above: &[Frame],
        name: &[u8],
        own: &Info,
        own_meta: &FileMeta,
        ent: &Info,
        sub: &Info,
        depth: usize,
        visit: Visit,
    ) {
        let mut shown = *own;
        shown.add(ent);
        if !self.a.separate_dirs {
            shown.add(sub);
        }
        // an `FTS_ERR` visit is not a directory type, so it prints only at level 0
        // (`du.c:648`)
        let print = match visit {
            Visit::ReadError => depth == 0,
            _ => self.prints(depth, true),
        };
        if print
            && self.keeps(shown.shown(self.a))
            && self.emit(&entry_path(above, name), &shown, own_meta, depth, true) == Flow::Stop
        {
            self.stopped = true;
        }
    }
}

/// `add_exclude_file (add_exclude, exclude, FILE, EXCLUDE_WILDCARDS, '\n')`
/// (`du.c:867-873`, `exclude.c:544-641`): patterns one per line, trailing blanks cut,
/// blank lines skipped.
fn add_patterns<R: Read>(r: &mut BufReader<R>, ex: &mut Exclude) -> std::io::Result<()> {
    let mut line = Vec::new();
    loop {
        line.clear();
        if r.read_until(b'\n', &mut line)? == 0 {
            return Ok(());
        }
        add_pattern_line(&line, ex);
    }
}

/// One pattern line, with `exclude.c:613-625`'s trimming.
fn add_pattern_line(line: &[u8], ex: &mut Exclude) {
    let mut end = line.len();
    while end > 0 && line[end - 1] == b'\n' {
        end -= 1;
    }
    while end > 0 && matches!(line[end - 1], b' ' | b'\t' | 0x0b | 0x0c | b'\r') {
        end -= 1;
    }
    if end == 0 {
        return;
    }
    ex.add(&line[..end]);
}

/// The names of `--files0-from=-`, taken from the stage input as it arrives (one name in
/// memory at a time). The core's `Files0From` wraps a `Read`, and `Input` is not one while
/// the stage still needs `StageIo` to write — see CONTRACT_REQUEST.md.
struct StdinNames {
    buf: Vec<u8>,
    pos: usize,
    done: bool,
    index: u64,
}

impl StdinNames {
    /// The next NUL-terminated name, or `None` at the end of the input.
    fn next(&mut self, io: &mut StageIo) -> Option<Result<OsString, Files0Error>> {
        loop {
            if let Some(i) = self.buf[self.pos..].iter().position(|&b| b == 0) {
                let name = self.buf[self.pos..self.pos + i].to_vec();
                self.pos += i + 1;
                self.index += 1;
                return Some(if name.is_empty() {
                    Err(Files0Error::ZeroLength { index: self.index })
                } else {
                    Ok(crate::platform::os_from_bytes(name))
                });
            }
            if self.done {
                // a final name with no NUL still counts
                if self.pos < self.buf.len() {
                    let name = self.buf[self.pos..].to_vec();
                    self.pos = self.buf.len();
                    self.index += 1;
                    return Some(Ok(crate::platform::os_from_bytes(name)));
                }
                return None;
            }
            let part = {
                let mut it = io.input(0).chunks();
                match it.next_chunk() {
                    Some(Ok(c)) => Some(c.to_vec()),
                    Some(Err(_)) => None,
                    None => None,
                }
            };
            match part {
                Some(c) => {
                    if c.is_empty() {
                        self.done = true;
                    }
                    self.buf.extend_from_slice(&c);
                }
                None => self.done = true,
            }
        }
    }
}

pub fn run(a: &DuArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    // the arguments decide the mask; `describe()` settled it and the port carries it
    let schema = io.out().schema().clone();
    let mut ex = Exclude::default();
    let mut failed = false;
    let mut list: Option<Files0From<ReadHandle>> = None;

    // 1. what GNU does between its first option and its first traversal, in its order
    for step in &a.steps {
        match step {
            Step::Say(m) => {
                say(io, m);
                failed = true;
            }
            Step::Die(m) => {
                say(io, m);
                return Ok(Status::code(1));
            }
            Step::DieTry(m) => {
                say(io, m);
                try_help(io);
                return Ok(Status::code(1));
            }
            Step::Warn(m) => {
                // `error (0, 0, …)`: a warning is printed and the run stays a success, so
                // it goes to the err port as a plain line, not as an error record
                // (04 §4, as in chown's `warn_dot`).
                let _ = io.err().line(format!("du: {m}").as_bytes());
            }
            Step::EndLoop => {
                if failed {
                    // `if (!ok) usage (EXIT_FAILURE)` (`du.c:911-912`)
                    try_help(io);
                    return Ok(Status::code(1));
                }
            }
            Step::AddPattern(p) => ex.add(p),
            Step::ReadExclude(f) => {
                let r = if f == "-" {
                    let mut lines: Vec<Vec<u8>> = Vec::new();
                    let mut err = None;
                    {
                        let mut it = io.input(0).lines(b'\n');
                        while let Some(l) = it.next_line() {
                            match l {
                                Ok(l) => lines.push(l.to_vec()),
                                Err(e) => {
                                    err = Some(e);
                                    break;
                                }
                            }
                        }
                    }
                    for l in lines {
                        add_pattern_line(&l, &mut ex);
                    }
                    match err {
                        Some(e) => Err(e),
                        None => Ok(()),
                    }
                } else {
                    match ctx.fs().open_read(&PathBuf::from(f)) {
                        Ok(h) => add_patterns(&mut BufReader::new(h), &mut ex),
                        Err(e) => Err(e),
                    }
                };
                if let Err(e) = r {
                    // `error (0, errno, "%s", quotef (optarg))` (`du.c:870`)
                    io.soft_error(&PathBuf::from(f), &e);
                    failed = true;
                }
            }
            Step::OpenFiles0(f) => match ctx.fs().open_read(&PathBuf::from(f)) {
                Ok(h) => list = Some(Files0From::new(h)),
                Err(e) => {
                    // `error (EXIT_FAILURE, errno, _("cannot open %s for reading"), …)`
                    let msg = format!(
                        "cannot open {} for reading: {}",
                        quote_name(f, QuoteStyle::ShellEscapeAlways),
                        error_text(&e)
                    );
                    let r = ErrRecord::new("du", msg).path(&PathBuf::from(f)).io(&e);
                    let _ = io.err_record(r);
                    return Ok(Status::code(1));
                }
            },
        }
    }

    // 2. the walk: one hierarchy per operand, or per name of the list
    let from_stdin = a.files0_from.as_deref() == Some(OsStr::new("-"));
    let mut w = Walker {
        a,
        ctx: &*ctx,
        io,
        schema,
        ex,
        seen: HashSet::new(),
        hash_all: hash_all(a),
        ancestors: Vec::new(),
        root_dev: None,
        tot: Info::default(),
        stopped: false,
    };
    if a.operands.is_empty() && a.files0_from.is_none() {
        // `cwd_only` (`du.c:739`, `1032`)
        w.walk_operand(b".");
    } else {
        for op in &a.operands {
            w.walk_operand(op.as_encoded_bytes());
            if w.stopped {
                break;
            }
        }
    }
    if !w.stopped && from_stdin {
        walk_stdin_names(&mut w);
    }
    if !w.stopped
        && let Some(mut list) = list.take()
    {
        while !w.stopped {
            match list.next() {
                Some(Ok(name)) => w.walk_list_name(&name),
                Some(Err(Files0Error::ZeroLength { index })) => w.zero_length(index),
                Some(Err(Files0Error::Io(e))) => {
                    w.list_read_error(&e);
                    break;
                }
                // `Files0Error` is `#[non_exhaustive]`; the arms above are the cases it
                // has. `NotRepresentable` cannot happen on unix, and the name is skipped.
                Some(Err(_)) => {}
                None => break,
            }
        }
    }

    // 3. the grand total (`du.c:1132`)
    if a.total && !w.stopped {
        w.emit_total();
    }
    let status = w.io.status();
    Ok(status)
}

/// `--files0-from=-`: the list arrives on the stage input, so its names are read between
/// the walks (bounded memory, and `-X -` may have taken the front of the same stream).
fn walk_stdin_names(w: &mut Walker<'_>) {
    let mut names = StdinNames {
        buf: Vec::new(),
        pos: 0,
        done: false,
        index: 0,
    };
    loop {
        let io = &mut *w.io;
        let next = names.next(io);
        match next {
            Some(Ok(name)) => w.walk_list_name(&name),
            Some(Err(Files0Error::ZeroLength { index })) => w.zero_length(index),
            Some(Err(Files0Error::Io(e))) => {
                w.list_read_error(&e);
                return;
            }
            // `Files0Error` is `#[non_exhaustive]`; the arms above are the cases it has.
            Some(Err(_)) => {}
            None => return,
        }
        if w.stopped {
            return;
        }
    }
}

fn say(io: &mut StageIo, msg: &str) {
    let _ = io.err_record(ErrRecord::new("du", msg.to_string()));
}

fn try_help(io: &mut StageIo) {
    let _ = io.err().line(b"Try 'du --help' for more information.");
}
