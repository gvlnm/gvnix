//! `gvnix pkg`: more commands and data for gvnix, as signed packages of its own releases
//! (02 §13.3). A built-in command always wins, nothing unsigned is used, and nothing is
//! fetched unless `install` or `update` is typed.
//!
//! [`format`] is what a package is, [`make`] makes one, [`place`] is where they are, [`store`]
//! installs and removes, [`cmd`] is the command, [`run`] runs the commands in packages.

pub mod cmd;
pub mod db;
pub mod fetch;
pub mod format;
mod known;
pub mod make;
pub mod place;
pub mod run;
pub mod store;

pub use place::Settings;

use gvnix_applet_api::DynApplet;
use std::sync::OnceLock;

static SETTINGS: OnceLock<fn() -> Settings> = OnceLock::new();
static READ: OnceLock<Settings> = OnceLock::new();

/// What `config.yml` says, read once and only when it is needed.
pub(crate) fn settings() -> Settings {
    READ.get_or_init(|| SETTINGS.get().map(|f| f()).unwrap_or_default())
        .clone()
}

/// Makes `gvnix pkg` and the commands of packages known to [`gvnix_applet_api::find`];
/// `read` gives the settings.
pub fn install(read: fn() -> Settings) {
    let _ = SETTINGS.set(read);
    gvnix_applet_api::install_packaged(find);
}

fn find(name: &str) -> Option<&'static dyn DynApplet> {
    if name == "pkg" {
        return Some(gvnix_applet_api::adapt::<cmd::Pkg>());
    }
    run::find(name, &|k| std::env::var_os(k))
}
