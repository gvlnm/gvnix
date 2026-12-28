//! One server for each gvnix folder, so for each user (owner 2026-12-28). It holds a lock on
//! `serve/server.lock` while it runs, which the system takes back however it ends, and says in
//! `serve/server.json` where its page is. Only its user can read that file: it has the page's key.

use serde::{Deserialize, Serialize};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// A server that runs, as it describes itself.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Running {
    pub pid: u32,
    /// `http://127.0.0.1:8090/`, for this computer.
    pub url: String,
    /// `None`: the page asks for the password.
    pub token: Option<String>,
    /// Started by the icon.
    pub icon: bool,
    pub started: u64,
    pub version: String,
}

pub enum Turn {
    /// This process is the server, for as long as it keeps this.
    Ours(Lock),
    Theirs,
}

/// `None` in it: this system or this folder has no locks, and nothing is known of others.
pub struct Lock(#[allow(dead_code)] Option<std::fs::File>);

fn dir(home: &Path) -> PathBuf {
    home.join("serve")
}

pub fn take(home: Option<&Path>) -> Turn {
    let Some(home) = home else {
        return Turn::Ours(Lock(None));
    };
    let open = || {
        gvnix_sys::create_private_dirs(&dir(home))?;
        std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(dir(home).join("server.lock"))
    };
    match open().map(|f| (f.try_lock(), f)) {
        Ok((Ok(()), f)) => {
            // of one that was killed
            forget(home);
            Turn::Ours(Lock(Some(f)))
        }
        Ok((Err(std::fs::TryLockError::WouldBlock), _)) => Turn::Theirs,
        Ok((Err(std::fs::TryLockError::Error(e)), _)) | Err(e) => {
            crate::log!(Info, "no lock in {}: {e}", dir(home).display());
            Turn::Ours(Lock(None))
        }
    }
}

pub fn tell(home: &Path, r: &Running) -> std::io::Result<()> {
    let (p, tmp) = (
        dir(home).join("server.json"),
        dir(home).join("server.json.tmp"),
    );
    let _ = std::fs::remove_file(&tmp);
    let mut f = crate::server::new_file(&tmp, 0o600)?;
    f.write_all(&serde_json::to_vec(r)?)?;
    drop(f);
    std::fs::rename(&tmp, &p)
}

pub fn forget(home: &Path) {
    let _ = std::fs::remove_file(dir(home).join("server.json"));
}

/// The server that runs. It may have started a moment ago, so this waits a little.
pub fn running(home: &Path) -> Option<Running> {
    for _ in 0..40 {
        if let Ok(b) = std::fs::read(dir(home).join("server.json"))
            && let Ok(r) = serde_json::from_slice(&b)
        {
            return Some(r);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    None
}

impl Running {
    /// Whether something still listens there.
    pub fn answers(&self) -> bool {
        let at = self.url.split("://").nth(1).unwrap_or_default();
        at.trim_end_matches('/')
            .parse()
            .is_ok_and(|a| std::net::TcpStream::connect_timeout(&a, Duration::from_secs(2)).is_ok())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_at_a_time() {
        let d = tempfile::tempdir().unwrap();
        let h = Some(d.path());
        let Turn::Ours(first) = take(h) else {
            panic!("nobody has it")
        };
        let me = Running {
            pid: 1,
            url: "http://127.0.0.1:1/".into(),
            token: Some("t".into()),
            icon: false,
            started: 0,
            version: "0".into(),
        };
        tell(d.path(), &me).unwrap();
        assert!(matches!(take(h), Turn::Theirs));
        let r = running(d.path()).unwrap();
        assert_eq!(r.token.as_deref(), Some("t"));
        assert!(!r.answers());
        drop(first);
        // what a killed one said of itself is no longer true
        let Turn::Ours(_second) = take(h) else {
            panic!("it is free again")
        };
        assert!(!d.path().join("serve/server.json").exists());
        assert!(matches!(take(None), Turn::Ours(_)));
    }
}
