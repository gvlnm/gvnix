use gvnix_applet_api::prelude::*;

/// No platform policy for a platform gvnix does not run `printenv` on: the byte comparison, so
/// the 04 §6 `pub use` re-export compiles everywhere G1 checks.
pub fn env_entry<'a>(
    mut env: impl Iterator<Item = (&'a OsStr, &'a OsStr)>,
    name: &OsStr,
) -> Option<&'a OsStr> {
    env.find(|(k, _)| *k == name).map(|(_, v)| v)
}
