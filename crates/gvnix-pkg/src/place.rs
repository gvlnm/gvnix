//! The two places for packages, the keys that are trusted there, and what is installed.

use crate::format::{self, Signed, VERSION, good_name, good_version, platform};
use gvnix_sign::{PublicKey, Purpose};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The public keys that this gvnix trusts from the start, a line each
/// (`gvnix-pkg-key v1 KEYID HEX`): the one that signs the releases, and the second one, kept
/// offline, that can take its place.
pub const BUILT_IN_KEYS: &[&str] = &[
    "gvnix-pkg-key v1 gvnix-packages-1 0ba6f6e379bb90e0c1d60b61857d271aecb8570b94229da775a63bfedfaf369f",
    "gvnix-pkg-key v1 gvnix-packages-2 c30ecdce6cd852322ee75341570c7526c0ffbdcf640d8fd982131b6d2242b4fc",
];

/// What `config.yml` says about packages.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    /// The system's packages are here (`packages: {dir: …}` in `/etc/gvnix/config.yml`).
    pub system_dir: Option<PathBuf>,
    /// The user's (in the user's own `config.yml`).
    pub user_dir: Option<PathBuf>,
    /// Where releases are downloaded from.
    pub from: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Whose {
    System,
    User,
}

impl Whose {
    pub fn word(self) -> &'static str {
        match self {
            Whose::System => "system",
            Whose::User => "user",
        }
    }
}

pub type Env<'a> = &'a dyn Fn(&str) -> Option<OsString>;

#[derive(Clone, Debug)]
pub struct Place {
    pub whose: Whose,
    /// `/var/lib/gvnix`, `~/.gvnix`.
    pub root: PathBuf,
    /// The packages: `ROOT/pkg`, or the folder that is set.
    pub dir: PathBuf,
    /// `GVNIX_SYSTEM_DIR` is set: this "system" belongs to who runs the command.
    moved: bool,
}

/// A package in a place, as far as the names of the folders tell.
#[derive(Clone, Debug)]
pub struct Found {
    pub whose: Whose,
    pub name: String,
    pub version: String,
    pub dir: PathBuf,
}

impl Found {
    /// It is of this gvnix's release.
    pub fn current(&self) -> bool {
        self.version == VERSION
    }
}

/// `GVNIX_SYSTEM_DIR`, which moves `/var/lib/gvnix` (tests, images).
fn moved(env: Env<'_>) -> Option<PathBuf> {
    env("GVNIX_SYSTEM_DIR")
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
}

impl Place {
    pub fn of(whose: Whose, env: Env<'_>, set: &Settings) -> Option<Place> {
        let (root, dir) = match whose {
            Whose::System => (
                moved(env).or_else(|| gvnix_sys::system_data_dir().map(Path::to_path_buf))?,
                &set.system_dir,
            ),
            Whose::User => (gvnix_sys::gvnix_home(env)?, &set.user_dir),
        };
        let dir = dir.clone().unwrap_or_else(|| root.join("pkg"));
        Some(Place {
            whose,
            moved: whose == Whose::System && moved(env).is_some(),
            root,
            dir,
        })
    }

    /// The system's first: a user's package never hides one of root's.
    pub fn all(env: Env<'_>, set: &Settings) -> Vec<Place> {
        [Whose::System, Whose::User]
            .into_iter()
            .filter_map(|w| Place::of(w, env, set))
            .collect()
    }

    pub fn db(&self) -> PathBuf {
        self.root.join("db").join("gvnix_pkg.db")
    }

    pub fn package_dir(&self, version: &str, name: &str) -> PathBuf {
        self.dir.join(version).join(name)
    }

    /// Refuses a folder that someone else could change: it and every folder on the way from the
    /// place's own must be root's or, in the user's place, the user's, and writable by nobody
    /// else. What is not there yet is fine.
    pub fn check_owner(&self, dir: &Path) -> Result<(), String> {
        let mut on_the_way: Vec<&Path> = dir
            .ancestors()
            .take_while(|a| a.starts_with(&self.dir))
            .collect();
        on_the_way.reverse();
        for p in on_the_way {
            let m = match gvnix_sys::sys().metadata(p, false) {
                Ok(m) => m,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
                Err(e) => return Err(format!("{}: {}", p.display(), gvnix_sys::error_text(&e))),
            };
            if m.kind != gvnix_sys::FileKind::Dir {
                return Err(format!("{}: not a folder", p.display()));
            }
            self.check_rights(p, &m)?;
        }
        Ok(())
    }

    fn check_rights(&self, p: &Path, m: &gvnix_sys::FileMeta) -> Result<(), String> {
        let me = gvnix_sys::euid();
        let mine = self.whose == Whose::User || self.moved;
        let owner = m.uid.is_none_or(|u| u == 0 || (mine && Some(u) == me));
        if !owner {
            return Err(format!("{} belongs to another user: not used", p.display()));
        }
        if m.mode.is_some_and(|b| b & 0o022 != 0) {
            return Err(format!(
                "others can write to {}: not used (chmod go-w)",
                p.display()
            ));
        }
        Ok(())
    }

    /// The folders with a package's name, by name and then version; nothing in them is read.
    pub fn found(&self) -> Vec<Found> {
        let names = |d: &Path| -> Vec<String> {
            std::fs::read_dir(d)
                .into_iter()
                .flatten()
                .flatten()
                .filter_map(|e| e.file_name().into_string().ok())
                .collect()
        };
        let mut v: Vec<Found> = names(&self.dir)
            .into_iter()
            .filter(|n| good_version(n))
            .flat_map(|version| {
                let d = self.dir.join(&version);
                names(&d)
                    .into_iter()
                    .filter(|n| good_name(n))
                    .map(|name| Found {
                        whose: self.whose,
                        dir: d.join(&name),
                        name,
                        version: version.clone(),
                    })
                    .collect::<Vec<_>>()
            })
            .collect();
        v.sort_by(|a, b| (&a.name, &a.version).cmp(&(&b.name, &b.version)));
        v
    }

    /// Reads what signs and describes a package; `keys` are this place's.
    pub fn open(&self, f: &Found, keys: &[PublicKey]) -> Result<Signed, String> {
        self.check_owner(&f.dir)?;
        let s = Signed::open(&format::read_texts(&f.dir)?, keys)?;
        if s.package.name != f.name || s.package.version != f.version {
            return Err(format!(
                "it is {} {}, in the folder of another",
                s.package.name, s.package.version
            ));
        }
        if !s.package.fits() {
            return Err(format!(
                "made for {}, not for {}",
                s.package.platform,
                platform()
            ));
        }
        Ok(s)
    }

    /// The keys trusted in this place: the built-in ones and `/etc/gvnix/keys/*.pub`; for the
    /// user's place also `~/.gvnix/keys/*.pub`. So every user can check what root installed.
    pub fn keys(&self, env: Env<'_>) -> Result<Vec<PublicKey>, String> {
        let mut keys = Vec::new();
        for k in BUILT_IN_KEYS {
            keys.push(
                PublicKey::parse(Purpose::PACKAGES, k).map_err(|e| format!("built in: {e}"))?,
            );
        }
        let mut dirs: Vec<PathBuf> = match moved(env) {
            Some(d) => vec![d.join("keys")],
            None => gvnix_sys::system_config_dir()
                .map(|d| d.join("keys"))
                .into_iter()
                .collect(),
        };
        if self.whose == Whose::User {
            dirs.push(self.root.join("keys"));
        }
        for d in dirs {
            read_keys(&d, &mut keys)?;
        }
        Ok(keys)
    }
}

fn read_keys(dir: &Path, keys: &mut Vec<PublicKey>) -> Result<(), String> {
    let bad =
        |p: &Path, e: std::io::Error| format!("{}: {}", p.display(), gvnix_sys::error_text(&e));
    let rd = match std::fs::read_dir(dir) {
        Ok(r) => r,
        Err(e)
            if matches!(
                e.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
            ) =>
        {
            return Ok(());
        }
        Err(e) => return Err(bad(dir, e)),
    };
    let mut files: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "pub"))
        .collect();
    files.sort();
    if files.is_empty() {
        return Ok(());
    }
    for p in std::iter::once(dir).chain(files.iter().map(PathBuf::as_path)) {
        let m = gvnix_sys::sys().metadata(p, true).map_err(|e| bad(p, e))?;
        if m.mode.is_some_and(|b| b & 0o022 != 0) {
            return Err(format!(
                "others can write to {}: no key is trusted from there (chmod go-w)",
                p.display()
            ));
        }
    }
    for p in files {
        let text = std::fs::read_to_string(&p).map_err(|e| bad(&p, e))?;
        if !Purpose::PACKAGES.is_other_key(&text) {
            keys.push(
                PublicKey::parse(Purpose::PACKAGES, &text)
                    .map_err(|e| format!("{}: {e}", p.display()))?,
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_keys_are_two_good_ones() {
        let keys: Vec<PublicKey> = BUILT_IN_KEYS
            .iter()
            .map(|k| PublicKey::parse(Purpose::PACKAGES, k).unwrap())
            .collect();
        assert_eq!(keys.len(), 2);
        assert_ne!(keys[0].id, keys[1].id);
    }
}
