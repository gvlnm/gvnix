//! The last list of a release that was fetched here, kept so that a missing command can name the
//! line that installs it, without asking the network. A list that is not signed, or is another
//! gvnix's, counts as none.

use crate::format::{Limits, List};
use crate::place::{Env, Place, Settings};
use crate::store;
use gvnix_applet_api::{RunCtx, WriteOpts};
use std::io::{self, Read as _, Write as _};
use std::path::PathBuf;

/// The signature's line, then the list.
fn file(p: &Place) -> PathBuf {
    p.root.join("db").join("gvnix_pkg.list")
}

/// Keeps `list`. It is a convenience: that it cannot be written is no error.
pub fn keep(ctx: &RunCtx, p: &Place, list: &[u8], sig: &str) {
    let write = || -> Result<(), String> {
        store::new_root(ctx, p)?;
        store::new_dir(ctx, &p.root.join("db"))?;
        let (to, fs) = (file(p), ctx.fs());
        let new = to.with_extension(format!("new-{}", std::process::id()));
        let w = |e: io::Error| e.to_string();
        let mut f = fs.open_write(&new, WriteOpts::truncate()).map_err(w)?;
        let done = writeln!(f, "{}", sig.trim_end())
            .and_then(|()| f.write_all(list))
            .and_then(|()| fs.rename(&new, &to));
        if done.is_err() {
            let _ = fs.remove_file(&new);
        }
        done.map_err(w)
    };
    let _ = write();
}

fn read(p: &Place, env: Env<'_>) -> Option<List> {
    let most = Limits::DEFAULT.list + Limits::DEFAULT.text;
    let mut b = Vec::new();
    let f = std::fs::File::open(file(p)).ok()?;
    f.take(most).read_to_end(&mut b).ok()?;
    let end = b.iter().position(|&c| c == b'\n')?;
    let sig = std::str::from_utf8(b.get(..end)?).ok()?;
    List::open(b.get(end + 1..)?, sig, &p.keys(env).ok()?).ok()
}

/// Whether a list that is known here has a command `name` for this system.
pub fn offers(name: &str, env: Env<'_>, set: &Settings) -> bool {
    Place::all(env, set).iter().any(|p| {
        read(p, env).is_some_and(|l| {
            l.here()
                .any(|e| e.name == name && e.kind == crate::format::Kind::Command)
        })
    })
}
