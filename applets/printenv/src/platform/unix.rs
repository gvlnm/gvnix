use gvnix_applet_api::prelude::*;

/// Not the pilot: the name comparison of the Unix platforms is the byte comparison `linux.rs`
/// documents, and `environ` works the same way there.
pub fn env_entry<'a>(
    mut env: impl Iterator<Item = (&'a OsStr, &'a OsStr)>,
    name: &OsStr,
) -> Option<&'a OsStr> {
    env.find(|(k, _)| *k == name).map(|(_, v)| v)
}
