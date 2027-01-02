//! Installing and removing: everything is prepared beside the packages and then renamed, in
//! one step with the record, so a command that is stopped leaves the old or the new.

use crate::db::{Db, Row};
use crate::fetch::Source;
use crate::format::{
    self, Entry, Limits, SIG, SUMS, Signed, VERSION, YML, file_name, folder, inside, sha256_of,
};
use crate::place::{Found, Place, Whose};
use gvnix_applet_api::{RunCtx, WriteOpts};
use gvnix_archive::tar::reader::{Fail, Kind as Member, Pull, Reader};
use gvnix_sign::PublicKey;
use gvnix_sys::FileKind;
use std::io::{self, Read, Write as _};
use std::path::{Path, PathBuf};

/// Names beside the packages: being made; the one before, until the new one is in its place.
const NEW: &str = ".new-";
const OLD: &str = ".old-";

fn told(p: &Path) -> impl Fn(io::Error) -> String + '_ {
    move |e| format!("{}: {}", p.display(), gvnix_sys::error_text(&e))
}

/// Where a package comes from.
#[derive(Clone, Copy, Debug)]
pub enum From<'a> {
    File(&'a Path),
    Release(&'a Source, &'a Entry),
}

/// A package that is in its place now.
#[derive(Debug)]
pub struct Put {
    pub signed: Signed,
    /// Bytes of its files.
    pub size: u64,
    /// It was not there before, whole and the same.
    pub new: bool,
}

/// A place while nobody else changes it.
pub struct Store<'a> {
    ctx: &'a RunCtx,
    pub place: &'a Place,
    keys: Vec<PublicKey>,
    db: Db,
    limits: Limits,
    /// Locked until it is closed.
    _lock: std::fs::File,
}

impl std::fmt::Debug for Store<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Store({:?})", self.place)
    }
}

impl<'a> Store<'a> {
    pub fn open(ctx: &'a RunCtx, place: &'a Place, keys: Vec<PublicKey>) -> Result<Self, String> {
        new_root(ctx, place)?;
        place.check_owner(&place.dir)?;
        new_dir(ctx, &place.dir)?;
        place.check_owner(&place.dir)?;
        let p = place.dir.join(".lock");
        let lock = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&p)
            .map_err(told(&p))?;
        lock.lock().map_err(told(&p))?;
        let db = place.db();
        if let Some(d) = db.parent() {
            new_dir(ctx, d)?;
        }
        ctx.authorize_path(&db, gvnix_core::ActionClass::Write)
            .map_err(|e| e.to_string())?;
        let s = Store {
            ctx,
            place,
            keys,
            db: Db::open(&db)?,
            limits: Limits::DEFAULT,
            _lock: lock,
        };
        s.recover()?;
        Ok(s)
    }

    /// What a command that was stopped left: a package that was on its way out goes back, the
    /// rest is removed.
    fn recover(&self) -> Result<(), String> {
        let dir = &self.place.dir;
        let names = std::fs::read_dir(dir)
            .and_then(Iterator::collect::<Result<Vec<_>, _>>)
            .map_err(told(dir))?;
        for e in names {
            let name = e.file_name();
            let Some(name) = name.to_str() else { continue };
            if name.starts_with(NEW) {
                remove_all(self.ctx, &e.path())?;
            } else if let Some((version, package)) =
                name.strip_prefix(OLD).and_then(|n| n.split_once('~'))
            {
                let home = self.place.package_dir(version, package);
                if std::fs::symlink_metadata(&home).is_ok() {
                    remove_all(self.ctx, &e.path())?;
                } else {
                    self.ctx
                        .fs()
                        .rename(&e.path(), &home)
                        .map_err(told(&home))?;
                }
            }
        }
        Ok(())
    }

    /// Installs one package. `may` refuses it by what it says it is, before anything is kept.
    pub fn install(
        &mut self,
        from: From<'_>,
        may: &dyn Fn(&Signed) -> Result<(), String>,
    ) -> Result<Put, String> {
        let new = self.place.dir.join(format!("{NEW}{}", std::process::id()));
        let r = self.install_in(&new, from, may);
        let gone = remove_all(self.ctx, &new);
        let r = r?;
        gone?;
        Ok(r)
    }

    fn install_in(
        &mut self,
        new: &Path,
        from: From<'_>,
        may: &dyn Fn(&Signed) -> Result<(), String>,
    ) -> Result<Put, String> {
        new_dir(self.ctx, new)?;
        let (packed, source) = match from {
            From::File(p) => (p.to_path_buf(), p.display().to_string()),
            From::Release(s, e) => {
                let name = file_name(&e.name, VERSION, &e.platform);
                let to = new.join("packed.tgz");
                self.download(s, &name, e, &to)?;
                (to, s.shown(&name))
            }
        };
        let files = new.join("files");
        let top = self
            .unpack(&packed, &files)
            .map_err(|m| format!("{source}: {m}"))?;
        let signed = Signed::open(&format::read_texts(&files)?, &self.keys)
            .and_then(|s| {
                let p = &s.package;
                if top != folder(&p.name, &p.version) {
                    return Err(format!("it is {} {}, but in {top}", p.name, p.version));
                }
                if p.version != VERSION {
                    return Err(format!(
                        "{} {} is for gvnix {}; this is gvnix {VERSION}",
                        p.name, p.version, p.version
                    ));
                }
                if !p.fits() {
                    return Err(format!(
                        "{} is made for {}, this is {}",
                        p.name,
                        p.platform,
                        format::platform()
                    ));
                }
                if let From::Release(_, e) = from
                    && (e.name != p.name || e.needs != p.needs || e.kind != p.kind)
                {
                    return Err(format!("it is not what the list says of {}", e.name));
                }
                may(&s)?;
                Ok(s)
            })
            .map_err(|m| format!("{source}: {m}"))?;
        let size = signed
            .check_files(&files)
            .map_err(|m| format!("{source}: {m}"))?;
        let p = &signed.package;
        let home = self.place.package_dir(&p.version, &p.name);
        let version_dir = self.place.dir.join(&p.version);
        new_dir(self.ctx, &version_dir)?;
        self.place.check_owner(&version_dir)?;
        let there = std::fs::symlink_metadata(&home).is_ok();
        if there {
            let f = Found {
                whose: self.place.whose,
                name: p.name.clone(),
                version: p.version.clone(),
                dir: home.clone(),
            };
            // whole, and the same: nothing to do
            if let Ok(s) = self.place.open(&f, &self.keys)
                && s.id == signed.id
                && s.check_files(&home).is_ok()
            {
                return Ok(Put {
                    signed,
                    size,
                    new: false,
                });
            }
        }
        let row = Row {
            name: p.name.clone(),
            version: p.version.clone(),
            sums: signed.id.clone(),
            key: signed.key.clone(),
            source,
            installed: self.ctx.wall_clock(),
        };
        let old = self.old(&p.version, &p.name);
        let fs = self.ctx.fs();
        self.db.change(
            &[],
            &[row],
            || {
                if there {
                    fs.rename(&home, &old).map_err(told(&home))?;
                }
                fs.rename(&files, &home).map_err(|e| {
                    if there {
                        let _ = fs.rename(&old, &home);
                    }
                    told(&home)(e)
                })
            },
            || {
                let _ = fs.rename(&home, &files);
                if there {
                    let _ = fs.rename(&old, &home);
                }
            },
        )?;
        if there {
            remove_all(self.ctx, &old)?;
        }
        // the package of an earlier gvnix is not run any more
        for f in self.place.found() {
            if f.name == p.name && f.version != p.version {
                remove_all(self.ctx, &f.dir)?;
                let _ = fs.remove_dir(&self.place.dir.join(&f.version));
            }
        }
        Ok(Put {
            signed,
            size,
            new: true,
        })
    }

    fn old(&self, version: &str, name: &str) -> PathBuf {
        self.place.dir.join(format!("{OLD}{version}~{name}"))
    }

    /// Downloads a package and checks it against the signed list, before it is unpacked.
    fn download(&self, s: &Source, name: &str, e: &Entry, to: &Path) -> Result<(), String> {
        let shown = s.shown(name);
        if e.size > self.limits.packed {
            return Err(format!("{shown}: larger than {} bytes", self.limits.packed));
        }
        let mut from = s.open(self.ctx, name)?.take(e.size + 1);
        let mut out = self.create(to, 0o600)?;
        io::copy(&mut from, &mut out)
            .map_err(|e| format!("{shown}: {}", gvnix_sys::error_text(&e)))?;
        drop(out);
        let mut f = std::fs::File::open(to).map_err(told(to))?;
        let (sum, n) = sha256_of(&mut f).map_err(told(to))?;
        if n != e.size || sum != e.sha256 {
            return Err(format!("{shown}: it is not the file of the signed list"));
        }
        Ok(())
    }

    fn create(&self, p: &Path, mode: u32) -> Result<gvnix_applet_api::WriteHandle, String> {
        let o = WriteOpts {
            create: true,
            exclusive: true,
            mode: Some(mode),
            ..WriteOpts::default()
        };
        self.ctx.fs().open_write(p, o).map_err(told(p))
    }

    /// Unpacks into the new folder `to`: only files and folders with plain names, all below one
    /// folder, whose name is the answer. Owners, times and rights in the archive do not count.
    fn unpack(&self, packed: &Path, to: &Path) -> Result<String, String> {
        let f = self.ctx.fs().open_read(packed).map_err(told(packed))?;
        let mut src = Gz(flate2::read::GzDecoder::new(io::BufReader::new(f)));
        let mut r = Reader::new(&mut src);
        let bad = |f: Fail| match f {
            Fail::Ends => "not a whole package".to_string(),
            Fail::Read(e) => format!("not a package: {}", gvnix_sys::error_text(&e)),
            Fail::Large(m) => m,
        };
        new_dir(self.ctx, to)?;
        let mut top: Option<String> = None;
        let (mut members, mut total) = (0usize, 0u64);
        let mut buf = vec![0u8; 128 * 1024];
        while let Some(m) = r.next_member().map_err(bad)? {
            members += 1;
            // folders count too
            if members > self.limits.files * 2 {
                return Err(format!("more than {} files", self.limits.files));
            }
            let name = std::str::from_utf8(m.path())
                .map_err(|_| "a name that is not UTF-8".to_string())?
                .to_string();
            let top = top.get_or_insert_with(|| name.split('/').next().unwrap_or("").to_string());
            if !top.starts_with("gvnix-pkg-") {
                return Err(format!("{name:?}: not a package of gvnix"));
            }
            if !matches!(m.kind, Member::File | Member::Dir) || m.map.is_some() {
                return Err(format!(
                    "{name:?} is a {}: a package has only files and folders",
                    m.kind.name()
                ));
            }
            let Some(rel) = inside(&name, top)? else {
                continue;
            };
            let path = to.join(rel);
            if m.kind == Member::Dir {
                if m.stored > 0 {
                    return Err(format!("{name:?}: a folder with data in it"));
                }
                new_dirs(self.ctx, to, rel)?;
                continue;
            }
            if let Some((parent, _)) = rel.rsplit_once('/') {
                new_dirs(self.ctx, to, parent)?;
            }
            let most = if [YML, SUMS, SIG].contains(&rel) {
                self.limits.text
            } else {
                self.limits.file
            };
            let mode = if rel.starts_with("bin/") {
                0o755
            } else {
                0o644
            };
            let mut out = self.create(&path, mode)?;
            let mut n = 0u64;
            loop {
                let k = r.data(&mut buf).map_err(bad)?;
                if k == 0 {
                    break;
                }
                n += k as u64;
                total += k as u64;
                if n > most || total > self.limits.total {
                    return Err(format!("{name:?}: too large"));
                }
                out.write_all(&buf[..k]).map_err(told(&path))?;
            }
            out.set_mode(mode).map_err(told(&path))?;
            out.sync().map_err(told(&path))?;
        }
        if let Some(n) = r.notes.iter().find(|n| n.error) {
            return Err(n.text.clone());
        }
        top.ok_or_else(|| "an empty archive".to_string())
    }

    /// Removes every version of `name`; what was there.
    pub fn remove(&mut self, name: &str) -> Result<Vec<Found>, String> {
        let found: Vec<Found> = self
            .place
            .found()
            .into_iter()
            .filter(|f| f.name == name)
            .collect();
        let fs = self.ctx.fs();
        let out: Vec<(PathBuf, PathBuf)> = found
            .iter()
            .enumerate()
            .map(|(i, f)| {
                let to = format!("{NEW}gone-{}-{i}", std::process::id());
                (f.dir.clone(), self.place.dir.join(to))
            })
            .collect();
        let back = |n: usize| {
            for (home, away) in &out[..n] {
                let _ = fs.rename(away, home);
            }
        };
        self.db.change(
            &[name.to_string()],
            &[],
            || {
                for (i, (home, away)) in out.iter().enumerate() {
                    if let Err(e) = fs.rename(home, away) {
                        back(i);
                        return Err(told(home)(e));
                    }
                }
                Ok(())
            },
            || back(out.len()),
        )?;
        for (f, (_, away)) in found.iter().zip(&out) {
            remove_all(self.ctx, away)?;
            let _ = fs.remove_dir(&self.place.dir.join(&f.version));
        }
        Ok(found)
    }

    /// Makes the record again from `good`, the packages that were checked.
    pub fn rebuild(&mut self, good: &[(Found, Signed)]) -> Result<(), String> {
        let before = Db::read(&self.place.db());
        let rows: Vec<Row> = good
            .iter()
            .map(|(f, s)| {
                before
                    .iter()
                    .find(|r| r.name == f.name && r.sums == s.id)
                    .cloned()
                    .unwrap_or_else(|| Row {
                        name: f.name.clone(),
                        version: f.version.clone(),
                        sums: s.id.clone(),
                        key: s.key.clone(),
                        source: String::new(),
                        installed: 0,
                    })
            })
            .collect();
        let all: Vec<String> = before.into_iter().map(|r| r.name).collect();
        self.db.change(&all, &rows, || Ok(()), || ())
    }
}

struct Gz<R>(flate2::read::GzDecoder<R>);

impl<R: io::BufRead> Pull for Gz<R> {
    fn pull(&mut self, b: &mut [u8]) -> io::Result<usize> {
        self.0.read(b)
    }
}

/// The place's own folder: the user's is private, the system's packages are for all.
pub(crate) fn new_root(ctx: &RunCtx, place: &Place) -> Result<(), String> {
    let mode = if place.whose == Whose::System {
        0o755
    } else {
        0o700
    };
    let fs = ctx.fs();
    if fs.metadata(&place.root, true).is_err() {
        fs.create_dir(&place.root, Some(mode), true)
            .map_err(told(&place.root))?;
    }
    Ok(())
}

/// A folder that only its owner changes; fine when it is there.
pub(crate) fn new_dir(ctx: &RunCtx, p: &Path) -> Result<(), String> {
    match ctx.fs().create_dir(p, Some(0o755), false) {
        Ok(()) => ctx.fs().set_mode(p, 0o755, false).map_err(told(p)),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(e) => Err(told(p)(e)),
    }
}

/// `rel` below `to`, folder by folder.
fn new_dirs(ctx: &RunCtx, to: &Path, rel: &str) -> Result<(), String> {
    let mut p = to.to_path_buf();
    for c in rel.split('/') {
        p.push(c);
        new_dir(ctx, &p)?;
        if !std::fs::symlink_metadata(&p).is_ok_and(|m| m.is_dir()) {
            return Err(format!("{rel:?} is a file and a folder"));
        }
    }
    Ok(())
}

/// Removes `p` and all below it, following no link; fine when it is not there.
fn remove_all(ctx: &RunCtx, p: &Path) -> Result<(), String> {
    let fs = ctx.fs();
    let m = match fs.metadata(p, false) {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(told(p)(e)),
    };
    if m.kind != FileKind::Dir {
        return fs.remove_file(p).map_err(told(p));
    }
    for e in fs.read_dir(p).map_err(told(p))? {
        remove_all(ctx, &p.join(e.map_err(told(p))?.name))?;
    }
    fs.remove_dir(p).map_err(told(p))
}
